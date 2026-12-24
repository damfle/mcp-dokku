# AGENTS.md — Rust Project Guidelines

## Project context

- Cargo workspace. If `Cargo.toml` declares `[workspace]` members, run commands from the workspace root unless targeting a crate with `-p <crate>`.
- Toolchain pinned via `rust-toolchain.toml`. Never change the pinned channel or components without an explicit request. Staying current: bumping the pin is a normal maintenance commit, done deliberately and separately.
- Edition: always the latest — currently `edition = "2024"`, declared by every crate. Migrate to newer editions when they stabilize (`cargo fix --edition`, separate commit). Never start new code on an older edition.
- MSRV declared in `Cargo.toml` (`rust-version`). All code must compile on it.
- Targets: 64-bit only — `aarch64-unknown-linux-gnu`, `x86_64-unknown-linux-gnu`, `riscv64gc-unknown-linux-gnu`. Stay cross-compilable:
  - No hardcoded pointer width, endianness, word or page size assumptions. Use `usize`/`isize` for sizes and offsets; never `4`/`8` literals.
  - `#[cfg(target_arch)]` only for genuinely arch-specific code (SIMD, atomics), always with a working fallback for every target.
  - Wire formats use explicit fixed-size types (`u32`, `u64`) with defined endianness — never serialized `usize` or `NativeEndian`.
  - CI cross-compiles all three targets; host-only code is a bug. Full tests on at least one target per architecture family, cross-compile at minimum elsewhere.

## Non-negotiable gates

Before declaring any task complete, ALL of the following pass with zero warnings:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features        # includes doctests
cargo doc --workspace --no-deps              # RUSTDOCFLAGS="-D warnings"
nix flake check                              # when flake is touched
```

Run `cargo fmt --all` (without `--check`) to fix formatting. Never weaken configuration to make code pass — fix the code instead.

## Code style

- `rustfmt` is the single source of truth. No manual reformatting, no custom `rustfmt.toml` unless the project already has one.
- Idiomatic Rust: `Option`/`Result` combinators over nested `match`, iterators over index loops when clearer.
- `unwrap()`, `expect()`, `panic!()`, `todo!()`, `unimplemented!()` forbidden in library/application code. Allowed in `#[cfg(test)]` and `benches/`, with a justification comment for `expect()`.
- No `unsafe` without no-alternative justification. Every `unsafe` block gets a `// SAFETY:` comment stating the invariant.
- Errors: concrete types via `thiserror` (libraries); `anyhow` only in binaries/tests. Never `String` as an error type in public APIs.
- No bloat, no overengineering: no speculative generality, no "just in case" abstractions, no unused config options, no pass-through wrappers. Every function, trait, and module must have a current caller — if you cannot name its user, delete it.
- No reinvented or wrapped standard types: use `Option`, `Result`, `Duration`, `PathBuf`, `HashMap`, `Cow`. A newtype (`UserId(u64)`) only when the domain distinction prevents real bugs. Custom code doing a job std or a standard crate already does is a defect.
- No premature abstraction: no single-impl traits, no generics where concrete suffices, no builders for two-field structs, no `Arc<Mutex<...>>` for flexibility. Start concrete; abstract when a second real use case exists.
- No compatibility shims, deprecated aliases, or backport methods. When an API changes, update every call site in the same atomic commit. `#[deprecated]` items are deleted, not accumulated.
- No dead code, unused imports, or unused dependencies (`cargo machete`/`udeps`). Remove unused dependencies in the same change. No `#[allow(dead_code)]` — the lint firing means the code is dead (delete it) or has a caller coming in the same PR (wire it).

## File size limit

Hard cap: every source file — code, tests, examples, benches — stays under 500 total lines.

- At ~400 lines, plan a split proactively. Split by responsibility, not mechanically; a module does one thing.
- Generated files are the only exception, confined to a marked path (e.g. `src/generated/`) with a regeneration note.

## Testing

Exhaustive, not bloated. Every public function, every error path, and every edge case (empty, boundary, invalid input) is tested.

