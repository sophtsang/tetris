use std::io::{self, BufReader};
use std::net::TcpStream;

use crate::bot::MultiPlayerBot;
use crate::protocol::{LeaderboardRow, Outcome};

/// A connection to the server.
pub struct Client {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
}

/// A connection that has received `GAME_START` and is ready to play.
pub struct GameConnection {
    client: Client,
    pub player: usize,
    pub seed: u64,
}

impl Client {
    pub fn connect(server_addr: &str) -> io::Result<Self> {
        let _ = server_addr;
        todo!()
    }

    /// Sends `REGISTER`. Returns false on `ERR`.
    pub fn register(&mut self, username: &str) -> io::Result<bool> {
        let _ = username;
        todo!()
    }

    pub fn leaderboard(&mut self) -> io::Result<Vec<LeaderboardRow>> {
        todo!()
    }

    /// Sends `MATCHMAKE`, waits for `QUEUING`, then blocks until `GAME_START`.
    pub fn matchmake(self, username: &str) -> io::Result<GameConnection> {
        let _ = username;
        todo!()
    }
}

impl GameConnection {
    /// Plays the game to the end. Build `bot` after `matchmake`, from
    /// `config.with_seed(self.seed)` (`bot::bot_from_config`), so its
    /// simulation matches the server's.
    pub fn play(self, bot: &mut dyn MultiPlayerBot) -> io::Result<Outcome> {
        let _ = bot;
        todo!()
    }

    /// Gives back the connection, so the bot can queue again on the same socket.
    pub fn into_client(self) -> Client {
        self.client
    }
}
