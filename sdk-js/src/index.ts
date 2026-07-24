// @zkplay/sdk — a thin, typed wrapper over the wasm-bindgen bindings in `pkg/`.
//
// Every byte of wire logic (postcard codec, framing, the seating handshake, the
// seat-challenge text, sign-request validation) runs as the compiled Rust from
// `zkplay-interface`. This file adds ZERO protocol logic — it only shapes the
// generated surface into an ergonomic API. That is the anti-drift guarantee:
// the TS SDK cannot disagree with the wire because it *is* the wire.

import __wbg_init, {
  connect as wasmConnect,
  connectShell as wasmConnectShell,
  connectPlayback as wasmConnectPlayback,
  isEmbedded,
  playbackRequested,
  LiveSession,
  Shell,
  Playback,
} from '../pkg/zkplay_sdk_wasm.js';

export { isEmbedded, playbackRequested, Shell, Playback };

/** Load the SDK wasm module. Call once before anything else. `wasmUrl` points
 * at the packaged `zkplay_sdk_wasm_bg.wasm` (e.g. a bundler asset URL, or
 * `new URL('@zkplay/sdk/wasm', import.meta.url)`). */
export async function init(wasmUrl: string | URL): Promise<void> {
  await __wbg_init({ module_or_path: wasmUrl });
}

/** The enclave-signed outcome envelope (hex `0x…`). */
export interface SignedEnvelope {
  sessionId: string;
  signature: string;
  signer: string;
}

/** A decided match: per-seat payout fractions (parts-per-billion) + scores. */
export interface Outcome {
  payouts: number[];
  scores: number[];
  signed: SignedEnvelope | null;
}

export interface ConnectOptions {
  /** Base URL of the platform api Worker (for the server lookup). */
  apiBaseUrl: string;
  serverId: string;
  ticket: string;
  /** Realtime games send inputs/views as datagrams. Default `false` (turn-based). */
  datagram?: boolean;
  /** Datagram mode: how often the held input is (re)sent, ms. Default 50. */
  inputResendMs?: number;
  /** Embedded play: the `Shell` from {@link connectShell}. Omit for standalone
   * dev (signs via `window.ethereum`). */
  shell?: Shell | null;
  onStatus?: (message: string) => void;
  onSeated?: (seat: number) => void;
  /** Your opaque per-seat view bytes — decode them with your game's own rules. */
  onView?: (bytes: Uint8Array) => void;
  onRejected?: (malformed: boolean, reason: string) => void;
}

/** A live match in progress. */
export class Session {
  constructor(private readonly inner: LiveSession) {}

  /** Send one opaque input payload (encode your own move bytes). */
  sendInput(bytes: Uint8Array): void {
    this.inner.sendInput(bytes);
  }

  /** Resolves with the {@link Outcome} when the match is decided, rejects with
   * an error string. Call once. */
  async outcome(): Promise<Outcome> {
    return JSON.parse((await this.inner.outcome()) as string) as Outcome;
  }
}

/** Start a live match. Wire up your renderer via `onView` and drive moves with
 * {@link Session.sendInput}; `await session.outcome()` for the result. */
export function connect(options: ConnectOptions): Session {
  const noop = () => {};
  const inner = wasmConnect(
    options.apiBaseUrl,
    options.serverId,
    options.ticket,
    options.datagram ?? false,
    options.inputResendMs ?? 50,
    options.shell ?? undefined,
    options.onStatus ?? noop,
    options.onSeated ?? noop,
    options.onView ?? noop,
    options.onRejected ?? (() => {}),
  );
  return new Session(inner);
}

/** Handshake with the embedding shell. Resolves to a {@link Shell} (its
 * `serverId`/`ticket`/`seat`/… are the match context), or `null` when the page
 * is top-level (standalone dev). */
export async function connectShell(): Promise<Shell | null> {
  return (await wasmConnectShell()) as Shell | null;
}

/** Handshake as a replay viewer. Resolves to a {@link Playback} (register your
 * frame renderer via `onFrame`), or `null` when top-level. */
export async function connectPlayback(): Promise<Playback | null> {
  return (await wasmConnectPlayback()) as Playback | null;
}
