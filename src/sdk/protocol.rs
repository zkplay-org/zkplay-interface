//! The postMessage protocol (docs/FRONTEND-SDK.md) — `SDK_PROTOCOL_VERSION` 1.
//!
//! Every message is a JSON string tagged with `"type"`. The GAME pins the
//! origin of the first valid `init` and sends everything to that origin
//! thereafter; the SHELL allowlists the game origin on its listener. Hex is
//! `0x` + lowercase throughout (the api-shared canonical form).
//!
//! This module is pure — types plus the sign-request validation the shell runs
//! before it will touch a wallet — so the whole contract is host-testable.

use serde::{Deserialize, Serialize};

pub const SDK_PROTOCOL_VERSION: u32 = 1;

/// The only `sign_request.kind` the shell will serve.
pub const SIGN_KIND_SEAT_CHALLENGE: &str = "seat-challenge";

/// Messages the shell sends into the iframe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ShellToGame {
    Init(InitMsg),
    SignResponse(SignResponseMsg),
    /// Playback mode: replay a finished match (the OMNISCIENT record). Sent
    /// instead of `init` when the iframe carries the playback marker. There is no
    /// seat / ticket / signing — playback is spectator-only, and the omniscient
    /// render path is unreachable during live play (two-hook principle).
    PlaybackInit(PlaybackInitMsg),
    /// One archive frame for the game to render at `at_ms`. The shell owns the
    /// timeline and pushes the current frame; the game only draws it.
    PlaybackFrame(PlaybackFrameMsg),
}

/// Messages the game sends up to the shell.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GameToShell {
    /// Sent on load (and again on every iframe reload); the shell answers
    /// with `init`, or refuses loudly on a version mismatch.
    Ready {
        v: u32,
    },
    SignRequest(SignRequestMsg),
    Outcome(OutcomeMsg),
    /// Best-effort status for the match chrome's status line; no game control.
    Phase {
        status: PhaseStatus,
    },
}

/// The capability the shell hands the game: the ticket plus the session
/// context it admits to (docs/FRONTEND-SDK.md — the ticket IS the capability;
/// safe because a seat additionally requires the staked wallet's signature).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InitMsg {
    pub v: u32,
    /// The platform session id, `0x` + 64 hex.
    pub session_id: String,
    /// This player's seat: an index into `roster`.
    pub seat: u8,
    pub game_slug: String,
    pub stake_usdc: u32,
    /// Wallet addresses in seat order, `0x` + 40 hex each.
    pub roster: Vec<String>,
    /// The registry pick serving this match.
    pub server_id: String,
    /// The platform ticket (docs/LOBBY.md §3c) admitting this player.
    pub ticket: String,
    /// Game-specific configuration, opaque to the shell.
    pub game_config: serde_json::Value,
}

/// The playback capability: which finished match to replay. Omniscient — no
/// per-seat view, no signing (the archive is a record, not evidence;
/// TRUST-MODEL §5). The game renders `PlaybackFrame`s via its OWN
/// `render_archive_frame` path, distinct from live `render_view` (WIT decision 20).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaybackInitMsg {
    pub v: u32,
    /// The platform session id, `0x` + 64 hex.
    pub session_id: String,
    pub game_slug: String,
    /// Wallet addresses in seat order (for labelling), `0x` + 40 hex each.
    pub roster: Vec<String>,
    /// Game-specific configuration, opaque to the shell.
    pub game_config: serde_json::Value,
}

/// One omniscient archive frame. `frame` is `0x` + hex of the game's opaque
/// `archive-frame()` bytes (docs/ARCHIVE-FORMAT.md); `at_ms` is match time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaybackFrameMsg {
    pub at_ms: u64,
    pub frame: String,
}

/// The game asking the shell's wallet to sign the enclave's seat challenge.
/// The shell validates these fields against ITS OWN match context and then
/// rebuilds the canonical message itself — the iframe never supplies free-form
/// bytes to sign.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignRequestMsg {
    /// Correlates the eventual `sign_response`; game-chosen, opaque.
    pub id: String,
    pub kind: String,
    /// `0x` + 64 hex; must equal the shell's session.
    pub session_id: String,
    /// Must equal the shell's seat.
    pub seat: u8,
    /// The server-issued challenge nonce, `0x` + 64 hex.
    pub nonce: String,
}

