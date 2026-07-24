//! Lobby tickets (docs/LOBBY.md §3c) — the platform's signed attestation that a
//! staked match exists and this wallet holds seat `seat` in it.
//!
//! This is the **read side** of the ticket contract — the only part a game
//! client needs: the `Ticket` shape and [`peek_ticket`], which decodes a
//! ticket's payload so a game frontend can read its own session/seat/roster to
//! answer the identity challenge (docs/FRONTEND-SDK.md).
//!
//! The **sign/verify side** — minting (the match DO, with the secret
//! `LOBBY_TICKET_SIGNING_KEY`) and verification (the game-server) — is
//! platform-internal and lives in `zkplay-api-shared`, not in this public
//! contract crate. They share this one `Ticket` definition, so the wire can't
//! drift.
//!
//! Wire form: `base64url(postcard(Ticket)) . base64url(ed25519_sig)`, the
//! signature over `DOMAIN ‖ 0x00 ‖ payload`.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::{Deserialize, Serialize};

pub const TICKET_VERSION: u8 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ticket {
    pub version: u8,
    /// The platform session id — the match DO's unique id, the game-server's
    /// match id, and the on-chain `bytes32`, all at once (LOBBY.md §1).
    pub session_id: [u8; 32],
    pub game_slug: String,
    pub stake_usdc: u32,
    /// Wallet addresses in seat order; length = the game's declared seat count.
    pub roster: Vec<[u8; 20]>,
    /// This ticket-holder's seat: an index into `roster`.
    pub seat: u8,
    pub expires_at_unix: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TicketError {
    Malformed,
    BadSignature,
    Expired,
    /// Structurally signed but semantically impossible: bad version, seat out
    /// of range, empty or duplicate-address roster.
    Invalid,
}

impl core::fmt::Display for TicketError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Malformed => write!(f, "malformed ticket"),
            Self::BadSignature => write!(f, "ticket signature invalid"),
            Self::Expired => write!(f, "ticket expired"),
            Self::Invalid => write!(f, "ticket contents invalid"),
        }
    }
}

/// Decode a ticket's payload WITHOUT verifying its signature — client-side
/// introspection only (a game client needs its own session/seat/roster to
/// answer the identity challenge). NEVER a substitute for the platform's
/// verification: the game-server always verifies, and a peeked ticket proves
/// nothing.
pub fn peek_ticket(wire: &str) -> Result<Ticket, TicketError> {
    let (payload_b64, _) = wire.split_once('.').ok_or(TicketError::Malformed)?;
    let payload = URL_SAFE_NO_PAD
        .decode(payload_b64)
        .map_err(|_| TicketError::Malformed)?;
    postcard::from_bytes(&payload).map_err(|_| TicketError::Malformed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ticket() -> Ticket {
        Ticket {
            version: TICKET_VERSION,
            session_id: [0xAA; 32],
            game_slug: "conformance".into(),
            stake_usdc: 25,
            roster: vec![[0x11; 20], [0x22; 20]],
            seat: 1,
            expires_at_unix: 9_000,
        }
    }

    /// Build a wire form without the sign side (which lives in the platform):
    /// `base64url(postcard(ticket)) . <anything>` — peek ignores the signature.
    fn wire_for(t: &Ticket) -> String {
        format!(
            "{}.sig",
            URL_SAFE_NO_PAD.encode(postcard::to_allocvec(t).unwrap())
        )
    }

    #[test]
    fn peek_decodes_without_verifying() {
        let wire = wire_for(&ticket());
        assert_eq!(peek_ticket(&wire).unwrap(), ticket());
        // Peek ignores the signature entirely — even a mangled one decodes…
        let (payload, _) = wire.split_once('.').unwrap();
        assert_eq!(peek_ticket(&format!("{payload}.!!!")).unwrap(), ticket());
        // …but a mangled payload does not.
        assert!(peek_ticket("!!!.sig").is_err());
        assert!(peek_ticket("no-dot").is_err());
    }
}
