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
#![no_std]

extern crate alloc;

pub mod archive;
pub mod constants;
pub mod live;
pub mod slug;

pub use constants::PAYOUT_UNIT;
pub use slug::{GameId, GameIdError};
