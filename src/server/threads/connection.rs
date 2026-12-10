use std::io::{self, BufRead, BufReader};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::{Conn, Server, WRITE_TIMEOUT};
use crate::matchmaking::QueuedBot;
use crate::protocol::{Request, Response};

// handles / talks to one client while it plays
pub(super) fn handle_connection(server: &Server, stream: TcpStream) -> io::Result<()> {
    // FRAMEs are tiny and latency matters more than throughput
    stream.set_nodelay(true)?;
    // a client that stops reading must not stall its game forever: a write
    // that blocks this long counts as a disconnect
    stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
    let conn = Arc::new(Conn {
        writer: Mutex::new(stream.try_clone()?),
        game: Mutex::new(None),
        closed: AtomicBool::new(false),
    });
    // username this connection queued with, if any
    let mut active: Option<String> = None;

    let result = read_requests(server, &conn, stream, &mut active);

    // client is gone: tell its game, and take it out of the queue
    conn.closed.store(true, Ordering::Release);
    if let Some(name) = active {
        let mut lobby = server.lobby.lock().unwrap();
        let ours = lobby
            .active
            .get(&name)
            .is_some_and(|c| Arc::ptr_eq(c, &conn));
        // only still in `matchmaker` if no game was made yet; a game thread
        // cleans up its own players
        if ours && lobby.matchmaker.remove(&name) {
            lobby.active.remove(&name);
        }
    }
    result
}

fn read_requests(
    server: &Server,
    conn: &Arc<Conn>,
    stream: TcpStream,
    active: &mut Option<String>,
) -> io::Result<()> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Ok(()); // disconnected
        }
        let line = line.trim_end_matches(['\n', '\r']);

        match Request::parse(line) {
            Ok(Request::Input(action)) => {
                // Technically a client could answer the last frame before seeing a GAMEOVER.
                let game = conn.game.lock().unwrap();
                match game.as_ref() {
                    Some(link) => link
                        .session
                        .lock()
                        .unwrap()
                        .submit_input(link.player, action),
                    None if active.is_some() => {}
                    // Input sent without game being started
                    None => {
                        drop(game);
                        conn.send(&Response::Err)?;
                    }
                }
            }
            Ok(Request::Register(name)) => {
                let ok = server.leaderboard.lock().unwrap().register(&name);
                if ok {
                    server.leaderboard_dirty.store(true, Ordering::Release);
                }
                conn.send(if ok { &Response::Ok } else { &Response::Err })?;
            }
            Ok(Request::Leaderboard) => {
                let rows = server.leaderboard.lock().unwrap().rows();
                conn.send(&Response::Leaderboard(rows))?;
            }
            Ok(Request::Matchmake(name)) => {
                let reply = matchmake(server, conn, active, name);
                let sent = conn.send(&reply);
                if reply == Response::Queuing {
                    let name = active.as_deref().unwrap_or_default();
                    if sent.is_err() {
                        // gone before it was queued: release the name
                        server.lobby.lock().unwrap().active.remove(name);
                    } else {
                        // only queue once QUEUING is on the wire, so
                        // GAME_START can never arrive before it
                        enqueue(server, name);
                    }
                }
                sent?;
            }
            // malformed line: inside a game, ignore it (the input slot keeps
            // its value); outside a game, ERR and keep the connection
            Err(_) => {
                if !conn.in_game() {
                    conn.send(&Response::Err)?;
                }
            }
        }
    }
}

// MATCHMAKE input and reserves the usernam
fn matchmake(
    server: &Server,
    conn: &Arc<Conn>,
    active: &mut Option<String>,
    name: String,
) -> Response {
    if !server.leaderboard.lock().unwrap().is_registered(&name) {
        return Response::Err;
    }
    let mut lobby = server.lobby.lock().unwrap();
    // this connection is already queued or playing under some name
    let busy = active
        .as_ref()
        .is_some_and(|prev| lobby.active.get(prev).is_some_and(|c| Arc::ptr_eq(c, conn)));
    // or this username is queued or playing
    if busy || lobby.active.contains_key(&name) {
        return Response::Err;
    }
    lobby.active.insert(name.clone(), Arc::clone(conn));
    *active = Some(name);
    Response::Queuing
}

// queues a reserved username into the matchmaking queue
fn enqueue(server: &Server, name: &str) {
    // elo read before taking the lobby lock: the two locks are never nested
    let elo = server
        .leaderboard
        .lock()
        .unwrap()
        .elo(name)
        .unwrap_or_default();
    let mut lobby = server.lobby.lock().unwrap();
    lobby.matchmaker.enqueue(QueuedBot {
        username: name.to_string(),
        elo,
        queued_at: Instant::now(),
    });
}
