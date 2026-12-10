use p5_tetris::bot::{BOT_NAMES, bot_from_config};
use p5_tetris::client::Client;
use p5_tetris::load_resources::load_resources;
use p5_tetris::protocol::Response;
use std::error::Error;
use std::io;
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

    let mut client = Client::connect(&args.server)?;

    match args.command {
        Command::Register { username } => {
            let registered = client.register(&username)?;
            println!("{}", if registered { "OK" } else { "ERR" });
            Ok(())
        }
        Command::Leaderboard => {
            let rows = client.leaderboard()?;
            print!("{}", Response::Leaderboard(rows));
            Ok(())
        }
        Command::Matchmake {
            username,
            resources,
            bot,
        } => {
            if !BOT_NAMES.contains(&bot.as_str()) {
                return Err(io::Error::from(io::ErrorKind::InvalidInput).into());
            }
            let (config, tetrominoes) = load_resources(&resources)?;
            let mut game = client.matchmake(&username)?;
            let mut bot = bot_from_config(&bot, config.with_seed(game.seed), tetrominoes)?;
            let outcome = game.play(bot.as_mut())?;
            print!("{}", Response::GameOver(outcome));
            Ok(())
        }
    }
}
