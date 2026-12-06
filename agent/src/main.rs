mod cli;
mod config;
mod input;
mod media;
mod server;
mod state;

use std::sync::{Arc, Mutex};

use anyhow::Result;
use clap::Parser;
use tracing_subscriber::{EnvFilter, layer::SubscriberExt, util::SubscriberInitExt};

fn main() -> Result<()> {
    let cli = cli::Cli::parse();
    let config = config::Config::from_cli(cli)?;
    init_tracing();

    media::init()?;

    let geometry = Arc::new(Mutex::new(state::Geometry::detect()));

    let input = if config.allow_input {
        match input::spawn() {
            Ok(handle) => Some(handle),
            Err(error) => {
                tracing::warn!(%error, "input injection is unavailable; continuing without it");
                None
            }
        }
    } else {
        None
    };

    let state = state::AppState::new(&config, Arc::clone(&geometry));
    let pipeline = media::PipelineHandle::build(&config, geometry, input)?;
    state.set_pipeline(pipeline);

    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;

    let result = runtime.block_on(server::run(config, state.clone()));
    state.stop();
    result
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,osib_agent=debug"));

    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer().with_target(true))
        .try_init();
}
