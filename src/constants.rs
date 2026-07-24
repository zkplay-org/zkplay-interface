//! Compile-time constants shared platform-wide.

/// Payout fractions are parts-per-billion of the pot; a game's payout vector
/// MUST sum to exactly this (docs/WIT.md decision 5).
pub const PAYOUT_UNIT: u32 = 1_000_000_000;

// --- Presence (docs/WIT.md "Provisional platform numbers") ------------------
// QUIC connection loss is the PRIMARY drop signal (instant); the heartbeat is
// the slow backstop for connections the transport still considers alive. ANY
// authenticated traffic from a seat resets its presence timer.

/// Client → host heartbeat cadence over the reliable stream.
pub const HEARTBEAT_INTERVAL_MS: u64 = 10_000;

/// Silence (no traffic at all) after which the host rules `seat-dropped`.
pub const SEAT_DROPPED_AFTER_MS: u64 = 30_000;

/// The reconnect window: continuously dropped this long → `seat-quit`.
/// Deliberately generous — rules forfeit sooner via `awaiting()`.
pub const SEAT_QUIT_AFTER_DROPPED_MS: u64 = 120_000;

/// Stake → all-present window; missing it aborts the match before `create`.
pub const JOIN_WINDOW_MS: u64 = 60_000;

/// Header carrying the dev-only game-server start token (unset in prod).
pub const HEADER_DEV_TOKEN: &str = "X-ZKPLAY-DEV-TOKEN";

/// A player id is a 32-byte identifier across the whole platform.
pub const PLAYER_ID_LEN: usize = 32;

/// A game-server id is a 32-byte identifier, base64url-encoded on the wire.
pub const SERVER_ID_LEN: usize = 32;

/// Header carrying the fleet **bootstrap** secret. Gates `register` only — the
/// one call a server makes before it has an identity of its own.
pub const HEADER_INTERNAL_TOKEN: &str = "X-ZKPLAY-INTERNAL-TOKEN";

/// Header carrying a server's own token, issued at registration. Gates
/// `update-cert`, so a server can only ever move its OWN cert pin.
pub const HEADER_SERVER_TOKEN: &str = "X-ZKPLAY-SERVER-TOKEN";

/// A server token is 32 random bytes, base64url-encoded on the wire.
pub const SERVER_TOKEN_LEN: usize = 32;

// --- Server → registry heartbeat, token rotation, liveness (docs/SETUP.md §8d) -
// One loop does double duty: it keeps the registry row FRESH (so a crashed or
// scaled-down server stops being handed to clients) and ROTATES the server
// token (so a leaked token dies within a couple of rotations instead of
// forever). `TOKEN_TTL > STALE_AFTER > 2×HEARTBEAT`: a couple of missed beats
// don't drop a healthy server, and a stopped one's token outlives its freshness
// just long enough to self-heal on restart.

/// Server → registry heartbeat cadence: refreshes `updated_at` + token expiry.
pub const SERVER_HEARTBEAT_SECS: u64 = 30;

/// Rotate the server token roughly this often (on the next heartbeat past it).
pub const SERVER_TOKEN_ROTATE_SECS: u64 = 900; // 15 min

/// A server token is rejected past `now + this` (refreshed by each heartbeat),
/// so a server that stops heartbeating loses its token within the window.
pub const SERVER_TOKEN_TTL_SECS: u64 = 300; // 5 min

/// A `live` row whose `updated_at` is older than this is treated as stale and
/// NOT handed to clients (lookup) or picked for new matches.
pub const SERVER_STALE_AFTER_SECS: u64 = 90;
