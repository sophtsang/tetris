//! Measurements for Part 5. Nothing here writes to disk or stdout while a game
//! runs: tick timestamps stay in memory and are written once the game ends.

use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

// Records the time each tick loop wakes up, before any other work.
// Tick rate acts as an approx for the game's qos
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

    // For approx qos: call right after the tick loop wakes up for the next tick
    pub fn record(&mut self, now: Instant) {
        let start = *self.start.get_or_insert(now);
        let offset_us = now.duration_since(start).as_micros();
        // record a timestamp t_k for every tick k, timestamp should be taken imm
        // after the tick loop wakes up for tick k (happening here)
        self.offsets_us.push(u32::try_from(offset_us).unwrap_or(u32::MAX));
    }

    // to support the --tick-stats <dir> flag, we have the finished game writing to
    // <dir>/<game_id>.txt, w/ one line per tick k >= 1 of the form:
    //      <k> <interval_us> <lateness_us> 
    // where interval = t_k - t_{k-1} and lateness = t_k - (t_0 + k * T).
    pub fn write(&self, dir: &Path, game_id: &str, tick_period: Duration) -> io::Result<()> {
        use std::fmt::Write as _;

        let period_ns = tick_period.as_nanos() as i64; // T = 1/60s
        let mut out = String::with_capacity(self.offsets_us.len() * 20);
        for (k, pair) in self.offsets_us.windows(2).enumerate() {
            let k = k + 1;
            let interval_us = pair[1] - pair[0]; // tick interval: t_k - t_{k-1}
            let expected_us = (k as i64 * period_ns) / 1000;
            let lateness_us = pair[1] as i64 - expected_us; // lateness: l_k = t_k - (t_0 + k * T)
            writeln!(out, "{k} {interval_us} {lateness_us}").unwrap();
        }

        fs::create_dir_all(dir)?;
        fs::write(dir.join(format!("{game_id}.txt")), out)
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

    pub fn len(&self) -> usize {
        self.fun_scores.len()
    }

    /// CSV rows `<time_s>,<queue_us_p0>,<queue_us_p1>,<fun>` for matches
    /// `from..`, all stamped with `time_s`.
    pub fn csv_rows_since(&self, from: usize, time_s: u64) -> String {
        use std::fmt::Write as _;

        let mut out = String::new();
        for i in from..self.fun_scores.len() {
            let (q0, q1) = (self.queue_times_us[2 * i], self.queue_times_us[2 * i + 1]);
            writeln!(out, "{time_s},{q0},{q1},{}", self.fun_scores[i]).unwrap();
        }
        out
    }
}
