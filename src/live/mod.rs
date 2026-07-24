//! Live-session transport primitives: framing, codec, and the game-agnostic
//! wire protocol.
//!
//! **Deliberately game-agnostic.** Nothing here knows what any game is. A
//! frame carries opaque bytes; [`protocol`]'s messages carry opaque payloads
//! and views; a game's own encoding lives in that game's `logic` crate.
//!
//! A transport that names games welds itself to the game list: every consumer
//! recompiles and re-matches over games it will never handle.
//! Adding a game here must
//! not require editing this module.

pub mod codec;
pub mod framing;
pub mod protocol;
