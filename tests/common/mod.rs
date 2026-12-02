//! Shared helpers for the end-to-end MCP protocol tests: spawn a server
//! over an in-memory duplex stream with fake SSH/deploy layers, and call
//! its tools through a real rmcp client.

// Each integration test binary compiles this module separately, so helpers
// used by only one of them would otherwise warn as dead code.
#![allow(dead_code)]

use std::sync::Arc;

use mcp_dokku::config::Config;
use mcp_dokku::server::DokkuServer;
use mcp_dokku::testing::{StubDeployer, StubRunner};
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::{RoleClient, ServiceExt};
use serde_json::Value;

/// Spawn server + client over a duplex stream with a fresh stub deployer;
/// returns the client, the runner (to assert on recorded SSH calls), and
/// the server task handle.
pub async fn spawn_pair(
    config: Config,
    runner: Arc<StubRunner>,
) -> (
    rmcp::service::RunningService<RoleClient, ()>,
    Arc<StubRunner>,
    tokio::task::JoinHandle<()>,
) {
    let (client, runner, _deployer, handle) =
        spawn_pair_full(config, runner, Arc::new(StubDeployer::new())).await;
    (client, runner, handle)
}

/// Like [`spawn_pair`], but also takes the stub deployer (to assert on
/// recorded git pushes) and returns it.
pub async fn spawn_pair_full(
    config: Config,
    runner: Arc<StubRunner>,
    deployer: Arc<StubDeployer>,
) -> (
    rmcp::service::RunningService<RoleClient, ()>,
    Arc<StubRunner>,
    Arc<StubDeployer>,
    tokio::task::JoinHandle<()>,
) {
    let server = DokkuServer::new(config, runner.clone(), deployer.clone());
    let (client_io, server_io) = tokio::io::duplex(64 * 1024);
    // The server's `serve` waits for the client handshake, so it must run
    // concurrently with the client's `serve`.
    let handle = tokio::spawn(async move {
        let service = server.serve(server_io).await.expect("server should start");
        let _ = service.waiting().await;
    });
    let client = ().serve(client_io).await.expect("client should start");
    (client, runner, deployer, handle)
}

/// Call one tool by name with JSON arguments.
pub async fn call_tool(
    client: &rmcp::service::RunningService<RoleClient, ()>,
    name: &str,
    arguments: Value,
) -> CallToolResult {
    let params = match arguments.as_object().cloned() {
        Some(args) => CallToolRequestParams::new(name.to_string()).with_arguments(args),
        None => CallToolRequestParams::new(name.to_string()),
    };
    client
        .call_tool(params)
        .await
        .expect("call_tool should not be a protocol error")
}

/// The first text block of a tool result.
pub fn text_of(result: &CallToolResult) -> String {
    result
        .content
        .first()
        .and_then(|block| block.as_text())
        .map(|text| text.text.clone())
        .unwrap_or_default()
}

/// The tool's JSON payload. Older negotiated protocol versions strip
/// `structuredContent` on the wire, but the text content always carries the
/// same JSON.
pub fn payload(result: &CallToolResult) -> Value {
    serde_json::from_str(&text_of(result)).expect("tool result text should be JSON")
}
