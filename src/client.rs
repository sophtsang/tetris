use std::io::{self, BufRead, BufReader, Write};
use std::net::TcpStream;

use crate::bot::MultiPlayerBot;
use crate::protocol::{LeaderboardRow, Outcome, Request, Response, is_valid_username};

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
        let write_stream = TcpStream::connect(server_addr)?;
        // without this, Nagle holds each INPUT until the previous one is acked,
        // which only happens with the next FRAME, so every move lands a tick late
        write_stream.set_nodelay(true)?;
        let read_stream = write_stream.try_clone()?;

        Ok(Client {
            reader: BufReader::new(read_stream),
            writer: write_stream,
        })
    }

    fn read_line(&mut self, line: &mut String) -> io::Result<()> {
        line.clear();
        self.reader.read_line(line)?;
        if line.pop() != Some('\n') {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(())
    }

    /// Registers a bot. Returns false for an invalid username or an `ERR` reply.
    pub fn register(&mut self, username: &str) -> io::Result<bool> {
        if !is_valid_username(username) {
            return Ok(false);
        }

        let request = Request::Register(username.to_owned());
        write!(self.writer, "{request}")?;

        let mut response = String::new();
        self.read_line(&mut response)?;

        match Response::parse(&response) {
            Ok(Response::Ok) => Ok(true),
            Ok(Response::Err) => Ok(false),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }

    pub fn leaderboard(&mut self) -> io::Result<Vec<LeaderboardRow>> {
        let request = Request::Leaderboard;
        write!(self.writer, "{request}")?;

        let mut response = String::new();
        self.read_line(&mut response)?;
        let Ok(Response::LeaderboardHeader { count }) = Response::parse(&response) else {
            return Err(io::ErrorKind::InvalidData.into());
        };

        let mut rows = Vec::new();
        for _ in 0..count {
            self.read_line(&mut response)?;
            let row = LeaderboardRow::parse(&response).map_err(|_| io::ErrorKind::InvalidData)?;
            rows.push(row);
        }
        Ok(rows)
    }

    /// Sends `MATCHMAKE`, waits for `QUEUING`, then blocks until `GAME_START`.
    pub fn matchmake(mut self, username: &str) -> io::Result<GameConnection> {
        if !is_valid_username(username) {
            return Err(io::ErrorKind::InvalidInput.into());
        }

        let request = Request::Matchmake(username.to_owned());
        write!(self.writer, "{request}")?;

        let mut response = String::new();
        self.read_line(&mut response)?;
        match Response::parse(&response) {
            Ok(Response::Queuing) => {}
            Ok(Response::Err) => return Err(io::ErrorKind::PermissionDenied.into()),
            _ => return Err(io::ErrorKind::InvalidData.into()),
        }

        self.read_line(&mut response)?;
        let Ok(Response::GameStart { player, seed }) = Response::parse(&response) else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        Ok(GameConnection {
            client: self,
            player,
            seed,
        })
    }
}

impl GameConnection {
    /// Plays the game to the end. Build `bot` after `matchmake`, from
    /// `config.with_seed(self.seed)` (`bot::bot_from_config`), so its
    /// simulation matches the server's.
    pub fn play(&mut self, bot: &mut dyn MultiPlayerBot) -> io::Result<Outcome> {
        let mut response = String::new();
        loop {
            let request = Request::Input(bot.get_move());
            write!(self.client.writer, "{request}")?;

            self.client.read_line(&mut response)?;
            match Response::parse(&response) {
                Ok(Response::Frame { mut actions, .. }) => {
                    // server sends bot 0 then bot 1 but bot 1 updates with own action first
                    if self.player == 1 {
                        actions.swap(0, 1);
                    }
                    bot.update_with(&actions);
                }
                Ok(Response::GameOver(outcome)) => return Ok(outcome),
                _ => return Err(io::ErrorKind::InvalidData.into()),
            }
        }
    }

    /// Gives back the connection, so the bot can queue again on the same socket.
    pub fn into_client(self) -> Client {
        self.client
    }
}
