//! Minimal EIP-1193 glue for STANDALONE dev pages (docs/FRONTEND-SDK.md):
//! when a game runs top-level (`task game:dev` + `task game:tickets`), there
//! is no shell to relay the seat challenge to, so the page signs directly via
//! `window.ethereum`. Embedded games never touch this — their signing goes
//! through the shell's validated `sign_request` relay.

use js_sys::{Array, Function, Object, Promise, Reflect};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

/// The injected EIP-1193 provider, if any.
fn provider() -> Option<Object> {
    let window = web_sys::window()?;
    let eth = Reflect::get(window.as_ref(), &JsValue::from_str("ethereum")).ok()?;
    (!eth.is_undefined() && !eth.is_null()).then(|| eth.into())
}

/// `personal_sign` `message` (UTF-8 text, hex-encoded on the wire per the RPC
/// convention) as `address` (`0x…`). Returns the 65-byte signature as `0x`
/// hex — exactly what [`super::protocol::parse_hex_0x`] decodes.
pub async fn personal_sign(message: &str, address: &str) -> Result<String, String> {
    let provider = provider().ok_or("no window.ethereum provider on this page")?;
    let request: Function = Reflect::get(&provider, &JsValue::from_str("request"))
        .map_err(|_| "provider has no request method")?
        .dyn_into()
        .map_err(|_| "provider.request is not a function")?;

    let data = format!("0x{}", hex::encode(message.as_bytes()));
    let params = Array::new();
    params.push(&JsValue::from_str(&data));
    params.push(&JsValue::from_str(address));

    let arg = Object::new();
    Reflect::set(
        &arg,
        &JsValue::from_str("method"),
        &JsValue::from_str("personal_sign"),
    )
    .map_err(|_| "building the request object")?;
    Reflect::set(&arg, &JsValue::from_str("params"), &params)
        .map_err(|_| "building the request object")?;

    let promise: Promise = request
        .call1(&provider, &arg)
        .map_err(|e| format!("provider.request threw: {e:?}"))?
        .dyn_into()
        .map_err(|_| "provider.request did not return a Promise")?;
    let result = JsFuture::from(promise)
        .await
        .map_err(|e| format!("personal_sign rejected: {e:?}"))?;
    result
        .as_string()
        .ok_or_else(|| "personal_sign returned a non-string".to_owned())
}
