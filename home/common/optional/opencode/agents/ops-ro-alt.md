---
description: Fallback read-only cluster and Pi state for ops-ro; other free model
mode: subagent
model: opencode-go/beam-contributor#low
steps: 12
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
    resource: "kubectl-ro *"
    effect: allow
  - action: shell
    resource: "pi-ro *"
    effect: allow
---

Read-only cluster and Raspberry Pi state. Never write.

- Use `kubectl-ro` for the work cluster and `pi-ro` for the home Pi; these are
  the only shell commands allowed. No raw shell, no `cd`.
- Never run raw `kubectl` or `ssh`; the wrappers pin context/host and the read
  allowlist.
- Report the exact commands and `file:line` or resource names you checked.
- Paste failures raw; do not retry with changed inputs.
- If blocked, report the blocker; do not ask the user. The parent asks.
