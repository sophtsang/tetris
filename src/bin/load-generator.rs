//! Part 5 load generator: runs N bots concurrently against a server for a
//! fixed duration. Each bot registers, queues, plays, waits a random delay
//! (the arrival distribution is the group's choice), and queues again. Aim for
//! about 80% of bots playing or queuing at any time.

use std::error::Error;
use std::path::PathBuf;

use clap::Parser;

#[derive(Debug, Parser)]
#[command(name = "load-generator")]
struct Args {
    /// Server address, as host:port.
    #[arg(long)]
    server: String,

    /// Number of bots.
    #[arg(long)]
    n: usize,

    /// How long to run, in seconds (the real runs need at least 30 minutes).
    #[arg(long, default_value_t = 1800)]
    duration_secs: u64,

    #[arg(long, default_value = "resources")]
    resources: PathBuf,

    /// Prefix for usernames, so several generators can share one server.
    #[arg(long, default_value = "load")]
    prefix: String,
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse();
    let _ = args;
    todo!("load generator")
}
