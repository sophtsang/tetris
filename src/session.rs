use std::fs;
use std::io;
use std::path::Path;

use crate::bot::TetrisAction;
use crate::game::{Game, GameState};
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
        let config = config.with_seed(seed); 

        let games = [
            Game::new(config, tetrominoes.clone())?,
            Game::new(config, tetrominoes)?,
        ];

        Ok(
            GameSession {
                games: games,
                log: GameLog::new(config, 2),
                slots: [None; 2],
                tick: 0,
                max_ticks: max_ticks,
                trace: [Vec::new(), Vec::new()]
            }
        )
    }

    // Possible that INPUT arrives on an update tick from player, if player's 
    // slot is empty, then store the action, else skip
    pub fn submit_input(&mut self, player: usize, action: TetrisAction) {
        if self.slots[player] == None {
            self.slots[player] = Some(action);
        }
    }
    
    pub fn tick(&mut self) -> Result<TickReport, String> {
        // i. take the action out of the player's slot, using E if the slot is empty
        let mut actions = [TetrisAction::E; 2];

        for p in 0..2 {
            let action = self.slots[p].take().unwrap_or(TetrisAction::E);
            actions[p] = action;
            self.trace[p].push(action);

            // iii. apply the actions to the gamd, advance one tick
            match self.games[p].update(action.into())? {
                GameState::ToppedOut => self.log.topped_out(p),
                GameState::Playing => {},
                GameState::Locked { rows_cleared } => {
                    self.log.update_cleared(p, rows_cleared)
                }
            }
        }

        self.log.update(&mut self.games)?;

        let topped_out = [
            self.log.game_states[0] == GameState::ToppedOut,
            self.log.game_states[1] == GameState::ToppedOut,
        ];

        let result = match topped_out {
            [true, true] => Some(GameResult::Draw),
            [true, false] => Some(GameResult::Winner(1)),
            [false, true] => Some(GameResult::Winner(0)),
            [false, false] if self.tick + 1 >= self.max_ticks => Some(GameResult::Draw),
            [false, false] => None,
        };

        self.tick += 1;

        Ok(TickReport {
            tick: self.tick - 1,
            applied: actions,
            result: result
        })
    }

    // If the player disconnect, the other player auto wins.
    pub fn forfeit(&self, player: usize) -> GameResult {
        GameResult::Winner((player + 1) % 2)
    }

    // this is called once when game over:
    // u64 seed /n player 0's actions /n player 1's actions
    pub fn write_trace(&self, dir: &Path, seed: u64, game_id: &str) -> io::Result<()> {
        use std::fmt::Write as _;
        let mut out = String::with_capacity(23 + self.trace[0].len() + self.trace[1].len());
        // Writing to a String can't fail, so the unwraps never panic.
        writeln!(out, "{seed}").unwrap();
        for actions in &self.trace {
            for action in actions {
                // TetrisAction's Debug output is its letter: C W L R D H E.
                write!(out, "{action:?}").unwrap();
            }
            out.push('\n');
        }

        fs::create_dir_all(dir)?;
        fs::write(dir.join(format!("{game_id}.txt")), out)
    }
}
