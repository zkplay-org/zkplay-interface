//! The seat identity challenge message (TRUST-MODEL §5 step 3,
//! docs/FRONTEND-SDK.md) — the canonical text a staked wallet EIP-191 personal-signs to
//! prove, TO THE ENCLAVE, that it holds its seat.
//!
//! The game-server sends `IdentityChallenge { nonce }` after ticket
//! verification; the client signs this message (embedded games relay it to the
//! shell, standalone dev pages sign via `window.ethereum`); the server recovers
//! the signer and requires it to equal `ticket.roster[ticket.seat]`.
//!
//! The format lives HERE — in ONE place next to the ticket code — so the
//! shell, the game frontends, the game-server, and every test build the exact
//! same bytes. The shell in particular reconstructs the message ITSELF from
//! the game's `sign_request` fields (never signing free-form iframe bytes), so
//! any drift between builders would surface as a refused seat, not a silent
//! signature over attacker-chosen text.

/// Build the canonical seat-challenge text:
///
/// ```text
/// zkplay.xyz seat challenge
/// session: 0x<64 hex>
/// seat: <n>
/// nonce: 0x<64 hex>
/// ```
pub fn build_seat_challenge_message(session_id: &[u8; 32], seat: u8, nonce: &[u8; 32]) -> String {
    format!(
        "zkplay.xyz seat challenge\nsession: 0x{}\nseat: {seat}\nnonce: 0x{}",
        hex::encode(session_id),
        hex::encode(nonce)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_canonical_form() {
        // Byte-exact: signer recovery depends on every participant building
        // this identical string.
        let msg = build_seat_challenge_message(&[0xAB; 32], 1, &[0x01; 32]);
        assert_eq!(
            msg,
            "zkplay.xyz seat challenge\n\
             session: 0xabababababababababababababababababababababababababababababababab\n\
             seat: 1\n\
             nonce: 0x0101010101010101010101010101010101010101010101010101010101010101"
        );
    }

    #[test]
    fn every_field_changes_the_message() {
        let base = build_seat_challenge_message(&[0xAB; 32], 1, &[0x01; 32]);
        assert_ne!(
            base,
            build_seat_challenge_message(&[0xAC; 32], 1, &[0x01; 32])
        );
        assert_ne!(
            base,
            build_seat_challenge_message(&[0xAB; 32], 0, &[0x01; 32])
        );
        assert_ne!(
            base,
            build_seat_challenge_message(&[0xAB; 32], 1, &[0x02; 32])
        );
    }
}
