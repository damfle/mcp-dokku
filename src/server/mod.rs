//! MCP server wiring: the rmcp [`ServerHandler`] and the tool definitions.
//!
//! Each `#[tool]` method is a thin adapter over the functions in
//! [`crate::tools`]; tool-level failures are returned as MCP tool errors
//! (`isError: true`) so the caller sees the reason in the chat.

use std::future::Future;
use std::sync::Arc;
use std::time::Instant;

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, ErrorData};
use rmcp::{ServerHandler, tool, tool_handler, tool_router};
use serde_json::Value;
use tracing::Instrument;

use crate::config::Config;
use crate::deploy::Deployer;
use crate::ssh::DokkuRunner;
use crate::telemetry;
use crate::tools::{self, ToolError};

mod params;

pub use params::*;

/// Shared state for all MCP tools: resolved config plus the SSH runner and
/// the git deployer.
///
/// # Examples
///
/// ```
/// use std::sync::Arc;
/// use mcp_dokku::config::Mode;
/// use mcp_dokku::server::DokkuServer;
/// use mcp_dokku::testing::{StubDeployer, StubRunner, stub_config};
///
/// let server = DokkuServer::new(
///     stub_config(Mode::ReadOnly),
///     Arc::new(StubRunner::new()),
///     Arc::new(StubDeployer::new()),
/// );
/// assert_eq!(server.config().dokku_mcp_mode, Mode::ReadOnly);
/// ```
#[derive(Clone)]
pub struct DokkuServer {
    config: Arc<Config>,
    runner: Arc<dyn DokkuRunner>,
    deployer: Arc<dyn Deployer>,
}

impl DokkuServer {
    /// Create a server from a resolved config, an SSH runner, and a
    /// git deployer.
    pub fn new(config: Config, runner: Arc<dyn DokkuRunner>, deployer: Arc<dyn Deployer>) -> Self {
        DokkuServer {
            config: Arc::new(config),
            runner,
            deployer,
        }
    }

    /// The resolved configuration.
    pub fn config(&self) -> &Config {
        &self.config
    }
}

