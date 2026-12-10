# {{project}}

{{description}}

## Development

The dev shell provides the Rust toolchain and the check tools. `direnv allow`
or `nix develop` first; the first evaluation fetches `flake.lock` inputs, so run
`nix flake lock` after scaffolding.

```console
just check   # fmt + clippy + nextest
just run
nix build    # packages.default
```

## Layout

- `src/main.rs` — binary entry point.
- `tests/smoke.rs` — runs the built binary and checks its output.
- Backlog — tasks, plans, notes, and decisions; use `lore backlog`.
