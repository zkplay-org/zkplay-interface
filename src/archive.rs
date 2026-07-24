//! The match archive container (docs/ARCHIVE-FORMAT.md, WIT.md decision 20,
//! TRUST-MODEL §5).
//!
//! **A record, not evidence.** Money moves on the enclave's signature; nothing
//! re-runs a match. The archive is the game's `archive-frame` output stream — an
//! omniscient spectator view for watching, debugging, and highlight reels —
//! wrapped in this host-owned, game-agnostic container. Frame bytes are opaque:
//! only the game's own frontend (its required playback renderer) can interpret
//! them.
//!
//! **Seek-indexed + streamable.** Frames are appended as they are produced (the
//! writer never holds the whole match in memory — playback plan decision 4), and
//! a footer index maps each frame's `at_ms` to its byte offset for O(1) scrub.
//! This module holds the format constants, the header/frame types, and a
//! `no_std` reader over an in-memory buffer (reused by the SDK). The streaming
//! *writer* lives in the game-server (it needs std/tokio + seek).
//!
//! **No result metadata here.** Payouts, scores, and the settlement roster live
//! in the `game_session` D1 row, never in this file (playback plan decision 5).

use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::live::codec;

/// File magic: ASCII "ZKPA".
pub const ARCHIVE_MAGIC: [u8; 4] = *b"ZKPA";

/// Bumped when the container layout changes shape (docs/ARCHIVE-FORMAT.md).
pub const ARCHIVE_VERSION: u16 = 2;

/// Fixed preamble length: magic(4) + version(2) + header_len(4) + index_offset(8)
/// + frame_count(4).
pub const PREAMBLE_LEN: usize = 22;

/// Byte offset of `index_offset` within the preamble (patched at close).
const OFF_INDEX_OFFSET: usize = 10;
/// Byte offset of `frame_count` within the preamble (patched at close).
const OFF_FRAME_COUNT: usize = 18;

/// One index entry: `(at_ms, byte offset of the frame record)`.
const INDEX_ENTRY_LEN: usize = 16;
/// Per-frame record prefix: at_ms(8) + len(4).
const FRAME_PREFIX_LEN: usize = 12;

/// What produced the frames — the match context, all known at t=0 (`create`).
/// Self-identifying so the file stands alone; carries NO result metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveHeader {
    /// The game slug (matches the registry row).
    pub game: String,
    /// The contract version the game declared.
    pub engine_version: u32,
    /// sha256 of the engine component that ran this match (TRUST-MODEL #39).
    pub component_digest: [u8; 32],
    /// The host-drawn seed. Publishing it post-settlement is part of the reveal —
    /// nobody outside the enclave saw it during play.
    pub seed: Vec<u8>,
    /// The platform match config (may be empty).
    pub game_config: Vec<u8>,
}

/// One archive frame, host-stamped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveFrame {
    /// Ms since match start (t=0 = `create`) when this frame was produced.
    pub at_ms: u64,
    /// The game's opaque frame bytes, verbatim from `archive-frame()`.
    pub frame: Vec<u8>,
}

/// A malformed or truncated archive buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArchiveError {
    /// Not an archive (bad magic).
    BadMagic,
    /// A container version this build does not understand.
    UnknownVersion(u16),
    /// The buffer ends before a declared region does.
    Truncated,
    /// The header block did not decode.
    BadHeader,
    /// A frame index is out of range.
    FrameOutOfRange,
}

/// Build the 22-byte preamble. `index_offset` / `frame_count` are `0`
/// placeholders while streaming, then the real values when the writer patches
/// offset 0 at close.
pub fn encode_preamble(header_len: u32, index_offset: u64, frame_count: u32) -> [u8; PREAMBLE_LEN] {
    let mut out = [0u8; PREAMBLE_LEN];
    out[0..4].copy_from_slice(&ARCHIVE_MAGIC);
    out[4..6].copy_from_slice(&ARCHIVE_VERSION.to_le_bytes());
    out[6..10].copy_from_slice(&header_len.to_le_bytes());
    out[OFF_INDEX_OFFSET..OFF_INDEX_OFFSET + 8].copy_from_slice(&index_offset.to_le_bytes());
    out[OFF_FRAME_COUNT..OFF_FRAME_COUNT + 4].copy_from_slice(&frame_count.to_le_bytes());
    out
}

/// Encode one frame record: `[at_ms u64][len u32][bytes]`.
pub fn encode_frame_record(at_ms: u64, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(FRAME_PREFIX_LEN + bytes.len());
    out.extend_from_slice(&at_ms.to_le_bytes());
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
    out
}