/// Run one tool under a tracing span, recording metrics and SSH health, then
/// map the outcome onto an MCP call result.
async fn run_tool<F>(tool: &'static str, fut: F) -> Result<CallToolResult, ErrorData>
where
    F: Future<Output = Result<Value, ToolError>>,
{
    let start = Instant::now();
    let result = fut
        .instrument(tracing::info_span!("mcp_dokku_tool_call", tool))
        .await;
    match &result {
        Ok(_) => telemetry::set_ssh_healthy(true),
        Err(ToolError::Ssh(_)) | Err(ToolError::Deploy(_)) => telemetry::set_ssh_healthy(false),
        Err(_) => {}
    }
    telemetry::record_tool_call(tool, result.is_ok(), start.elapsed());
    finish(result)
}

/// Map a tool result onto an MCP call result: success becomes structured
/// content, failure becomes a caller-visible tool error.
fn finish(result: Result<Value, ToolError>) -> Result<CallToolResult, ErrorData> {
    match result {
        Ok(value) => Ok(CallToolResult::structured(value)),
        Err(err) => {
            tracing::warn!(error = %err, "tool call failed");
            Ok(CallToolResult::error(vec![ContentBlock::text(
                err.to_string(),
            )]))
        }
    }
}

#[tool_router]
impl DokkuServer {
    /// List the Dokku apps on the host.
    #[tool(
        name = "list_apps",
        description = "List Dokku apps on the host (read-only). Apps blocked by DOKKU_APP_ALLOWLIST/DOKKU_APP_DENYLIST are filtered out."
    )]
    async fn list_apps(&self) -> Result<CallToolResult, ErrorData> {
        run_tool(
            "list_apps",
            tools::list_apps(&self.config, self.runner.as_ref()),
        )
        .await
    }

    /// Get the process report of an app.
    #[tool(
        name = "app_report",
        description = "Get the ps:report of a Dokku app (read-only): running state, process count, restart policy, scale capability."
    )]
    async fn app_report(
        &self,
        Parameters(AppParams { app }): Parameters<AppParams>,
    ) -> Result<CallToolResult, ErrorData> {
        run_tool(
            "app_report",
            tools::app_report(&self.config, self.runner.as_ref(), &app),
        )
        .await
    }

    /// Get the environment config vars of an app, with secrets masked.
    #[tool(
        name = "app_config",
        description = "Get the environment config vars of a Dokku app (read-only). Secret-looking keys (PASSWORD, TOKEN, DATABASE_URL, ...) are masked as *** unless reveal_secrets=true is passed explicitly."
    )]
    async fn app_config(
        &self,
        Parameters(AppConfigParams {
            app,
            reveal_secrets,
        }): Parameters<AppConfigParams>,
    ) -> Result<CallToolResult, ErrorData> {
        run_tool(
            "app_config",
            tools::app_config(&self.config, self.runner.as_ref(), &app, reveal_secrets),
        )
        .await
    }

    /// Fetch recent logs of an app.
    #[tool(
        name = "app_logs",
        description = "Fetch the most recent log lines of a Dokku app (read-only). lines defaults to 50 and is clamped to at most 500."
    )]
    async fn app_logs(
        &self,
        Parameters(AppLogsParams { app, lines }): Parameters<AppLogsParams>,
    ) -> Result<CallToolResult, ErrorData> {
        run_tool(
            "app_logs",
            tools::app_logs(&self.config, self.runner.as_ref(), &app, lines),
        )
        .await
    }

    /// Get the domain / VHOST report of an app.
    #[tool(
        name = "app_domains",
        description = "Get the domains:report of a Dokku app (read-only): app vhosts such as <app>.<global-domain>."
    )]
    async fn app_domains(
        &self,
        Parameters(AppParams { app }): Parameters<AppParams>,
    ) -> Result<CallToolResult, ErrorData> {
        run_tool(
            "app_domains",
            tools::app_domains(&self.config, self.runner.as_ref(), &app),
        )
        .await
    }

    /// Derive the public URLs of an app from its domains.
    #[tool(
        name = "app_url",
        description = "Derive the public URLs of a Dokku app from its domains report (read-only). Returns {app, urls, primary}; scheme defaults to https."
    )]
    async fn app_url(
        &self,
        Parameters(AppUrlParams { app, scheme }): Parameters<AppUrlParams>,
    ) -> Result<CallToolResult, ErrorData> {
        run_tool(
            "app_url",
            tools::app_url(&self.config, self.runner.as_ref(), &app, &scheme),
        )
        .await
    }

    /// Get the port mappings of an app.
    #[tool(
        name = "app_ports",
        description = "Get the ports:report of a Dokku app (read-only): the configured port map (e.g. http:80:5000) and the auto-detected one (e.g. http:5000:5000). If the detected host port is not 80/443, the vhost is not reachable on the standard web port — fix it with set_ports."
    )]
    async fn app_ports(
        &self,
        Parameters(AppParams { app }): Parameters<AppParams>,
    ) -> Result<CallToolResult, ErrorData> {
        run_tool(
            "app_ports",
            tools::app_ports(&self.config, self.runner.as_ref(), &app),
        )
        .await
    }

    /// List the build history of an app.
    #[tool(
        name = "app_builds",
        description = "List the builds:list of a Dokku app (read-only): one entry per build with id, status, exit code, duration, source, and log path — the first place to look when a deploy failed."
    )]
    async fn app_builds(
        &self,
        Parameters(AppParams { app }): Parameters<AppParams>,
    ) -> Result<CallToolResult, ErrorData> {
        run_tool(
            "app_builds",
            tools::app_builds(&self.config, self.runner.as_ref(), &app),
        )
        .await
    }

    /// Get the proxy report of an app.
    #[tool(
        name = "app_proxy",
        description = "Get the proxy:report of a Dokku app (read-only): proxy type (nginx), the ports it listens on, and whether it is enabled — the reachability counterpart of app_ports."
    )]
    async fn app_proxy(
        &self,
        Parameters(AppParams { app }): Parameters<AppParams>,
    ) -> Result<CallToolResult, ErrorData> {
        run_tool(
            "app_proxy",
            tools::app_proxy(&self.config, self.runner.as_ref(), &app),
        )
        .await
    }

    /// Get the network report of an app.
    #[tool(
        name = "app_network",
        description = "Get the network:report of a Dokku app (read-only): detected web listeners (container IPs/ports, e.g. 172.17.0.2:5000) and network settings."
    )]
    async fn app_network(
        &self,
        Parameters(AppParams { app }): Parameters<AppParams>,
    ) -> Result<CallToolResult, ErrorData> {
        run_tool(
            "app_network",
            tools::app_network(&self.config, self.runner.as_ref(), &app),
        )
        .await
    }

    /// Get the checks report of an app.
    #[tool(
        name = "app_checks",
        description = "Get the checks:report of a Dokku app (read-only): zero-downtime deploy settings (wait-to-retire, disabled/skipped checks)."
    )]
    async fn app_checks(
        &self,
        Parameters(AppParams { app }): Parameters<AppParams>,
    ) -> Result<CallToolResult, ErrorData> {
        run_tool(
            "app_checks",
            tools::app_checks(&self.config, self.runner.as_ref(), &app),
        )
        .await
    }

    /// Create a new Dokku app.
    #[tool(
        name = "create_app",
        description = "Create a new Dokku app (mutating). Requires DOKKU_MCP_MODE=read-write. Name: lowercase letters, digits, hyphens. The app is reachable at <name>.<global-vhost>, e.g. my-app.dokku.example.com."
    )]
    async fn create_app(
        &self,
        Parameters(CreateAppParams { name }): Parameters<CreateAppParams>,
    ) -> Result<CallToolResult, ErrorData> {
        run_tool(
            "create_app",
            tools::create_app(&self.config, self.runner.as_ref(), &name),
        )
        .await
    }

    /// Set config vars on an app.
    #[tool(
        name = "set_config",
        description = "Set one or more config vars on a Dokku app (mutating; restarts the app unless no_restart=true). Requires DOKKU_MCP_MODE=read-write and confirm=true. Values are never echoed back — only the keys."
    )]
    async fn set_config(
        &self,
        Parameters(SetConfigParams {
            app,
            pairs,
            confirm,
            no_restart,
        }): Parameters<SetConfigParams>,
    ) -> Result<CallToolResult, ErrorData> {
        run_tool(
            "set_config",
            tools::set_config(
                &self.config,
                self.runner.as_ref(),
                &app,
                &pairs,
                confirm,
                no_restart,
            ),
        )
        .await
    }

    /// Restart an app.
    #[tool(
        name = "restart_app",
        description = "Restart all processes of a Dokku app (mutating; downtime possible). Requires DOKKU_MCP_MODE=read-write and confirm=true."
    )]
    async fn restart_app(
        &self,
        Parameters(RestartAppParams { app, confirm }): Parameters<RestartAppParams>,
    ) -> Result<CallToolResult, ErrorData> {
        run_tool(
            "restart_app",
            tools::restart_app(&self.config, self.runner.as_ref(), &app, confirm),
        )
        .await
    }

    /// Scale process types of an app.
    #[tool(
        name = "scale_app",
        description = "Scale process types of a Dokku app, e.g. scale={\"web\": 2, \"worker\": 1} (mutating). Requires DOKKU_MCP_MODE=read-write and confirm=true."
    )]
    async fn scale_app(
        &self,
        Parameters(ScaleAppParams {
            app,
            scale,
            confirm,
        }): Parameters<ScaleAppParams>,
    ) -> Result<CallToolResult, ErrorData> {
        run_tool(
            "scale_app",
            tools::scale_app(&self.config, self.runner.as_ref(), &app, &scale, confirm),
        )
        .await
    }

    /// Set the port mappings of an app and rebuild the proxy config.
    #[tool(
        name = "set_ports",
        description = "Replace the port mappings of a Dokku app, e.g. mappings=[\"http:80:5000\"], and rebuild the proxy config (ports:set + proxy:build-config; mutating). Requires DOKKU_MCP_MODE=read-write and confirm=true. Use http:80:<container-port> when the app should be reachable on the standard web port."
    )]
    async fn set_ports(
        &self,
        Parameters(SetPortsParams {
            app,
            mappings,
            confirm,
        }): Parameters<SetPortsParams>,
    ) -> Result<CallToolResult, ErrorData> {
        run_tool(
            "set_ports",
            tools::set_ports(&self.config, self.runner.as_ref(), &app, &mappings, confirm),
        )
        .await
    }

    /// Deploy an app by pushing a local git clone to it.
    #[tool(
        name = "deploy_app",
        description = "Deploy a Dokku app by running `git push` from a local clone (mutating; triggers a build). repo is a path on the machine running this server; ref defaults to HEAD and is pushed to the app's git remote ssh://<dokku_git_user>@<host>:<port>/<app>. Requires DOKKU_MCP_MODE=read-write and confirm=true. Returns the deployed git_rev and the tail of the build output."
    )]
    async fn deploy_app(
        &self,
        Parameters(DeployAppParams {
            app,
            repo,
            git_ref,
            confirm,
        }): Parameters<DeployAppParams>,
    ) -> Result<CallToolResult, ErrorData> {
        run_tool(
            "deploy_app",
            tools::deploy_app(
                &self.config,
                self.runner.as_ref(),
                self.deployer.as_ref(),
                &app,
                &repo,
                &git_ref,
                confirm,
            ),
        )
        .await
    }
}

#[tool_handler(
    router = Self::tool_router(),
    name = "mcp-dokku",
    instructions = "Inspect and manage a Dokku PaaS instance over SSH. Default mode is read-only; mutating tools require DOKKU_MCP_MODE=read-write and an explicit confirm=true per call. Secrets in app_config are masked unless reveal_secrets=true. deploy_app pushes a local git clone over SSH using the server's configured key. There is no free-form shell tool by design."
)]
impl ServerHandler for DokkuServer {}
