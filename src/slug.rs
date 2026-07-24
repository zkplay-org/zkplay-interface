//! Game identity — a validated slug, nothing more.
//!
//! A game is a database row on the platform, not a compile-time type; at the
//! wire boundary (archive header, release manifest, routes) it is just its
//! slug. `GameId` is the one validated-slug type both repos share, replacing
//! the monorepo's closed `enum GameId { TicTacToe, Pong, .. }` — the platform
//! can no longer enumerate games, and games never disagree with it on what a
//! legal slug is. It serializes as a plain string (`#[serde(transparent)]`), so
//! it is byte-identical to a bare `String` on both JSON and postcard wires.
//!
//! `no_std` (uses `alloc::string::String` + `core::error::Error`) so the
//! game `logic` crates and the OpenVM guest can hold one.

use alloc::string::{String, ToString};
use serde::{Deserialize, Serialize};

/// A validated game slug: 1–64 chars of `[a-z0-9]` separated by single
/// hyphens (no leading/trailing/double hyphen). Matches the platform DB
/// insert rule; serializes as a plain string.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct GameId(String);

/// Why a slug was rejected. Hand-rolled (no `thiserror`) to stay `no_std`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameIdError {
    Empty,
    TooLong,
    Format(String),
}

const MAX_SLUG_LEN: usize = 64;

impl core::fmt::Display for GameIdError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            GameIdError::Empty => f.write_str("game slug is empty"),
            GameIdError::TooLong => {
                write!(f, "game slug exceeds {MAX_SLUG_LEN} chars")
            }
            GameIdError::Format(s) => write!(
                f,
                "game slug `{s}` is not lowercase-kebab ([a-z0-9] with single hyphens)"
            ),
        }
    }
}

impl core::error::Error for GameIdError {}

impl GameId {
    pub fn new(slug: impl Into<String>) -> Result<Self, GameIdError> {
        let slug = slug.into();
        if slug.is_empty() {
            return Err(GameIdError::Empty);
        }
        if slug.len() > MAX_SLUG_LEN {
            return Err(GameIdError::TooLong);
        }
        let valid = slug.split('-').all(|seg| {
            !seg.is_empty()
                && seg
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        });
        if !valid {
            return Err(GameIdError::Format(slug));
        }
        Ok(Self(slug))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Consume into the inner `String`.
    pub fn into_string(self) -> String {
        self.0
    }
}

impl core::fmt::Display for GameId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

impl core::str::FromStr for GameId {
    type Err = GameIdError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

impl<'de> Deserialize<'de> for GameId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let slug = String::deserialize(deserializer)?;
        Self::new(slug).map_err(|e| serde::de::Error::custom(e.to_string()))
    }
}

/// Convenience: `GameId == "slug"` so display/comparison call sites (which used
/// to match on enum variants) read naturally.
impl PartialEq<str> for GameId {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for GameId {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_slugs() {
        for s in [
            "tic-tac-toe",
            "pong",
            "sea-battle",
            "highcard",
            "a",
            "x2-y3-z4",
        ] {
            assert!(GameId::new(s).is_ok(), "{s}");
        }
    }

    #[test]
    fn rejects_invalid_slugs() {
        assert_eq!(GameId::new(""), Err(GameIdError::Empty));
        assert_eq!(GameId::new("a".repeat(65)), Err(GameIdError::TooLong));
        for s in [
            "Tic-Tac-Toe",
            "sea_battle",
            "-pong",
            "pong-",
            "sea--battle",
            "sea battle",
        ] {
            assert!(matches!(GameId::new(s), Err(GameIdError::Format(_))), "{s}");
        }
    }

    #[test]
    fn serde_round_trips_as_plain_string() {
        let id = GameId::new("sea-battle").unwrap();
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, "\"sea-battle\"");
        let back: GameId = serde_json::from_str(&json).unwrap();
        assert_eq!(back, id);
        assert!(serde_json::from_str::<GameId>("\"Bad Slug\"").is_err());
    }
}
