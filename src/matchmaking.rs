//! The matchmaking queue: an Elo window that widens with waiting time.
//!
//! Each queued bot accepts opponents within `BASE_GAP + GAP_PER_SEC *
//! seconds_waited` Elo of its own rating. On every `take_pairs`
//! call, bots are visited from longest wait to shortest; each one is paired
//! with its closest-Elo unmatched neighbour if their Elo gap fits the wider of
//! the two bots' windows. Bots without an acceptable partner stay queued while
//! their windows keep growing, so every bot is matched eventually: the window
//! has no cap, and a bot waits at most about `(gap - BASE_GAP) / GAP_PER_SEC`
//! seconds for an opponent `gap` Elo away.
//!
//! `BASE_GAP` and `GAP_PER_SEC` set the trade-off between queue time (wide
//! windows) and fun (narrow windows).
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

/// Elo window of a bot that just joined the queue.
pub const BASE_GAP: f64 = 50.0;
/// Growth of the Elo window per second of waiting.
pub const GAP_PER_SEC: f64 = 25.0;

/// Largest Elo gap a bot accepts after waiting `waited`.
fn allowed_gap(waited: Duration) -> f64 {
    BASE_GAP + GAP_PER_SEC * waited.as_secs_f64()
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

    /// Takes every pair that should start now. The bot that has waited
    /// longer is `p0`.
    ///
    /// O(n log n) in the queue length: two sorts, then each bot finds its
    /// nearest unmatched neighbours in O(1) through a linked list over the
    /// Elo order.
    pub fn take_pairs(&mut self, now: Instant) -> Vec<Pairing> {
        let n = self.queue.len();
        if n < 2 {
            return Vec::new();
        }
        let queue = &self.queue;
        let waited = |i: usize| now.saturating_duration_since(queue[i].queued_at);
        let allowed = |i: usize| allowed_gap(waited(i));
        let gap = |i: usize, j: usize| (queue[i].elo - queue[j].elo).abs();

        let mut by_elo: Vec<usize> = (0..n).collect();
        by_elo.sort_by(|&a, &b| queue[a].elo.total_cmp(&queue[b].elo));
        let mut rank = vec![0; n];
        for (r, &i) in by_elo.iter().enumerate() {
            rank[i] = r;
        }
        // unmatched neighbours in Elo order, by rank
        let mut prev: Vec<Option<usize>> = (0..n).map(|r| r.checked_sub(1)).collect();
        let mut next: Vec<Option<usize>> = (0..n).map(|r| (r + 1 < n).then_some(r + 1)).collect();

        let mut by_wait: Vec<usize> = (0..n).collect();
        by_wait.sort_by_key(|&i| queue[i].queued_at);

        let mut matched = vec![false; n];
        let mut pairs = Vec::new();
        for &i in &by_wait {
            if matched[i] {
                continue;
            }
            let r = rank[i];
            let left = prev[r].map(|k| by_elo[k]);
            let right = next[r].map(|k| by_elo[k]);
            let Some(j) = [left, right]
                .into_iter()
                .flatten()
                .min_by(|&a, &b| gap(i, a).total_cmp(&gap(i, b)))
            else {
                continue;
            };
            if gap(i, j) <= allowed(i).max(allowed(j)) {
                matched[i] = true;
                matched[j] = true;
                unlink(r, &mut prev, &mut next);
                unlink(rank[j], &mut prev, &mut next);
                pairs.push((i, j));
            }
        }

        if pairs.is_empty() {
            return Vec::new();
        }
        let waits: Vec<[Duration; 2]> = pairs.iter().map(|&(i, j)| [waited(i), waited(j)]).collect();
        let mut slots: Vec<Option<QueuedBot>> = std::mem::take(&mut self.queue).into_iter().map(Some).collect();
        let pairings = pairs
            .into_iter()
            .zip(waits)
            .map(|((i, j), wait)| Pairing {
                p0: slots[i].take().unwrap(),
                p1: slots[j].take().unwrap(),
                wait,
            })
            .collect();
        self.queue = slots.into_iter().flatten().collect();
        pairings
    }
}

/// Removes rank `r` from the linked list of unmatched bots.
fn unlink(r: usize, prev: &mut [Option<usize>], next: &mut [Option<usize>]) {
    if let Some(p) = prev[r] {
        next[p] = next[r];
    }
    if let Some(nx) = next[r] {
        prev[nx] = prev[r];
    }
}

