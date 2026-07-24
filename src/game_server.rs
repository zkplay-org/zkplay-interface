//! The game-server registry: register, rotate a cert hash, look one up.
//!
//! This is the registry that makes the WebTransport cert pin work
//! (docs/SETUP.md §5). Three participants:
//!
//! - the **game-server** calls [`PATH_REGISTER`] at startup and
//!   [`PATH_UPDATE_CERT`] on every rotation (both internal-only);
//! - the **browser** calls [`PATH_LOOKUP`] immediately before connecting, to get
//!   the hash it will pin.
//!
//! §5.5 is the rule that shapes this: clients fetch the hash **fresh at connect
//! time and never cache it**. A stale hash is a failed connection, because the
//! server may have rotated since.

use serde::{Deserialize, Serialize};

/// Register a server (internal — game-server only).
pub const PATH_REGISTER: &str = "/game-server/register";
/// Publish a rotated cert hash (internal — game-server only).
pub const PATH_UPDATE_CERT: &str = "/game-server/update-cert";
/// Keepalive + token rotation (internal — game-server only).
pub const PATH_HEARTBEAT: &str = "/game-server/heartbeat";
/// Retire this server (internal — graceful scale-down).
pub const PATH_DEREGISTER: &str = "/game-server/deregister";
/// Resolve a server's connection details (called by browsers).
pub const PATH_LOOKUP: &str = "/game-server/lookup";

/// Announce a game-server and its initial cert.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterRequest {
    /// Address browsers will dial. QUIC is reached by bare IP — no DNS, no CDN
    /// in front of game traffic (docs/SETUP.md §5).
    pub public_ip: String,
    pub http_port: u16,
    pub quic_port: u16,
    /// base64url-no-pad of `sha256(cert_der)`.
    pub cert_hash: String,
    /// RFC 3339 UTC.
    pub cert_expires_at: String,
    /// `us` | `eu` | `none` — matchmaking's server-selection key (lobby.md
    /// §4/L5). `none` (the dev server) satisfies every seeker preference.
    pub region: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterResponse {
    /// Server-assigned id; the handle used by [`UpdateCertRequest`] and
    /// [`LookupRequest`]. Public — browsers look servers up by it.
    pub server_id: String,
    /// This server's own credential, for [`PATH_UPDATE_CERT`].
    ///
    /// **Returned exactly once and never again** — the api stores only a hash of
    /// it. Secret: whoever holds it can move this server's cert pin, so keep it
    /// in memory and never log it.
    pub server_token: String,
}

/// Publish a newly rotated cert hash.
///
/// Authenticated with this server's own [`RegisterResponse::server_token`] in
/// the `X-ZKPLAY-SERVER-TOKEN` header — NOT the fleet bootstrap secret, so one
/// server can never move another's pin.
///
/// **The game-server must land this call BEFORE swapping its live cert**
/// (docs/SETUP.md §5.4). The registry is the client's source of truth, so it has
/// to know the new hash no later than the endpoint starts serving it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateCertRequest {
    pub server_id: String,
    pub cert_hash: String,
    pub cert_expires_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateCertResponse {}

/// Keepalive: refreshes the server's liveness (`updated_at`) and its token
/// expiry. Set `rotate` to also ROTATE the token — the api mints a fresh one and
/// returns it. Authenticated with the current server token (`X-ZKPLAY-SERVER-
/// TOKEN`); the api accepts the previous token too during the rotation grace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatRequest {
    pub server_id: String,
    /// Ask the api to mint a new token this beat (roughly every
    /// `SERVER_TOKEN_ROTATE_SECS`). The server switches to it only on success.
    pub rotate: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatResponse {
    /// The freshly minted token when `rotate` was set — returned exactly once,
    /// the server swaps to it AFTER this 200 (publish-then-swap). `None` for a
    /// plain keepalive.
    pub server_token: Option<String>,
}

/// Retire this server on graceful shutdown (status → `dead`) so no new match is
/// routed to a draining process. Authenticated with the server token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeregisterRequest {
    pub server_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeregisterResponse {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookupRequest {
    pub server_id: String,
}

/// Everything a browser needs to open a pinned WebTransport session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookupResponse {
    pub public_ip: String,
    pub quic_port: u16,
    /// base64url-no-pad; the client decodes it to 32 raw bytes for
    /// `serverCertificateHashes`.
    pub cert_hash: String,
}