/// Exactly one of `signature` / `error` is set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignResponseMsg {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// The decided match, carrying the enclave-signed settlement envelope the
/// shell's result page settles with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutcomeMsg {
    /// Parts-per-billion payout per seat, roster order (docs/LOBBY.md §5).
    pub payouts: Vec<u32>,
    /// Game-specific score display, opaque to the shell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scores: Option<serde_json::Value>,
    pub signed: SignedEnvelope,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedEnvelope {
    /// `0x` + 64 hex.
    pub session_id: String,
    /// The enclave's 65-byte r‖s‖v signature, `0x` hex.
    pub signature: String,
    /// The recovered enclave address, `0x` + 40 hex (debugging aid; the
    /// contract recovers for itself).
    pub signer: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhaseStatus {
    Connecting,
    Seated,
    Playing,
    Dropped,
}

/// `0x` + lowercase hex — the wire form for every byte string in this
/// protocol.
pub fn hex_0x(bytes: &[u8]) -> String {
    format!("0x{}", hex::encode(bytes))
}

/// Parse `0x`-prefixed hex of any even length.
pub fn parse_hex_0x(s: &str) -> Option<Vec<u8>> {
    hex::decode(s.strip_prefix("0x")?).ok()
}

/// Parse `0x` + 64 lowercase-or-uppercase hex into 32 bytes.
pub fn parse_hex32(s: &str) -> Option<[u8; 32]> {
    let hex_part = s.strip_prefix("0x")?;
    if hex_part.len() != 64 {
        return None;
    }
    let bytes = hex::decode(hex_part).ok()?;
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    Some(out)
}

/// Why the shell refused a `sign_request` (returned to the game as the
/// `sign_response.error`; the wallet is never prompted).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignRequestRejection {
    /// Not a `seat-challenge` — the only signing the shell does for a game.
    WrongKind,
    /// The request's session is not the match this player accepted.
    SessionMismatch,
    /// The request's seat is not this player's seat.
    SeatMismatch,
    /// A field that must be `0x` + 64 hex is not.
    Malformed,
}

impl core::fmt::Display for SignRequestRejection {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::WrongKind => write!(f, "unsupported sign_request kind"),
            Self::SessionMismatch => write!(f, "sign_request session does not match this match"),
            Self::SeatMismatch => write!(f, "sign_request seat does not match this seat"),
            Self::Malformed => write!(f, "malformed sign_request"),
        }
    }
}

/// The validated fields of an accepted `sign_request`, as bytes — exactly what
/// [`crate::seat_challenge::build_seat_challenge_message`] takes,
/// so acceptance and message-building cannot diverge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeatChallengeFields {
    pub session_id: [u8; 32],
    pub seat: u8,
    pub nonce: [u8; 32],
}

