//! One game between two players, independent of how it is scheduled.
//!
//! All three servers drive the same `GameSession`: the threaded server from a
//! thread, the multi-process server from a child process, the async server from
//! a task. The session never touches a socket or the clock, so the tick
//! logic and the traces are identical in every mode.
//!
//! Seeding: everything comes from the u64 seed sent in `GAME_START`. Build
//! games with `config.with_seed(seed)` (see `random::seed_bytes_from_u64`).
//! The client builds its bot from the same seeded config
//! (`bot::bot_from_config`).
//!
//! Traces record what the server applied, not what clients sent: every
//! action including `E`, through the last tick. If a client disconnects, the
//! trace ends at the last completed tick.

use std::io;
use std::path::Path;

use crate::bot::TetrisAction;
use crate::game::Game;
use crate::multiplayer::GameLog;
use crate::resources::{Config, Tetrominoes};

/// Default limit on game length: 5 minutes at 60 Hz.
pub const DEFAULT_MAX_GAME_TICKS: u32 = 18_000;
/// Default tick rate.
pub const TICKS_PER_SECOND: u32 = 60;

/// How a finished game ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameResult {
    /// The given player (0 or 1) won.
    Winner(usize),
    Draw,
}

/// What `GameSession::tick` produced.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TickReport {
    pub tick: u32,
    /// The actions actually applied this tick, sent to both players in `FRAME`.
    pub applied: [TetrisAction; 2],
    /// `Some` if the game ended on this tick.
    pub result: Option<GameResult>,
}

pub struct GameSession {
    seed: u64,
    games: [Game; 2],
    log: GameLog,
    /// One input slot per player, holding at most one action.
    slots: [Option<TetrisAction>; 2],
    tick: u32,
    max_ticks: u32,
    /// Applied actions per player, for `--trace-dir`.
    trace: [Vec<TetrisAction>; 2],
}

impl GameSession {
    pub fn new(
        config: Config,
        tetrominoes: Tetrominoes,
        seed: u64,
        max_ticks: u32,
    ) -> Result<Self, String> {
        let _ = (config.with_seed(seed), tetrominoes, max_ticks);
        todo!("build both games and the GameLog from the seeded config")
    }

    /// Handles an `INPUT` from `player`: stored if the slot is empty,
    /// discarded otherwise.
    pub fn submit_input(&mut self, player: usize, action: TetrisAction) {
        let _ = (player, action);
        todo!()
    }

    /// Runs one tick: take both slots (`E` if empty), clear them, apply both
    /// actions, advance the game, and check top-out and max ticks.
    pub fn tick(&mut self) -> TickReport {
        todo!()
    }

    /// Ends the game because `player` disconnected: the other player wins.
    /// No partial tick is added to the trace.
    pub fn forfeit(&mut self, player: usize) -> GameResult {
        let _ = player;
        todo!()
    }

    /// Writes `<dir>/<game_id>.txt`:
    /// - line 1: the u64 seed
    /// - line 2: player 0's applied actions (P5 multiplayer format)
    /// - line 3: player 1's applied actions
    pub fn write_trace(&self, dir: &Path, game_id: &str) -> io::Result<()> {
        let _ = (dir, game_id);
        todo!()
    }
}