/// Encode one index entry: `[at_ms u64][offset u64]`.
pub fn encode_index_entry(at_ms: u64, offset: u64) -> [u8; INDEX_ENTRY_LEN] {
    let mut out = [0u8; INDEX_ENTRY_LEN];
    out[0..8].copy_from_slice(&at_ms.to_le_bytes());
    out[8..16].copy_from_slice(&offset.to_le_bytes());
    out
}

fn read_u32(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at + 4)?;
    Some(u32::from_le_bytes(s.try_into().ok()?))
}

fn read_u64(b: &[u8], at: usize) -> Option<u64> {
    let s = b.get(at..at + 8)?;
    Some(u64::from_le_bytes(s.try_into().ok()?))
}

/// A read-only view over an in-memory archive buffer (docs/ARCHIVE-FORMAT.md).
///
/// `no_std`: works over `&[u8]` so the SDK (wasm) and the game-server's own tests
/// share one parser. Seeks to any frame by `at_ms` without loading the rest.
pub struct ArchiveReader<'a> {
    data: &'a [u8],
    header: ArchiveHeader,
    /// `(at_ms, offset)` in ascending `at_ms` (== frame order).
    index: Vec<(u64, u64)>,
}

impl<'a> ArchiveReader<'a> {
    /// Parse the preamble, header, and index. Does not touch frame payloads.
    pub fn parse(data: &'a [u8]) -> Result<Self, ArchiveError> {
        if data.len() < PREAMBLE_LEN {
            return Err(ArchiveError::Truncated);
        }
        if data[0..4] != ARCHIVE_MAGIC {
            return Err(ArchiveError::BadMagic);
        }
        let version = u16::from_le_bytes([data[4], data[5]]);
        if version != ARCHIVE_VERSION {
            return Err(ArchiveError::UnknownVersion(version));
        }
        let header_len = read_u32(data, 6).ok_or(ArchiveError::Truncated)? as usize;
        let index_offset =
            read_u64(data, OFF_INDEX_OFFSET).ok_or(ArchiveError::Truncated)? as usize;
        let frame_count = read_u32(data, OFF_FRAME_COUNT).ok_or(ArchiveError::Truncated)? as usize;

        let header_bytes = data
            .get(PREAMBLE_LEN..PREAMBLE_LEN + header_len)
            .ok_or(ArchiveError::Truncated)?;
        let header: ArchiveHeader =
            codec::decode(header_bytes).map_err(|_| ArchiveError::BadHeader)?;

        let index_end = index_offset
            .checked_add(
                frame_count
                    .checked_mul(INDEX_ENTRY_LEN)
                    .ok_or(ArchiveError::Truncated)?,
            )
            .ok_or(ArchiveError::Truncated)?;
        let index_bytes = data
            .get(index_offset..index_end)
            .ok_or(ArchiveError::Truncated)?;
        let mut index = Vec::with_capacity(frame_count);
        for entry in index_bytes.chunks_exact(INDEX_ENTRY_LEN) {
            let at_ms = u64::from_le_bytes(entry[0..8].try_into().unwrap());
            let offset = u64::from_le_bytes(entry[8..16].try_into().unwrap());
            index.push((at_ms, offset));
        }

        Ok(Self {
            data,
            header,
            index,
        })
    }

    pub fn header(&self) -> &ArchiveHeader {
        &self.header
    }

    pub fn frame_count(&self) -> usize {
        self.index.len()
    }

    /// The `at_ms` of frame `i` (from the index, no payload read).
    pub fn frame_at_ms(&self, i: usize) -> Option<u64> {
        self.index.get(i).map(|(at_ms, _)| *at_ms)
    }

    /// Read frame `i`'s payload, following its indexed byte offset.
    pub fn frame(&self, i: usize) -> Result<ArchiveFrame, ArchiveError> {
        let (_, offset) = *self.index.get(i).ok_or(ArchiveError::FrameOutOfRange)?;
        let offset = offset as usize;
        let at_ms = read_u64(self.data, offset).ok_or(ArchiveError::Truncated)?;
        let len = read_u32(self.data, offset + 8).ok_or(ArchiveError::Truncated)? as usize;
        let start = offset + FRAME_PREFIX_LEN;
        let bytes = self
            .data
            .get(start..start + len)
            .ok_or(ArchiveError::Truncated)?;
        Ok(ArchiveFrame {
            at_ms,
            frame: bytes.to_vec(),
        })
    }

