//! The `respondi` binary.

use std::path::PathBuf;
use std::process::ExitCode;

use respondi_server::AppState;
use respondi_server::app;
use respondi_server::config::{self, Config};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("respondi: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse()?;
    let path = args.config.or_else(default_config);
    let config = config::load(path.as_deref())?;
    init_tracing(&config);

    let state = AppState::from_config(&config)?;
    let listener = tokio::net::TcpListener::bind(&config.server.bind).await?;
    tracing::info!(bind = %config.server.bind, "respondi listening");

    axum::serve(listener, app(state))
        .with_graceful_shutdown(shutdown())
        .await?;

    Ok(())
}

fn default_config() -> Option<PathBuf> {
    let path = PathBuf::from("respondi.toml");
    path.exists().then_some(path)
}

fn init_tracing(config: &Config) {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(&config.logging.level));

    if config.logging.format == "json" {
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .json()
            .init();
    } else {
        tracing_subscriber::fmt().with_env_filter(filter).init();
    }
}

async fn shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};

        let mut terminate = signal(SignalKind::terminate()).expect("install the SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }

    tracing::info!("shutting down");
}

struct Args {
    config: Option<PathBuf>,
}

impl Args {
    fn parse() -> Result<Self, String> {
        let mut config = None;
        let mut args = std::env::args().skip(1);

        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--config" | "-c" => {
                    config = Some(args.next().ok_or("--config requires a path")?.into());
                }
                "--help" | "-h" => {
                    println!(
                        "respondi {}\n\nUsage: respondi [--config <path>]\n\nEnvironment:\n  RESPONDI_BIND  override server.bind\n  RUST_LOG       override logging.level",
                        env!("CARGO_PKG_VERSION")
                    );
                    std::process::exit(0);
                }
                other => return Err(format!("unknown argument: {other}")),
            }
        }

        Ok(Self { config })
    }
}
