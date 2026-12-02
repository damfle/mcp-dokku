//! # mcp-dokku
//!
//! An MCP (Model Context Protocol) server, written in Rust, that lets MCP
//! clients such as Cursor or Claude Desktop inspect and manage a
//! [Dokku](https://dokku.com/) PaaS host over SSH — structured tools,
//! read-only by default, with explicit guardrails so "convenient" does not
//! become unrestricted shell access.
//!
//! The server speaks MCP over stdio and shells out to the system `ssh`
//! client, so authentication uses your normal `~/.ssh/config`, agent, or
//! `DOKKU_SSH_KEY_PATH`. Dokku's forced-command SSH user receives plugin
//! invocations such as `apps:list` directly; when connecting as a regular
//! user, set `dokku_command_prefix = "sudo -n dokku"`.
//!
//! # Getting started
//!
//! ```no_run
//! use std::sync::Arc;
//!
//! use clap::Parser;
//! use mcp_dokku::config::{Cli, Config};
//! use mcp_dokku::deploy::{Deployer, SystemGit};
//! use mcp_dokku::server::DokkuServer;
//! use mcp_dokku::ssh::{DokkuRunner, SystemSsh};
//! use rmcp::ServiceExt;
//!
//! # async fn example() -> Result<(), Box<dyn std::error::Error>> {
//! let cli = Cli::parse();
//! let config = Config::load(&cli)?;
//! let runner: Arc<dyn DokkuRunner> = Arc::new(SystemSsh::new(&config));
//! let deployer: Arc<dyn Deployer> = Arc::new(SystemGit::new(&config));
//! let server = DokkuServer::new(config, runner, deployer);
//! let service = server.serve(rmcp::transport::stdio_pipes()).await?;
//! service.waiting().await?;
//! # Ok(())
//! # }
//! ```
//!
//! # Guardrails
//!
//! - Read-only by default (`dokku_mcp_mode = "read-only"`); mutating tools
//!   require `read-write` and an explicit `confirm = true` per call.
//! - App allowlist/denylist (`dokku_app_allowlist` / `dokku_app_denylist`);
//!   the denylist always wins.
//! - Secret-looking config keys are masked as `***` unless
//!   `reveal_secrets = true` is passed explicitly.
//! - There is no free-form shell tool: one Dokku command, one tool, one
//!   parser. `destroy_app` is intentionally not exposed.
//! - `deploy_app` pushes a local git clone over SSH using the server's own
//!   configured key (`dokku_git_user`); the MCP client never sees the key.

#![warn(missing_docs)]

pub mod config;
pub mod deploy;
pub mod parsers;
pub mod server;
pub mod ssh;
pub mod telemetry;
pub mod testing;
pub mod tools;
