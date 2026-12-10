# {{project}}

{{description}}

## Development

`direnv allow` or `nix develop` enters the dev shell. The first evaluation
fetches the `flake.lock` inputs, so run `nix flake lock` after scaffolding.

```console
nix flake check
nix fmt
```

## Layout

- `flake.nix` — dev shell and formatter. No package output yet.
- Backlog — tasks, plans, notes, and decisions; use `lore backlog`.
