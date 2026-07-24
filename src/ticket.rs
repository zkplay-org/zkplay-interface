//! Lobby tickets (docs/LOBBY.md §3c) — the platform's signed attestation
//! that a staked match exists and this wallet holds seat `seat` in it.
//!
//! Minted by the match DO (ed25519, `LOBBY_TICKET_SIGNING_KEY`); verified by
//! the game-server against `ZKPLAY_LOBBY_TICKET_PUBKEY`. Verification lives
//! HERE — with no Worker dependencies — so the enclave links exactly the code
//! these tests exercise. Asymmetric on purpose: the enclave holds no secret
//! shared with Cloudflare.
//!
//! Wire form: `base64url(postcard(Ticket)) . base64url(ed25519_sig)`, signature
//! over `DOMAIN ‖ 0x00 ‖ payload`.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};

const DOMAIN: &[u8] = b"zkplay.ticket.v1";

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

fn signed_bytes(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(DOMAIN.len() + 1 + payload.len());
    out.extend_from_slice(DOMAIN);
    out.push(0);
    out.extend_from_slice(payload);
    out
}

pub fn mint_ticket(signing_seed: &[u8; 32], ticket: &Ticket) -> String {
    let payload = postcard::to_allocvec(ticket).expect("ticket serialize");
    let key = SigningKey::from_bytes(signing_seed);
    let sig = key.sign(&signed_bytes(&payload));
    format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(&payload),
        URL_SAFE_NO_PAD.encode(sig.to_bytes())
    )
}

/// The public half of a ticket-signing seed, as the 32 bytes the game-server
/// configures (`ZKPLAY_LOBBY_TICKET_PUBKEY`).
pub fn ticket_pubkey(signing_seed: &[u8; 32]) -> [u8; 32] {
    SigningKey::from_bytes(signing_seed)
        .verifying_key()
        .to_bytes()
}

/// Decode a ticket's payload WITHOUT verifying its signature — client-side
/// introspection only (a game client needs its own session/seat/roster to
/// answer the identity challenge, docs/FRONTEND-SDK.md). Never a substitute
/// for [`verify_ticket`]: the game-server always verifies, and a peeked
/// ticket proves nothing.
pub fn peek_ticket(wire: &str) -> Result<Ticket, TicketError> {
    let (payload_b64, _) = wire.split_once('.').ok_or(TicketError::Malformed)?;
    let payload = URL_SAFE_NO_PAD
        .decode(payload_b64)
        .map_err(|_| TicketError::Malformed)?;
    postcard::from_bytes(&payload).map_err(|_| TicketError::Malformed)
}

