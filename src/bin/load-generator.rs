use std::error::Error;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use clap::Parser;
use p5_tetris::bot::{BOT_NAMES, bot_from_config};
use p5_tetris::client::Client;
use p5_tetris::load_resources::load_resources;
use p5_tetris::protocol::Outcome;
use p5_tetris::resources::{Config, Tetrominoes};

/// Wait before retrying after a connection or protocol error.
const RETRY_DELAY: Duration = Duration::from_secs(1);
/// After the duration ends, give up waiting for games after this long
/// (a game lasts at most 5 minutes by default).
const FINISH_GRACE: Duration = Duration::from_secs(360);

#[derive(Debug, Parser)]
#[command(name = "load-generator")]
struct Args {
    /// Server address, as host:port.
    #[arg(long)]
    server: String,

    /// Number of bots.
    #[arg(long)]
    n: usize,

    /// How long bots keep queuing, in seconds (the real runs need at least 30 minutes).
    #[arg(long, default_value_t = 1800)]
    duration_secs: u64,

    #[arg(long, default_value = "resources")]
    resources: PathBuf,

    /// Prefix for usernames, so several generators can share one server.
    #[arg(long, default_value = "load")]
    prefix: String,

    /// Bots to use, comma separated, each with an optional integer weight:
    /// `random-bot:249,good-bot:1` makes 1 bot in 250 a good-bot.
    #[arg(long, value_delimiter = ',', default_value = "good-bot")]
    bots: Vec<String>,

    /// Target fraction of time each bot spends queuing or playing.
    #[arg(long, default_value_t = 0.8)]
    active_target: f64,

    /// Bots start at random times within this many seconds.
    #[arg(long, default_value_t = 10)]
    ramp_secs: u64,

    /// Seconds between CSV report lines.
    #[arg(long, default_value_t = 5)]
    report_secs: u64,
}

/// State shared by every bot thread and the reporter.
struct Shared {
    server: String,
    config: Config,
    tetrominoes: Tetrominoes,
    deadline: Instant,
    active_target: f64,

    idle: AtomicUsize,
    queued: AtomicUsize,
    playing: AtomicUsize,

    bot_games: AtomicU64,
    wins: AtomicU64,
    losses: AtomicU64,
    draws: AtomicU64,
    errors: AtomicU64,
}