    /// The last frame at or before `at_ms` (the one on screen at that scrub
    /// point), or frame 0 if `at_ms` precedes the first. `None` for an empty
    /// archive.
    pub fn seek_at_ms(&self, at_ms: u64) -> Option<usize> {
        if self.index.is_empty() {
            return None;
        }
        // partition_point: first index strictly after `at_ms`.
        let after = self.index.partition_point(|(t, _)| *t <= at_ms);
        Some(after.saturating_sub(1))
    }

    /// Load every frame (convenience for tests / small archives).
    pub fn frames(&self) -> Result<Vec<ArchiveFrame>, ArchiveError> {
        (0..self.frame_count()).map(|i| self.frame(i)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Assemble a container the way the writer does (in-memory), for parser tests.
    fn build(header: &ArchiveHeader, frames: &[(u64, Vec<u8>)]) -> Vec<u8> {
        let header_bytes = codec::encode(header).unwrap();
        let mut out = Vec::new();
        out.extend_from_slice(&encode_preamble(header_bytes.len() as u32, 0, 0));
        out.extend_from_slice(&header_bytes);
        let mut index = Vec::new();
        for (at_ms, bytes) in frames {
            index.push((*at_ms, out.len() as u64));
            out.extend_from_slice(&encode_frame_record(*at_ms, bytes));
        }
        let index_offset = out.len() as u64;
        for (at_ms, off) in &index {
            out.extend_from_slice(&encode_index_entry(*at_ms, *off));
        }
        // Patch the preamble.
        out[..PREAMBLE_LEN].copy_from_slice(&encode_preamble(
            header_bytes.len() as u32,
            index_offset,
            frames.len() as u32,
        ));
        out
    }

    fn header() -> ArchiveHeader {
        ArchiveHeader {
            game: "tic-tac-toe".into(),
            engine_version: 1,
            component_digest: [7u8; 32],
            seed: alloc::vec![9u8; 32],
            game_config: Vec::new(),
        }
    }

    #[test]
    fn round_trips_header_and_frames() {
        let frames = alloc::vec![
            (0u64, alloc::vec![1, 2, 3]),
            (150u64, alloc::vec![4, 5]),
            (900u64, alloc::vec![6, 7, 8, 9]),
        ];
        let buf = build(&header(), &frames);
        let r = ArchiveReader::parse(&buf).unwrap();
        assert_eq!(r.header(), &header());
        assert_eq!(r.frame_count(), 3);
        assert_eq!(r.frame(1).unwrap().frame, alloc::vec![4, 5]);
        assert_eq!(r.frame(1).unwrap().at_ms, 150);
        assert_eq!(r.frames().unwrap().len(), 3);
    }

    #[test]
    fn seeks_by_at_ms() {
        let frames = alloc::vec![
            (0u64, alloc::vec![0]),
            (150u64, alloc::vec![1]),
            (900u64, alloc::vec![2]),
        ];
        let buf = build(&header(), &frames);
        let r = ArchiveReader::parse(&buf).unwrap();
        assert_eq!(r.seek_at_ms(0), Some(0));
        assert_eq!(r.seek_at_ms(100), Some(0)); // before the second frame
        assert_eq!(r.seek_at_ms(150), Some(1)); // exactly on it
        assert_eq!(r.seek_at_ms(500), Some(1)); // between 2nd and 3rd
        assert_eq!(r.seek_at_ms(10_000), Some(2)); // past the end → last
    }

    #[test]
    fn empty_archive_has_no_frames() {
        let buf = build(&header(), &[]);
        let r = ArchiveReader::parse(&buf).unwrap();
        assert_eq!(r.frame_count(), 0);
        assert_eq!(r.seek_at_ms(0), None);
        assert!(r.frame(0).is_err());
    }

    #[test]
    fn rejects_bad_magic_and_version() {
        let mut buf = build(&header(), &[(0, alloc::vec![1])]);
        let mut bad_magic = buf.clone();
        bad_magic[0] = b'X';
        assert!(matches!(
            ArchiveReader::parse(&bad_magic),
            Err(ArchiveError::BadMagic)
        ));
        buf[4] = 99; // version low byte
        assert!(matches!(
            ArchiveReader::parse(&buf),
            Err(ArchiveError::UnknownVersion(_))
        ));
    }

    #[test]
    fn rejects_a_truncated_buffer() {
        let buf = build(&header(), &[(0, alloc::vec![1, 2, 3])]);
        assert!(matches!(
            ArchiveReader::parse(&buf[..PREAMBLE_LEN - 1]),
            Err(ArchiveError::Truncated)
        ));
    }
}
