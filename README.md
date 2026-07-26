# ZKPLAY-INTERFACE

The **shared wire/type contract** between
[ZKPLAY-PLATFORM](../ZKPLAY-PLATFORM) (the game-agnostic backend/runtime) and
[ZKPLAY-GAMES](../ZKPLAY-GAMES) (the games). Both repos depend on this one;
neither depends on the other's source.

It exists to kill a silent-drift class of bug: the wire between the two halves
must not live as two hand-maintained copies. Consolidating into one shared
definition means a breaking change fails to compile on both sides at once
instead of corrupting replays or breaking the handshake silently.

## What's here

| Contract | Form | Path |
|---|---|---|
| Generic engine WIT | `zkplay:engine` (v0.2) | `wit/engine-v0.2/` |
| `GameId` | validated-slug newtype (replaces the old closed `enum GameId`) | `src/slug.rs` |
| Archive container | postcard session-record header/frames/trailer | `src/archive.rs` |
| Live wire | the game⇄game-server framing/protocol/codec | `src/live/` |
| Constants | `PAYOUT_UNIT`, heartbeat cadence, … | `src/constants.rs` |
| shell⇄game SDK | postMessage protocol + web-sys shell/game halves | `src/sdk/` |
| Game-facing DTOs | seat-challenge, ticket peek, game-server connect, eth fmt | `src/{seat_challenge,ticket,game_server,eth}.rs` |

**Not here:** the DB game registry — that is a platform-owned service with no
games-side copy.

> `src/slug.rs`'s `GameId` is a validated-slug newtype — the platform does not
> enumerate games, so identity at the wire boundary is just a slug.

## The crate: `zkplay-interface`

`#![no_std]` + `alloc` at the base, so the game `logic` crates and the future
OpenVM RISC-V guest can consume the wire types.

```
default features  →  pure no_std wire types (slug + archive + live + constants + DTOs).
                     Compiles for native AND wasm32, no web-sys.
--features std    →  std error-trait sugar (additive).
--features web    →  adds the browser SDK/eth helpers (shell + game postMessage,
                     viem bridge). Implies std. Only the browser frontends enable it.
```

## Distribution

**Local dev — sibling-path convention.** Both consumer repos assume this repo is
a sibling checkout at `../ZKPLAY-INTERFACE`:

- **WIT** — each consumer's top-level `wit/` is a **symlink** to
  `../ZKPLAY-INTERFACE/wit`. `task interface:link` (re)creates it from
  `$ZKPLAY_INTERFACE_PATH` (default `../ZKPLAY-INTERFACE`).
- **Rust crate** — a Cargo path dependency, `zkplay-interface = { path =
  "../ZKPLAY-INTERFACE" }`.

**Productionization.** The WIT ships via a `wkg`/OCI registry (pinned by
version); the Rust crate ships via crates.io (pinned by semver). Both replace
the sibling-path convention without any code change in the consumers — only the
dependency source line changes.

## Verify

```
task lint    # fmt + clippy -D warnings (default + web) + both-target check + WIT parse
task test
```

## Evolving the contract

A contract bump is a **new sibling** (`wit/engine-v0.3/`, a new `ARCHIVE_VERSION`
arm, a `protocol_version` bump), never an in-place mutation — engines, archives,
and frontends each target exactly one version, recorded in the platform catalog
row. Because both repos build against the same definition, a breaking change
fails to compile on both sides at once instead of drifting silently.

**v0.1 → v0.2 was the one exception, and deliberately so.** It was a rename, not
a sibling: v0.1 never shipped. No third-party engine was ever built against it,
the only implementations were the four reference games and the conformance
double, and all of them move together in one commit. Keeping a dead sibling
would have meant carrying a second binding module and a second supported
`engine-version` for zero consumers. From v0.2 on — the first contract a
stranger can publish against — the sibling rule is real.
