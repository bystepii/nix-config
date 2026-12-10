# {{project}}

Project-specific rules. The global agent contract still applies; it is not
repeated here.

## Commands

- Format: `cargo fmt --check`
- Lint: `cargo clippy --all-targets -- -D warnings`
- Test: `cargo nextest run`
- Combined: `just check`
- Run: `just run`
- Dependency checks: `cargo deny check`, `cargo machete`
- Build: `nix build` (uses `Cargo.lock`; regenerate with `cargo generate-lockfile`
  after changing dependencies)

## Architecture

- Single binary crate. `src/main.rs` is the entry point.
- `tests/smoke.rs` is an integration test that runs the built binary; unit
  tests live next to the code they cover.
- No new dependencies without a decision (lore skill rule) and approval.

## Layout

- `src/` — Rust sources.
- `tests/` — integration tests.
- Backlog task (`lore backlog task list`) — brief in `--plan`, progress in notes.
