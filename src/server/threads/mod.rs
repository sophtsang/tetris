mod connection;
mod game;

use std::collections::HashMap;
use std::io::{self, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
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
    writer: Mutex<TcpStream>,
    game: Mutex<Option<GameLink>>,
    closed: AtomicBool,
}

/// How a connection reaches its current game.
struct GameLink {
    session: Arc<Mutex<GameSession>>,
    player: usize,
}

impl Conn {
    // sends 1 msg
    fn send(&self, response: &Response) -> io::Result<()> {
        let line = response.to_string();
        let mut writer = self.writer.lock().unwrap();
        writer.write_all(line.as_bytes())
    }

    fn in_game(&self) -> bool {
        self.game.lock().unwrap().is_some()
    }
}

pub fn run(args: &ServerArgs) -> io::Result<()> {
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
        leaderboard: Mutex::new(leaderboard),
        leaderboard_dirty: AtomicBool::new(false),
        lobby: Mutex::new(Lobby { matchmaker: Matchmaker::new(), active: HashMap::new() }),
        match_stats: Mutex::new(MatchStats::default()),
        game_ids: GameIds::new(),
    });

    let listener = TcpListener::bind(("0.0.0.0", args.port))?;
    eprintln!("tetris-server (threads) listening on port {}", args.port);

    {
        let server = Arc::clone(&server);
        thread::spawn(move || matchmaker_loop(&server));
    }
    {
        let server = Arc::clone(&server);
        thread::spawn(move || saver_loop(&server));
    }

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let server = Arc::clone(&server);
                thread::spawn(move || {
                    if let Err(e) = handle_connection(&server, stream) {
                        eprintln!("connection error: {e}");
                    }
                });
            }
            // e.g. out of file descriptors under heavy load: keep serving
            Err(e) => {
                eprintln!("accept failed: {e}");
                thread::sleep(Duration::from_millis(10));
            }
        }
    }
    Ok(())
}

// name says it all
fn matchmaker_loop(server: &Arc<Server>) {
    loop {
        thread::sleep(MATCHMAKE_INTERVAL);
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
            thread::spawn(move || run_game(&server, pair, conns));
        }
    }
}

// saving to leaderboard and allat
fn saver_loop(server: &Server) {
    loop {
        thread::sleep(SAVE_INTERVAL);
        if !server.leaderboard_dirty.swap(false, Ordering::AcqRel) {
            continue;
        }
        // serialize under the lock, write after releasing it
        let json = server.leaderboard.lock().unwrap().to_json();
        let saved = json.and_then(|json| Leaderboard::write_json(&json, &server.leaderboard_file));
        if let Err(e) = saved {
            eprintln!("could not save leaderboard: {e}");
            server.leaderboard_dirty.store(true, Ordering::Release); // retry next time
        }
    }
}
