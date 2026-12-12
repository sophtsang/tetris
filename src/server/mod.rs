//! `tetris-server`: one binary, three concurrency modes.
//!
//! Rules every mode follows (TA clarifications):
//! - Each client keeps one TCP connection for control commands (`REGISTER`,
//!   `LEADERBOARD`, `MATCHMAKE`). A game can reuse that connection or use a
//!   new one; that choice is up to each mode. Write up what you observe for
//!   each, since it affects scalability.
//! - Malformed or unknown line outside a game: reply `ERR`, keep the
//!   connection. Inside a game: ignore it, input slot unchanged. The report
//!   must explain why, and when you would not want to do this.
//! - A queued player may wait forever; disconnecting removes them from the queue.

use std::io;
use std::path::PathBuf;

use clap::{Parser, ValueEnum};

use crate::session::DEFAULT_MAX_GAME_TICKS;

pub mod async_server;
pub mod common;
pub mod multi_process;
pub mod threads;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Mode {
    /// Part 3: one child process per game. No threads.
    MultiProcess,
    /// Part 2: OS threads in a single process.
    Threads,
    /// Part 4: async/await (tokio).
    Async,
}

#[derive(Debug, Clone, Parser)]
#[command(name = "tetris-server")]
pub struct ServerArgs {
    #[arg(long, default_value = "resources")]
    pub resources: PathBuf,

    #[arg(long, default_value_t = 4414)]
    pub port: u16,

    #[arg(long, value_enum, default_value_t = Mode::Threads)]
    pub mode: Mode,

    /// Write `<dir>/<game-id>.txt` with each finished game's applied actions.
    #[arg(long)]
    pub trace_dir: Option<PathBuf>,

    #[arg(long, default_value_t = DEFAULT_MAX_GAME_TICKS)]
    pub max_game_ticks: u32,

    /// Part 5: write `<dir>/<game-id>.txt` with per-tick interval and lateness.
    #[arg(long)]
    pub tick_stats: Option<PathBuf>,

    /// Part 5: append `<time_s>,<queue_us_p0>,<queue_us_p1>,<fun>` for every
    /// match made to this CSV file, about once a second.
    #[arg(long)]
    pub match_stats: Option<PathBuf>,

    /// Where the leaderboard is saved between restarts.
    #[arg(long, default_value = "leaderboard.json")]
    pub leaderboard_file: PathBuf,

    /// Internal: run as a game-session child process (multi-process mode only).
    /// The parent passes whatever the child needs; see `multi_process.rs`.
    #[arg(long, hide = true, requires_all = ["p1_fd", "p2_fd"])]
    pub game_session: bool,

    // Internal: for game-session mode, the file descriptor of the TCP stream for player 1.
    #[arg(long, hide = true)]
    pub p1_fd: Option<i32>,

    // Internal: for game-session mode, the file descriptor of the TCP stream for player 2.
    #[arg(long, hide = true)]
    pub p2_fd: Option<i32>,
}

/// Runs the server in the mode chosen on the command line.
pub fn run(args: ServerArgs) -> io::Result<()> {
    if args.game_session {
        return multi_process::run_game_session(&args);
    }
    match args.mode {
        Mode::Threads => threads::run(&args),
        Mode::MultiProcess => multi_process::run(&args),
        Mode::Async => async_server::run(&args),
    }
}
