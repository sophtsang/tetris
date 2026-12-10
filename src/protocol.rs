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
    /// The header of a leaderboard being read one line at a time.
    LeaderboardHeader {
        count: usize,
    },
    GameStart {
        player: usize,
        seed: u64,
    },
    Frame {
        tick: u32,
        actions: [TetrisAction; 2],
    },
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

/// Returns whether `name` is a valid username that fits in one wire field.
pub fn is_valid_username(name: &str) -> bool {
    name.len() <= MAX_USERNAME_LEN
        && name.is_ascii()
        && !name.trim().is_empty()
        && !name.contains([' ', '\r', '\n'])
}

fn parse_action(action: &str) -> Result<TetrisAction, ParseError> {
    match action {
        "C" => Ok(TetrisAction::C),
        "W" => Ok(TetrisAction::W),
        "L" => Ok(TetrisAction::L),
        "R" => Ok(TetrisAction::R),
        "D" => Ok(TetrisAction::D),
        "H" => Ok(TetrisAction::H),
        "E" => Ok(TetrisAction::E),
        _ => Err(ParseError::InvalidAction),
    }
}

impl Request {
    /// Parses one line (without the trailing `\n`). What the server does
    /// with an `Err` depends on where the player is:
    /// - not in a game: reply `ERR` and keep the connection open;
    /// - in a game: ignore the line (including an invalid action), so the
    ///   input slot keeps whatever it had.
    pub fn parse(line: &str) -> Result<Self, ParseError> {
        let fields: Vec<&str> = line.split(' ').collect();

        match fields[0] {
            "REGISTER" => {
                if fields.len() != 2 {
                    return Err(ParseError::BadArguments);
                }
                let username = fields[1];
                if is_valid_username(username) {
                    Ok(Request::Register(username.to_owned()))
                } else {
                    Err(ParseError::InvalidUsername)
                }
            }
            "LEADERBOARD" => {
                if fields.len() == 1 {
                    Ok(Request::Leaderboard)
                } else {
                    Err(ParseError::BadArguments)
                }
            }
            "MATCHMAKE" => {
                if fields.len() != 2 {
                    return Err(ParseError::BadArguments);
                }
                let username = fields[1];
                if is_valid_username(username) {
                    Ok(Request::Matchmake(username.to_owned()))
                } else {
                    Err(ParseError::InvalidUsername)
                }
            }
            "INPUT" => {
                if fields.len() != 2 {
                    return Err(ParseError::BadArguments);
                }
                let action = parse_action(fields[1])?;
                Ok(Request::Input(action))
            }
            _ => Err(ParseError::UnknownCommand),
        }
    }
}

impl Response {
    /// Parses one line (without the trailing `\n`). `LEADERBOARD <n>` only
    /// gives the header: the caller reads the `n` rows with `LeaderboardRow::parse`.
    pub fn parse(line: &str) -> Result<Self, ParseError> {
        let fields: Vec<&str> = line.split(' ').collect();

        match fields[0] {
            "OK" => {
                if fields.len() != 1 {
                    return Err(ParseError::BadArguments);
                }
                Ok(Response::Ok)
            }
            "ERR" => {
                if fields.len() != 1 {
                    return Err(ParseError::BadArguments);
                }
                Ok(Response::Err)
            }
            "QUEUING" => {
                if fields.len() != 1 {
                    return Err(ParseError::BadArguments);
                }
                Ok(Response::Queuing)
            }
            "LEADERBOARD" => {
                if fields.len() != 2 {
                    return Err(ParseError::BadArguments);
                }
                let count = fields[1].parse().map_err(|_| ParseError::BadArguments)?;
                Ok(Response::LeaderboardHeader { count })
            }
            "GAME_START" => {
                if fields.len() != 3 {
                    return Err(ParseError::BadArguments);
                }
                let player = match fields[1] {
                    "0" => 0,
                    "1" => 1,
                    _ => return Err(ParseError::BadArguments),
                };
                let seed = fields[2].parse().map_err(|_| ParseError::BadArguments)?;
                Ok(Response::GameStart { player, seed })
            }
            "FRAME" => {
                if fields.len() != 4 {
                    return Err(ParseError::BadArguments);
                }
                let tick = fields[1].parse().map_err(|_| ParseError::BadArguments)?;
                let actions = [parse_action(fields[2])?, parse_action(fields[3])?];
                Ok(Response::Frame { tick, actions })
            }
            "GAMEOVER" => {
                if fields.len() != 2 {
                    return Err(ParseError::BadArguments);
                }
                let outcome = match fields[1] {
                    "WIN" => Outcome::Win,
                    "LOSS" => Outcome::Loss,
                    "DRAW" => Outcome::Draw,
                    _ => return Err(ParseError::BadArguments),
                };
                Ok(Response::GameOver(outcome))
            }
            _ => Err(ParseError::UnknownCommand),
        }
    }
}

impl LeaderboardRow {
    pub fn parse(line: &str) -> Result<Self, ParseError> {
        let fields: Vec<&str> = line.split(' ').collect();
        let [rank, username, elo, wins, losses, draws] = fields.as_slice() else {
            return Err(ParseError::BadArguments);
        };
        if !is_valid_username(username) {
            return Err(ParseError::InvalidUsername);
        }
        let elo: f64 = elo.parse().map_err(|_| ParseError::BadArguments)?;
        if !elo.is_finite() {
            return Err(ParseError::BadArguments);
        }
        Ok(Self {
            rank: rank.parse().map_err(|_| ParseError::BadArguments)?,
            username: (*username).to_owned(),
            elo,
            wins: wins.parse().map_err(|_| ParseError::BadArguments)?,
            losses: losses.parse().map_err(|_| ParseError::BadArguments)?,
            draws: draws.parse().map_err(|_| ParseError::BadArguments)?,
        })
    }
}

/// Formats the request line, including the trailing `\n`.
impl fmt::Display for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Register(username) => writeln!(f, "REGISTER {username}"),
            Self::Leaderboard => writeln!(f, "LEADERBOARD"),
            Self::Matchmake(username) => writeln!(f, "MATCHMAKE {username}"),
            Self::Input(action) => writeln!(f, "INPUT {action:?}"),
        }
    }
}

/// Formats the full line(s), including the trailing `\n`. `Leaderboard`
/// writes the header and all rows.
impl fmt::Display for Response {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Response::Ok => writeln!(f, "OK"),
            Response::Err => writeln!(f, "ERR"),
            Response::Queuing => writeln!(f, "QUEUING"),
            Response::Leaderboard(rows) => {
                writeln!(f, "LEADERBOARD {}", rows.len())?;
                for row in rows {
                    writeln!(
                        f,
                        "{} {} {:.ELO_DECIMALS$} {} {} {}",
                        row.rank, row.username, row.elo, row.wins, row.losses, row.draws
                    )?;
                }
                Ok(())
            }
            Response::LeaderboardHeader { count } => writeln!(f, "LEADERBOARD {count}"),
            Response::GameStart { player, seed } => writeln!(f, "GAME_START {player} {seed}"),
            Response::Frame {
                tick,
                actions: [p0, p1],
            } => writeln!(f, "FRAME {tick} {p0:?} {p1:?}"),
            Response::GameOver(outcome) => {
                writeln!(
                    f,
                    "GAMEOVER {}",
                    match outcome {
                        Outcome::Win => "WIN",
                        Outcome::Loss => "LOSS",
                        Outcome::Draw => "DRAW",
                    }
                )
            }
        }
    }
}