- No compiler re-tests (asserting a struct has fields) or duplicate cases with different literals. Prefer table-driven tests over copy-pasted functions.
- `#[should_panic]` sparingly; prefer asserting `Result::Err` values.
- Unit tests in `#[cfg(test)] mod tests` (sibling `tests.rs` if the 500-line cap requires); integration tests in `tests/`.
- Property-based tests (`proptest`) where invariants matter (parsers, serializers, arithmetic), with CI-friendly iteration counts.
- Bug fix: write the failing test first, then fix the code.
- External dependencies (HTTP APIs, DBs, queues, filesystem, clocks, randomness) are always mocked in unit tests. Boundaries sit behind traits (`HttpClient`, `UserRepository`, `Clock`) with in-memory fakes. If code is untestable without a real dependency, the design is wrong — refactor first.
- Fakes behave realistically (values, errors, sequences), not just `Ok`. Hand-written fakes first; `mockall` only when hand-writing is impractical, subject to dependency rules.
- Deterministic tests: mock clocks, seed randomness, no sleeps. Intermittent failure is a bug in the test.
- Real external services only in integration tests, only when explicitly agreed, self-contained (e.g. `testcontainers`), and `#[ignore]`-gated so `cargo test` stays hermetic.

## Documentation (rustdoc)

Undocumented code is unfinished code.

- Every public item — crate, module, struct, enum, trait, function, constant, macro — has a doc comment. No exceptions, no placeholder docs, no comments that just repeat the item name.
- Conventions: short summary line (no trailing period), blank line, details. Sections as applicable: `# Errors`, `# Panics`, `# Safety`, `# Examples`. `Result`-returning functions document failure conditions; panicking functions document when.
- Every public function/type gets a runnable `# Examples` doctest unless trivially self-evident (state the reason). Doctests must compile — failing doctests are failing tests. `no_run` only for side effects; `ignore` only with justification.
- Crate-level `//!` docs explain purpose, concepts, and a getting-started example. Module-level `//!` docs explain responsibility, not a word.
- `# Safety` section mandatory on all `unsafe` items.
- Intra-doc links (`[Foo]`, `[Bar::baz]`) over plain-text references; broken links fail the gate.

## Documentation maintenance

Docs change in the same commit as the behavior they describe. When a task changes anything user-visible, update before declaring it done: rustdoc and doctests (API change), `README.md` and `.example` files (new/changed command, option, env var), README setup instructions (dependency, toolchain, edition, target, nix change), README/`CONTRIBUTING.md` (CI or release process change). README examples must compile and reflect current behavior — shrink the README rather than let it go stale. A task is not complete until README, CHANGELOG (if present), rustdoc, and `.example` files all agree with the code.

## Dependencies

Small, healthy, up-to-date tree. Dependency hell is prevented, not fixed later.

- Justify before adding: does std cover it? Is the crate actively maintained? Is it the de-facto standard? Prefer widely adopted crates over niche one-maintainer crates.
- Check transitive impact with `cargo tree -p <crate>` after adding. A convenience crate dragging 30 transitive deps is rejected.
- Resolve duplicate major versions (`cargo tree -duplicates`) before merging. Audit with `cargo audit` (or `cargo deny check advisories`) before merging if configured.
- Always latest: any task touching a dependency checks `cargo outdated`/crates.io and upgrades. Staying behind requires a written reason in the PR (breaking change, MSRV conflict).
- No `*` versions. Caret-declared (e.g. `"2.1"`); since no lockfile is committed, fresh builds resolve latest compatible versions — keep the manifest floor matching what was tested. Exact `=` pins go in `Cargo.toml`, never a committed lockfile.
- No Git dependencies except explicitly agreed patches.
- Feature hygiene: `default-features = false`, enable only what is needed; no heavy optional features ("extra", "full") unless required.
- Workspace hygiene: shared versions declared once in `[workspace.dependencies]`, referenced with `workspace = true`. No crate pins divergent versions.

