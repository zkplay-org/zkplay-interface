//! `zkplay-sdk` — the shell⇄game embed contract (docs/FRONTEND-SDK.md).
//!
//! A game runs inside the shell's sandboxed cross-origin iframe and talks to
//! it over `postMessage` with the JSON messages in [`protocol`]. The two
//! halves of the conversation live here:
//!
//! - [`game`] — used by game frontends: handshake with the shell (falling back
//!   to standalone when there is no embedding parent), relay the enclave's
//!   seat challenge to the shell's wallet, deliver the signed outcome.
//! - [`shell`] — used by the landing crate: host the iframe, answer `ready`
//!   with `init` (the ticket travels there, never in a URL), validate and
//!   serve `sign_request`, surface `outcome`/`phase` as signals.
//!
//! The protocol is the contract (FRONTEND-SDK.md is its spec once the track
//! lands); this crate is the reference client. Security posture in one line:
//! the shell only ever signs the canonical seat-challenge text it rebuilds
//! ITSELF from validated fields, and a leaked ticket alone cannot take a seat
//! because the game-server demands the staked wallet's signature (TRUST-MODEL
//! §5 step 3).

pub mod eth;
pub mod game;
pub mod protocol;
pub mod shell;
pub mod timeline;
