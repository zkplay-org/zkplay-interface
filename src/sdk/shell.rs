//! `sdk::shell` — the embedding half, used by the landing crate
//! (docs/FRONTEND-SDK.md). [`GameFrame`] owns the sandboxed cross-origin iframe, answers
//! every `ready` with `init` (so an iframe reload re-handshakes), gates
//! `sign_request` through [`super::protocol::validate_sign_request`] before
//! any wallet involvement, and surfaces `outcome`/`phase` as signals for the
//! match/result views.

use std::cell::RefCell;
use std::rc::Rc;

use crate::seat_challenge::build_seat_challenge_message;
use futures::future::LocalBoxFuture;
use futures_signals::signal::Mutable;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;
use web_sys::{HtmlIFrameElement, MessageEvent};

use super::game::PLAYBACK_MARKER;
use super::protocol::{
    validate_sign_request, GameToShell, InitMsg, OutcomeMsg, PhaseStatus, PlaybackFrameMsg,
    PlaybackInitMsg, ShellToGame, SignResponseMsg, SDK_PROTOCOL_VERSION,
};

/// Signs the canonical seat-challenge text with THIS player's wallet. The
/// text is built by the shell from validated fields — the signer never sees
/// game-supplied bytes.
pub type SeatSigner = Rc<dyn Fn(String) -> LocalBoxFuture<'static, Result<String, String>>>;

type MessageListener = Closure<dyn FnMut(MessageEvent)>;

pub struct GameFrameConfig {
    /// The iframe `src` — the game bundle (`URL_GAME_PLAYER` in dev, a
    /// different localhost port than the shell so the isolation is real).
    pub game_url: String,
    /// The allowlisted origin: messages are accepted from and sent to it only.
    pub game_origin: String,
    /// Built by the caller from its `MatchCtx`; `v` is stamped here.
    pub init: InitMsg,
    pub signer: SeatSigner,
}

/// The shell-side controller. Create it, embed [`GameFrame::iframe`] in the
/// match view, and watch the signals; drop (or [`GameFrame::dispose`]) on
/// unmount to detach the window listener.
pub struct GameFrame {
    iframe: HtmlIFrameElement,
    /// The decided match, once the game delivers the enclave envelope.
    pub outcome: Mutable<Option<OutcomeMsg>>,
    /// Best-effort game status for the match chrome's status line.
    pub phase: Mutable<Option<PhaseStatus>>,
    /// The game's protocol version when it isn't ours — the loud refusal
    /// (FRONTEND-SDK Q4). No `init` is sent to a mismatched game.
    pub version_mismatch: Mutable<Option<u32>>,
    listener: RefCell<Option<MessageListener>>,
}

fn post_to_game(iframe: &HtmlIFrameElement, origin: &str, msg: &ShellToGame) {
    let Some(window) = iframe.content_window() else {
        return;
    };
    let json = serde_json::to_string(msg).expect("message serialize");
    let _ = window.post_message(&JsValue::from_str(&json), origin);
}

