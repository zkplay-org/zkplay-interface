//! `sdk::live_client` — the game-agnostic live-match client (the "SDK seed").
//!
//! This is the transport driver every ZKPlay game frontend runs, lifted out of
//! the per-game `play.rs` files (tic-tac-toe/pong/sea-battle/highcard) so it
//! exists once. It knows nothing about any game: inputs go out as **opaque
//! bytes** the game encoded, and views arrive as **opaque bytes** the game
//! decodes ([`Event::View`]). The `@zkplay/sdk` npm package is a thin
//! wasm-bindgen wrapper over this module (see `sdk-js/`).
//!
//! # The connect dance (docs/SETUP.md §5.5)
//!
//! 1. POST `lookup(server_id)` to the api → `{public_ip, quic_port, cert_hash}`
//! 2. decode the base64url hash to 32 raw bytes
//! 3. `WebTransport` to `https://{ip}:{port}` pinning that hash — **every time**,
//!    never cached (servers rotate certs ~every 8 days; there is no CA, the pin
//!    is the whole trust root).
//!
//! Then the seating handshake on the reliable stream — `Join{ticket}` →
//! `IdentityChallenge{nonce}` → sign (shell wallet relay OR `window.ethereum`)
//! → `ProveIdentity{sig}` → `Welcome{seat}` (TRUST-MODEL §5 step 3: the enclave
//! seats wallets, not tickets) — and finally the play loop, which differs only
//! by [`Transport`]: turn-based games stream inputs/views, realtime games send
//! them as datagrams (redundantly for inputs, one-per-tick for views).

use std::cell::RefCell;
use std::rc::Rc;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use bytes::Bytes;
use futures::channel::mpsc;
use futures::StreamExt as _;
use gloo_net::http::Request;
use gloo_timers::future::TimeoutFuture;
use wasm_bindgen_futures::spawn_local;

use crate::constants::HEARTBEAT_INTERVAL_MS;
use crate::game_server::{LookupRequest, LookupResponse, PATH_LOOKUP};
use crate::live::framing::FrameReader;
use crate::live::protocol::{ClientMsg, ServerMsg, SignedOutcome};
use crate::live::{codec, framing};
use crate::sdk::game::Shell;
use crate::sdk::protocol::{hex_0x, parse_hex_0x, OutcomeMsg, PhaseStatus, SignedEnvelope};
use crate::seat_challenge::build_seat_challenge_message;
use crate::ticket::peek_ticket;

const READ_CHUNK: usize = 4096;

/// How the game's opaque input/view bytes cross the wire.
pub enum Transport {
    /// Turn-based: inputs + views ride the framed reliable stream.
    Reliable,
    /// Realtime: inputs + views ride datagrams (Welcome/Rejected/Decided still
    /// ride the reliable stream). The held input is (re)sent every
    /// `input_resend_ms` — redundancy over a lossy pipe, not flooding (the
    /// server's sticky-input rules make repeats free).
    Datagram { input_resend_ms: u32 },
}

/// Everything needed to reach a match. `api_base_url` was a per-game frontend
/// const (`config::URL_API`); as a shared client it is a field.
pub struct Config {
    pub api_base_url: String,
    pub server_id: String,
    pub ticket: String,
    pub transport: Transport,
}

/// How the seat-identity challenge gets signed (docs/FRONTEND-SDK.md).
pub enum Signer {
    /// Embedded: relay to the shell's validated wallet; the outcome + phase
    /// updates also flow up to the shell (player-submitted settlement).
    Shell(Rc<Shell>),
    /// Standalone dev: sign directly via `window.ethereum` over the ticket's
    /// own roster address.
    WindowEthereum,
}

/// What the game UI needs to know, as it happens. [`Event::View`] carries the
/// **opaque** per-seat view bytes — the game decodes them with its own rules
/// (this crate never learns a game's shape).
#[derive(Debug)]
pub enum Event {
    Status(String),
    Seated {
        seat: u8,
    },
    View(Vec<u8>),
    Rejected {
        malformed: bool,
        reason: String,
    },
    Finished {
        payouts: Vec<u32>,
        scores: Vec<i64>,
        signed: Option<SignedOutcome>,
    },
}

