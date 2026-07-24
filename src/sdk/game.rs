//! `sdk::game` — the game-frontend half (docs/FRONTEND-SDK.md).
//!
//! [`connect`] runs the ready/init handshake with the embedding shell and
//! resolves to a [`Shell`] capability, or `None` when the page is top-level
//! (standalone dev keeps its `?server=&ticket=` flow). The `ready` goes to
//! `"*"` (it carries only the protocol version); the origin of the first valid
//! `init` is pinned and every message after that — in either direction — is
//! bound to it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use futures::channel::oneshot;
use wasm_bindgen::prelude::*;
use web_sys::{MessageEvent, Window};

use super::protocol::{
    GameToShell, InitMsg, OutcomeMsg, PhaseStatus, PlaybackInitMsg, ShellToGame, SignRequestMsg,
    SignResponseMsg, SDK_PROTOCOL_VERSION, SIGN_KIND_SEAT_CHALLENGE,
};

/// The connected shell: the init capability plus the message channel back up.
pub struct Shell {
    parent: Window,
    origin: String,
    init: InitMsg,
    state: Rc<State>,
    /// The window's message listener, kept alive for the page's lifetime.
    _listener: Rc<Closure<dyn FnMut(MessageEvent)>>,
}

#[derive(Default)]
struct State {
    /// Pinned to the origin of the first valid `init`.
    origin: RefCell<Option<String>>,
    init_waiter: RefCell<Option<oneshot::Sender<InitMsg>>>,
    pending_signs: RefCell<HashMap<String, oneshot::Sender<SignResponseMsg>>>,
    next_sign_id: Cell<u64>,
}

/// True when this page runs inside an embedding frame — decide the mode
/// synchronously at boot, then [`connect`] for the handshake.
pub fn embedded() -> bool {
    (|| {
        let window = web_sys::window()?;
        let parent = window.parent().ok().flatten()?;
        Some(!js_sys::Object::is(parent.as_ref(), window.as_ref()))
    })()
    .unwrap_or(false)
}

/// Handshake with the embedding shell. `None` = standalone (no parent frame);
/// otherwise resolves once the shell answers our `ready` with `init`. A shell
/// that refuses (version mismatch) never answers, so callers race this with
/// their own boot UI rather than awaiting it unconditionally.
pub async fn connect() -> Option<Shell> {
    let window = web_sys::window()?;
    let parent = window.parent().ok().flatten()?;
    if js_sys::Object::is(parent.as_ref(), window.as_ref()) {
        return None;
    }

    let state = Rc::new(State::default());
    let (init_tx, init_rx) = oneshot::channel();
    *state.init_waiter.borrow_mut() = Some(init_tx);

    let listener = Rc::new(Closure::new({
        let state = state.clone();
        move |event: MessageEvent| on_message(&state, &event)
    }));
    window
        .add_event_listener_with_callback("message", (*listener).as_ref().unchecked_ref())
        .ok()?;

    let ready = serde_json::to_string(&GameToShell::Ready {
        v: SDK_PROTOCOL_VERSION,
    })
    .expect("ready serialize");
    parent.post_message(&JsValue::from_str(&ready), "*").ok()?;

    let init = init_rx.await.ok()?;
    let origin = state
        .origin
        .borrow()
        .clone()
        .expect("origin pinned with init");
    Some(Shell {
        parent,
        origin,
        init,
        state,
        _listener: listener,
    })
}

fn on_message(state: &Rc<State>, event: &MessageEvent) {
    let Some(text) = event.data().as_string() else {
        return;
    };
    let Ok(msg) = serde_json::from_str::<ShellToGame>(&text) else {
        return;
    };
    // Once pinned, only the shell's origin is heard.
    if let Some(origin) = &*state.origin.borrow() {
        if event.origin() != *origin {
            return;
        }
    }
    match msg {
        ShellToGame::Init(init) => {
            // First valid init pins; later ones (or wrong versions) are noise.
            if state.origin.borrow().is_some() || init.v != SDK_PROTOCOL_VERSION {
                return;
            }
            *state.origin.borrow_mut() = Some(event.origin());
            if let Some(waiter) = state.init_waiter.borrow_mut().take() {
                let _ = waiter.send(init);
            }
        }
        ShellToGame::SignResponse(response) => {
            if let Some(waiter) = state.pending_signs.borrow_mut().remove(&response.id) {
                let _ = waiter.send(response);
            }
        }
        // Playback messages belong to `connect_playback`'s listener, not the
        // live handshake — ignore them here.
        ShellToGame::PlaybackInit(_) | ShellToGame::PlaybackFrame(_) => {}
    }
}

impl Shell {
    /// The capability the shell handed over (session, seat, roster, ticket…).
    pub fn init(&self) -> &InitMsg {
        &self.init
    }

    /// The shell origin all messages are bound to.
    pub fn origin(&self) -> &str {
        &self.origin
    }

    fn post(&self, msg: &GameToShell) {
        let json = serde_json::to_string(msg).expect("message serialize");
        let _ = self
            .parent
            .post_message(&JsValue::from_str(&json), &self.origin);
    }

