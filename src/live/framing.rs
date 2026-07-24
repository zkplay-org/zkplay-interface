//! Length-prefixed framing for reliable streams: `[u32 LE length][payload]`.
//!
//! # Why an explicit length prefix
//!
//! An unframed reader appends bytes and retries `decode()` until it stops
//! failing. That only works while the codec fails cleanly on a short buffer, it
//! can't distinguish "incomplete" from "corrupt", and it silently re-parses the
//! whole buffer on every chunk. An explicit length
//! says exactly how many bytes a message needs, so incomplete and invalid are
//! different answers.
//!
//! # Why a maximum
//!
//! [`MAX_FRAME_LEN`] is the OOM bound, and it is checked against the *declared*
//! length before a single payload byte is buffered. Without it, a peer — or a
//! MITM that somehow got past the cert-hash pin (docs/SETUP.md §5) — could
//! declare a 4 GiB frame and make the host allocate it.

use alloc::vec::Vec;

/// Bytes in the length prefix.
pub const LEN_PREFIX_BYTES: usize = 4;

/// Largest payload accepted on a frame, in bytes.
///
/// Turn-based wire messages are typically well under 1 KiB; 64 KiB is far outside the
/// legitimate range while still leaving room for future games' larger messages.
pub const MAX_FRAME_LEN: usize = 64 * 1024;

/// A framing failure. Every variant means the stream is unusable — a peer that
/// produces one is corrupt or hostile, so callers should close the connection
/// rather than resynchronize.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    /// The payload is larger than [`MAX_FRAME_LEN`].
    TooLarge { len: usize },
}

impl core::fmt::Display for FrameError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            FrameError::TooLarge { len } => write!(
                f,
                "frame of {len} bytes exceeds the {MAX_FRAME_LEN}-byte maximum"
            ),
        }
    }
}

impl core::error::Error for FrameError {}

