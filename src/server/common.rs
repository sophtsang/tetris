use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::protocol::Outcome;
use crate::session::{GameResult, GameSession, TICKS_PER_SECOND};
use crate::stats::TickRecorder;

/// Time between ticks: 1/60 s.
pub const TICK_PERIOD: Duration = Duration::from_nanos(1_000_000_000 / TICKS_PER_SECOND as u64);

/// For unique game ids: `<server start time>-<counter>`.
pub struct GameIds {
    started_at: u64,
    next: AtomicU64,
}

impl GameIds {
    pub fn new() -> Self {
        Self {
            started_at: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
            next: AtomicU64::new(0),
        }
    }

    pub fn next(&self) -> String {
        format!("{}-{}", self.started_at, self.next.fetch_add(1, Ordering::Relaxed))
    }
}

pub fn outcome_for(result: GameResult, player: usize) -> Outcome {
    match result {
        GameResult::Draw => Outcome::Draw,
        GameResult::Winner(p) if p == player => Outcome::Win,
        GameResult::Winner(_) => Outcome::Loss,
    }
}

pub fn write_game_files(
    trace_dir: Option<&Path>,
    tick_stats_dir: Option<&Path>,
    session: &GameSession,
    recorder: Option<&TickRecorder>,
    seed: u64,
    game_id: &str,
) {
    if let Some(dir) = trace_dir {
        if let Err(e) = session.write_trace(dir, seed, game_id) {
            eprintln!("game {game_id}: could not write trace: {e}");
        }
    }
    if let (Some(dir), Some(recorder)) = (tick_stats_dir, recorder) {
        let period_us = TICK_PERIOD.as_micros() as u32;
        if let Err(e) = recorder.write(dir, game_id, period_us) {
            eprintln!("game {game_id}: could not write tick stats: {e}");
        }
    }
}