/// Play one match to its `Decided`, reporting [`Event`]s as they happen.
/// `inputs` feeds opaque game-input payloads (the game encodes its own move
/// bytes); `report` receives every [`Event`].
pub async fn play(
    config: Config,
    signer: Signer,
    inputs: mpsc::UnboundedReceiver<Vec<u8>>,
    report: impl Fn(Event),
) -> Result<(), String> {
    let shell = match &signer {
        Signer::Shell(shell) => Some(shell.clone()),
        Signer::WindowEthereum => None,
    };

    send_phase(shell.as_deref(), PhaseStatus::Connecting);
    report(Event::Status(format!(
        "looking up server {}…",
        config.server_id
    )));
    let server = lookup(&config.api_base_url, &config.server_id).await?;

    report(Event::Status(format!(
        "connecting to {}:{} (pinning {}…)",
        server.public_ip,
        server.quic_port,
        &server.cert_hash[..8.min(server.cert_hash.len())]
    )));
    let session = connect(&server).await?;

    // The client opens the stream — the server is waiting on it.
    let (mut send, recv) = session
        .open_bi()
        .await
        .map_err(|e| format!("opening a stream: {e}"))?;
    let mut reader = Reader::new(recv);

    // Ticket-only seating (docs/LOBBY.md §4): Join MUST be the first message.
    // Writing it directly here (before any input/heartbeat machinery) keeps
    // that guarantee.
    write_msg(
        &mut send,
        &ClientMsg::Join {
            ticket: config.ticket.clone(),
        },
    )
    .await?;

    // The identity challenge (TRUST-MODEL §5 step 3), before any Welcome and
    // before any input machinery starts talking.
    let ServerMsg::IdentityChallenge { nonce } = reader.next().await? else {
        return Err("expected the identity challenge after Join".to_owned());
    };
    report(Event::Status("proving seat identity…".to_owned()));
    let signature = seat_signature(&signer, &config.ticket, &nonce).await?;
    write_msg(&mut send, &ClientMsg::ProveIdentity { signature }).await?;

    match config.transport {
        Transport::Reliable => play_reliable(send, reader, inputs, shell.as_deref(), &report).await,
        Transport::Datagram { input_resend_ms } => {
            play_datagram(
                session,
                send,
                reader,
                inputs,
                input_resend_ms,
                shell.as_deref(),
                &report,
            )
            .await
        }
    }
}

/// Turn-based loop: one writer task owns the send stream so inputs and
/// heartbeats never interleave; views arrive framed on the same stream.
async fn play_reliable(
    send: web_transport::SendStream,
    mut reader: Reader,
    mut inputs: mpsc::UnboundedReceiver<Vec<u8>>,
    shell: Option<&Shell>,
    report: &impl Fn(Event),
) -> Result<(), String> {
    // One writer owns `send`; inputs + heartbeats funnel in as messages.
    let (tx, mut rx) = mpsc::unbounded::<ClientMsg>();
    {
        let mut send = send;
        spawn_local(async move {
            while let Some(msg) = rx.next().await {
                if let Err(err) = write_msg(&mut send, &msg).await {
                    web_sys::console::warn_1(&format!("writer stopped: {err}").into());
                    return;
                }
            }
        });
    }

    // Heartbeat: presence proof while the player thinks (any traffic resets the
    // server's timer; this covers idle).
    {
        let tx = tx.clone();
        spawn_local(async move {
            loop {
                TimeoutFuture::new(HEARTBEAT_INTERVAL_MS as u32).await;
                if tx.unbounded_send(ClientMsg::Heartbeat).is_err() {
                    return;
                }
            }
        });
    }

    // Forward the game's opaque input payloads.
    {
        let tx = tx.clone();
        spawn_local(async move {
            while let Some(bytes) = inputs.next().await {
                if tx.unbounded_send(ClientMsg::Input(bytes)).is_err() {
                    return;
                }
            }
        });
    }

    let ServerMsg::Welcome { seat, .. } = reader.next().await? else {
        return Err("expected Welcome after the identity proof".to_owned());
    };
    send_phase(shell, PhaseStatus::Seated);
    report(Event::Seated { seat });

    let mut playing = false;
    loop {
        match reader.next().await? {
            ServerMsg::View(bytes) => {
                if !playing {
                    playing = true;
                    send_phase(shell, PhaseStatus::Playing);
                }
                report(Event::View(bytes));
            }
            ServerMsg::Rejected { malformed, reason } => {
                report(Event::Rejected { malformed, reason })
            }
            ServerMsg::Decided {
                payouts,
                scores,
                signed,
            } => {
                relay_finished(shell, report, payouts, scores, signed);
                return Ok(());
            }
            ServerMsg::Welcome { .. } => return Err("unexpected second Welcome".to_owned()),
            ServerMsg::IdentityChallenge { .. } => {
                return Err("unexpected identity challenge mid-match".to_owned())
            }
        }
    }
}

