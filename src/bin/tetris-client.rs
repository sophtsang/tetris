use std::error::Error;
use std::path::PathBuf;

use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(name = "tetris-client")]
struct Args {
    /// Server address, as host:port.
    #[arg(long)]
    server: String,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    Register {
        #[arg(long)]
        username: String,
    },
    Leaderboard,
    Matchmake {
        #[arg(long)]
        username: String,

        #[arg(long, default_value = "resources")]
        resources: PathBuf,

        /// Which bot plays (see `--list-bots` on the P5 binary).
        #[arg(long, default_value = "good-bot")]
        bot: String,
    },
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse();
    let _ = args.server;
    match args.command {
        Command::Register { username } => todo!("register {username}"),
        Command::Leaderboard => todo!("print the leaderboard"),
        Command::Matchmake { username, resources, bot } => {
            todo!("matchmake {username} with {bot} using {}", resources.display())
        }
    }
}
