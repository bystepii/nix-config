# {{project}}

{{description}}

## Development

The dev shell provides the Rust toolchain and the check tools. `direnv allow`
or `nix develop` first.

`Cargo.lock` is intentionally not committed. Generate it before building with
Nix or running in a fresh checkout:

```console
nix flake lock
nix develop -c cargo generate-lockfile
just check
```

```console
just run     # listens on http://127.0.0.1:8080
curl http://127.0.0.1:8080/health
nix build    # packages.default; requires Cargo.lock
```

## Layout

- `src/main.rs` — axum service with `GET /health`, `TraceLayer` tracing, and
  graceful shutdown.
- `tests/smoke.rs` — package metadata check.
- Backlog — tasks, plans, notes, and decisions; use `lore backlog`.
