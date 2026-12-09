//! A small profiler for the placement bots.
//!
//! Plays a bot on the same game as `tests/bot_40_lines.rs` until it clears 40
//! lines, timing every frame and counting how many frames each piece takes.
//!
//!     cargo run --profile profiling --example profile_bot -- [single|multi]
//!
//! `single` profiles `PlacementBot` and `multi` profiles
//! `MultiplayerPlacementBot` against an idle opponent. `parts` times the
//! operations the search repeats for every placement. For a function-level
//! profile, run the built binary under a sampling profiler, e.g.
//!
//!     samply record ./target/profiling/examples/profile_bot multi
//!
//! The single player bot prints its plans to stdout, so the report goes to
//! stderr.

use std::path::Path;
use std::time::{Duration, Instant};

use p5_tetris::bot::{
    MultiPlayerBot, MultiplayerPlacementBot, PlacementBot, SinglePlayerBot, TetrisAction,
};
use p5_tetris::game::{Game, GameState};
use p5_tetris::load_resources::load_resources;

const TARGET_LINES: usize = 40;
const MAX_FRAMES: usize = 20_000;
/// One frame at 60 frames per second, the limit for multiplayer bots.
const FRAME_BUDGET: Duration = Duration::from_micros(16_667);

/// Lets both bot kinds share one profiling loop.
trait ProfiledBot {
    fn next_move(&self) -> TetrisAction;
    fn record(&mut self, action: TetrisAction);
}

impl ProfiledBot for PlacementBot {
    fn next_move(&self) -> TetrisAction {
        SinglePlayerBot::get_move(self)
    }

    fn record(&mut self, action: TetrisAction) {
        SinglePlayerBot::update_with(self, action);
    }
}

impl ProfiledBot for MultiplayerPlacementBot {
    fn next_move(&self) -> TetrisAction {
        MultiPlayerBot::get_move(self)
    }

    /// The opponent stays idle, so it never sends garbage.
    fn record(&mut self, action: TetrisAction) {
        MultiPlayerBot::update_with(self, &[action, TetrisAction::E]);
    }
}

/// Timing collected over one run of a bot.
#[derive(Default)]
struct Stats {
    /// Time spent in `get_move` on each frame.
    move_times: Vec<Duration>,
    /// Time spent in `update_with` on each frame.
    update_times: Vec<Duration>,
    /// Frames from a piece spawning until it locks.
    frames_per_piece: Vec<usize>,
    /// Longest `get_move` call for each piece, i.e. the frame the bot searched.
    search_times: Vec<Duration>,
    lines_cleared: usize,
    topped_out: bool,
}

/// Plays `bot` on `game` until it clears `TARGET_LINES`, tops out, or runs
/// out of frames.
fn run(bot: &mut impl ProfiledBot, game: &mut Game) -> Stats {
    let mut stats = Stats::default();
    let mut piece_frames = 0;
    let mut piece_search = Duration::ZERO;

    for _ in 0..MAX_FRAMES {
        let start = Instant::now();
        let action = bot.next_move();
        let move_time = start.elapsed();

        let state = game
            .update(action.into())
            .expect("game failed to process bot action");

        let start = Instant::now();
        bot.record(action);
        stats.update_times.push(start.elapsed());

        stats.move_times.push(move_time);
        piece_frames += 1;
        piece_search = piece_search.max(move_time);

        match state {
            GameState::Locked { rows_cleared } => {
                stats.lines_cleared += rows_cleared;
                stats.frames_per_piece.push(piece_frames);
                stats.search_times.push(piece_search);
                piece_frames = 0;
                piece_search = Duration::ZERO;
            }
            GameState::ToppedOut => {
                stats.topped_out = true;
                break;
            }
            GameState::Playing => {}
        }

        if stats.lines_cleared >= TARGET_LINES {
            break;
        }
    }

    stats
}

/// Prints the average, median, 99th percentile and maximum of `times`.
fn summarize(label: &str, times: &[Duration]) {
    if times.is_empty() {
        eprintln!("{label}: no samples");
        return;
    }
    let mut sorted = times.to_vec();
    sorted.sort();
    let total: Duration = sorted.iter().sum();
    let percentile = |p: f64| sorted[((sorted.len() - 1) as f64 * p) as usize];
    eprintln!(
        "{label}: avg {:.3?}, median {:.3?}, p99 {:.3?}, max {:.3?}, total {:.3?}",
        total / sorted.len() as u32,
        percentile(0.5),
        percentile(0.99),
        sorted[sorted.len() - 1],
        total,
    );
}

fn report(mode: &str, stats: &Stats) {
    let frames = stats.move_times.len();
    let pieces = stats.frames_per_piece.len();
    let over_budget = stats.move_times.iter().filter(|&&t| t > FRAME_BUDGET).count();

    eprintln!("== {mode}");
    eprintln!(
        "frames: {frames}, pieces locked: {pieces}, lines cleared: {}, topped out: {}",
        stats.lines_cleared, stats.topped_out
    );
    if pieces > 0 {
        let total: usize = stats.frames_per_piece.iter().sum();
        eprintln!(
            "frames per piece: avg {:.1}, min {}, max {}",
            total as f64 / pieces as f64,
            stats.frames_per_piece.iter().min().unwrap(),
            stats.frames_per_piece.iter().max().unwrap(),
        );
    }
    summarize("get_move per frame", &stats.move_times);
    summarize("update_with per frame", &stats.update_times);
    summarize("search per piece", &stats.search_times);
    eprintln!("frames over 16.7ms budget: {over_budget}/{frames}");
}

/// Average time of `op` over many runs.
fn time_op(label: &str, mut op: impl FnMut()) {
    const RUNS: u32 = 200_000;
    let start = Instant::now();
    for _ in 0..RUNS {
        op();
    }
    eprintln!("{label}: {:.1?}", start.elapsed() / RUNS);
}

/// Times the operations the bot's search repeats for every placement it tries.
fn profile_parts(game: &Game) {
    eprintln!("== parts (average per call)");
    time_op("Game::clone", || {
        std::hint::black_box(game.clone());
    });
    time_op("Board::clone", || {
        std::hint::black_box(game.board.clone());
    });
    time_op("Game::clone + hard drop", || {
        let mut dropped = game.clone();
        std::hint::black_box(dropped.update(TetrisAction::H.into()).unwrap());
    });
    time_op("board cost (holes + flatness + height)", || {
        let board = &game.board;
        std::hint::black_box(
            board.hole_count() + board.flatness_cost() + board.highest_filled_row().unwrap_or(0),
        );
    });
}

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "single".to_string());
    let resources = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources");
    let (config, tetrominoes) = load_resources(&resources).unwrap();
    let mut game = Game::new(config, tetrominoes).unwrap();

    let stats = match mode.as_str() {
        "single" => run(&mut PlacementBot::new(&resources), &mut game),
        "multi" => run(&mut MultiplayerPlacementBot::new(&resources), &mut game),
        "parts" => return profile_parts(&game),
        other => panic!("unknown mode {other:?}, expected single, multi or parts"),
    };
    report(&mode, &stats);
}
