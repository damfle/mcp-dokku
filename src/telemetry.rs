//! Observability: structured logs (see `main.rs`), a tracing span per tool
//! call, and an optional HTTP endpoint exposing Prometheus `/metrics` and the
//! `/healthz` / `/readyz` / `/startupz` probes.
//!
//! The endpoint is disabled unless `metrics_addr` is configured (CLI
//! `--metrics-addr`, env `DOKKU_MCP_METRICS_ADDR`, or `metrics_addr` in the
//! TOML file) — a stdio MCP server has no application port of its own, so the
//! listen address is opt-in, e.g. `127.0.0.1:8080`.

use std::net::SocketAddr;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use metrics_exporter_prometheus::{PrometheusBuilder, PrometheusHandle, PrometheusRecorder};
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// Errors from telemetry setup.
#[derive(Debug, Error)]
pub enum TelemetryError {
    /// The global metrics recorder was already installed
    #[error("metrics recorder already installed: {0}")]
    RecorderInstalled(#[from] metrics::SetRecorderError<PrometheusRecorder>),

    /// The metrics/health endpoint could not bind
    #[error("failed to bind {addr}: {source}")]
    Bind {
        /// The requested address
        addr: SocketAddr,
        /// The underlying IO error
        source: std::io::Error,
    },
}

static INIT: Once = Once::new();
static HANDLE: std::sync::OnceLock<PrometheusHandle> = std::sync::OnceLock::new();
static STARTED: AtomicBool = AtomicBool::new(false);
static SSH_OK: AtomicBool = AtomicBool::new(true);

/// Install the global Prometheus recorder and mark startup complete.
/// Idempotent.
///
/// # Errors
///
/// Returns an error if a global recorder was already installed by someone
/// else.
pub fn init() -> Result<(), TelemetryError> {
    let mut result = Ok(());
    INIT.call_once(|| {
        let recorder = PrometheusBuilder::new().build_recorder();
        let handle = recorder.handle();
        match metrics::set_global_recorder(recorder) {
            Ok(()) => {
                let _ = HANDLE.set(handle);
                STARTED.store(true, Ordering::Release);
            }
            Err(e) => result = Err(TelemetryError::RecorderInstalled(e)),
        }
    });
    result
}

/// Record one tool call: counter by tool/status and a latency histogram.
/// No-op when no recorder is installed.
pub fn record_tool_call(tool: &'static str, ok: bool, elapsed: Duration) {
    let status = if ok { "ok" } else { "error" };
    metrics::counter!("mcp_dokku_tool_calls_total", "tool" => tool, "status" => status)
        .increment(1);
    metrics::histogram!("mcp_dokku_tool_call_duration_seconds", "tool" => tool)
        .record(elapsed.as_secs_f64());
    metrics::gauge!("mcp_dokku_ssh_healthy").set(if SSH_OK.load(Ordering::Acquire) {
        1.0
    } else {
        0.0
    });
}

/// Update the SSH health flag (drives `/readyz` and the `ssh_healthy` gauge).
pub fn set_ssh_healthy(ok: bool) {
    SSH_OK.store(ok, Ordering::Release);
}

/// Whether the last Dokku SSH call succeeded (initially true).
pub fn ssh_healthy() -> bool {
    SSH_OK.load(Ordering::Acquire)
}

/// Serve `/metrics` and the health probes on `addr` until the process exits.
/// Returns the bound address (useful with port 0).
///
/// # Errors
///
/// Returns [`TelemetryError::Bind`] when the address cannot be bound.
///
/// # Examples
///
/// ```no_run
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
/// mcp_dokku::telemetry::init()?;
/// let bound = mcp_dokku::telemetry::serve("127.0.0.1:8080".parse()?).await?;
/// println!("metrics on {bound}");
/// # Ok(())
/// # }
/// ```
pub async fn serve(addr: SocketAddr) -> Result<SocketAddr, TelemetryError> {
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|source| TelemetryError::Bind { addr, source })?;
    let bound = listener
        .local_addr()
        .map_err(|source| TelemetryError::Bind { addr, source })?;
    tokio::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((socket, _)) => {
                    tokio::spawn(async move {
                        let _ = handle_connection(socket).await;
                    });
                }
                Err(err) => {
                    tracing::warn!(%err, "metrics endpoint accept failed");
                    break;
                }
            }
        }
    });
    Ok(bound)
}

