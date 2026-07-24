# @zkplay/sdk examples

- **number-duel/** — a minimal pure-TS game frontend (no Rust toolchain). It
  shows the whole SDK surface: `init` → embedded/standalone detection →
  `connectShell` → `connect` (seat proof, opaque views, opaque inputs) →
  `await session.outcome()`.

The key idea it demonstrates: your **view and input bytes are opaque to the
SDK** — you own their encoding and your engine Component must match. number-duel
uses a one-byte encoding, so there is no codec to reimplement anywhere; the
postcard wire is entirely the SDK's concern.

Type-check it against the built package:

```
task sdk-js                                                  # build @zkplay/sdk first
cd sdk-js && npx tsc --noEmit --project examples/number-duel/tsconfig.json
```

Playing a real match additionally needs a running platform (api + game-server)
and a deployed engine Component that speaks your chosen view/input encoding.