/// The shell's gate in front of its wallet: accept only a well-formed
/// seat-challenge for the session AND seat of the match THIS player accepted
/// (`own_*` come from the shell's `MatchCtx`, never from the request).
pub fn validate_sign_request(
    request: &SignRequestMsg,
    own_session_id: &str,
    own_seat: u8,
) -> Result<SeatChallengeFields, SignRequestRejection> {
    if request.kind != SIGN_KIND_SEAT_CHALLENGE {
        return Err(SignRequestRejection::WrongKind);
    }
    let session_id = parse_hex32(&request.session_id).ok_or(SignRequestRejection::Malformed)?;
    // An unparseable own-session means the shell has no match this request
    // could belong to — refuse as a mismatch rather than trusting the request.
    let own_session = parse_hex32(own_session_id).ok_or(SignRequestRejection::SessionMismatch)?;
    if session_id != own_session {
        return Err(SignRequestRejection::SessionMismatch);
    }
    if request.seat != own_seat {
        return Err(SignRequestRejection::SeatMismatch);
    }
    let nonce = parse_hex32(&request.nonce).ok_or(SignRequestRejection::Malformed)?;
    Ok(SeatChallengeFields {
        session_id,
        seat: request.seat,
        nonce,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SID: &str = "0xabababababababababababababababababababababababababababababababab";
    const NONCE: &str = "0x0101010101010101010101010101010101010101010101010101010101010101";

    fn init_msg() -> InitMsg {
        InitMsg {
            v: SDK_PROTOCOL_VERSION,
            session_id: SID.into(),
            seat: 1,
            game_slug: "tic-tac-toe".into(),
            stake_usdc: 25,
            roster: vec![
                format!("0x{}", "11".repeat(20)),
                format!("0x{}", "22".repeat(20)),
            ],
            server_id: "srv-1".into(),
            ticket: "payload.sig".into(),
            game_config: serde_json::json!({ "board": 3 }),
        }
    }

    fn sign_request() -> SignRequestMsg {
        SignRequestMsg {
            id: "sr-1".into(),
            kind: SIGN_KIND_SEAT_CHALLENGE.into(),
            session_id: SID.into(),
            seat: 1,
            nonce: NONCE.into(),
        }
    }

    // --- round trips: every message survives JSON and carries its tag -------

    #[test]
    fn shell_to_game_round_trips() {
        for (msg, tag) in [
            (ShellToGame::Init(init_msg()), "\"type\":\"init\""),
            (
                ShellToGame::SignResponse(SignResponseMsg {
                    id: "sr-1".into(),
                    signature: Some(format!("0x{}", "aa".repeat(65))),
                    error: None,
                }),
                "\"type\":\"sign_response\"",
            ),
            (
                ShellToGame::SignResponse(SignResponseMsg {
                    id: "sr-1".into(),
                    signature: None,
                    error: Some("refused".into()),
                }),
                "\"type\":\"sign_response\"",
            ),
            (
                ShellToGame::PlaybackInit(PlaybackInitMsg {
                    v: SDK_PROTOCOL_VERSION,
                    session_id: SID.into(),
                    game_slug: "tic-tac-toe".into(),
                    roster: vec![
                        format!("0x{}", "11".repeat(20)),
                        format!("0x{}", "22".repeat(20)),
                    ],
                    game_config: serde_json::json!({}),
                }),
                "\"type\":\"playback_init\"",
            ),
            (
                ShellToGame::PlaybackFrame(PlaybackFrameMsg {
                    at_ms: 900,
                    frame: "0xdeadbeef".into(),
                }),
                "\"type\":\"playback_frame\"",
            ),
        ] {
            let json = serde_json::to_string(&msg).unwrap();
            assert!(json.contains(tag), "{json}");
            assert_eq!(serde_json::from_str::<ShellToGame>(&json).unwrap(), msg);
        }
    }

    #[test]
    fn game_to_shell_round_trips() {
        for (msg, tag) in [
            (
                GameToShell::Ready {
                    v: SDK_PROTOCOL_VERSION,
                },
                "\"type\":\"ready\"",
            ),
            (
                GameToShell::SignRequest(sign_request()),
                "\"type\":\"sign_request\"",
            ),
            (
                GameToShell::Outcome(OutcomeMsg {
                    payouts: vec![900_000_000, 0],
                    scores: Some(serde_json::json!([3, 1])),
                    signed: SignedEnvelope {
                        session_id: SID.into(),
                        signature: format!("0x{}", "bb".repeat(65)),
                        signer: format!("0x{}", "cc".repeat(20)),
                    },
                }),
                "\"type\":\"outcome\"",
            ),
            (
                GameToShell::Phase {
                    status: PhaseStatus::Seated,
                },
                "\"type\":\"phase\"",
            ),
        ] {
            let json = serde_json::to_string(&msg).unwrap();
            assert!(json.contains(tag), "{json}");
            assert_eq!(serde_json::from_str::<GameToShell>(&json).unwrap(), msg);
        }
    }

    #[test]
    fn hex_helpers_round_trip() {
        let bytes = vec![0x00, 0xAB, 0xFF];
        assert_eq!(hex_0x(&bytes), "0x00abff");
        assert_eq!(parse_hex_0x("0x00abff"), Some(bytes));
        assert_eq!(parse_hex_0x("00abff"), None, "0x prefix required");
        assert_eq!(parse_hex_0x("0xzz"), None);
    }

    #[test]
    fn phase_status_wire_form_is_snake_case() {
        assert_eq!(
            serde_json::to_string(&PhaseStatus::Connecting).unwrap(),
            "\"connecting\""
        );
    }

    #[test]
    fn unknown_type_fails_parse() {
        for json in [
            r#"{"type":"evil","v":1}"#,
            r#"{"v":1}"#,
            "not json",
            r#"{"type":"ready"}"#, // missing v
        ] {
            assert!(serde_json::from_str::<GameToShell>(json).is_err(), "{json}");
        }
    }

    // --- the sign-request validation matrix ---------------------------------

    #[test]
    fn valid_request_accepted_with_parsed_fields() {
        let fields = validate_sign_request(&sign_request(), SID, 1).unwrap();
        assert_eq!(fields.session_id, [0xAB; 32]);
        assert_eq!(fields.seat, 1);
        assert_eq!(fields.nonce, [0x01; 32]);
        // The accepted fields feed the ONE canonical builder.
        let msg = crate::seat_challenge::build_seat_challenge_message(
            &fields.session_id,
            fields.seat,
            &fields.nonce,
        );
        assert!(msg.starts_with("zkplay.xyz seat challenge\n"));
    }

    #[test]
    fn session_case_is_normalized() {
        let mut req = sign_request();
        req.session_id = SID.to_uppercase().replace("0X", "0x");
        assert!(validate_sign_request(&req, SID, 1).is_ok());
    }

    #[test]
    fn wrong_kind_refused() {
        let mut req = sign_request();
        req.kind = "arbitrary-bytes".into();
        assert_eq!(
            validate_sign_request(&req, SID, 1),
            Err(SignRequestRejection::WrongKind)
        );
    }

    #[test]
    fn wrong_session_refused() {
        let mut req = sign_request();
        req.session_id = format!("0x{}", "cd".repeat(32));
        assert_eq!(
            validate_sign_request(&req, SID, 1),
            Err(SignRequestRejection::SessionMismatch)
        );
    }

    #[test]
    fn wrong_seat_refused() {
        let req = sign_request();
        assert_eq!(
            validate_sign_request(&req, SID, 0),
            Err(SignRequestRejection::SeatMismatch)
        );
    }

    #[test]
    fn shell_without_a_session_refuses() {
        for own in ["", "demo", "0x1234"] {
            assert_eq!(
                validate_sign_request(&sign_request(), own, 1),
                Err(SignRequestRejection::SessionMismatch),
                "{own:?}"
            );
        }
    }

    #[test]
    fn malformed_request_fields_refused() {
        for bad_session in ["", "abab", "0x12", &format!("0x{}", "zz".repeat(32))] {
            let mut req = sign_request();
            req.session_id = bad_session.into();
            assert_eq!(
                validate_sign_request(&req, SID, 1),
                Err(SignRequestRejection::Malformed),
                "{bad_session:?}"
            );
        }
        for bad_nonce in ["", "0101", "0x01", &format!("0x{}", "zz".repeat(32))] {
            let mut req = sign_request();
            req.nonce = bad_nonce.into();
            assert_eq!(
                validate_sign_request(&req, SID, 1),
                Err(SignRequestRejection::Malformed),
                "{bad_nonce:?}"
            );
        }
    }

    #[test]
    fn kind_is_checked_before_fields_leak_anything() {
        // Wrong kind + wrong everything → WrongKind, so the error reveals no
        // detail about the real match context.
        let req = SignRequestMsg {
            id: "sr-1".into(),
            kind: "eth_sign".into(),
            session_id: "garbage".into(),
            seat: 9,
            nonce: "garbage".into(),
        };
        assert_eq!(
            validate_sign_request(&req, SID, 1),
            Err(SignRequestRejection::WrongKind)
        );
    }
}
