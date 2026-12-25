//! Command line, startup and shutdown.

use std::env;
use std::ffi::{OsStr, OsString};
use std::future::{IntoFuture, pending};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::oneshot;
use tokio::time::{interval, sleep};
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;
use tuwwelface::config::Config;
use tuwwelface::measure::Measurements;
use tuwwelface::web::{self, App};

const USAGE: &str = "usage: tuwwelface --config FILE [--devtest FILE]

options:
  --config FILE   configuration file (required)
  --devtest FILE  offer measurements of the homeserver, added to FILE
  --version       show the version
  --help          show this text

The environment variable RUST_LOG sets the log level, by default \"info\".";

/// How often expired sessions are looked for.
const CLEANUP_INTERVAL: Duration = Duration::from_secs(60);
/// Longest time to wait, after the signal to stop, for requests and changes
/// that are still running.
const STOP_LIMIT: Duration = Duration::from_secs(30);

enum Command {
    Serve {
        config: PathBuf,
        devtest: Option<PathBuf>,
    },
    Print(String),
}

#[tokio::main]
async fn main() -> ExitCode {
    let command = match parse_args(env::args_os().skip(1)) {
        Ok(command) => command,
        Err(error) => {
            eprintln!("error: {error:#}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let (config, devtest) = match command {
        Command::Print(text) => {
            println!("{text}");
            return ExitCode::SUCCESS;
        }
        Command::Serve { config, devtest } => (config, devtest),
    };
    let (filter, unusable) = log_filter(env::var_os("RUST_LOG"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
    if let Some(reason) = unusable {
        warn!(reason, "RUST_LOG cannot be used, logging at \"info\"");
    }
    match serve(config, devtest).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            error!("{error:#}");
            ExitCode::FAILURE
        }
    }
}

/// The log level that `RUST_LOG` asks for, and if it cannot be used, why.
fn log_filter(value: Option<OsString>) -> (EnvFilter, Option<String>) {
    let parsed = match value.as_deref().map(OsStr::to_str) {
        None | Some(Some("")) => return (EnvFilter::new("info"), None),
        Some(None) => Err("it is not UTF-8".to_owned()),
        Some(Some(text)) => EnvFilter::try_new(text).map_err(|error| error.to_string()),
    };
    match parsed {
        Ok(filter) => (filter, None),
        Err(reason) => (EnvFilter::new("info"), Some(reason)),
    }
}

fn parse_args(mut args: impl Iterator<Item = OsString>) -> Result<Command> {
    let command = match args.next().as_ref().and_then(|a| a.to_str()) {
        Some("--config") => Command::Serve {
            config: args.next().context("--config needs a file name")?.into(),
            devtest: match args.next() {
                Some(option) if option == "--devtest" => {
                    Some(args.next().context("--devtest needs a file name")?.into())
                }
                Some(extra) => bail!("unexpected argument {extra:?}"),
                None => None,
            },
        },
        Some("--version") => Command::Print(format!("tuwwelface {}", web::version())),
        Some("--help") => Command::Print(USAGE.to_owned()),
        Some(other) => bail!("unknown argument {other:?}"),
        None => bail!("--config is missing"),
    };
    if let Some(extra) = args.next() {
        bail!("unexpected argument {extra:?}");
    }
    Ok(command)
}

async fn serve(path: PathBuf, devtest: Option<PathBuf>) -> Result<()> {
    let config = Config::load(&path)?;
    let listen = config.listen;
    for warning in config.warnings() {
        warn!("{warning}");
    }
    let measurements = devtest
        .map(|path| {
            Measurements::open(&path)
                .with_context(|| format!("cannot write measurements to {}", path.display()))
        })
        .transpose()?;
    if let Some(measurements) = &measurements {
        warn!(file = %measurements.path().display(), "offering measurements of the homeserver");
    }
    let app = App::with_measurements(config, measurements)?;
    let mut terminate =
        signal(SignalKind::terminate()).context("cannot handle the termination signal")?;
    let mut interrupt =
        signal(SignalKind::interrupt()).context("cannot handle the interrupt signal")?;
    let listener = TcpListener::bind(listen)
        .await
        .with_context(|| format!("cannot listen on {listen}"))?;
    let config = &app.config;
    info!(
        version = web::version(),
        %listen,
        public_url = %config.public_url,
        homeserver = %config.homeserver.url,
        timeout_seconds = config.homeserver.timeout.as_secs(),
        session_lifetime_seconds = config.session.lifetime.as_secs(),
        "started"
    );
    let cleaned = app.clone();
    tokio::spawn(async move {
        let mut ticks = interval(CLEANUP_INTERVAL);
        loop {
            ticks.tick().await;
            cleaned.end_expired_sessions().await;
        }
    });
    // Login attempts are counted per client address.
    let service = web::router(app.clone()).into_make_service_with_connect_info::<SocketAddr>();
    let (stopping, stop) = oneshot::channel();
    let server = axum::serve(listener, service).with_graceful_shutdown(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
        info!("stopping, waiting for running requests and changes");
        // The receiver lives as long as the server.
        let _ = stopping.send(());
    });
    let finished = async {
        server.into_future().await.context("server failed")?;
        app.finish_background_work().await;
        info!("stopped");
        Ok(())
    };
    let too_long = async {
        match stop.await {
            Ok(()) => sleep(STOP_LIMIT).await,
            // The server ended without a signal, which it reports itself.
            Err(_) => pending().await,
        }
    };
    tokio::select! {
        result = finished => result,
        () = too_long => {
            warn!(
                seconds = STOP_LIMIT.as_secs(),
                "stopped although requests or changes are still running"
            );
            Ok(())
        }
    }
}