## Repository state

The repository is stateless. Only source code, `Cargo.toml`, `rust-toolchain.toml`, `flake.nix`, `Containerfile` + `.containerignore`, `deploy/` manifests, `.example` templates, and docs are ever committed.

- `Cargo.lock` and `flake.lock` are ignored. Pinning happens via manifest constraints (`Cargo.toml`) and inline flake input refs — never via committed lockfiles, even to "fix" a flaky dependency.
- CI builds from fresh resolution; a green pipeline never depends on a developer's local lockfile.
- `.gitignore` covers all generated/machine-specific state, kept current as the project evolves: lockfiles, `target/`, `result`, `.direnv`, `.env`, real config files (everything except `*.example`), `*.db`, `*.log`, IDE folders (`.idea/`, `.vscode/` except shared settings), container build leftovers (`.container/`, `*.tar`, `oci-layout/`), nix/vendored artifacts (`nix-result*`, `vendor/` unless explicitly vendored). New tool or artifact → its ignore entry lands in the same commit.

## Nix

Exactly one `flake.nix` at the repository root — no `default.nix`, `shell.nix`, `overlay.nix`, or separate module files unless the single flake becomes genuinely unwieldy.

- Provides both:
  1. `devShells.<system>.default`: pinned Rust toolchain, `rust-analyzer`, `rustfmt`, `clippy`, and project tools (e.g. `cargo-nextest`, `cargo-audit`). Entering the shell means zero manual setup for fmt, clippy, test, build.
  2. `packages.<system>.default`: the project built via `buildRustPackage` (or crane as a flake input), so `nix build` produces the binary.
- Inputs pinned inline to exact GitHub refs; no lockfile expected or committed.
- Dev shell and package use the same nixpkgs revision; the flake's Rust version matches `rust-toolchain.toml` — on conflict, the toolchain file wins and the flake is wrong.
- Expose only the systems actually targeted. `nix flake check` must pass and `nix develop -c cargo build` must succeed for the task to be done.

## Configuration

Always TOML. Never YAML, JSON, or INI config files.

- Fixed precedence, highest first: (1) CLI args, (2) environment variables, (3) TOML file. An explicit arg beats env, env beats file; a missing source falls through. `--no-color` must beat `color = true` in the file.
- Consistent names across all three sources: `--database-url` / `DATABASE_URL` (optionally `MYAPP_`-prefixed) / `database_url`.
- One config library, one resolution path (e.g. `clap` derive with `env` + TOML layer, or `figment`/`config` args-first). Hand-rolled precedence merging is a bug factory.
- Real config files are never committed. Any file the app reads at runtime is `.gitignore`d the moment it is introduced.
- Ship `config.toml.example` / `.env.example` — the `.example` suffix is mandatory. It is the source of truth for the config schema: every option the code reads appears in it, with a comment on purpose and default, updated in the same commit as any option change. Placeholders are obviously fake (no real credentials, hostnames, production URLs); the example stays valid and loadable.
- Missing-config errors must point to the `.example` file ("copy config.toml.example to config.toml and fill in the values").

## Observability

Observability is OTLP-first, and HTTP endpoints exist only for long-running services. A CLI, a game, or one-shot tooling exposes no HTTP API at all.

- Every application emits OpenTelemetry via OTLP when the runtime is compatible: metrics, structured logs, traces.
- If the binary is a long-running service: the Prometheus `/metrics` endpoint and the health endpoints below are mandatory. Otherwise (CLI, tooling, batch jobs): no HTTP API is exposed — OTLP export only.
- Metrics: request/error counters, latency histograms, queue depths, plus at least one application-specific metric. Prometheus naming (`_seconds`, `_bytes`, `_total` suffixes). No cardinality bombs — never user IDs, raw paths, or unbounded values in labels.
- Logs: JSON to stdout via `tracing`, one event per line. Never `println!`/`eprintln!` for application logs. Errors are logged with fields, not interpolated strings.
- Traces: spans for every meaningful unit of work (handler, DB query, external call), OTLP export, `traceparent` propagation on outgoing calls.
- One shared telemetry setup module per workspace — one exporter config, log format, metric registry. Binaries initialize at startup and flush on SIGTERM.
- Telemetry ships with the code, not as a follow-up: new handler/task/call gets spans, logs, metrics in the same commit, with tests asserting on them. Endpoints configurable via the standard precedence; disabled unless configured, enabled in production config.

