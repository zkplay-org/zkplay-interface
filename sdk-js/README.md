# @zkplay/sdk

The ZKPlay game-frontend SDK for **non-Rust** game developers. Write your game
in TypeScript/JavaScript and it plays inside the ZKPlay shell exactly like the
Rust reference games do.

It is **generated from the `zkplay-interface` Rust contract via wasm-bindgen** —
the postcard wire codec, framing, the seating handshake, the seat-challenge
text, and sign-request validation all run as the *actual* Rust compiled to
wasm. This package is a thin typed wrapper over it, so it can never drift from
the wire.

> Spec (normative): `docs/FRONTEND-SDK.md` (the postMessage protocol) and the
> live-wire in `zkplay-interface`'s `live` module.

## What it gives you

- **`connectShell()`** — the embedded handshake; returns the match context
  (`serverId`, `ticket`, `seat`, `sessionId`, `roster`, `gameConfigJson`).
- **`connect(options)`** — join the match over WebTransport (cert-pinned),
  prove your seat (the shell's wallet signs, or `window.ethereum` standalone),
  stream opaque views to your renderer, push opaque inputs, and `await
  session.outcome()`. Turn-based by default; `datagram: true` for realtime.
- **`connectPlayback()`** — the replay path; register an `onFrame` renderer.
- **`isEmbedded()` / `playbackRequested()`** — decide your boot mode.

The SDK is **game-agnostic**: your view/input **bytes are opaque to it** — you
own their encoding (that is your game's rules), the platform owns *who talks
when*.

## Usage sketch

```ts
import { init, isEmbedded, connectShell, connect } from '@zkplay/sdk';

await init(new URL('@zkplay/sdk/wasm', import.meta.url));

const shell = isEmbedded() ? await connectShell() : null;
const session = connect({
  apiBaseUrl: API_URL,
  serverId: shell?.serverId ?? params.get('server')!,
  ticket:   shell?.ticket   ?? params.get('ticket')!,
  shell,
  onSeated: (seat) => { /* … */ },
  onView:   (bytes) => renderYourView(bytes),   // decode with YOUR rules
});

// on a player action:
session.sendInput(encodeYourMove(move));

const outcome = await session.outcome();   // { payouts, scores, signed }
```

## Building

```
task sdk-js     # (from the repo root) wasm build → wasm-bindgen → tsc
```

Requires the `wasm32-unknown-unknown` target and `wasm-bindgen-cli` pinned to
the exact version of the `wasm-bindgen` crate (the task asserts this).
