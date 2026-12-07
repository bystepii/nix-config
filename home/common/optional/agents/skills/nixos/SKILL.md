---
name: NixOS project flakes
description: Use when creating, changing, or verifying a Nix flake, devShell, package, or NixOS/Home Manager configuration.
---

# NixOS project flakes

- Every project has a `flake.nix` with `devShells.default`, `packages.default`,
  `checks`, and `formatter`.
- Enter it with `nix develop -c <command>` or direnv (`.envrc` with `use flake`).
- Pin `nixpkgs` and commit `flake.lock` with the flake.
- Never install project tools globally. Add them to the devShell.
- Verify with `nix flake check` for evaluation and checks, and `nix build` for
  packages.
- Format Nix files with the flake formatter; format only touched files.
- For Home Manager, prefer declarative `programs.*` options over imperative
  dotfile edits.
