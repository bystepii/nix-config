# {{project}}

Project-specific rules. The global agent contract still applies; it is not
repeated here.

## Commands

- Format: `cargo fmt --check`
- Lint: `cargo clippy --all-targets -- -D warnings`
- Test: `cargo nextest run`
- Combined: `just check`
- Run: `just run` (`GET http://127.0.0.1:8080/health`)
- Dependency checks: `cargo deny check`, `cargo machete`
- Build: `nix develop -c cargo generate-lockfile` once, then `nix build`

## Architecture

- One axum service, one binary. `main` builds the router, binds
  `127.0.0.1:8080`, and serves with graceful shutdown.
- `GET /health` returns `{"status":"ok"}`.
- `TraceLayer` handles request tracing; `tracing_subscriber` is configured from
  `RUST_LOG` with an `info` default.
- `Cargo.lock` is not committed. Nix builds need it, so generate it first.
- No new dependencies without a decision (lore skill rule) and approval.

## Layout

- `src/` — Rust sources.
- `tests/` — integration tests.
- Backlog task (`lore backlog task list`) — brief in `--plan`, progress in notes.
