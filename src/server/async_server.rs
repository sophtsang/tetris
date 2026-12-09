//! Part 4: `--mode async`. async/await on tokio. Never block the runtime:
//! no blocking socket calls, and no `std::sync::Mutex` held across an `.await`.

use std::io;

use super::ServerArgs;

/// Builds the tokio runtime and runs the server on it.
pub fn run(args: &ServerArgs) -> io::Result<()> {
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(serve(args))
}

async fn serve(args: &ServerArgs) -> io::Result<()> {
    let _ = args;
    todo!("async server")
}
