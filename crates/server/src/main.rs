//! The `respondi` binary.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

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

    if let Command::Healthcheck { url } = &args.command {
        return healthcheck(url).await;
    }

    let path = args.config.or_else(default_config);
    let config = config::load(path.as_deref())?;
    init_tracing(&config);

    let state = AppState::from_config(&config)?;
    state.start_request_log_cleanup(config.request_log.cleanup_interval);
    state.catalog().initialize().await;
    let listener = tokio::net::TcpListener::bind(&config.server.bind).await?;
    tracing::info!(bind = %config.server.bind, "respondi listening");

    axum::serve(listener, app(state))
        .with_graceful_shutdown(shutdown())
        .await?;

    Ok(())
}

async fn healthcheck(url: &str) -> Result<(), Box<dyn std::error::Error>> {
    let response = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()?
        .get(url)
        .send()
        .await?;

    if response.status().is_success() {
        Ok(())
    } else {
        Err(format!("healthcheck returned HTTP {}", response.status()).into())
    }
}

fn default_config() -> Option<PathBuf> {
    let path = PathBuf::from("respondi.toml");
    path.exists().then_some(path)
}

fn default_healthcheck_url() -> String {
    std::env::var("RESPONDI_HEALTHCHECK_URL")
        .unwrap_or_else(|_| "http://127.0.0.1:8080/healthz".to_owned())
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

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Serve,
    Healthcheck { url: String },
}

struct Args {
    config: Option<PathBuf>,
    command: Command,
}

impl Args {
    fn parse() -> Result<Self, String> {
        Self::parse_from(std::env::args().skip(1))
    }

    fn parse_from<I>(args: I) -> Result<Self, String>
    where
        I: IntoIterator<Item = String>,
    {
        let mut args = args.into_iter().peekable();

        if args.peek().map(String::as_str) == Some("healthcheck") {
            args.next();
            let url = match args.next() {
                Some(flag) if flag == "--url" => args.next().ok_or("--url requires a value")?,
                Some(other) => return Err(format!("unknown argument: {other}")),
                None => default_healthcheck_url(),
            };
            if let Some(other) = args.next() {
                return Err(format!("unknown argument: {other}"));
            }
            return Ok(Self {
                config: None,
                command: Command::Healthcheck { url },
            });
        }

        let mut config = None;
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--config" | "-c" => {
                    config = Some(args.next().ok_or("--config requires a path")?.into());
                }
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                other => return Err(format!("unknown argument: {other}")),
            }
        }

        Ok(Self {
            config,
            command: Command::Serve,
        })
    }
}

fn print_help() {
    println!(
        "respondi {}\n\nUsage:\n  respondi [--config <path>]\n  respondi healthcheck [--url <url>]\n\nEnvironment:\n  RESPONDI_BIND           override server.bind\n  RESPONDI_API_KEY        override server.api_key\n  RESPONDI_DEFAULT_MODEL  override server.default_model\n  RESPONDI_SCRIPTS_DIR    override every upstreams.*.scripts_dir\n  RESPONDI_HEALTHCHECK_URL  override the healthcheck URL\n  RUST_LOG                override logging.level",
        env!("CARGO_PKG_VERSION")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn parses_the_default_serve_command() {
        let parsed = Args::parse_from(args(&[])).expect("args");
        assert_eq!(parsed.command, Command::Serve);
        assert!(parsed.config.is_none());
    }

    #[test]
    fn parses_a_config_path() {
        let parsed = Args::parse_from(args(&["--config", "respondi.toml"])).expect("args");
        assert_eq!(parsed.config, Some(PathBuf::from("respondi.toml")));
        assert_eq!(parsed.command, Command::Serve);
    }

    #[test]
    fn parses_the_healthcheck_command() {
        let parsed = Args::parse_from(args(&["healthcheck", "--url", "http://localhost/healthz"]))
            .expect("args");
        assert_eq!(
            parsed.command,
            Command::Healthcheck {
                url: "http://localhost/healthz".to_owned()
            }
        );
    }

    #[test]
    fn rejects_unknown_arguments() {
        assert!(Args::parse_from(args(&["--bogus"])).is_err());
        assert!(Args::parse_from(args(&["healthcheck", "--bogus"])).is_err());
    }
}