impl GameFrame {
    pub fn new(config: GameFrameConfig) -> Result<Rc<Self>, JsValue> {
        let window = web_sys::window().ok_or_else(|| JsValue::from_str("no window"))?;
        let document = window
            .document()
            .ok_or_else(|| JsValue::from_str("no document"))?;
        let iframe: HtmlIFrameElement = document.create_element("iframe")?.dyn_into()?;
        // Cross-origin to the shell regardless; same-origin to ITSELF so the
        // game bundle can fetch/store under its own origin.
        iframe.set_attribute("sandbox", "allow-scripts allow-same-origin")?;
        iframe.set_src(&config.game_url);

        let outcome = Mutable::new(None);
        let phase = Mutable::new(None);
        let version_mismatch = Mutable::new(None);

        let mut init = config.init;
        init.v = SDK_PROTOCOL_VERSION;
        let game_origin = config.game_origin;
        let signer = config.signer;

        let listener = Closure::new({
            let iframe = iframe.clone();
            let outcome = outcome.clone();
            let phase = phase.clone();
            let version_mismatch = version_mismatch.clone();
            move |event: MessageEvent| {
                // Allowlist: the configured origin AND our own iframe's window.
                if event.origin() != game_origin {
                    return;
                }
                let (Some(source), Some(frame_window)) = (event.source(), iframe.content_window())
                else {
                    return;
                };
                if !js_sys::Object::is(source.as_ref(), frame_window.as_ref()) {
                    return;
                }
                let Some(text) = event.data().as_string() else {
                    return;
                };
                let Ok(msg) = serde_json::from_str::<GameToShell>(&text) else {
                    return;
                };
                match msg {
                    GameToShell::Ready { v } => {
                        // set_neq, not set: an unchanged signal must not
                        // re-render the consumer's DOM — re-parenting an
                        // iframe reloads it, which would re-trigger `ready`
                        // and loop forever.
                        if v != SDK_PROTOCOL_VERSION {
                            version_mismatch.set_neq(Some(v));
                            return;
                        }
                        version_mismatch.set_neq(None);
                        post_to_game(&iframe, &game_origin, &ShellToGame::Init(init.clone()));
                    }
                    GameToShell::SignRequest(request) => {
                        match validate_sign_request(&request, &init.session_id, init.seat) {
                            Ok(fields) => {
                                let message = build_seat_challenge_message(
                                    &fields.session_id,
                                    fields.seat,
                                    &fields.nonce,
                                );
                                let signer = signer.clone();
                                let iframe = iframe.clone();
                                let game_origin = game_origin.clone();
                                spawn_local(async move {
                                    let (signature, error) = match signer(message).await {
                                        Ok(signature) => (Some(signature), None),
                                        Err(error) => (None, Some(error)),
                                    };
                                    post_to_game(
                                        &iframe,
                                        &game_origin,
                                        &ShellToGame::SignResponse(SignResponseMsg {
                                            id: request.id,
                                            signature,
                                            error,
                                        }),
                                    );
                                });
                            }
                            // Refused without a wallet prompt. The warn is
                            // deliberate: a refused sign_request is either a
                            // game bug or an attack, and should be visible.
                            Err(rejection) => {
                                web_sys::console::warn_1(
                                    &format!("sign_request {} refused: {rejection}", request.id)
                                        .into(),
                                );
                                post_to_game(
                                    &iframe,
                                    &game_origin,
                                    &ShellToGame::SignResponse(SignResponseMsg {
                                        id: request.id,
                                        signature: None,
                                        error: Some(rejection.to_string()),
                                    }),
                                );
                            }
                        }
                    }
                    GameToShell::Outcome(delivered) => outcome.set_neq(Some(delivered)),
                    GameToShell::Phase { status } => phase.set_neq(Some(status)),
                }
            }
        });
        window.add_event_listener_with_callback("message", listener.as_ref().unchecked_ref())?;

        Ok(Rc::new(Self {
            iframe,
            outcome,
            phase,
            version_mismatch,
            listener: RefCell::new(Some(listener)),
        }))
    }

    /// The element to embed in the match view.
    pub fn iframe(&self) -> &HtmlIFrameElement {
        &self.iframe
    }

    /// Detach the window listener (idempotent; also runs on drop).
    pub fn dispose(&self) {
        if let Some(listener) = self.listener.borrow_mut().take() {
            if let Some(window) = web_sys::window() {
                let _ = window.remove_event_listener_with_callback(
                    "message",
                    listener.as_ref().unchecked_ref(),
                );
            }
        }
    }
}

impl Drop for GameFrame {
    fn drop(&mut self) {
        self.dispose();
    }
}

// --- Playback (the shell half of the omniscient replay path) -----------------

pub struct PlaybackConfig {
    /// The game bundle URL — the playback marker is appended here so the game
    /// picks its `render_archive_frame` path over live play.
    pub game_url: String,
    pub game_origin: String,
    /// Which finished match to replay; `v` is stamped here.
    pub init: PlaybackInitMsg,
}