/// Handle one HTTP/1.x request: route on the path of the request line.
async fn handle_connection(mut socket: TcpStream) -> std::io::Result<()> {
    let mut buf = vec![0u8; 8192];
    let n = socket.read(&mut buf).await?;
    let request = String::from_utf8_lossy(&buf[..n]);
    let path = request
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .split('?')
        .next()
        .unwrap_or("/");
    let (status, content_type, body) = match path {
        "/metrics" => (
            "200 OK",
            "text/plain; version=0.0.4",
            HANDLE
                .get()
                .map(PrometheusHandle::render)
                .unwrap_or_default(),
        ),
        // Liveness: the process is up and serving.
        "/healthz" => ("200 OK", "text/plain", "ok\n".to_string()),
        // Startup: the recorder is installed and startup completed.
        "/startupz" => {
            if STARTED.load(Ordering::Acquire) {
                ("200 OK", "text/plain", "ok\n".to_string())
            } else {
                (
                    "503 Service Unavailable",
                    "text/plain",
                    "starting\n".to_string(),
                )
            }
        }
        // Readiness: the last Dokku SSH call succeeded.
        "/readyz" => {
            if ssh_healthy() {
                ("200 OK", "text/plain", "ok\n".to_string())
            } else {
                (
                    "503 Service Unavailable",
                    "text/plain",
                    "ssh unhealthy\n".to_string(),
                )
            }
        }
        _ => ("404 Not Found", "text/plain", "not found\n".to_string()),
    };
    let response = format!(
        "HTTP/1.1 {status}\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    socket.write_all(response.as_bytes()).await?;
    socket.flush().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn get(addr: SocketAddr, path: &str) -> String {
        let mut socket = TcpStream::connect(addr).await.expect("connect");
        socket
            .write_all(format!("GET {path} HTTP/1.0\r\n\r\n").as_bytes())
            .await
            .expect("write");
        let mut buf = Vec::new();
        socket.read_to_end(&mut buf).await.expect("read");
        String::from_utf8_lossy(&buf).into_owned()
    }

    // One test for all endpoints: they share global recorder/health state.
    #[tokio::test]
    async fn serves_metrics_and_health_probes() {
        init().expect("init");
        record_tool_call("list_apps", true, Duration::from_millis(3));
        let bound = serve("127.0.0.1:0".parse().expect("addr"))
            .await
            .expect("serve");

        let metrics = get(bound, "/metrics").await;
        assert!(metrics.starts_with("HTTP/1.1 200 OK"), "{metrics}");
        assert!(metrics.contains("mcp_dokku_tool_calls_total"), "{metrics}");
        assert!(
            metrics.contains("mcp_dokku_tool_call_duration_seconds"),
            "{metrics}"
        );

        let healthz = get(bound, "/healthz").await;
        assert!(healthz.starts_with("HTTP/1.1 200 OK"));
        let startupz = get(bound, "/startupz").await;
        assert!(startupz.starts_with("HTTP/1.1 200 OK"));

        // Readiness follows real SSH state.
        set_ssh_healthy(true);
        let readyz = get(bound, "/readyz").await;
        assert!(readyz.starts_with("HTTP/1.1 200 OK"), "{readyz}");
        set_ssh_healthy(false);
        let readyz = get(bound, "/readyz").await;
        assert!(readyz.starts_with("HTTP/1.1 503"), "{readyz}");
        set_ssh_healthy(true);

        let missing = get(bound, "/nope").await;
        assert!(missing.starts_with("HTTP/1.1 404"), "{missing}");
    }
}