## Containers and Kubernetes

Containers are for Kubernetes services only. A CLI, a game, or tooling ships as a native binary (nix package, `cargo install`) — no Containerfile, no image.

### Containerfile and .containerignore

- One `Containerfile` (built with `podman build`) per service binary at the repository root, each paired with its `.containerignore`.
- Multi-stage depends on the context, it is not systematic: stage 1 builds with the toolchain, stage 2 copies only the static binary into a minimal base — `scratch` if fully static, else `gcr.io/distroless/cc` or `alpine`. Never ship the toolchain or build caches. A single-stage build is acceptable when it reaches the same minimal result.
- Rootless: the image runs as a non-root user (rootless containers end to end — build and runtime). `dumb-init`/`tini` or a static init so signals reach the app, which must handle SIGTERM (flush telemetry, close connections).
- `.containerignore` excludes everything not needed to compile the binary: `target/`, `.git/`, `result`, `.direnv`, docs, IDE files, real config files, secrets. No lockfile exists, so the build always resolves fresh.
- No `Dockerfile`, no docker-compose, no docker in docs or scripts; the image recipe stays a `Containerfile`. Docker tooling is acceptable inside GitHub Actions CI (better supported than podman): build the Containerfile with `docker/build-push-action`. Podman remains the local build tool.

### Health endpoints (services only)

Served on the application (or dedicated `:8080`) port, no auth:

- `/healthz` — liveness: process up, not deadlocked. Never checks dependencies.
- `/readyz` — readiness: dependencies reachable, warm-up done; failure during startup or outage so Kubernetes stops routing traffic.
- `/startupz` — startup: initialization complete; gates the other two during slow boot.

`200` when healthy, `503` when not, driven by real internal state — not hardcoded `200`s. Tested like any other handler.

### Kubernetes (Helm chart)

When a Kubernetes deployment is requested, the configuration takes the form of a Helm chart — no scattered raw manifests. One chart per service (e.g. `deploy/<service>/chart/`), with the three probes wired:

```yaml
livenessProbe:
  httpGet: { path: /healthz, port: http }
  periodSeconds: 10
  failureThreshold: 3
readinessProbe:
  httpGet: { path: /readyz, port: http }
  periodSeconds: 5
  failureThreshold: 3
startupProbe:
  httpGet: { path: /startupz, port: http }
  periodSeconds: 5
  failureThreshold: 30
```

- Resource requests/limits set. Security context: non-root, `readOnlyRootFilesystem: true`, no new privileges.
- Config from a ConfigMap (the `.example` TOML maps to it); secrets from a Secret as env vars (which override the file per precedence). `/metrics` port annotated for scraping.
- Renaming an endpoint or port requires updating the chart in the same commit.

## CI pipeline

CI (GitHub Actions unless another provider) runs on every push and PR, as a strict sequence — a failure stops the pipeline; later stages never run on broken code:

1. `fmt` — `cargo fmt --all -- --check`
2. `lint` — `cargo clippy --workspace --all-targets --all-features -- -D warnings`
3. `test` — `cargo test --workspace --all-features`
4. `build` — `cargo build --workspace --release --all-features`

- No `continue-on-error`, no skipped or optional stages. Green means all four passed. CI uses the pinned toolchain, never an ad-hoc install. Cache (`Swatinem/rust-cache`) for speed, never to mask failures. CI cross-compiles all three targets (see Project context).
- Existing steps (auto-tag, CD, cross-compile) are preserved when gates are added: extend the pipeline, never break it.
- Tagging: when all four stages pass on `main`, CI creates an annotated tag derived from the workspace `Cargo.toml` version. Idempotent — skip if the tag exists; a new tag requires a version-bump commit on `main` (bumps are their own commit, never mixed with features). Tags are immutable: never force, move, or delete a published tag. Never tags on other branches or failed pipelines.

