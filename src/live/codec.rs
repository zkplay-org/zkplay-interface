//! The wire codec: postcard.
//!
//! Compact, cheap to decode, and `no_std`-friendly. The SAME encoding is used
//! for live messages and for the session record. The choice is a preference,
//! not a contract (its original motivation is historical —
//! docs/historical/design-evolution.md); it is kept because it works.

use alloc::vec::Vec;
use serde::{de::DeserializeOwned, Serialize};

/// A codec failure. Postcard's own error is not re-exported: callers can only
/// act on "this didn't decode", and keeping it opaque means the codec stays
/// swappable without changing every caller's error handling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodecError {
    /// The value could not be encoded.
    Encode,
    /// The bytes were not a valid encoding of the target type.
    Decode,
}

impl core::fmt::Display for CodecError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            CodecError::Encode => f.write_str("failed to encode message"),
            CodecError::Decode => f.write_str("failed to decode message"),
        }
    }
}

impl core::error::Error for CodecError {}

/// Encode a message to bytes.
pub fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, CodecError> {
    postcard::to_allocvec(value).map_err(|_| CodecError::Encode)
}

/// Decode a message from bytes.
pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, CodecError> {
    postcard::from_bytes(bytes).map_err(|_| CodecError::Decode)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
    struct Sample {
        seat: u8,
        secret: [u8; 32],
    }

    #[test]
    fn roundtrips() {
        let value = Sample {
            seat: 1,
            secret: [7; 32],
        };
        let bytes = encode(&value).unwrap();
        assert_eq!(decode::<Sample>(&bytes).unwrap(), value);
    }

    #[test]
    fn garbage_fails_to_decode() {
        assert_eq!(decode::<Sample>(&[0xFF]), Err(CodecError::Decode));
    }

    /// A truncated buffer must be an error, never a silently short read.
    #[test]
    fn truncated_input_fails_to_decode() {
        let bytes = encode(&Sample {
            seat: 1,
            secret: [7; 32],
        })
        .unwrap();
        assert_eq!(
            decode::<Sample>(&bytes[..bytes.len() - 1]),
            Err(CodecError::Decode)
        );
    }

    #[test]
    fn encoding_is_compact() {
        // 1 seat byte + 32 secret bytes, no field names on the wire.
        let bytes = encode(&Sample {
            seat: 1,
            secret: [7; 32],
        })
        .unwrap();
        assert_eq!(bytes.len(), 33);
    }

    #[test]
    fn empty_input_fails_to_decode() {
        assert_eq!(decode::<Sample>(&[]), Err(CodecError::Decode));
    }
}
