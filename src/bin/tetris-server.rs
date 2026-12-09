use clap::Parser;
use p5_tetris::server::{self, ServerArgs};

fn main() -> std::io::Result<()> {
    server::run(ServerArgs::parse())
}
