use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::protocol::{LeaderboardRow, Outcome};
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

impl PlayerRecord {
    /// A newly registered bot: Elo 1000, no games played.
    pub fn new() -> Self {
        Self { elo: STARTING_ELO, wins: 0, losses: 0, draws: 0 }
    }

    /// Counts one finished game and stores the player's new rating.
    fn record(&mut self, outcome: Outcome, new_elo: f64) {
        match outcome {
            Outcome::Win => self.wins += 1,
            Outcome::Loss => self.losses += 1,
            Outcome::Draw => self.draws += 1,
        }
        self.elo = new_elo;
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Leaderboard {
    players: HashMap<String, PlayerRecord>,
}

// expected_a = 1 / (1 + 10^((elo_b - elo_a) / 400)), elo score based off chess
pub fn expected_score(elo_a: f64, elo_b: f64) -> f64 {
    1.0 / (1.0 + 10f64.powf((elo_b - elo_a) / 400.0))
}

/// elo_a' = elo_a + K * (score_a - expected_a), where score_a is 1 for a win,
/// 0.5 for a draw and 0 for a loss.
fn updated_elo(elo: f64, opponent_elo: f64, outcome: Outcome) -> f64 {
    let score = match outcome {
        Outcome::Win => 1.0,
        Outcome::Draw => 0.5,
        Outcome::Loss => 0.0,
    };
    elo + ELO_K * (score - expected_score(elo, opponent_elo))
}

impl Leaderboard {
    // leaderboard should be persistent and live through server restarts, so the
    // server should serialize / deserialize current leaderboard state to a file on disk
    
    // deserialize / load leaderboard from path, or make one ig
    pub fn load(path: &Path) -> io::Result<Self> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            // no file yet, so start with an empty leaderboard
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => {
                return Err(io::Error::new(
                    e.kind(),
                    format!("could not read {}: {e}", path.display()),
                ));
            }
        };
        // the whole Leaderboard struct
        serde_json::from_str(&text).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("could not parse {}: {e}", path.display()),
            )
        })
    }

    // serialize / saves to `path` as a json: string -> playerrecord
    // Writes to a temp file and renames it over `path`, so a crash mid-write
    // leaves the previous leaderboard intact instead of a half-written file.
    //
    // To keep disk I/O out of the lock, callers can use `to_json` under the
    // lock and `write_json` after releasing it, instead of calling `save`.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        Self::write_json(&self.to_json()?, path)
    }

    /// serializes the leaderboard 
    pub fn to_json(&self) -> io::Result<String> {
        serde_json::to_string_pretty(self)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    /// writes already serialized JSON to `path` via temp file + rename.
    pub fn write_json(json: &str, path: &Path) -> io::Result<()> {
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json)?;
        fs::rename(&tmp, path)
    }

    /// Returns false if the name is already registered.
    pub fn register(&mut self, username: &str) -> bool {
        if self.is_registered(username) {
            return false;
        }
        self.players.insert(username.to_string(), PlayerRecord::new());
        true
    }

    pub fn is_registered(&self, username: &str) -> bool {
        self.players.contains_key(username)
    }

    pub fn elo(&self, username: &str) -> Option<f64> {
        self.players.get(username).map(|p| p.elo)
    }

    // Updates both players' records and Elo together. `result` is from the
    // session, where player 0 is p0 and player 1 is p1.
    pub fn record_result(&mut self, p0: &str, p1: &str, result: GameResult) {
        // read both old ratings first; unregistered names should never get here
        let (Some(elo0), Some(elo1)) = (self.elo(p0), self.elo(p1)) else {
            return;
        };

        let (outcome0, outcome1) = match result {
            GameResult::Winner(0) => (Outcome::Win, Outcome::Loss),
            GameResult::Winner(_) => (Outcome::Loss, Outcome::Win),
            GameResult::Draw => (Outcome::Draw, Outcome::Draw),
        };

        let new_elo0 = updated_elo(elo0, elo1, outcome0);
        let new_elo1 = updated_elo(elo1, elo0, outcome1);

        if let Some(record) = self.players.get_mut(p0) {
            record.record(outcome0, new_elo0);
        }
        if let Some(record) = self.players.get_mut(p1) {
            record.record(outcome1, new_elo1);
        }
    }

    // Rows sorted by Elo, highest first, ties broken by username.
    pub fn rows(&self) -> Vec<LeaderboardRow> {
        let mut sorted: Vec<_> = self.players.iter().collect();
        sorted.sort_by(|(name_a, a), (name_b, b)| {
            b.elo.total_cmp(&a.elo).then_with(|| name_a.cmp(name_b))
        });

        sorted
            .into_iter()
            .enumerate()
            .map(|(i, (username, record))| LeaderboardRow {
                rank: i + 1,
                username: username.clone(),
                elo: record.elo,
                wins: record.wins,
                losses: record.losses,
                draws: record.draws,
            })
            .collect()
    }
}
