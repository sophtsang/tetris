use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::{Conn, GameLink, Server};
use crate::matchmaking::{Pairing, fun_score};
use crate::protocol::Response;
use crate::server::common::{TICK_PERIOD, outcome_for, write_game_files};
use crate::session::{GameResult, GameSession};
use crate::stats::TickRecorder;

pub(super) async fn run_game(server: Arc<Server>, pair: Pairing, conns: [Arc<Conn>; 2]) {
    let names = [pair.p0.username, pair.p1.username];
    let game_id = server.game_ids.next();
    let seed: u64 = rand::random();

    let score = fun_score(pair.p0.elo, pair.p1.elo);
    server.match_stats.lock().unwrap().record(pair.wait, score);

    let session = match GameSession::new(
        server.config,
        server.tetrominoes.clone(),
        seed,
        server.max_game_ticks,
    ) {
        Ok(session) => Arc::new(Mutex::new(session)),
        Err(e) => {
            eprintln!("game {game_id}: could not start: {e}");
            end_game(&server, &names, &conns, None).await;
            return;
        }
    };

    for (player, conn) in conns.iter().enumerate() {
        *conn.game.lock().unwrap() = Some(GameLink {
            session: Arc::clone(&session),
            player,
        });
    }

    let mut recorder = server
        .tick_stats_dir
        .as_ref()
        .map(|_| TickRecorder::with_capacity(server.max_game_ticks));
    let result = play(&session, &conns, seed, recorder.as_mut()).await;

    end_game(&server, &names, &conns, Some(result)).await;

    // no need to await here because tokio can deal with writing files even if the task is gone
    tokio::task::spawn_blocking(move || {
        write_game_files(
                server.trace_dir.as_deref(),
                server.tick_stats_dir.as_deref(),
                &session.lock().unwrap(),
                recorder.as_ref(),
                seed,
                &game_id,
            );
    });
    
}

// runs the tick loop until the game ends. doesn't wait, so if client doesn't
// return input in time just set as E
async fn play(
    session: &Mutex<GameSession>,
    conns: &[Arc<Conn>; 2],
    seed: u64,
    mut recorder: Option<&mut TickRecorder>,
) -> GameResult {
    for (player, conn) in conns.iter().enumerate() {
        if conn.send(&Response::GameStart { player, seed }).await.is_err() {
            return GameResult::Winner(1 - player);
        }
    }

    let start = Instant::now();
    for k in 1u32.. {
        // absolute deadlines, so a late tick does not push back every later one
        let deadline = start + TICK_PERIOD * k;
        let now = Instant::now();
        if deadline > now {
            tokio::time::sleep(deadline - now).await;
        }
        // timestamp first, before any other work this tick
        if let Some(recorder) = recorder.as_deref_mut() {
            recorder.record(Instant::now());
        }

        if let Some(player) = (0..2).find(|&p| conns[p].closed.load(Ordering::Acquire)) {
            return GameResult::Winner(1 - player);
        }

        let report = match session.lock().unwrap().tick() {
            Ok(report) => report,
            Err(e) => {
                eprintln!("simulation error, ending game as a draw: {e}");
                return GameResult::Draw;
            }
        };

        let frame = Response::Frame {
            tick: report.tick,
            actions: report.applied,
        };
        for (player, conn) in conns.iter().enumerate() {
            if conn.send(&frame).await.is_err() {
                return GameResult::Winner(1 - player);
            }
        }
        if let Some(result) = report.result {
            return result;
        }
    }
    unreachable!("the session ends the game by max_game_ticks")
}

// frees both players, sends GAMEOVER, and updates the leaderboard
async fn end_game(
    server: &Server,
    names: &[String; 2],
    conns: &[Arc<Conn>; 2],
    result: Option<GameResult>,
) {
    // free both players first, so a MATCHMAKE sent right after GAMEOVER works
    for conn in conns {
        *conn.game.lock().unwrap() = None;
    }
    {
        let mut lobby = server.lobby.lock().unwrap();
        for name in names {
            lobby.active.remove(name);
        }
    }

    let Some(result) = result else { return };
    for (player, conn) in conns.iter().enumerate() {
        // a client that already left just misses its GAMEOVER
        let _ = conn.send(&Response::GameOver(outcome_for(result, player))).await;
    }

    server
        .leaderboard
        .lock()
        .unwrap()
        .record_result(&names[0], &names[1], result);
    server.leaderboard_dirty.store(true, Ordering::Release);
}
