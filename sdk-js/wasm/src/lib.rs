//! `@zkplay/sdk` wasm bindings — a thin wasm-bindgen surface over
//! [`zkplay_interface::sdk`] so a third-party game frontend can play in pure
//! TS/JS. Every byte of wire logic (postcard codec, framing, the seating
//! handshake, the seat-challenge text, sign-request validation) runs as the
//! compiled Rust; this crate only marshals values to and from JS. That is the
//! anti-drift guarantee — the TS SDK cannot disagree with the wire because it
//! IS the wire.

use std::cell::RefCell;
use std::rc::Rc;

use futures::channel::{mpsc, oneshot};
use js_sys::{Function, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{future_to_promise, spawn_local};

use zkplay_interface::live::protocol::SignedOutcome;
use zkplay_interface::sdk::game;
use zkplay_interface::sdk::live_client::{self, Config, Event, Signer, Transport};
use zkplay_interface::sdk::protocol::hex_0x;

// --- shell (embedded mode) ---------------------------------------------------

/// The shell capability handed to an embedded game: the match context plus the
/// wallet relay for the seat-identity signature. Keep it alive for the match —
/// dropping it tears down the postMessage listener.
#[wasm_bindgen]
pub struct Shell {
    inner: Rc<game::Shell>,
}

#[wasm_bindgen]
impl Shell {
    #[wasm_bindgen(getter, js_name = serverId)]
    pub fn server_id(&self) -> String {
        self.inner.init().server_id.clone()
    }
    #[wasm_bindgen(getter)]
    pub fn ticket(&self) -> String {
        self.inner.init().ticket.clone()
    }
    #[wasm_bindgen(getter)]
    pub fn seat(&self) -> u8 {
        self.inner.init().seat
    }
    #[wasm_bindgen(getter, js_name = sessionId)]
    pub fn session_id(&self) -> String {
        self.inner.init().session_id.clone()
    }
    #[wasm_bindgen(getter, js_name = gameSlug)]
    pub fn game_slug(&self) -> String {
        self.inner.init().game_slug.clone()
    }
    #[wasm_bindgen(getter, js_name = stakeUsdc)]
    pub fn stake_usdc(&self) -> u32 {
        self.inner.init().stake_usdc
    }
    #[wasm_bindgen(getter)]
    pub fn roster(&self) -> Vec<String> {
        self.inner.init().roster.clone()
    }
    /// The game-specific config the shell passed, as a JSON string.
    #[wasm_bindgen(getter, js_name = gameConfigJson)]
    pub fn game_config_json(&self) -> String {
        serde_json::to_string(&self.inner.init().game_config).unwrap_or_else(|_| "null".into())
    }
}

/// True when running inside the shell's iframe. Decide the mode at boot.
#[wasm_bindgen(js_name = isEmbedded)]
pub fn is_embedded() -> bool {
    game::embedded()
}

/// Handshake with the embedding shell. Resolves to a [`Shell`], or `null` when
/// top-level (standalone dev keeps its `?server=&ticket=` flow).
#[wasm_bindgen(js_name = connectShell)]
pub fn connect_shell() -> js_sys::Promise {
    future_to_promise(async move {
        Ok(match game::connect().await {
            Some(shell) => JsValue::from(Shell {
                inner: Rc::new(shell),
            }),
            None => JsValue::NULL,
        })
    })
}

// --- live match --------------------------------------------------------------

/// A live match in progress: push opaque inputs, await the decided outcome.
#[wasm_bindgen]
pub struct LiveSession {
    input_tx: mpsc::UnboundedSender<Vec<u8>>,
    outcome: RefCell<Option<oneshot::Receiver<Result<JsValue, JsValue>>>>,
    /// Kept alive so the shell's postMessage listener survives the match.
    _shell: Option<Rc<game::Shell>>,
}

#[wasm_bindgen]
impl LiveSession {
    /// Send one opaque input payload (the game encodes its own move bytes).
    #[wasm_bindgen(js_name = sendInput)]
    pub fn send_input(&self, bytes: Vec<u8>) {
        let _ = self.input_tx.unbounded_send(bytes);
    }

    /// Resolves with the outcome JSON (`{payouts, scores, signed}`) when the
    /// match is decided, or rejects with an error string. Call once.
    #[wasm_bindgen]
    pub fn outcome(&self) -> js_sys::Promise {
        let rx = self.outcome.borrow_mut().take();
        future_to_promise(async move {
            match rx {
                Some(rx) => rx
                    .await
                    .unwrap_or_else(|_| Err(JsValue::from_str("session dropped"))),
                None => Err(JsValue::from_str("outcome already taken")),
            }
        })
    }
}

/// Start a live match. `shell` = a [`Shell`] for embedded play (wallet relay +
/// outcome/phase flow up to the shell); `null`/`undefined` for standalone dev
/// (`window.ethereum`). `datagram` picks the realtime transport; the callbacks
/// fire as the match runs and [`LiveSession::outcome`] resolves at the end.
#[allow(clippy::too_many_arguments)]
#[wasm_bindgen]
pub fn connect(
    api_base_url: String,
    server_id: String,
    ticket: String,
    datagram: bool,
    input_resend_ms: u32,
    shell: Option<Shell>,
    on_status: Function,
    on_seated: Function,
    on_view: Function,
    on_rejected: Function,
) -> LiveSession {
    let (input_tx, input_rx) = mpsc::unbounded::<Vec<u8>>();
    let (outcome_tx, outcome_rx) = oneshot::channel::<Result<JsValue, JsValue>>();
    let outcome_slot = Rc::new(RefCell::new(Some(outcome_tx)));

    let shell_inner = shell.map(|s| s.inner);
    let signer = match &shell_inner {
        Some(inner) => Signer::Shell(inner.clone()),
        None => Signer::WindowEthereum,
    };
    let transport = if datagram {
        Transport::Datagram { input_resend_ms }
    } else {
        Transport::Reliable
    };
    let config = Config {
        api_base_url,
        server_id,
        ticket,
        transport,
    };

    let outcome_for_events = outcome_slot.clone();
    spawn_local(async move {
        let result = live_client::play(config, signer, input_rx, move |event| match event {
            Event::Status(msg) => {
                let _ = on_status.call1(&JsValue::NULL, &JsValue::from_str(&msg));
            }
            Event::Seated { seat } => {
                let _ = on_seated.call1(&JsValue::NULL, &JsValue::from_f64(f64::from(seat)));
            }
            Event::View(bytes) => {
                let _ = on_view.call1(&JsValue::NULL, &Uint8Array::from(&bytes[..]));
            }
            Event::Rejected { malformed, reason } => {
                let _ = on_rejected.call2(
                    &JsValue::NULL,
                    &JsValue::from_bool(malformed),
                    &JsValue::from_str(&reason),
                );
            }
            Event::Finished {
                payouts,
                scores,
                signed,
            } => {
                if let Some(tx) = outcome_for_events.borrow_mut().take() {
                    let _ = tx.send(Ok(JsValue::from_str(&outcome_json(
                        &payouts, &scores, &signed,
                    ))));
                }
            }
        })
        .await;
        if let Err(err) = result {
            if let Some(tx) = outcome_slot.borrow_mut().take() {
                let _ = tx.send(Err(JsValue::from_str(&err)));
            }
        }
    });

    LiveSession {
        input_tx,
        outcome: RefCell::new(Some(outcome_rx)),
        _shell: shell_inner,
    }
}

fn outcome_json(payouts: &[u32], scores: &[i64], signed: &Option<SignedOutcome>) -> String {
    let signed_json = signed.as_ref().map(|s| {
        serde_json::json!({
            "sessionId": hex_0x(&s.session_id_hash),
            "signature": hex_0x(&s.signature),
            "signer": hex_0x(&s.signer),
        })
    });
    serde_json::json!({
        "payouts": payouts,
        "scores": scores,
        "signed": signed_json,
    })
    .to_string()
}

// --- playback (replay viewer) ------------------------------------------------

/// True when this page was loaded as a replay (the shell's URL marker).
#[wasm_bindgen(js_name = playbackRequested)]
pub fn playback_requested() -> bool {
    game::playback_requested()
}

/// A connected replay session: register a per-frame renderer; the shell drives
/// the timeline and pushes frames. Keep it alive for the replay's lifetime.
#[wasm_bindgen]
pub struct Playback {
    inner: game::Playback,
}

#[wasm_bindgen]
impl Playback {
    #[wasm_bindgen(getter, js_name = sessionId)]
    pub fn session_id(&self) -> String {
        self.inner.init().session_id.clone()
    }
    #[wasm_bindgen(getter, js_name = gameSlug)]
    pub fn game_slug(&self) -> String {
        self.inner.init().game_slug.clone()
    }
    #[wasm_bindgen(getter)]
    pub fn roster(&self) -> Vec<String> {
        self.inner.init().roster.clone()
    }
    #[wasm_bindgen(getter, js_name = gameConfigJson)]
    pub fn game_config_json(&self) -> String {
        serde_json::to_string(&self.inner.init().game_config).unwrap_or_else(|_| "null".into())
    }

    /// Register the per-frame renderer: `(atMs: number, frame: Uint8Array)`.
    #[wasm_bindgen(js_name = onFrame)]
    pub fn on_frame(&self, cb: Function) {
        self.inner.on_frame(move |at_ms, bytes| {
            let _ = cb.call2(
                &JsValue::NULL,
                &JsValue::from_f64(at_ms as f64),
                &Uint8Array::from(&bytes[..]),
            );
        });
    }
}

/// Handshake as a replay viewer. Resolves to a [`Playback`], or `null` when
/// top-level.
#[wasm_bindgen(js_name = connectPlayback)]
pub fn connect_playback() -> js_sys::Promise {
    future_to_promise(async move {
        Ok(match game::connect_playback().await {
            Some(pb) => JsValue::from(Playback { inner: pb }),
            None => JsValue::NULL,
        })
    })
}
