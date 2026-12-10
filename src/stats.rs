//! Measurements for Part 5. Nothing here writes to disk or stdout while a game
//! runs: tick timestamps stay in memory and are written once the game ends.

use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

/// Records the time each tick loop wakes up, before any other work.
#[derive(Debug)]
pub struct TickRecorder {
    start: Option<Instant>,
    /// Microseconds since `start`, one per tick.
    offsets_us: Vec<u32>,
}

impl TickRecorder {
    pub fn with_capacity(max_ticks: u32) -> Self {
        Self { start: None, offsets_us: Vec::with_capacity(max_ticks as usize) }
    }

    /// Call right after the tick loop wakes up for the next tick.
    pub fn record(&mut self, now: Instant) {
        let _ = now;
        todo!()
    }

    /// Writes `<dir>/<game_id>.txt`, one line per tick k >= 1:
    /// `<k> <interval_us> <lateness_us>`, where interval = t_k - t_{k-1} and
    /// lateness = t_k - (t_0 + k * T).
    pub fn write(&self, dir: &Path, game_id: &str, tick_period_us: u32) -> io::Result<()> {
        let _ = (dir, game_id, tick_period_us);
        todo!()
    }
}

/// In-memory matchmaking measurements. Each score corresponds to two
/// consecutive queue times, in player order.
#[derive(Debug, Default)]
pub struct MatchStats {
    pub queue_times_us: Vec<u64>,
    pub fun_scores: Vec<f64>,
}

impl MatchStats {
    pub fn record(&mut self, wait: [Duration; 2], fun_score: f64) {
        self.queue_times_us
            .extend(wait.map(|duration| u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)));
        self.fun_scores.push(fun_score);
    }
}
