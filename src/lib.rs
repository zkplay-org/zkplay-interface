//! # zkplay-interface
//!
//! The shared wire/type contract between ZKPLAY-PLATFORM (the game-agnostic
//! stack) and ZKPLAY-GAMES (the games). One definition each — no
//! hand-maintained per-repo copies to silently drift.
//!
//! `#![no_std]` + `alloc` at the base (so the game `logic` crates and the
//! future OpenVM RISC-V guest can consume the wire types); the browser SDK/eth
//! helpers that touch web-sys sit behind the additive `web` feature.
//!
//! - [`slug::GameId`] — the one validated-slug type both repos share (used in
//!   the archive header, release manifests, and routes). Replaces the closed
//!   `enum GameId` the platform used to own.
//!
//! Modules absorbed from the monorepo's `zkplay-shared` / `zkplay-api-shared` /
//! `zkplay-sdk` land here incrementally (archive, live, constants,
//! seat_challenge, ticket, game_server, eth, sdk) — see SPLIT-REPOS.md §3.
//!
//! **The spec docs stay normative.** This Rust crate is ONE conforming
//! implementation of the wire; non-Rust games implement the archive/SDK wire
//! straight from the specs. Nothing here is the DB registry (that is a
//! platform-owned service, not a shared type).
//! Feature tiers:
//! - **base** (`no_std` + `alloc`): `slug`, `archive`, `live`, `constants` —
//!   the wire types reachable from the game `logic` crates and the OpenVM guest.
//! - **`std`**: the game-facing DTO surface games + the game-server share —
//!   `seat_challenge`, `game_server`, `eth`. Browser-wasm and native both
//!   enable it; only the no_std guest/logic stay on the bare base.
//! - **`web`** (implies `std`): the browser SDK/eth postMessage helpers.
#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

pub mod archive;
pub mod constants;
pub mod live;
pub mod slug;

pub use constants::PAYOUT_UNIT;
pub use slug::{GameId, GameIdError};

// --- std DTO surface (games' frontends + the game-server) -------------------
#[cfg(feature = "std")]
pub mod eth;
// Re-exported at the crate root (their home in the former api-shared), so
// consumers write `zkplay_interface::format_eth_address`.
#[cfg(feature = "std")]
pub use eth::{format_eth_address, parse_eth_address};
#[cfg(feature = "std")]
pub mod game_server;
#[cfg(feature = "std")]
pub mod seat_challenge;
#[cfg(feature = "std")]
pub mod ticket;

// --- web tier: the shell⇄game postMessage SDK (browser only) ----------------
#[cfg(feature = "web")]
pub mod sdk;