    /// Relay the enclave's seat challenge: ask the shell's wallet to sign the
    /// canonical message for OUR session + seat and this server nonce. The
    /// shell rebuilds the text itself; we only name the fields.
    pub async fn request_seat_signature(&self, nonce: &[u8; 32]) -> Result<String, String> {
        let id = format!("sr-{}", self.state.next_sign_id.get());
        self.state
            .next_sign_id
            .set(self.state.next_sign_id.get() + 1);
        let (tx, rx) = oneshot::channel();
        self.state.pending_signs.borrow_mut().insert(id.clone(), tx);
        self.post(&GameToShell::SignRequest(SignRequestMsg {
            id,
            kind: SIGN_KIND_SEAT_CHALLENGE.into(),
            session_id: self.init.session_id.clone(),
            seat: self.init.seat,
            nonce: format!("0x{}", hex::encode(nonce)),
        }));
        let response = rx
            .await
            .map_err(|_| "shell connection dropped".to_string())?;
        match (response.signature, response.error) {
            (Some(signature), None) => Ok(signature),
            (_, Some(error)) => Err(error),
            _ => Err("sign_response carried neither signature nor error".into()),
        }
    }

    /// Deliver the decided match + enclave envelope to the shell's result flow.
    pub fn send_outcome(&self, outcome: OutcomeMsg) {
        self.post(&GameToShell::Outcome(outcome));
    }

    /// Best-effort status for the match chrome.
    pub fn send_phase(&self, status: PhaseStatus) {
        self.post(&GameToShell::Phase { status });
    }
}

// --- Playback (the omniscient replay path — two-hook principle) --------------

/// The URL marker the shell adds to a playback iframe's `src`. The game reads it
/// synchronously at boot to pick [`connect_playback`] over the live [`connect`].
pub const PLAYBACK_MARKER: &str = "zkplay_playback";

/// True when this page was loaded as a replay (the shell set [`PLAYBACK_MARKER`]
/// in the query). Decide the mode at boot, then `connect_playback`.
pub fn playback_requested() -> bool {
    (|| {
        let search = web_sys::window()?.location().search().ok()?;
        Some(
            search
                .trim_start_matches('?')
                .split('&')
                .any(|kv| kv.split('=').next() == Some(PLAYBACK_MARKER)),
        )
    })()
    .unwrap_or(false)
}

/// A connected playback session: the capability plus a place to hang the game's
/// per-frame render callback. The shell drives the timeline and pushes frames;
/// the game only draws each one (its `render_archive_frame`, NOT `render_view`).
pub struct Playback {
    init: PlaybackInitMsg,
    state: Rc<PlaybackState>,
    _listener: Rc<Closure<dyn FnMut(MessageEvent)>>,
}

/// The game's per-frame renderer: `(at_ms, decoded archive-frame bytes)`.
type FrameHandler = Box<dyn FnMut(u64, Vec<u8>)>;

#[derive(Default)]
struct PlaybackState {
    origin: RefCell<Option<String>>,
    init_waiter: RefCell<Option<oneshot::Sender<PlaybackInitMsg>>>,
    on_frame: RefCell<Option<FrameHandler>>,
}

/// Handshake as a replay viewer. `None` = standalone (no embedding parent).
/// Resolves once the shell answers our `ready` with `playback_init`.
pub async fn connect_playback() -> Option<Playback> {
    let window = web_sys::window()?;
    let parent = window.parent().ok().flatten()?;
    if js_sys::Object::is(parent.as_ref(), window.as_ref()) {
        return None;
    }

    let state = Rc::new(PlaybackState::default());
    let (init_tx, init_rx) = oneshot::channel();
    *state.init_waiter.borrow_mut() = Some(init_tx);

    let listener = Rc::new(Closure::new({
        let state = state.clone();
        move |event: MessageEvent| on_playback_message(&state, &event)
    }));
    window
        .add_event_listener_with_callback("message", (*listener).as_ref().unchecked_ref())
        .ok()?;

    let ready = serde_json::to_string(&GameToShell::Ready {
        v: SDK_PROTOCOL_VERSION,
    })
    .expect("ready serialize");
    parent.post_message(&JsValue::from_str(&ready), "*").ok()?;

    let init = init_rx.await.ok()?;
    Some(Playback {
        init,
        state,
        _listener: listener,
    })
}

fn on_playback_message(state: &Rc<PlaybackState>, event: &MessageEvent) {
    let Some(text) = event.data().as_string() else {
        return;
    };
    let Ok(msg) = serde_json::from_str::<ShellToGame>(&text) else {
        return;
    };
    if let Some(origin) = &*state.origin.borrow() {
        if event.origin() != *origin {
            return;
        }
    }
    match msg {
        ShellToGame::PlaybackInit(init) => {
            if state.origin.borrow().is_some() || init.v != SDK_PROTOCOL_VERSION {
                return;
            }
            *state.origin.borrow_mut() = Some(event.origin());
            if let Some(waiter) = state.init_waiter.borrow_mut().take() {
                let _ = waiter.send(init);
            }
        }
        ShellToGame::PlaybackFrame(frame) => {
            // Only after the origin is pinned by playback_init.
            if state.origin.borrow().is_none() {
                return;
            }
            let Some(bytes) = super::protocol::parse_hex_0x(&frame.frame) else {
                return;
            };
            if let Some(handler) = state.on_frame.borrow_mut().as_mut() {
                handler(frame.at_ms, bytes);
            }
        }
        ShellToGame::Init(_) | ShellToGame::SignResponse(_) => {}
    }
}

impl Playback {
    /// The replay capability (session, game, roster, config).
    pub fn init(&self) -> &PlaybackInitMsg {
        &self.init
    }

    /// Register the game's frame renderer. Called for every frame the shell
    /// pushes, with `(at_ms, decoded archive-frame bytes)`.
    pub fn on_frame(&self, handler: impl FnMut(u64, Vec<u8>) + 'static) {
        *self.state.on_frame.borrow_mut() = Some(Box::new(handler));
    }
}
