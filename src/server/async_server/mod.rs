mod connection;
mod game;

use std::collections::HashMap;
use std::io;
use tokio::net::{TcpListener};
use tokio::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::ServerArgs;
use super::common::GameIds;
use crate::leaderboard::Leaderboard;
use crate::load_resources::load_resources;
use crate::matchmaking::{Matchmaker, Pairing};
use crate::protocol::Response;
use crate::resources::{Config, Tetrominoes};
use crate::session::GameSession;
use crate::stats::MatchStats;

use connection::handle_connection;
use game::run_game;
use tokio::io::AsyncWriteExt;
use tokio::net::tcp::OwnedWriteHalf;

/// How often the matchmaker looks for pairs.
const MATCHMAKE_INTERVAL: Duration = Duration::from_millis(10);
/// A write blocked this long (client not reading) counts as a disconnect.
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);
/// How often the leaderboard is saved if it changed.
const SAVE_INTERVAL: Duration = Duration::from_secs(1);

// state shared by every thread
struct Server {
    config: Config,
    tetrominoes: Tetrominoes,
    max_game_ticks: u32,
    trace_dir: Option<PathBuf>,
    tick_stats_dir: Option<PathBuf>,
    leaderboard_file: PathBuf,
    match_stats_file: Option<PathBuf>,

    leaderboard: Mutex<Leaderboard>,
    /// Set when the leaderboard changes; cleared by the saver thread.
    leaderboard_dirty: AtomicBool,
    lobby: Mutex<Lobby>,
    match_stats: Mutex<MatchStats>,
    game_ids: GameIds,
}

// players that are queued in a lobby
struct Lobby {
    matchmaker: Matchmaker,
    active: HashMap<String, Arc<Conn>>,
}

/// One client connection, shared between its connection thread and the
/// game thread of the game it is in.
struct Conn {
    writer: tokio::sync::Mutex<OwnedWriteHalf>,
    game: Mutex<Option<GameLink>>,
    closed: AtomicBool,
}

/// How a connection reaches its current game.
#[derive(Clone)] // this is so we can have the game be dropped by the time we need to send conn in connections.rs
struct GameLink {
    session: Arc<Mutex<GameSession>>,
    player: usize,
}

impl Conn {
    // sends 1 msg
    async fn send(&self, response: &Response) -> io::Result<()> {
        let line = response.to_string();
        let mut writer = self.writer.lock().await;
        tokio::time::timeout(WRITE_TIMEOUT,  writer.write_all(line.as_bytes())).await?
    }

    fn in_game(&self) -> bool {
        self.game.lock().unwrap().is_some()
    }
}

pub fn run(args: &ServerArgs) -> io::Result<()> {
    // same as multi threaded server
    let (config, tetrominoes) =
        load_resources(&args.resources).map_err(|e| io::Error::other(e.to_string()))?;
    let leaderboard = Leaderboard::load(&args.leaderboard_file)?;

    for dir in [&args.trace_dir, &args.tick_stats].into_iter().flatten() {
        std::fs::create_dir_all(dir)?;
    }

    let server = Arc::new(Server {
        config,
        tetrominoes,
        max_game_ticks: args.max_game_ticks,
        trace_dir: args.trace_dir.clone(),
        tick_stats_dir: args.tick_stats.clone(),
        leaderboard_file: args.leaderboard_file.clone(),
        match_stats_file: args.match_stats.clone(),
        leaderboard: Mutex::new(leaderboard),
        leaderboard_dirty: AtomicBool::new(false),
        lobby: Mutex::new(Lobby { matchmaker: Matchmaker::new(), active: HashMap::new() }),
        match_stats: Mutex::new(MatchStats::default()),
        game_ids: GameIds::new(),
    });

    // replace all the tcp function calls with the tokio versions and wrap in `block_on`
    tokio::runtime::Runtime::new()?.block_on(async {
        let listener = TcpListener::bind(("0.0.0.0", args.port)).await?;
        eprintln!("tetris-server (async) listening on port {}", args.port);

        {
            let server = Arc::clone(&server);
            tokio::spawn(async move { matchmaker_loop(&server).await });
        }
        {
            let server = Arc::clone(&server);
            tokio::spawn(async move { saver_loop(&server).await });
        }

        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    let server = Arc::clone(&server);
                    tokio::spawn(async move {
                        if let Err(e) = handle_connection(&server, stream).await {
                            eprintln!("connection error: {e}");
                        }
                    });
                }
                // e.g. out of file descriptors under heavy load: keep serving
                Err(e) => {
                    eprintln!("accept failed: {e}");
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            }
        }
    })
}

// name says it all
async fn matchmaker_loop(server: &Arc<Server>) {
    loop {
        tokio::time::sleep(MATCHMAKE_INTERVAL).await;
        let games: Vec<(Pairing, [Arc<Conn>; 2])> = {
            let mut lobby = server.lobby.lock().unwrap();
            let pairs = lobby.matchmaker.take_pairs(Instant::now());
            pairs
                .into_iter()
                .filter_map(|pair| {
                    let c0 = lobby.active.get(&pair.p0.username)?.clone();
                    let c1 = lobby.active.get(&pair.p1.username)?.clone();
                    Some((pair, [c0, c1]))
                })
                .collect()
        };
        // spawn outside the lock
        for (pair, conns) in games {
            let server = Arc::clone(server);
            tokio::spawn(async move { run_game(server, pair, conns).await });
        }
    }
}

// saving to leaderboard and allat
async fn saver_loop(server: &Server) {
    let started = Instant::now();
    let mut match_rows_written = 0;
    loop {
        tokio::time::sleep(SAVE_INTERVAL).await;
        if let Some(path) = &server.match_stats_file {
            match_rows_written = append_match_stats(server, path, match_rows_written, started).await;
        }
        if !server.leaderboard_dirty.swap(false, Ordering::AcqRel) {
            continue;
        }
        // serialize under the lock, write after releasing it

        let saved = async {
            let json = server.leaderboard.lock().unwrap().to_json()?;
            let path = server.leaderboard_file.clone();
            tokio::task::spawn_blocking(move || Leaderboard::write_json(&json, &path)).await?
        }.await;
        if let Err(e) = saved {
            eprintln!("could not save leaderboard: {e}");
            server.leaderboard_dirty.store(true, Ordering::Release); // retry next time
        }
    }
}

/// Appends the matches made since the last call to the match stats CSV.
/// Returns how many rows have been written in total.
async fn append_match_stats(server: &Server, path: &Path, written: usize, started: Instant) -> usize {
    let (rows, total) = {
        let stats = server.match_stats.lock().unwrap();
        (stats.csv_rows_since(written, started.elapsed().as_secs()), stats.len())
    };
    if total == written {
        return written;
    }
    // this is kinda nasty but it's adapted from the multithreaded and i dont wanna make it cleaner so whatever
    let appended = async {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .await?
            .write_all(rows.as_bytes())
            .await
    }.await;
    match appended {
        Ok(()) => total,
        Err(e) => {
            eprintln!("could not write match stats: {e}");
            written
        }
    }
}
