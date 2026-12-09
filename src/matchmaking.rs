//! The matchmaking queue. Part 5 requires something better than plain FIFO
//! that balances queue time against "fun" (for example, match close Elo
//! first and widen the allowed Elo gap the longer a bot waits).
//!
//! A bot may stay queued forever (the TA confirmed there is no timeout).
//!
//! The algorithm is plain data with no locking, so all three servers can share
//! it and wrap it in their own synchronization.

use std::time::{Duration, Instant};

/// A bot waiting for a game.
#[derive(Debug, Clone)]
pub struct QueuedBot {
    pub username: String,
    pub elo: f64,
    pub queued_at: Instant,
}

/// Two bots matched together, with how long each waited.
#[derive(Debug, Clone)]
pub struct Pairing {
    pub p0: QueuedBot,
    pub p1: QueuedBot,
    pub wait: [Duration; 2],
}

#[derive(Debug, Default)]
pub struct Matchmaker {
    queue: Vec<QueuedBot>,
}

impl Matchmaker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns false if the bot is already queued.
    pub fn enqueue(&mut self, bot: QueuedBot) -> bool {
        let _ = bot;
        todo!()
    }

    /// Removes a bot, for example because it disconnected while queued.
    pub fn remove(&mut self, username: &str) -> bool {
        let _ = username;
        todo!()
    }

    pub fn contains(&self, username: &str) -> bool {
        self.queue.iter().any(|b| b.username == username)
    }

    /// Takes every pair that should start now.
    pub fn take_pairs(&mut self, now: Instant) -> Vec<Pairing> {
        let _ = now;
        todo!()
    }
}

/// The "fun" score of a match, defined by the group (for example, how close
/// to 50% the expected win chance is). Higher is more fun.
pub fn fun_score(elo_a: f64, elo_b: f64) -> f64 {
    let _ = (elo_a, elo_b);
    todo!()
}
