//! The game-agnostic client ↔ game-server wire protocol.
//!
//! Payloads and views are opaque bytes — the platform standardizes who talks
//! when, not serialization (docs/WIT.md decision 14). A game's payload/view
//! encoding lives in that game's `logic` crate, shared by its frontend.

use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Bumped when these messages change shape.
pub const PROTOCOL_VERSION: u16 = 2;

/// Client → server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientMsg {
    /// A game input; the bytes go to the engine's `step` as
    /// `input.payload`, host-enveloped with seat + arrival time.
    Input(Vec<u8>),
    /// Presence proof for a legally idle player (a chess player thinking).
    /// Any traffic resets the presence timer; this exists for when there is
    /// no other traffic to send (docs/WIT.md "Provisional platform numbers").
    Heartbeat,
    /// REQUIRED first message on the reliable stream (docs/LOBBY.md §4):
    /// the platform-signed ticket naming the session, the roster, and the
    /// sender's seat. The server verifies it against the lobby's pubkey and
    /// refuses the connection otherwise — a valid ticket is the platform's
    /// attestation of a staked match, and there is no other way to a seat.
    Join { ticket: String },
    /// REQUIRED answer to [`ServerMsg::IdentityChallenge`] (TRUST-MODEL §5
    /// step 3): a 65-byte r‖s‖v EIP-191 personal-sign by the STAKED wallet
    /// over the canonical seat-challenge text
    /// (`zkplay_api_shared::seat_challenge`). The server recovers the signer
    /// and requires it to equal `ticket.roster[ticket.seat]` — a leaked
    /// ticket alone cannot take a seat.
    ProveIdentity { signature: Vec<u8> },
}

/// Server → client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServerMsg {
    /// Sent immediately after `Join` verifies, before any Welcome: prove the
    /// staked wallet TO THE ENCLAVE by personal-signing the canonical
    /// seat-challenge text over this nonce (TRUST-MODEL §5 step 3). Answered
    /// with [`ClientMsg::ProveIdentity`] within the join window, or the
    /// connection is refused.
    IdentityChallenge { nonce: [u8; 32] },
    /// First message: which seat you are, and the match's game config.
    /// Seats are assigned by the server — a client that could name its own
    /// seat could claim its opponent's.
    Welcome { seat: u8, game_config: Vec<u8> },
    /// Your view, verbatim from the game's `view(seat)` — opaque bytes only
    /// your game frontend can decode.
    View(Vec<u8>),
    /// The rules (or the host envelope) rejected your input; the match state
    /// is unchanged — try again.
    Rejected { malformed: bool, reason: String },
    /// The match is decided: payout fractions (parts-per-billion, seat
    /// order) and game-defined scores. The last message.
    ///
    /// `signed` is the settlement envelope (docs/LOBBY.md §5): present
    /// when the server holds an escrow binding, `None` in unbound dev runs.
    /// Delivered to EVERY seat — settlement is player-submitted
    /// (TRUST-MODEL §10), so each player must hold the signed outcome.
    Decided {
        payouts: Vec<u32>,
        scores: Vec<i64>,
        signed: Option<SignedOutcome>,
    },
}

/// The enclave-signed outcome the chain settles on: the escrow recovers
/// `signer` from `signature` over its own digest of (domain, chain, escrow,
/// session, payouts) and checks it against the blessed-key registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedOutcome {
    /// The platform session id — the `bytes32` the contract knows the match
    /// by, the match DO's unique id, and the archive's match id, all at once
    /// (docs/LOBBY.md §1).
    pub session_id_hash: [u8; 32],
    /// 65-byte r‖s‖v recoverable secp256k1 signature over the outcome digest.
    pub signature: Vec<u8>,
    /// The signer's Ethereum address (informational — the contract recovers
    /// its own; the frontend uses this for display/debugging).
    pub signer: [u8; 20],
}