/// Realtime loop: inputs go out redundantly by datagram (the held value is
/// resent on a cadence), views arrive by datagram (a lost one is corrected by
/// the next tick), and must-arrive messages ride the reliable stream.
#[allow(clippy::too_many_arguments)]
async fn play_datagram(
    session: web_transport::Session,
    mut send: web_transport::SendStream,
    mut reader: Reader,
    mut inputs: mpsc::UnboundedReceiver<Vec<u8>>,
    input_resend_ms: u32,
    shell: Option<&Shell>,
    report: &impl Fn(Event),
) -> Result<(), String> {
    // The latest opaque input, resent on the cadence below. `None` until the
    // game sends its first input.
    let latest: Rc<RefCell<Option<Vec<u8>>>> = Rc::new(RefCell::new(None));
    {
        let latest = latest.clone();
        spawn_local(async move {
            while let Some(bytes) = inputs.next().await {
                *latest.borrow_mut() = Some(bytes);
            }
        });
    }
    {
        let session = session.clone();
        let latest = latest.clone();
        spawn_local(async move {
            loop {
                TimeoutFuture::new(input_resend_ms).await;
                let current = latest.borrow().clone();
                if let Some(bytes) = current {
                    let Ok(encoded) = codec::encode(&ClientMsg::Input(bytes)) else {
                        return;
                    };
                    if session.send_datagram(Bytes::from(encoded)).await.is_err() {
                        return;
                    }
                }
            }
        });
    }

    // Precomputed heartbeat frame (sent from the loop so `send` has one owner).
    let heartbeat = framing::encode_frame(
        &codec::encode(&ClientMsg::Heartbeat).map_err(|e| format!("encoding heartbeat: {e}"))?,
    )
    .map_err(|e| format!("framing heartbeat: {e}"))?;

    // Views in, by datagram, funnelled to the single report site below.
    let (view_tx, mut view_rx) = mpsc::unbounded::<ServerMsg>();
    {
        let session = session.clone();
        spawn_local(async move {
            loop {
                let Ok(payload) = session.recv_datagram().await else {
                    return;
                };
                if let Ok(msg) = codec::decode::<ServerMsg>(&payload) {
                    if view_tx.unbounded_send(msg).is_err() {
                        return;
                    }
                }
            }
        });
    }

    let ServerMsg::Welcome { seat, .. } = reader.next().await? else {
        return Err("expected Welcome after the identity proof".to_owned());
    };
    send_phase(shell, PhaseStatus::Seated);
    report(Event::Seated { seat });

    let mut hb_elapsed: u32 = 0;
    let mut playing = false;
    loop {
        use futures::FutureExt as _;
        futures::select! {
            msg = view_rx.next() => {
                if let Some(ServerMsg::View(bytes)) = msg {
                    if !playing {
                        playing = true;
                        send_phase(shell, PhaseStatus::Playing);
                    }
                    report(Event::View(bytes));
                }
            }
            msg = reader.next().fuse() => {
                match msg? {
                    ServerMsg::Rejected { malformed, reason } => {
                        report(Event::Rejected { malformed, reason })
                    }
                    ServerMsg::Decided { payouts, scores, signed } => {
                        relay_finished(shell, report, payouts, scores, signed);
                        return Ok(());
                    }
                    // The server never streams realtime views, but a view that
                    // arrives here decodes the same — pass its bytes through.
                    ServerMsg::View(bytes) => report(Event::View(bytes)),
                    ServerMsg::Welcome { .. } => {
                        return Err("unexpected second Welcome".to_owned())
                    }
                    ServerMsg::IdentityChallenge { .. } => {
                        return Err("unexpected identity challenge mid-match".to_owned())
                    }
                }
            }
            _ = TimeoutFuture::new(1_000).fuse() => {
                hb_elapsed += 1_000;
                if u64::from(hb_elapsed) >= HEARTBEAT_INTERVAL_MS {
                    hb_elapsed = 0;
                    send.write(&heartbeat)
                        .await
                        .map_err(|e| format!("heartbeat write: {e}"))?;
                }
            }
        }
    }
}

/// Answer the identity challenge: embedded relays to the shell's wallet,
/// standalone signs via `window.ethereum` over the ticket's roster address.
async fn seat_signature(
    signer: &Signer,
    ticket_str: &str,
    nonce: &[u8; 32],
) -> Result<Vec<u8>, String> {
    let signature_hex = match signer {
        Signer::Shell(shell) => shell
            .request_seat_signature(nonce)
            .await
            .map_err(|e| format!("the shell refused the seat signature: {e}"))?,
        Signer::WindowEthereum => {
            let ticket = peek_ticket(ticket_str).map_err(|e| format!("undecodable ticket: {e}"))?;
            let address = crate::format_eth_address(&ticket.roster[usize::from(ticket.seat)]);
            let message = build_seat_challenge_message(&ticket.session_id, ticket.seat, nonce);
            crate::sdk::eth::personal_sign(&message, &address)
                .await
                .map_err(|e| format!("wallet signing failed: {e}"))?
        }
    };
    parse_hex_0x(&signature_hex).ok_or("the seat signature is not 0x hex".to_owned())
}

