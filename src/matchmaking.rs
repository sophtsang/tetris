//! The matchmaking queue. Part 5 requires something better than plain FIFO
//! that balances queue time against "fun" (for example, match close Elo
//! first and widen the allowed Elo gap the longer a bot waits).
//!
//! A bot may stay queued forever (the TA confirmed there is no timeout).
//!
//! The algorithm is plain data with no locking, so all three servers can share
//! it and wrap it in their own synchronization.

use std::time::{Duration, Instant};

use crate::leaderboard::expected_score;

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
        if self.contains(&bot.username) {
            false
        } else {
            self.queue.push(bot);
            true
        }
    }

    /// Removes a queued bot and returns whether it was present.
    pub fn remove(&mut self, username: &str) -> bool {
        let Some(index) = self.queue.iter().position(|bot| bot.username == username) else {
            return false;
        };
        self.queue.remove(index);
        true
    }

    pub fn contains(&self, username: &str) -> bool {
        self.queue.iter().any(|b| b.username == username)
    }

    /// Takes every pair that should start now.
    pub fn take_pairs(&mut self, now: Instant) -> Vec<Pairing> {
        let mut pairings = Vec::new();

        while self.queue.len() >= 2 {
            let p0 = self.queue.remove(0);
            let p1 = self.queue.remove(0);
            let wait = [
                now.saturating_duration_since(p0.queued_at),
                now.saturating_duration_since(p1.queued_at),
            ];

            pairings.push(Pairing { p0, p1, wait });
        }

        pairings
    }
}

/// The "fun" score of a match, defined by the group (for example, how close
/// to 50% the expected win chance is). Higher is more fun.
pub fn fun_score(elo_a: f64, elo_b: f64) -> f64 {
    1.0 - 2.0 * (expected_score(elo_a, elo_b) - 0.5).abs()
}