/// The shell-side replay controller: hosts the sandboxed iframe, answers the
/// game's `ready` with `playback_init`, and pushes archive frames the caller's
/// timeline selects. The caller (landing) fetches + parses the container and
/// drives the timeline; this only owns the iframe + the wire.
pub struct PlaybackController {
    iframe: HtmlIFrameElement,
    game_origin: String,
    /// The game's protocol version when it isn't ours (loud refusal, no frames).
    pub version_mismatch: Mutable<Option<u32>>,
    listener: RefCell<Option<MessageListener>>,
}

/// Append the playback marker to a URL, respecting an existing query string.
fn with_playback_marker(url: &str) -> String {
    let sep = if url.contains('?') { '&' } else { '?' };
    format!("{url}{sep}{PLAYBACK_MARKER}=1")
}

impl PlaybackController {
    pub fn new(config: PlaybackConfig) -> Result<Rc<Self>, JsValue> {
        let window = web_sys::window().ok_or_else(|| JsValue::from_str("no window"))?;
        let document = window
            .document()
            .ok_or_else(|| JsValue::from_str("no document"))?;
        let iframe: HtmlIFrameElement = document.create_element("iframe")?.dyn_into()?;
        iframe.set_attribute("sandbox", "allow-scripts allow-same-origin")?;
        iframe.set_src(&with_playback_marker(&config.game_url));

        let version_mismatch = Mutable::new(None);
        let mut init = config.init;
        init.v = SDK_PROTOCOL_VERSION;
        let game_origin = config.game_origin;

        let listener = Closure::new({
            let iframe = iframe.clone();
            let game_origin = game_origin.clone();
            let version_mismatch = version_mismatch.clone();
            move |event: MessageEvent| {
                if event.origin() != game_origin {
                    return;
                }
                let (Some(source), Some(frame_window)) = (event.source(), iframe.content_window())
                else {
                    return;
                };
                if !js_sys::Object::is(source.as_ref(), frame_window.as_ref()) {
                    return;
                }
                let Some(text) = event.data().as_string() else {
                    return;
                };
                // A replay game only ever needs to say `ready`; anything else is
                // ignored (no signing, no outcome in playback).
                if let Ok(GameToShell::Ready { v }) = serde_json::from_str::<GameToShell>(&text) {
                    if v != SDK_PROTOCOL_VERSION {
                        version_mismatch.set_neq(Some(v));
                        return;
                    }
                    version_mismatch.set_neq(None);
                    post_to_game(
                        &iframe,
                        &game_origin,
                        &ShellToGame::PlaybackInit(init.clone()),
                    );
                }
            }
        });
        window.add_event_listener_with_callback("message", listener.as_ref().unchecked_ref())?;

        Ok(Rc::new(Self {
            iframe,
            game_origin,
            version_mismatch,
            listener: RefCell::new(Some(listener)),
        }))
    }

    /// The element to embed in the replay view.
    pub fn iframe(&self) -> &HtmlIFrameElement {
        &self.iframe
    }

    /// Push one archive frame for the game to render at `at_ms` (the caller's
    /// timeline decides which one and when).
    pub fn send_frame(&self, at_ms: u64, frame: &[u8]) {
        post_to_game(
            &self.iframe,
            &self.game_origin,
            &ShellToGame::PlaybackFrame(PlaybackFrameMsg {
                at_ms,
                frame: format!("0x{}", hex::encode(frame)),
            }),
        );
    }

    /// Detach the window listener (idempotent; also runs on drop).
    pub fn dispose(&self) {
        if let Some(listener) = self.listener.borrow_mut().take() {
            if let Some(window) = web_sys::window() {
                let _ = window.remove_event_listener_with_callback(
                    "message",
                    listener.as_ref().unchecked_ref(),
                );
            }
        }
    }
}

impl Drop for PlaybackController {
    fn drop(&mut self) {
        self.dispose();
    }
}
