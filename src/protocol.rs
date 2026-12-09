//! The P6 wire protocol. Every message is one ASCII line ending in `\n`, with
//! fields separated by a single space. Both the client and all three servers
//! use only this module to read and write lines, so the format lives in one place.
//!
//! Formats confirmed by the TA:
//! - Leaderboard row: `<idx> <username> <elo> <wins> <losses> <draws>`, with
//!   the Elo as a decimal to 3 places (`1016.000`).
//! - Game end: `GAMEOVER <WIN|LOSS|DRAW>`.
//! - `GAME_START <player> <seed>`, where the seed is a u64.
//! - `MATCHMAKE` always gets `QUEUING` (or `ERR`); there is no other reply.

use std::fmt;

use crate::bot::TetrisAction;

/// Usernames are 1 to 32 ASCII characters.
pub const MAX_USERNAME_LEN: usize = 32;
/// Decimal places for Elo on the wire.
pub const ELO_DECIMALS: usize = 3;

/// Lines sent from client to server.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Register(String),
    Leaderboard,
    Matchmake(String),
    Input(TetrisAction),
}

/// Lines sent from server to client.
#[derive(Debug, Clone, PartialEq)]
pub enum Response {
    Ok,
    Err,
    Queuing,
    /// `LEADERBOARD <n>` followed by `n` rows.
    Leaderboard(Vec<LeaderboardRow>),
    GameStart { player: usize, seed: u64 },
    Frame { tick: u32, actions: [TetrisAction; 2] },
    GameOver(Outcome),
}

/// One row of the leaderboard, as sent over the wire.
#[derive(Debug, Clone, PartialEq)]
pub struct LeaderboardRow {
    pub rank: usize,
    pub username: String,
    pub elo: f64,
    pub wins: u64,
    pub losses: u64,
    pub draws: u64,
}

/// Result of a game from one player's point of view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Win,
    Loss,
    Draw,
}

/// Why a line could not be parsed.
#[derive(Debug, Clone, PartialEq)]
pub enum ParseError {
    UnknownCommand,
    BadArguments,
    InvalidUsername,
    InvalidAction,
}

/// Returns whether `name` is a valid username. The TA only requires ASCII
/// and not all whitespace. Since fields are split on spaces, a name taken
/// from a parsed line is a single word anyway.
pub fn is_valid_username(name: &str) -> bool {
    todo!("ASCII, not just whitespace, at most MAX_USERNAME_LEN: {name}")
}

impl Request {
    /// Parses one line (without the trailing `\n`). What the server does
    /// with an `Err` depends on where the player is:
    /// - not in a game: reply `ERR` and keep the connection open;
    /// - in a game: ignore the line (including an invalid action), so the
    ///   input slot keeps whatever it had.
    pub fn parse(line: &str) -> Result<Self, ParseError> {
        todo!("parse request: {line}")
    }
}

impl Response {
    /// Parses one line (without the trailing `\n`). `LEADERBOARD <n>` only
    /// gives the header: the caller reads the `n` rows with `LeaderboardRow::parse`.
    pub fn parse(line: &str) -> Result<Self, ParseError> {
        todo!("parse response: {line}")
    }
}

impl LeaderboardRow {
    pub fn parse(line: &str) -> Result<Self, ParseError> {
        todo!("parse leaderboard row: {line}")
    }
}

/// Formats the full line(s), including the trailing `\n`.
impl fmt::Display for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let _ = f;
        todo!("format request")
    }
}

/// Formats the full line(s), including the trailing `\n`. `Leaderboard`
/// writes the header and all rows.
impl fmt::Display for Response {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let _ = f;
        todo!("format response")
    }
}
