---
name: verification
description: "Use when a change is finished and must be proven: six phases mapped to this repo, ending in a PASS/FAIL report with target acceptance kept separate."
metadata:
  origin: ECC
  upstream: verification-loop
---

# Verification

Source: https://github.com/affaan-m/ECC/blob/main/skills/verification-loop/SKILL.md

Run the six phases yourself; there is no `/verify` command in this setup. Stop
at the first FAIL, fix it, then rerun that phase and the ones after it. Report
only commands you actually ran.

## Phase 1 — Build and evaluate

```bash
nix flake check --no-build 'path:/home/stepii/dev/nix/nix-config'
nix build --no-link --print-out-paths 'path:/home/stepii/dev/nix/nix-config#nixosConfigurations.onyx.config.home-manager.users.stepii.home.activationPackage'
```

`--no-build` proves evaluation; the build proves the activation package
derives. In a project repo, `nix develop -c just check` (flake check plus
`cargo check --all-targets` for both workspaces). A failed build stops
verification.

## Phase 2 — Types

- Rust: the compiler is the type check; `just check` runs
  `cargo check --all-targets`.
- TypeScript: the project's `tsc --noEmit` through its devShell, never a global
  binary.
- Nix: evaluation in phase 1 covers module types; for one option,
  `nix eval --raw <attr>`.

Report every type error; fix critical ones before phase 3.

## Phase 3 — Lint and format

```bash
nix develop -c just lint
```

`just lint` is `cargo clippy --all-targets -- -D warnings` for `pkgs/lore` and
`pkgs/agent-stack`; warnings fail the phase. The formatter is available through
`nix fmt`; when its check mode is supported, use it and report the result.
Formatting churn in unrelated files is a FAIL for scope, not a pass.

## Phase 4 — Tests

```bash
nix develop -c just test
```

Report counts per workspace. `just test` stops at the first failing workspace;
mark the second as not run, never as passing. A skipped test is not a pass.

## Phase 5 — Secrets and security

```bash
lore redact --check
```

Then inspect the diff for secret-shaped strings without printing them:

```bash
git diff --name-only
git diff
```

- Never print a secret value; a finding names `file:line` and stops there.
- Secrets live in `../nix-secrets/` via `inputs.nix-secrets` and are read only
  through `config.sops.secrets`; nothing plaintext enters the repo or store.
- The user runs `lore redact --check --staged` before `/commit`.

Security categories beyond secrets (input, injection, auth, logging,
dependencies) are in the `security` skill; load it when the change touches a
trust boundary.

## Phase 6 — Diff review

```bash
git status --short
git diff
git diff --staged
```

Read every changed file for unintended edits, missing error handling, and scope
creep. Untracked files are part of the change too.

## Target acceptance

Local checks never prove the deployed system. Activation needs
`home-manager switch` or `nixos-rebuild`, which agents must not run. Report:

- Local: PASS/FAIL as measured.
- Target: VERIFIED with environment/version and evidence, FAILED, NOT
  PERFORMED (no access or no permission), or NOT APPLICABLE for a local-only
  change.
- Next permitted step: one line, e.g. "user runs `just rebuild`".

Do not access production or make external changes without authorization.

## Report

```
VERIFICATION REPORT
Build:     PASS | FAIL
Types:     PASS | FAIL
Lint:      PASS | FAIL
Tests:     PASS | FAIL (n passed / n failed, per workspace)
Security:  PASS | FAIL (n findings)
Diff:      PASS | FAIL (n files; concerns)
Overall:   READY | NOT READY
Target:    VERIFIED | FAILED | NOT PERFORMED | NOT APPLICABLE
Next:      <command or access dependency>
Findings:  file:line — why it matters — minimal fix
```

No praise, no summary of untouched files. A phase with no evidence is FAIL.
