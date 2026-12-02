//! Binary entrypoint: parse config, init logging, serve MCP over stdio.
//!
//! Logs are JSON on **stderr** (stdout carries the MCP protocol on a stdio
//! server); control the level with the standard `RUST_LOG` env var.

use std::process::ExitCode;
use std::sync::Arc;

use clap::Parser;
use rmcp::ServiceExt;
use thiserror::Error;

use mcp_dokku::config::{Cli, Config, ConfigError};
use mcp_dokku::deploy::{Deployer, SystemGit};
use mcp_dokku::server::DokkuServer;
use mcp_dokku::ssh::{DokkuRunner, SystemSsh};
use mcp_dokku::telemetry::{self, TelemetryError};

/// Fatal startup errors.
#[derive(Debug, Error)]
enum AppError {
    /// Configuration could not be loaded
    #[error(transparent)]
    Config(#[from] ConfigError),

    /// Telemetry setup failed
    #[error(transparent)]
    Telemetry(#[from] TelemetryError),

    /// The MCP service failed
    #[error("MCP server error: {0}")]
    Mcp(String),
}

/// Install the JSON tracing subscriber writing to stderr.
fn init_tracing() {
    use tracing_subscriber::EnvFilter;
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .json()
        .with_writer(std::io::stderr)
        .with_env_filter(filter)
        .init();
}

#[tokio::main]
async fn main() -> ExitCode {
    init_tracing();
    let cli = Cli::parse();
    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!(error = %err, "fatal error");
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> Result<(), AppError> {
    let config = Config::load(&cli)?;
    tracing::info!(
        host = %config.dokku_host,
        user = %config.dokku_ssh_user,
        port = config.dokku_ssh_port,
        mode = %config.dokku_mcp_mode,
        "starting mcp-dokku"
    );
    telemetry::init()?;
    if let Some(addr) = config.metrics_addr {
        let bound = telemetry::serve(addr).await?;
        tracing::info!(%bound, "serving /metrics and health probes");
    }
    let runner: Arc<dyn DokkuRunner> = Arc::new(SystemSsh::new(&config));
    let deployer: Arc<dyn Deployer> = Arc::new(SystemGit::new(&config));
    let server = DokkuServer::new(config, runner, deployer);
    let service = server
        .serve(rmcp::transport::stdio_pipes())
        .await
        .map_err(|e| AppError::Mcp(e.to_string()))?;
    let waiting = service.waiting();
    tokio::pin!(waiting);
    tokio::select! {
        result = &mut waiting => {
            match result {
                Ok(reason) => tracing::info!(?reason, "server stopped"),
                Err(err) => tracing::error!(%err, "server task failed"),
            }
        }
        _ = tokio::signal::ctrl_c() => {
            tracing::info!("SIGINT received, shutting down");
        }
        _ = sigterm() => {
            tracing::info!("SIGTERM received, shutting down");
        }
    }
    Ok(())
}

/// Completes when the process receives SIGTERM.
async fn sigterm() {
    use tokio::signal::unix::{SignalKind, signal};
    match signal(SignalKind::terminate()) {
        Ok(mut stream) => {
            stream.recv().await;
        }
        Err(_) => std::future::pending::<()>().await,
    }
}
