# mcp-dokku

An MCP (Model Context Protocol) server, written in Rust, that lets MCP clients such as Cursor or Claude Desktop inspect and manage a [Dokku](https://dokku.com/) PaaS host over SSH — structured tools, read-only by default, and explicit guardrails so "convenient" does not become unrestricted shell access.

Stay in the agent chat ("is `api` running, and show the last fifty log lines") instead of SSH-and-paste.

This is a Rust port of the Python [`dokku-mcp-server`](https://github.com/nunombispo/dokku-mcp-server), built on the official [`rmcp`](https://crates.io/crates/rmcp) SDK, speaking MCP over stdio.

## Features

- **Read-only by default** (`dokku_mcp_mode = "read-only"`)
- Uses the system `ssh` client, so your agent, `~/.ssh/config`, or `DOKKU_SSH_KEY_PATH` handle auth — one `ssh` invocation per Dokku command
- Structured parsers for Dokku CLI output (prefers `--format json`, falls back to report text)
- App allowlist / denylist (denylist always wins)
- Config secrets masked as `***` unless the `app_config` call passes `reveal_secrets = true`
- Mutating tools require `read-write` mode; `set_config` / `restart_app` / `scale_app` / `set_ports` / `deploy_app` also require `confirm = true` on every call
- `deploy_app` pushes a local git clone to the app over SSH using the server's own key (`dokku_git_user`) — the MCP client never handles the key
- No free-form shell tool — one Dokku command, one tool, one parser
- `destroy_app` is intentionally **not** exposed
- All commands used are valid on Dokku 0.38 (port mappings live in the `ports` plugin; config reporting is `config <app>`, not `config:report`)

## Tools

### Read-only

| Tool | Dokku command | Notes |
|---|---|---|
| `list_apps` | `apps:list` | JSON format preferred; filtered by allow/deny lists |
| `app_report` | `ps:report <app>` | running state, process count, restart policy |
| `app_config` | `config:export <app>` | secrets masked unless `reveal_secrets=true` |
| `app_logs` | `logs <app> -n <n>` | default 50 lines, hard max 500 |
| `app_domains` | `domains:report <app>` | VHOST report |
| `app_url` | derived | public URLs from domains, `scheme` defaults to `https` |
| `app_ports` | `ports:report <app>` | configured map (`http:80:5000`) vs auto-detected (`http:5000:5000`) |
| `app_builds` | `builds:list <app>` | build history: id, status, exit code, duration, log path |
| `app_proxy` | `proxy:report <app>` | proxy type and listen ports (nginx), enabled flag |
| `app_network` | `network:report <app>` | detected web listeners (container IP:port), network settings |
| `app_checks` | `checks:report <app>` | zero-downtime deploy settings |

### Mutating (gated)

| Tool | Dokku command | Guards |
|---|---|---|
| `create_app` | `apps:create <name>` | `read-write` + name validation |
| `set_config` | `config:set [--no-restart] <app> K=V...` | `read-write` + `confirm=true` (values never echoed back) |
| `restart_app` | `ps:restart <app>` | `read-write` + `confirm=true` |
| `scale_app` | `ps:scale <app> proc=n...` | `read-write` + `confirm=true` |
| `set_ports` | `ports:set <app> ...` + `proxy:build-config <app>` | `read-write` + `confirm=true`; mappings like `http:80:5000` |
| `deploy_app` | `git push` from a local clone | `read-write` + `confirm=true`; see below |

`confirm` must be passed explicitly on the tool call — it is never inferred from chatty assent.

New apps are reachable at `<name>.<global-vhost>` — on the reference host `*.dokku.example.com`, e.g. `my-awesome-app.dokku.example.com`.

### Debugging an app

The read-only surface covers the usual "is it up / why is it broken" loop without SSH:

```
app_report  → running? how many processes? restart policy?
app_logs    → last N runtime log lines (default 50, max 500)
app_builds  → build history with exit codes and log paths (a failed deploy shows up here)
app_ports / app_proxy / app_network  → port map vs proxy listen ports vs detected container listeners
app_domains / app_url  → vhosts and derived public URLs
app_config  → env vars, secrets masked unless reveal_secrets=true
```

`deploy_app` returns the tail of the latest build output plus the deployed `git_rev`, so the last deploy's logs are one call away too.

### Ports and reachability

When Dokku auto-detects the container port it maps `http:5000:5000`, so the nginx vhost listens on 5000 instead of 80 and the app is unreachable on the standard port. Check with `app_ports`, then fix with `set_ports(app, ["http:80:5000"])` (the container port is the one your app listens on, e.g. from `EXPOSE` or `PORT`). The mapping persists in the app config across redeploys.

### Deploying an app

`deploy_app(app, repo, ref?, confirm=true)` runs `git -C <repo> push ssh://<dokku_git_user>@<host>:<port>/<app> <ref>` on the machine running this server, with `GIT_SSH_COMMAND` pointed at the configured key (`dokku_ssh_key_path`) and port. `repo` must be a local clone on that machine; `ref` defaults to `HEAD`. The result includes the deployed `git_rev` (the app's `GIT_REV`) and the tail of the build output. The push must authenticate as Dokku's forced-command user, so when the management connection uses a sudo user (`dokku_ssh_user = "debian"`), keep `dokku_git_user = "dokku"` (the default) — a sudo user cannot receive git pushes.

## Build and run

```bash
cargo build --release
./target/release/mcp-dokku --dokku-host dokku.example.com
```

Or with nix: `nix build .#default` (produces `result/bin/mcp-dokku`), or in a container: `podman build -t mcp-dokku .` (see `Containerfile`; mount your ssh key and config, e.g. `-v ~/.ssh:/home/mcp/.ssh:ro -v ./config.toml:/etc/mcp-dokku/config.toml:ro` and set `-e DOKKU_MCP_CONFIG=/etc/mcp-dokku/config.toml`, or pass `--config /etc/mcp-dokku/config.toml` as an arg).

## Configuration

Precedence (highest first): CLI args > environment variables > TOML file (`config.toml` in the working directory, or `--config <path>`). Copy `config.toml.example` to `config.toml` and fill in the values — every option below exists in all three sources with the same name.

| CLI | Env var | TOML key | Default | Description |
|---|---|---|---|---|
| `--dokku-host` | `DOKKU_HOST` | `dokku_host` | *(required)* | Dokku SSH hostname or IP |
| `--dokku-ssh-user` | `DOKKU_SSH_USER` | `dokku_ssh_user` | `dokku` | SSH user |
| `--dokku-ssh-key-path` | `DOKKU_SSH_KEY_PATH` | `dokku_ssh_key_path` | *(agent/config)* | Path to the private key (`ssh -i`) |
| `--dokku-ssh-port` | `DOKKU_SSH_PORT` | `dokku_ssh_port` | `22` | SSH port |
| `--dokku-command-prefix` | `DOKKU_COMMAND_PREFIX` | `dokku_command_prefix` | *(empty)* | Prefix for every remote invocation, e.g. `sudo -n dokku` |
| `--dokku-mcp-mode` | `DOKKU_MCP_MODE` | `dokku_mcp_mode` | `read-only` | `read-only` or `read-write` |
| `--dokku-app-allowlist` | `DOKKU_APP_ALLOWLIST` | `dokku_app_allowlist` | empty | Comma-separated apps; empty = all |
| `--dokku-app-denylist` | `DOKKU_APP_DENYLIST` | `dokku_app_denylist` | empty | Comma-separated apps always blocked |
| `--command-timeout-seconds` | `DOKKU_COMMAND_TIMEOUT_SECONDS` | `command_timeout_seconds` | `30` | Per-command SSH timeout |
| `--dokku-git-user` | `DOKKU_GIT_USER` | `dokku_git_user` | `dokku` | SSH user for `deploy_app` git pushes (must be the forced-command `dokku` user when managing via sudo) |
| `--dokku-deploy-timeout-seconds` | `DOKKU_DEPLOY_TIMEOUT_SECONDS` | `dokku_deploy_timeout_seconds` | `600` | Timeout for one `deploy_app` push (builds can take minutes) |
| `--metrics-addr` | `DOKKU_MCP_METRICS_ADDR` | `metrics_addr` | *(disabled)* | `host:port` for the Prometheus `/metrics` and `/healthz`/`/readyz`/`/startupz` probes |

Every option above exists in all three sources with the same name. The config file location itself is CLI/env-only: `--config <path>` / `DOKKU_MCP_CONFIG`; when neither is given, `config.toml` in the working directory is loaded if it exists.

### Connecting as the `dokku` forced-command user

Dokku's SSH user uses a forced command: the server sends plugin invocations such as `apps:list`, **not** `dokku apps:list`. Verify with:

```bash
ssh dokku@your-host apps:list
```

### Connecting as a regular user (e.g. `debian` on a VPS)

```bash
ssh debian@your-host 'sudo -n dokku apps:list'
```

and set `dokku_ssh_user = "debian"` plus `dokku_command_prefix = "sudo -n dokku"` (same for the CLI flags / env vars). Deploys still push as `dokku_git_user` (default `"dokku"`), because only the forced-command user can receive git pushes.

### Dokku 0.38 command names

Dokku 0.38 renamed several commands; the ones that matter here: port mappings moved to the `ports` plugin (`ports:report` / `ports:set` / `ports:add` / `ports:clear` — `proxy:ports:*` is gone), and config reporting is `dokku config <app>` (`config:report` is gone; `config:show` and `config:export` still work). This server only invokes commands that exist on 0.38: `apps:list`, `apps:create`, `ps:report`, `ps:restart`, `ps:scale`, `config:export`/`config:show`/`config:set`, `logs`, `domains:report`, `ports:report`/`ports:set`, `proxy:build-config`.

## MCP client setup

### Cursor / Claude Desktop

Add to `~/.cursor/mcp.json` (or project `.cursor/mcp.json`):

```json
{
  "mcpServers": {
    "dokku": {
      "command": "/absolute/path/to/target/release/mcp-dokku",
      "args": ["--dokku-host", "dokku.example.com", "--dokku-ssh-user", "debian", "--dokku-command-prefix", "sudo -n dokku"],
      "env": {
        "DOKKU_MCP_MODE": "read-only"
      }
    }
  }
}
```

Or via env vars only:

```json
{
  "mcpServers": {
    "dokku": {
      "command": "/absolute/path/to/target/release/mcp-dokku",
      "env": {
        "DOKKU_HOST": "dokku.example.com",
        "DOKKU_SSH_USER": "debian",
        "DOKKU_COMMAND_PREFIX": "sudo -n dokku",
        "DOKKU_SSH_KEY_PATH": "/home/you/.ssh/id_ed25519",
        "DOKKU_MCP_MODE": "read-only"
      }
    }
  }
}
```

### Example prompts

| You type | Tools |
|---|---|
| "What apps are on my Dokku host?" | `list_apps` |
| "Is `api` running, and what's its public URL?" | `app_report`, `app_url` |
| "Show the last 50 log lines for `api`." | `app_logs` |
| "Which env keys does `api` have? Don't show secrets." | `app_config` |
| "Why did the last deploy of `api` fail?" | `app_builds`, `deploy_app` output |
| "On which port is `api` exposed?" | `app_ports`, `app_proxy`, `app_network` |
| "Expose `api` on port 80 (container port 5000)." | `set_ports` |
| "Deploy `api` from `/home/me/api`." | `deploy_app` |

## Observability and lifecycle

- Logs are JSON via `tracing`, written to **stderr** (stdout carries the MCP protocol on a stdio server); set `RUST_LOG` (e.g. `RUST_LOG=debug`) to control the level. Every tool call runs under a `mcp_dokku_tool_call` span, so `trace_id`/`span_id` appear in the logs.
- Metrics use the `metrics` + `metrics-exporter-prometheus` stack: `mcp_dokku_tool_calls_total{tool,status}`, `mcp_dokku_tool_call_duration_seconds{tool}`, and `mcp_dokku_ssh_healthy`. They are exposed in Prometheus text format on `/metrics` of the optional `metrics_addr` endpoint (disabled unless configured), alongside the health probes: `/healthz` (process up), `/startupz` (startup complete), `/readyz` (last Dokku SSH call succeeded — 503 otherwise). Labels are bounded (tool name + status only), no user IDs or paths.
- The server handles SIGINT/SIGTERM for a clean shutdown. OTLP trace export is not wired up: a stdio server has no persistent collector endpoint by default, and the spans are already in the JSON logs. There is no `deploy/` Kubernetes manifest for the same reason — an MCP stdio server is launched by the MCP client (which may itself run in a container via the `Containerfile`), it is not a network service.

## Security notes

- Prefer `read-only` for day-to-day LLM access.
- Use allowlists on shared hosts; the denylist always wins.
- Prefer an SSH agent or default `IdentityFile` over embedding private key paths when you can.
- Treat `reveal_secrets=true` and `read-write` mode as elevated privileges.
- There is no open-ended shell tool; that is intentional.

## Development

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features     # unit + doctests + in-process MCP tests
cargo doc --workspace --no-deps
```

With nix, `nix develop` drops you into a shell with the pinned toolchain plus `rustfmt`, `clippy`, `rust-analyzer`, `cargo-nextest`, and `cargo-audit` — no manual setup.

CI (`.github/workflows/ci.yml`, GitHub Actions) runs on **amd64 only** (`ubuntu-latest`, no cross-compile targets) as a strict sequence: `fmt` → `lint` → `test`. No release build or tagging yet — those land when the project is ready to ship.

Layout: `src/` — `main.rs` (entrypoint), `config/` (CLI/env/TOML + resolved `Config`), `ssh.rs` (runner trait + system ssh), `deploy.rs` (git-push deploys), `parsers.rs` (Dokku output parsing), `tools/` (one function per tool), `server/` (rmcp wiring + tool params). `tests/` runs a real rmcp client against the server over an in-memory stream with fake SSH/deploy layers, so `cargo test` stays hermetic — no Dokku host needed.

## License

MIT