/// The "fun" score of a match, defined by the group (for example, how close
/// to 50% the expected win chance is). Higher is more fun.
pub fn fun_score(elo_a: f64, elo_b: f64) -> f64 {
    1.0 - 2.0 * (expected_score(elo_a, elo_b) - 0.5).abs()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bot(name: &str, elo: f64, queued_at: Instant) -> QueuedBot {
        QueuedBot { username: name.to_string(), elo, queued_at }
    }

    fn names(pairs: &[Pairing]) -> Vec<(String, String)> {
        let mut out: Vec<_> = pairs
            .iter()
            .map(|p| {
                let mut pair = [p.p0.username.clone(), p.p1.username.clone()];
                pair.sort();
                (pair[0].clone(), pair[1].clone())
            })
            .collect();
        out.sort();
        out
    }

    #[test]
    fn equal_elo_pairs_immediately() {
        let t = Instant::now();
        let mut mm = Matchmaker::new();
        mm.enqueue(bot("a", 1000.0, t));
        mm.enqueue(bot("b", 1000.0, t));
        assert_eq!(names(&mm.take_pairs(t)), [("a".into(), "b".into())]);
        assert!(!mm.contains("a") && !mm.contains("b"));
    }

    #[test]
    fn pairs_closest_elo() {
        let t = Instant::now();
        let mut mm = Matchmaker::new();
        for (name, elo) in [("a", 1000.0), ("c", 1400.0), ("b", 1010.0), ("d", 1405.0)] {
            mm.enqueue(bot(name, elo, t));
        }
        let pairs = mm.take_pairs(t);
        assert_eq!(names(&pairs), [("a".into(), "b".into()), ("c".into(), "d".into())]);
    }

    #[test]
    fn far_apart_waits_until_window_is_wide_enough() {
        let t = Instant::now();
        let mut mm = Matchmaker::new();
        mm.enqueue(bot("low", 1000.0, t));
        mm.enqueue(bot("high", 1500.0, t));
        // gap 500 needs 50 + 25 * s >= 500, i.e. s >= 18
        assert!(mm.take_pairs(t + Duration::from_secs(17)).is_empty());
        assert!(mm.contains("low") && mm.contains("high"));
        let pairs = mm.take_pairs(t + Duration::from_secs(18));
        assert_eq!(pairs.len(), 1);
        assert_eq!(pairs[0].wait, [Duration::from_secs(18); 2]);
    }

    #[test]
    fn longest_waiting_bot_goes_first_and_is_p0() {
        let t = Instant::now();
        let mut mm = Matchmaker::new();
        mm.enqueue(bot("new", 1000.0, t + Duration::from_secs(5)));
        mm.enqueue(bot("old", 1020.0, t));
        let pairs = mm.take_pairs(t + Duration::from_secs(5));
        assert_eq!(pairs[0].p0.username, "old");
        assert_eq!(pairs[0].wait, [Duration::from_secs(5), Duration::ZERO]);
    }

    #[test]
    fn odd_bot_stays_queued() {
        let t = Instant::now();
        let mut mm = Matchmaker::new();
        for (name, elo) in [("a", 1000.0), ("b", 1001.0), ("c", 1002.0)] {
            mm.enqueue(bot(name, elo, t));
        }
        let pairs = mm.take_pairs(t);
        assert_eq!(pairs.len(), 1);
        let left = ["a", "b", "c"].into_iter().filter(|n| mm.contains(n)).count();
        assert_eq!(left, 1);
    }

    #[test]
    fn skips_matched_neighbours() {
        let t = Instant::now();
        let mut mm = Matchmaker::new();
        // b-c pair first (b waited longest); a must then reach past them to d
        mm.enqueue(bot("b", 1100.0, t));
        mm.enqueue(bot("c", 1101.0, t + Duration::from_millis(1)));
        mm.enqueue(bot("a", 1000.0, t + Duration::from_millis(2)));
        mm.enqueue(bot("d", 1200.0, t + Duration::from_millis(3)));
        let later = t + Duration::from_secs(10); // window 300: a-d (gap 200) fits
        assert_eq!(
            names(&mm.take_pairs(later)),
            [("a".into(), "d".into()), ("b".into(), "c".into())]
        );
    }

    #[test]
    fn remove_and_duplicates() {
        let t = Instant::now();
        let mut mm = Matchmaker::new();
        assert!(mm.enqueue(bot("a", 1000.0, t)));
        assert!(!mm.enqueue(bot("a", 1000.0, t)));
        assert!(mm.remove("a"));
        assert!(!mm.remove("a"));
        assert!(!mm.contains("a"));
    }
}