impl Shared {
    fn move_state(from: &AtomicUsize, to: &AtomicUsize) {
        to.fetch_add(1, Ordering::Relaxed);
        from.fetch_sub(1, Ordering::Relaxed);
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse();
    if args.n == 0 {
        return Err("--n must be at least 1".into());
    }
    if !(args.active_target > 0.0 && args.active_target <= 1.0) {
        return Err("--active-target must be in (0, 1]".into());
    }
    let mut bots = Vec::new();
    for entry in &args.bots {
        let (name, weight) = match entry.split_once(':') {
            Some((name, weight)) => (name, weight.parse::<usize>().map_err(|_| format!("bad weight in {entry}"))?),
            None => (entry.as_str(), 1),
        };
        if !BOT_NAMES.contains(&name) {
            return Err(format!("unknown bot {name}; choose from {BOT_NAMES:?}").into());
        }
        bots.extend(std::iter::repeat_n(name.to_string(), weight));
    }
    if bots.is_empty() {
        return Err("--bots needs at least one bot with a weight above 0".into());
    }
    let (config, tetrominoes) = load_resources(&args.resources)?;

    let start = Instant::now();
    let shared = Arc::new(Shared {
        server: args.server.clone(),
        config,
        tetrominoes,
        deadline: start + Duration::from_secs(args.duration_secs),
        active_target: args.active_target,
        idle: AtomicUsize::new(args.n),
        queued: AtomicUsize::new(0),
        playing: AtomicUsize::new(0),
        bot_games: AtomicU64::new(0),
        wins: AtomicU64::new(0),
        losses: AtomicU64::new(0),
        draws: AtomicU64::new(0),
        errors: AtomicU64::new(0),
    });

    for i in 0..args.n {
        let shared = Arc::clone(&shared);
        let username = format!("{}-{i}", args.prefix);
        let bot_name = bots[i % bots.len()].clone();
        let start_delay = Duration::from_secs_f64(rand::random::<f64>() * args.ramp_secs as f64);
        thread::Builder::new()
            .name(username.clone())
            .spawn(move || run_bot(&shared, &username, &bot_name, start_delay))?;
    }

    report(&shared, start, Duration::from_secs(args.report_secs.max(1)));
    Ok(())
}

/// Prints a CSV line every `interval` until the duration is over and every
/// game has finished.
fn report(shared: &Shared, start: Instant, interval: Duration) {
    println!("elapsed_s,idle,queued,playing,active_pct,bot_games,wins,losses,draws,errors");
    loop {
        thread::sleep(interval);
        let idle = shared.idle.load(Ordering::Relaxed);
        let queued = shared.queued.load(Ordering::Relaxed);
        let playing = shared.playing.load(Ordering::Relaxed);
        let total = (idle + queued + playing).max(1);
        println!(
            "{:.0},{idle},{queued},{playing},{:.1},{},{},{},{},{}",
            start.elapsed().as_secs_f64(),
            100.0 * (queued + playing) as f64 / total as f64,
            shared.bot_games.load(Ordering::Relaxed),
            shared.wins.load(Ordering::Relaxed),
            shared.losses.load(Ordering::Relaxed),
            shared.draws.load(Ordering::Relaxed),
            shared.errors.load(Ordering::Relaxed),
        );

        let now = Instant::now();
        // queued bots are dropped at exit: they leave the queue without a game
        if now >= shared.deadline && (playing == 0 || now >= shared.deadline + FINISH_GRACE) {
            return;
        }
    }
}

/// One bot: connect, register, then queue / play / idle until the deadline.
fn run_bot(shared: &Shared, username: &str, bot_name: &str, start_delay: Duration) {
    thread::sleep(start_delay);
    let mut client: Option<Client> = None;

    while Instant::now() < shared.deadline {
        let conn = match client.take() {
            Some(conn) => conn,
            None => match connect(shared, username) {
                Ok(conn) => conn,
                Err(_) => {
                    shared.errors.fetch_add(1, Ordering::Relaxed);
                    thread::sleep(RETRY_DELAY);
                    continue;
                }
            },
        };

        let active_start = Instant::now();
        Shared::move_state(&shared.idle, &shared.queued);
        let mut game = match conn.matchmake(username) {
            Ok(game) => game,
            Err(_) => {
                Shared::move_state(&shared.queued, &shared.idle);
                shared.errors.fetch_add(1, Ordering::Relaxed);
                thread::sleep(RETRY_DELAY);
                continue;
            }
        };
        Shared::move_state(&shared.queued, &shared.playing);

        let mut bot = bot_from_config(
            bot_name,
            shared.config.with_seed(game.seed),
            shared.tetrominoes.clone(),
        )
        .expect("bot names are checked in main");
        let outcome = game.play(bot.as_mut());
        Shared::move_state(&shared.playing, &shared.idle);

        match outcome {
            Ok(outcome) => {
                shared.bot_games.fetch_add(1, Ordering::Relaxed);
                let counter = match outcome {
                    Outcome::Win => &shared.wins,
                    Outcome::Loss => &shared.losses,
                    Outcome::Draw => &shared.draws,
                };
                counter.fetch_add(1, Ordering::Relaxed);
                client = Some(game.into_client());
            }
            Err(_) => {
                shared.errors.fetch_add(1, Ordering::Relaxed);
                continue;
            }
        }

        let idle = idle_time(active_start.elapsed(), shared.active_target);
        let remaining = shared.deadline.saturating_duration_since(Instant::now());
        thread::sleep(idle.min(remaining));
    }
}

/// Connects and registers. An existing registration (for example from an
/// earlier run against the same leaderboard) is fine.
fn connect(shared: &Shared, username: &str) -> io::Result<Client> {
    let mut client = Client::connect(&shared.server)?;
    client.register(username)?;
    Ok(client)
}

/// Exponentially distributed idle time with mean `active * (1 - a) / a`.
fn idle_time(active: Duration, active_target: f64) -> Duration {
    let mean = active.as_secs_f64() * (1.0 - active_target) / active_target;
    let u: f64 = rand::random();
    Duration::from_secs_f64(-mean * (1.0 - u).ln())
}
