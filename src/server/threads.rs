//! Part 2: `--mode threads`. A single process using `std::thread` and the
//! synchronization primitives the group chooses (explain them in the report).
//! Design for many connections: per-connection threads vs. a thread pool.

use std::io;

use super::ServerArgs;

pub fn run(args: &ServerArgs) -> io::Result<()> {
    let _ = args;
    todo!("multi-threaded server")
}
