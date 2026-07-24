# ZKPLAY-INTERFACE

The shared wire/type contract both ZKPLAY-PLATFORM and ZKPLAY-GAMES depend on.
Pure contract — WIT packages + one Rust crate. No services, no secrets, no game
knowledge, no DB registry.

## Before starting work

1. **`README.md`** — what this repo is and why it exists (the anti-drift
   consolidation).
2. The platform's `docs/WIT.md` and `docs/FRONTEND-SDK.md` — the normative
   specs (their home; the Rust `src/` here is one conforming implementation).

## Iron rules

- **The spec docs are normative; this crate is one conforming implementation.**
  A non-Rust game implements the SDK/archive wire from the spec, not from this
  crate. Never change a wire shape here without changing the spec doc in the
  same commit.
- **This is the single source of truth.** No vendored copies live in the
  consumer repos — they symlink the WIT (`wit/`) and path-depend on the crate.
  A change here is a change to both halves of ZKPlay at once; treat it as a
  contract bump (new WIT sibling `wit/engine-v0.2/` / new `ARCHIVE_VERSION` arm
  / `protocol_version` bump), never an in-place mutation of a shipped version.
- **`no_std` + `alloc` at the base.** `slug`, `archive`, `live`, `constants`
  and the game-facing DTOs must compile for native AND wasm32 with no
  target-specific deps (so the game `logic` crates and the OpenVM guest can
  hold them). web-sys/js-sys helpers (`sdk`, `eth`) live behind the `web`
  feature only.
- **No game knowledge, no DB registry, no services.** `GameId` is a validated
  slug and nothing more. If something needs a game's data or a running service,
  it belongs in a consumer repo, not here.
- **Pull-don't-push deps**: a dependency enters `Cargo.toml` only when a module
  here demands it.

## Verification

```
task lint    # fmt + clippy -D warnings (default + web) + both-target check + WIT parse
task test    # cargo test --all-features
```

Both must pass before any work is considered done.
