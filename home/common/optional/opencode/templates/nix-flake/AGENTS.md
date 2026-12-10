# {{project}}

Project-specific rules. The global agent contract still applies; it is not
repeated here.

## Commands

- Format: `nix fmt`
- Check: `nix flake check`
- Shell: `nix develop`

## Architecture

- One flake at the root. `devShells.default` carries the tools; the formatter is
  `nixfmt-rfc-style`.
- No package output. Add `packages.default` only when there is something to
  build.
- Keep `flake.lock` committed.
- No new inputs or dependencies without a decision (lore skill rule) and
  approval.

## Layout

- `flake.nix` — inputs, dev shell, formatter.
- Backlog task (`lore backlog task list`) — brief in `--plan`, progress in notes.
