//! Part 3: `--mode multi-process`. The main process handles registration,
//! the leaderboard and matchmaking. Each game runs in a child process
//! (`std::process::Command` running this binary with `--game-session`), which
//! reports the result back over a pipe, stdout or socket (explain the choice
//! in the report). No threads anywhere, including in the child.

use std::io;

use super::ServerArgs;

/// The main (parent) server process.
pub fn run(args: &ServerArgs) -> io::Result<()> {
    let _ = args;
    todo!("multi-process server: parent")
}

/// Entry point of a game-session child process.
pub fn run_game_session(args: &ServerArgs) -> io::Result<()> {
    let _ = args;
    todo!("multi-process server: child game session")
}