/// The debug console copy + (embedded) the envelope relay to the shell +
/// the final [`Event::Finished`]. Settlement is player-submitted (TRUST-MODEL
/// §10): the shell's result page settles from the relayed envelope.
fn relay_finished(
    shell: Option<&Shell>,
    report: &impl Fn(Event),
    payouts: Vec<u32>,
    scores: Vec<i64>,
    signed: Option<SignedOutcome>,
) {
    if let Some(signed) = &signed {
        web_sys::console::log_1(
            &format!(
                "SIGNED_OUTCOME session_id={} signature={} signer={}",
                hex_0x(&signed.session_id_hash),
                hex_0x(&signed.signature),
                hex_0x(&signed.signer),
            )
            .into(),
        );
    }
    if let (Some(shell), Some(signed)) = (shell, &signed) {
        shell.send_outcome(OutcomeMsg {
            payouts: payouts.clone(),
            scores: Some(serde_json::json!(scores)),
            signed: SignedEnvelope {
                session_id: hex_0x(&signed.session_id_hash),
                signature: hex_0x(&signed.signature),
                signer: hex_0x(&signed.signer),
            },
        });
    }
    report(Event::Finished {
        payouts,
        scores,
        signed,
    });
}

fn send_phase(shell: Option<&Shell>, status: PhaseStatus) {
    if let Some(shell) = shell {
        shell.send_phase(status);
    }
}

/// Ask the api where the server is and what to pin. Never cached (§5.5).
async fn lookup(api_base_url: &str, server_id: &str) -> Result<LookupResponse, String> {
    let url = format!("{api_base_url}{PATH_LOOKUP}");
    let response = Request::post(&url)
        .json(&LookupRequest {
            server_id: server_id.to_owned(),
        })
        .map_err(|e| format!("building the lookup request: {e}"))?
        .send()
        .await
        .map_err(|e| format!("lookup failed (is the api running?): {e}"))?;

    if !response.ok() {
        return Err(format!(
            "lookup returned HTTP {} — is that server id live?",
            response.status()
        ));
    }
    response
        .json::<LookupResponse>()
        .await
        .map_err(|e| format!("decoding the lookup response: {e}"))
}

/// Open a WebTransport session, pinning the server's cert hash.
async fn connect(server: &LookupResponse) -> Result<web_transport::Session, String> {
    // The wire carries base64url; the browser API wants the raw 32 bytes.
    let hash = URL_SAFE_NO_PAD
        .decode(&server.cert_hash)
        .map_err(|e| format!("the cert hash is not base64url: {e}"))?;

    let client = web_transport::ClientBuilder::new()
        .with_server_certificate_hashes(vec![hash])
        .map_err(|e| format!("pinning the cert hash: {e}"))?;

    // Bare IP, no DNS. https:// is required by the API even though no CA is
    // involved — the pin is what establishes trust.
    let url = format!("https://{}:{}", server.public_ip, server.quic_port);
    client
        .connect(url.parse().map_err(|e| format!("bad server url: {e}"))?)
        .await
        .map_err(|e| {
            format!(
                "WebTransport connect failed: {e}. If this persists, the server may have \
                 rotated its cert since the lookup, or UDP {} may be blocked.",
                server.quic_port
            )
        })
}

async fn write_msg(stream: &mut web_transport::SendStream, msg: &ClientMsg) -> Result<(), String> {
    let payload = codec::encode(msg).map_err(|e| format!("encoding: {e}"))?;
    let frame = framing::encode_frame(&payload).map_err(|e| format!("framing: {e}"))?;
    stream
        .write(&frame)
        .await
        .map_err(|e| format!("writing to the stream: {e}"))?;
    Ok(())
}

/// Reads framed `ServerMsg`s off the session's reliable stream.
struct Reader {
    stream: web_transport::RecvStream,
    frames: FrameReader,
}

impl Reader {
    fn new(stream: web_transport::RecvStream) -> Self {
        Self {
            stream,
            frames: FrameReader::new(),
        }
    }

    async fn next(&mut self) -> Result<ServerMsg, String> {
        loop {
            if let Some(payload) = self
                .frames
                .next_frame()
                .map_err(|e| format!("framing error from server: {e}"))?
            {
                return codec::decode(&payload).map_err(|e| format!("undecodable message: {e}"));
            }
            let chunk = self
                .stream
                .read(READ_CHUNK)
                .await
                .map_err(|e| format!("reading from the stream: {e}"))?
                .ok_or_else(|| "the server closed the connection".to_owned())?;
            self.frames.push(&chunk);
        }
    }
}
