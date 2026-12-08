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
    forward_log_filter();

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

    let state = state::AppState::new(&config, Arc::clone(&geometry), input.clone());
    let pipeline = media::PipelineHandle::build(&config, geometry, input)?;
    state.set_pipeline(pipeline);

    // `webrtcsink` installs the global tracing subscriber itself when it starts
    // its built-in signalling server, and refuses to run if a `log` logger or a
    // global subscriber already exists. Ours must therefore be initialised only
    // after the pipeline is running; until then its subscriber handles our
    // events as well, using the filter forwarded by `forward_log_filter`.
    init_tracing();

    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;

    let result = runtime.block_on(server::run(config, state.clone()));
    state.stop();
    result
}

/// Give `webrtcsink`'s logging setup the same filter the agent would use.
///
/// The signalling server reads `WEBRTCSINK_SIGNALLING_SERVER_LOG` and installs
/// the process-wide subscriber, so forward `RUST_LOG` (or our default) to it.
fn forward_log_filter() {
    let filter = std::env::var("RUST_LOG")
        .or_else(|_| std::env::var("WEBRTCSINK_SIGNALLING_SERVER_LOG"))
        .unwrap_or_else(|_| "info,osib_agent=debug".to_string());

    if std::env::var_os("WEBRTCSINK_SIGNALLING_SERVER_LOG").is_none() {
        // Single-threaded at this point, so mutating the environment is sound.
        unsafe { std::env::set_var("WEBRTCSINK_SIGNALLING_SERVER_LOG", filter) };
    }
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,osib_agent=debug"));

    // Fails harmlessly when `webrtcsink` already installed its subscriber.
    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer().with_target(true))
        .try_init();
}
