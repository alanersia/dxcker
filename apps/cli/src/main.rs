mod runtime;

use clap::Parser;
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(
    name = "dxcker",
    version,
    about = "A keyboard-first Docker operations cockpit"
)]
struct Args {
    /// Override the XDG configuration file.
    #[arg(long)]
    config: Option<PathBuf>,
    /// Maximum retained log lines.
    #[arg(long, env = "DXCKER_LOG_LINES")]
    log_lines: Option<usize>,
    /// tracing filter, for example info or dxcker=debug.
    #[arg(long, env = "DXCKER_LOG_LEVEL")]
    log_level: Option<String>,
    /// UI redraw interval in milliseconds (50-5000).
    #[arg(long, env = "DXCKER_REFRESH_MS")]
    refresh_ms: Option<u64>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    runtime::run(Args::parse()).await
}
