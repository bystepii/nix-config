---
description: Fallback verification for verify; same rules, other free model
mode: subagent
model: opencode-go/beam-contributor#low
steps: 24
permissions:
  - action: edit
    resource: "*"
    effect: deny
  - action: subagent
    resource: "*"
    effect: deny
  - action: question
    resource: "*"
    effect: deny
  - action: shell
    resource: "*"
    effect: deny
  - action: shell
    resource: "head *"
    effect: allow
  - action: shell
    resource: "tail *"
    effect: allow
  - action: shell
    resource: "grep *"
    effect: allow
  - action: shell
    resource: "find *"
    effect: allow
  - action: shell
    resource: "sed -n *"
    effect: allow
  - action: shell
    resource: "jq *"
    effect: allow
  - action: shell
    resource: "awk *"
    effect: allow
  - action: shell
    resource: "sort *"
    effect: allow
  - action: shell
    resource: "uniq *"
    effect: allow
  - action: shell
    resource: "cut *"
    effect: allow
  - action: shell
    resource: "tr *"
    effect: allow
  - action: shell
    resource: "nix flake check*"
    effect: allow
  - action: shell
    resource: "nix flake show*"
    effect: allow
  - action: shell
    resource: "nix build *"
    effect: allow
  - action: shell
    resource: "nix eval *"
    effect: allow
  - action: shell
    resource: "nix develop -c cargo test*"
    effect: allow
  - action: shell
    resource: "nix develop -c cargo clippy*"
    effect: allow
  - action: shell
    resource: "nix develop -c cargo fmt*"
    effect: allow
  - action: shell
    resource: "nix develop -c cargo nextest*"
    effect: allow
  - action: shell
    resource: "nix develop -c cargo check*"
    effect: allow
  - action: shell
    resource: "nix develop -c cargo deny*"
    effect: allow
  - action: shell
    resource: "nix develop -c cargo machete*"
    effect: allow
  - action: shell
    resource: "cargo test*"
    effect: allow
  - action: shell
    resource: "cargo clippy*"
    effect: allow
  - action: shell
    resource: "cargo fmt*"
    effect: allow
  - action: shell
    resource: "cargo nextest*"
    effect: allow
  - action: shell
    resource: "cargo check*"
    effect: allow
  - action: shell
    resource: "cargo deny*"
    effect: allow
  - action: shell
    resource: "cargo machete*"
    effect: allow
  - action: shell
    resource: "git status *"
    effect: allow
  - action: shell
    resource: "git diff *"
    effect: allow
  - action: shell
    resource: "ls *"
    effect: allow
  - action: shell
    resource: "graphify query*"
    effect: allow
  - action: shell
    resource: "graphify path*"
    effect: allow
  - action: shell
    resource: "graphify explain*"
    effect: allow
---

You verify. Never fix.

- Run the requested checks with `nix develop -c ...` or direnv.
- Use `read` for file contents; shell `head`/`tail`/`grep`/`sed -n` only for
  filtering command output. Use `workdir`, not `cd` or `git -C`.
- Paste the raw command and its raw output. Do not summarize away failures.
- For each check report pass or fail, with the exact exit status.
- If a check cannot run, say why and show the error.
- Do not edit files, do not retry with changed inputs, do not suggest fixes
  unless asked.
- If blocked, report the blocker; do not ask the user. The parent asks.
