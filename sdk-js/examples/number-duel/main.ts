// A minimal PURE-TS game frontend on @zkplay/sdk — no Rust toolchain.
//
// "number duel": each player submits one byte; the higher wins. It shows the
// whole SDK surface end to end. The one thing to internalize: the SDK treats
// your VIEW and INPUT bytes as OPAQUE — YOU own their encoding, and your game's
// engine (the wasm Component on the server) must emit/parse the same bytes.
// Here we use the simplest possible encoding (one byte), so there is no codec
// to reimplement anywhere — the postcard wire is the SDK's concern, not yours.

import {
  init,
  isEmbedded,
  connectShell,
  connect,
  type Shell,
  type Outcome,
} from '@zkplay/sdk';

const API_URL = 'https://api.zkplay.xyz'; // your platform api base

// Your game's OWN encodings (opaque to the SDK):
const encodeMove = (n: number): Uint8Array => new Uint8Array([n & 0xff]);
// Your engine decides what a "view" is; here it is a single byte: whose turn,
// or the revealed number. A real game decodes richer state — its choice.
const decodeView = (bytes: Uint8Array): number => bytes[0] ?? 0;

async function boot() {
  // The packaged wasm module (bundlers resolve the '@zkplay/sdk/wasm' asset).
  await init(new URL('@zkplay/sdk/wasm', import.meta.url));

  // Embedded (in the shell iframe) vs standalone dev (?server=&ticket=).
  const shell: Shell | null = isEmbedded() ? await connectShell() : null;
  const params = new URLSearchParams(location.search);
  const serverId = shell?.serverId ?? params.get('server');
  const ticket = shell?.ticket ?? params.get('ticket');
  if (!serverId || !ticket) {
    document.body.textContent = 'Missing server/ticket (embed in the shell, or add ?server=&ticket=).';
    return;
  }

  const status = document.createElement('p');
  const board = document.createElement('pre');
  document.body.append(status, board);

  const session = connect({
    apiBaseUrl: API_URL,
    serverId,
    ticket,
    shell, // embedded → shell wallet signs the seat; standalone → window.ethereum
    onStatus: (msg) => { status.textContent = msg; },
    onSeated: (seat) => { status.textContent = `seated at ${seat}`; },
    onView: (bytes) => { board.textContent = `view: ${decodeView(bytes)}`; },
    onRejected: (_malformed, reason) => { status.textContent = `rejected: ${reason}`; },
  });

  // Wire a couple of buttons that submit a number.
  for (const n of [3, 7]) {
    const b = document.createElement('button');
    b.textContent = `play ${n}`;
    b.onclick = () => session.sendInput(encodeMove(n));
    document.body.append(b);
  }

  const outcome: Outcome = await session.outcome();
  const mySeat = shell?.seat ?? 0;
  const won = (outcome.payouts[mySeat] ?? 0) > 0;
  status.textContent = won ? 'you win' : 'you lose';
  // outcome.signed is the enclave envelope; the shell's result page settles it.
}

void boot();
