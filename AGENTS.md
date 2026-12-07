# nix-config

## What this is

NixOS + Home Manager configuration. Flake at the repository root.

## Layout

- `hosts/nixos/<host>/` — host entry points and `host-spec.nix`
- `modules/home/` — reusable, option-gated Home Manager modules. Every module declares `options` and gates config behind `mkIf cfg.enable`.
- `home/common/optional/` — personal config imported per host from `home/stepii/<host>.nix`
- `home/stepii/common/` — per-user config, scanned automatically
- `pkgs/<name>/default.nix` — custom packages, auto-exposed as `pkgs.<name>`
- `overlays/default.nix` — overlay additions. Not needed for `pkgs/<name>`.
- `../nix-secrets/` — sops secrets. Never print values, never copy them into the repo or the Nix store.

## Commands

- `nix fmt` — format Nix files
- `nix flake check --no-build` — evaluation checks without building
- `nix build --no-link --print-out-paths .#nixosConfigurations.onyx.config.home-manager.users.stepii.home.activationPackage` — build the Home Manager activation package
- `nix eval --no-write-lock-file .#nixosConfigurations.onyx.config.home-manager.users.stepii.programs.opencode.enable`

## Rules

- Never run `nixos-rebuild switch` or `home-manager switch` unless explicitly asked.
- Never `git add`, `git commit`, `git push`, or rewrite history unless explicitly asked.
- Do not touch `hosts/nixos/onyx/network.nix`; it contains uncommitted user work.
- New personal config goes in `home/common/optional/<name>/` and is imported from `home/stepii/onyx.nix`.
- New reusable module goes in `modules/home/<name>.nix` with `options` and `mkIf cfg.enable`.
- Secrets are sops-only, sourced from `inputs.nix-secrets`.
- When in doubt, ask before changing host networking, boot, or secrets.

## Definition of done

- `nix fmt` clean for touched files
- targeted `nix eval` or `nix build` succeeds
- report exact commands and output