Example skeleton (GitHub Actions):

```yaml
name: ci
on:
  push:
    branches: [main]
  pull_request:

jobs:
  ci:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: Swatinem/rust-cache@v2
      - name: fmt
        run: cargo fmt --all -- --check
      - name: lint
        run: cargo clippy --workspace --all-targets --all-features -- -D warnings
      - name: test
        run: cargo test --workspace --all-features
      - name: build
        run: cargo build --workspace --release --all-features
      - name: tag
        if: github.ref == 'refs/heads/main' && success()
        run: |
          VERSION=$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[0].version')
          if git rev-parse "v${VERSION}" >/dev/null 2>&1; then
            echo "Tag v${VERSION} already exists, skipping"
          else
            git tag -a "v${VERSION}" -m "Release v${VERSION}"
            git push origin "v${VERSION}"
          fi
```

## Commands

| Task | Command |
| --- | --- |
| Check fast | `cargo check --workspace --all-targets` |
| Format | `cargo fmt --all` |
| Lint | `cargo clippy --workspace --all-targets --all-features -- -D warnings` |
| Test | `cargo test --workspace --all-features` |
| Build | `cargo build --workspace --all-features` |
| Docs | `cargo doc --workspace --no-deps` |
| Dependency tree | `cargo tree --duplicates` |
| Unused deps | `cargo machete` (or `cargo udeps` nightly if configured) |

## PR / commit conventions

- Commit messages follow Conventional Commits v1.0.0: `<type>[optional scope][!]: <description>`, types `feat`, `fix`, `build`, `chore`, `ci`, `docs`, `style`, `refactor`, `perf`, `test`, imperative mood, short subject; details in the body and footers.
- Branching follows GitHub Flow: `main` always stays releasable, work happens on short-lived topic branches, every change lands on `main` through a pull request. No long-lived develop/release branches.
- Versioning follows SemVer: MAJOR for breaking changes, MINOR for additive functionality, PATCH for fixes. Tags `vX.Y.Z` are immutable; version bumps are their own commit.
- One logical change per commit. Dependency changes, version bumps, and refactors are separate commits.
- PR description states: what changed, why, how it was tested.
- CI is the gate: a PR is never done until CI is green; never merged with red or skipped checks.
- Tradeoffs (performance vs clarity, dependency vs hand-rolled) are stated in the PR, never decided silently. A change that would break the 500-line limit or dependency rules comes with a restructuring plan first.

## Agent behavior notes

- Checkpoints: before any non-trivial change, commit the current state (`git add -A && git commit -m "wip: checkpoint before <task>"`, or `git stash` if committing is impossible). Checkpoint before each risky step in multi-step tasks, not just at the start. This is the revert point: a wrong or CI-breaking change is reset to the checkpoint, not hand-patched. Checkpoints are disposable — squashed or dropped once the real change passes all gates; they never appear in final history. A failing step is reverted and reported, never left half-changed.
- Never push. No `git push`, PR creation, release publishing, or tag pushing — not even when the work is obviously correct. Local add/commit/checkpoint/revert is allowed; anything involving a remote is the human's job. A task ends with a clean local state — gates passing, changes committed — and a report. If CI results are needed, say so and stop; do not push to trigger CI.
- Never ship placeholders. No `todo!()`, `unimplemented!()`, stub functions returning hardcoded values, commented-out logic, TODO comments, or partial implementations. Every task ends fully working: all code paths functional, all tests passing, all calls wired end to end. If a subtask is genuinely blocked, finish everything else and state precisely what remains.
- Never weaken configuration to compile: no `#[allow(clippy::...)]`, `#![allow(dead_code)]`, removed lints, or MSRV bumps.

