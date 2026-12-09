//! Registered bots and their records. Saved to disk so it survives restarts.
//!
//! Both players' ratings change in one call (`record_result`), so a
//! `LEADERBOARD` request never sees one bot updated and the other not. Each
//! server mode chooses how to protect this (mutex, single owner process,
//! tokio lock or actor task).

use std::collections::HashMap;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::protocol::LeaderboardRow;
use crate::session::GameResult;

pub const STARTING_ELO: f64 = 1000.0;
pub const ELO_K: f64 = 32.0;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerRecord {
    pub elo: f64,
    pub wins: u64,
    pub losses: u64,
    pub draws: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Leaderboard {
    players: HashMap<String, PlayerRecord>,
}

/// expected_a = 1 / (1 + 10^((elo_b - elo_a) / 400))
pub fn expected_score(elo_a: f64, elo_b: f64) -> f64 {
    let _ = (elo_a, elo_b);
    todo!()
}

impl Leaderboard {
    /// Loads from `path`, or starts empty if the file does not exist.
    pub fn load(path: &Path) -> io::Result<Self> {
        let _ = path;
        todo!()
    }

    /// Saves to `path`. Write to a temp file and rename, so a crash mid-write
    /// does not corrupt the leaderboard.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let _ = path;
        todo!()
    }

    /// Returns false if the name is already registered.
    pub fn register(&mut self, username: &str) -> bool {
        let _ = username;
        todo!()
    }

    pub fn is_registered(&self, username: &str) -> bool {
        self.players.contains_key(username)
    }

    pub fn elo(&self, username: &str) -> Option<f64> {
        self.players.get(username).map(|p| p.elo)
    }

    /// Updates both players' records and Elo together. `result` is from the
    /// session, where player 0 is `p0` and player 1 is `p1`.
    pub fn record_result(&mut self, p0: &str, p1: &str, result: GameResult) {
        let _ = (p0, p1, result);
        todo!()
    }

    /// Rows sorted by Elo, highest first, ties broken by username.
    pub fn rows(&self) -> Vec<LeaderboardRow> {
        todo!()
    }
}