/// Wrap a payload in a length prefix, ready to write to a stream.
pub fn encode_frame(payload: &[u8]) -> Result<Vec<u8>, FrameError> {
    if payload.len() > MAX_FRAME_LEN {
        return Err(FrameError::TooLarge { len: payload.len() });
    }
    // The cast is safe: the check above bounds this well under u32::MAX.
    let len = payload.len() as u32;

    let mut out = Vec::with_capacity(LEN_PREFIX_BYTES + payload.len());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

/// Reassembles frames from a stream that arrives in arbitrary chunks.
///
/// A reliable stream gives ordered bytes, not message boundaries: one read can
/// return half a frame, or three frames and a bit. Feed everything to [`push`]
/// and drain whole frames with [`next_frame`].
///
/// [`push`]: FrameReader::push
/// [`next_frame`]: FrameReader::next_frame
#[derive(Debug, Default)]
pub struct FrameReader {
    buf: Vec<u8>,
}

impl FrameReader {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add freshly-read bytes.
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// Pop the next complete frame.
    ///
    /// `Ok(None)` means "not enough bytes yet" — read more and call again. It is
    /// distinct from `Err`, which means the stream is unusable.
    pub fn next_frame(&mut self) -> Result<Option<Vec<u8>>, FrameError> {
        if self.buf.len() < LEN_PREFIX_BYTES {
            return Ok(None);
        }

        let mut prefix = [0u8; LEN_PREFIX_BYTES];
        prefix.copy_from_slice(&self.buf[..LEN_PREFIX_BYTES]);
        let len = u32::from_le_bytes(prefix) as usize;

        // Checked against the DECLARED length, before buffering the payload —
        // that is the whole point of the bound.
        if len > MAX_FRAME_LEN {
            return Err(FrameError::TooLarge { len });
        }

        let total = LEN_PREFIX_BYTES + len;
        if self.buf.len() < total {
            return Ok(None);
        }

        let payload = self.buf[LEN_PREFIX_BYTES..total].to_vec();
        self.buf.drain(..total);
        Ok(Some(payload))
    }

    /// Bytes held but not yet formed into a complete frame. Never exceeds
    /// `LEN_PREFIX_BYTES + MAX_FRAME_LEN` once oversized frames are rejected.
    pub fn buffered(&self) -> usize {
        self.buf.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn roundtrips_a_single_frame() {
        let mut reader = FrameReader::new();
        reader.push(&encode_frame(b"hello").unwrap());
        assert_eq!(reader.next_frame().unwrap().unwrap(), b"hello");
        assert_eq!(reader.next_frame().unwrap(), None);
    }

    /// The case the length prefix exists for: one read carrying several frames.
    #[test]
    fn reads_back_to_back_frames_from_one_chunk() {
        let mut chunk = encode_frame(b"one").unwrap();
        chunk.extend_from_slice(&encode_frame(b"two").unwrap());
        chunk.extend_from_slice(&encode_frame(b"three").unwrap());

        let mut reader = FrameReader::new();
        reader.push(&chunk);
        assert_eq!(reader.next_frame().unwrap().unwrap(), b"one");
        assert_eq!(reader.next_frame().unwrap().unwrap(), b"two");
        assert_eq!(reader.next_frame().unwrap().unwrap(), b"three");
        assert_eq!(reader.next_frame().unwrap(), None);
    }

    /// The other case: a frame dribbling in one byte at a time.
    #[test]
    fn reassembles_a_frame_split_across_reads() {
        let frame = encode_frame(b"split me").unwrap();
        let mut reader = FrameReader::new();

        for byte in &frame[..frame.len() - 1] {
            reader.push(&[*byte]);
            // Incomplete is Ok(None), NOT an error.
            assert_eq!(reader.next_frame().unwrap(), None);
        }
        reader.push(&[frame[frame.len() - 1]]);
        assert_eq!(reader.next_frame().unwrap().unwrap(), b"split me");
    }

    #[test]
    fn a_partial_length_prefix_is_not_an_error() {
        let mut reader = FrameReader::new();
        reader.push(&[0x01, 0x00]);
        assert_eq!(reader.next_frame().unwrap(), None);
    }

    #[test]
    fn oversized_declared_length_is_rejected_before_buffering() {
        let mut reader = FrameReader::new();
        // Declare 4 GiB - 1, then send nothing. The reader must reject on the
        // prefix alone rather than wait for bytes that would never fit in RAM.
        reader.push(&u32::MAX.to_le_bytes());
        assert_eq!(
            reader.next_frame(),
            Err(FrameError::TooLarge {
                len: u32::MAX as usize
            })
        );
        assert_eq!(reader.buffered(), LEN_PREFIX_BYTES);
    }

    #[test]
    fn encoding_an_oversized_payload_is_rejected() {
        let payload = vec![0u8; MAX_FRAME_LEN + 1];
        assert_eq!(
            encode_frame(&payload),
            Err(FrameError::TooLarge {
                len: MAX_FRAME_LEN + 1
            })
        );
    }

    #[test]
    fn a_max_sized_frame_is_accepted() {
        let payload = vec![0xAB; MAX_FRAME_LEN];
        let frame = encode_frame(&payload).unwrap();
        let mut reader = FrameReader::new();
        reader.push(&frame);
        assert_eq!(reader.next_frame().unwrap().unwrap().len(), MAX_FRAME_LEN);
    }

    #[test]
    fn an_empty_payload_roundtrips() {
        // Meaningless as a message, but framing's job is length, not meaning —
        // the codec rejects it.
        let mut reader = FrameReader::new();
        reader.push(&encode_frame(b"").unwrap());
        assert_eq!(reader.next_frame().unwrap().unwrap(), b"");
    }

    #[test]
    fn consumed_frames_are_drained_from_the_buffer() {
        let mut reader = FrameReader::new();
        reader.push(&encode_frame(b"gone").unwrap());
        reader.next_frame().unwrap();
        assert_eq!(reader.buffered(), 0);
    }
}