pub fn verify_ticket(pubkey: &[u8; 32], wire: &str, now_unix: u64) -> Result<Ticket, TicketError> {
    let (payload_b64, sig_b64) = wire.split_once('.').ok_or(TicketError::Malformed)?;
    let payload = URL_SAFE_NO_PAD
        .decode(payload_b64)
        .map_err(|_| TicketError::Malformed)?;
    let sig_bytes: [u8; 64] = URL_SAFE_NO_PAD
        .decode(sig_b64)
        .map_err(|_| TicketError::Malformed)?
        .try_into()
        .map_err(|_| TicketError::Malformed)?;

    let key = VerifyingKey::from_bytes(pubkey).map_err(|_| TicketError::BadSignature)?;
    key.verify(&signed_bytes(&payload), &Signature::from_bytes(&sig_bytes))
        .map_err(|_| TicketError::BadSignature)?;

    let ticket: Ticket = postcard::from_bytes(&payload).map_err(|_| TicketError::Malformed)?;

    if now_unix >= ticket.expires_at_unix {
        return Err(TicketError::Expired);
    }
    if ticket.version != TICKET_VERSION
        || ticket.roster.is_empty()
        || usize::from(ticket.seat) >= ticket.roster.len()
    {
        return Err(TicketError::Invalid);
    }
    // All roster addresses must be distinct — one wallet, one seat.
    for (i, a) in ticket.roster.iter().enumerate() {
        if ticket.roster[..i].contains(a) {
            return Err(TicketError::Invalid);
        }
    }
    Ok(ticket)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: [u8; 32] = [7; 32];

    fn ticket() -> Ticket {
        Ticket {
            version: TICKET_VERSION,
            session_id: [0xAA; 32],
            game_slug: "tic-tac-toe".into(),
            stake_usdc: 25,
            roster: vec![[0x11; 20], [0x22; 20]],
            seat: 1,
            expires_at_unix: 9_000,
        }
    }

    fn pubkey() -> [u8; 32] {
        ticket_pubkey(&SEED)
    }

    #[test]
    fn round_trip() {
        let wire = mint_ticket(&SEED, &ticket());
        assert_eq!(verify_ticket(&pubkey(), &wire, 8_999).unwrap(), ticket());
    }

    #[test]
    fn peek_decodes_without_verifying() {
        let wire = mint_ticket(&SEED, &ticket());
        assert_eq!(peek_ticket(&wire).unwrap(), ticket());
        // Peek ignores the signature entirely — even a mangled one decodes…
        let (payload, _) = wire.split_once('.').unwrap();
        assert_eq!(peek_ticket(&format!("{payload}.!!!")).unwrap(), ticket());
        // …but a mangled payload does not.
        assert!(peek_ticket("!!!.sig").is_err());
        assert!(peek_ticket("no-dot").is_err());
    }

    #[test]
    fn n_seat_roster_round_trips() {
        let mut t = ticket();
        t.roster = (0..10u8).map(|i| [i; 20]).collect();
        t.seat = 9;
        let wire = mint_ticket(&SEED, &t);
        assert_eq!(verify_ticket(&pubkey(), &wire, 0).unwrap(), t);
    }

    #[test]
    fn expired_fails() {
        let wire = mint_ticket(&SEED, &ticket());
        assert_eq!(
            verify_ticket(&pubkey(), &wire, 9_000),
            Err(TicketError::Expired)
        );
    }

    #[test]
    fn wrong_key_fails() {
        let wire = mint_ticket(&SEED, &ticket());
        let other = ticket_pubkey(&[8; 32]);
        assert_eq!(
            verify_ticket(&other, &wire, 0),
            Err(TicketError::BadSignature)
        );
    }

    #[test]
    fn any_field_tamper_fails() {
        let wire = mint_ticket(&SEED, &ticket());
        let (_, sig) = wire.split_once('.').unwrap();
        // Re-encode modified payloads under the ORIGINAL signature: every
        // field flip must invalidate it.
        let mutations: Vec<Ticket> = vec![
            {
                let mut t = ticket();
                t.session_id = [0xAB; 32];
                t
            },
            {
                let mut t = ticket();
                t.game_slug = "pong".into();
                t
            },
            {
                let mut t = ticket();
                t.stake_usdc = 26;
                t
            },
            {
                let mut t = ticket();
                t.roster[0] = [0x12; 20];
                t
            },
            {
                let mut t = ticket();
                t.seat = 0;
                t
            },
            {
                let mut t = ticket();
                t.expires_at_unix = u64::MAX;
                t
            },
        ];
        for m in mutations {
            let payload = postcard::to_allocvec(&m).unwrap();
            let forged = format!(
                "{}.{sig}",
                base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&payload)
            );
            assert_eq!(
                verify_ticket(&pubkey(), &forged, 0),
                Err(TicketError::BadSignature),
                "{m:?}"
            );
        }
    }

    #[test]
    fn seat_out_of_range_fails() {
        let mut t = ticket();
        t.seat = 2;
        let wire = mint_ticket(&SEED, &t);
        assert_eq!(
            verify_ticket(&pubkey(), &wire, 0),
            Err(TicketError::Invalid)
        );
    }

    #[test]
    fn duplicate_roster_address_fails() {
        let mut t = ticket();
        t.roster = vec![[0x11; 20], [0x11; 20]];
        let wire = mint_ticket(&SEED, &t);
        assert_eq!(
            verify_ticket(&pubkey(), &wire, 0),
            Err(TicketError::Invalid)
        );
    }

    #[test]
    fn empty_roster_fails() {
        let mut t = ticket();
        t.roster = vec![];
        t.seat = 0;
        let wire = mint_ticket(&SEED, &t);
        assert_eq!(
            verify_ticket(&pubkey(), &wire, 0),
            Err(TicketError::Invalid)
        );
    }

    #[test]
    fn wrong_version_fails() {
        let mut t = ticket();
        t.version = 2;
        let wire = mint_ticket(&SEED, &t);
        assert_eq!(
            verify_ticket(&pubkey(), &wire, 0),
            Err(TicketError::Invalid)
        );
    }

    #[test]
    fn malformed_wire_fails() {
        for wire in ["", "no-dot", "!!!.abc", "abc.!!!", "YQ.YQ"] {
            assert!(verify_ticket(&pubkey(), wire, 0).is_err(), "{wire}");
        }
    }
}
