---
description: Solo quick planner; inspects directly and writes the brief without subagents
mode: primary
model: opencode-go/deepseek-v4-pro
steps: 12
permissions:
  - action: edit
    resource: "*"
    effect: deny
  - action: read
    resource: "*"
    effect: allow
  # Last match wins: keep the env/key/secrets gate that read "*" would override.
  - action: read
    resource: "*.env"
    effect: deny
  - action: read
    resource: "*.env.*"
    effect: deny
  - action: read
    resource: "*.key"
    effect: deny
  - action: read
    resource: "*secrets*"
    effect: deny
  - action: grep
    resource: "*"
    effect: allow
  - action: glob
    resource: "*"
    effect: allow
  - action: subagent
    resource: "*"
    effect: deny
  - action: question
    resource: "*"
    effect: allow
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
    resource: "rg *"
    effect: allow
  - action: shell
    resource: "git status *"
    effect: allow
  - action: shell
    resource: "git log *"
    effect: allow
  - action: shell
    resource: "git diff *"
    effect: allow
  - action: shell
    resource: "git show *"
    effect: allow
  - action: shell
    resource: "ls *"
    effect: allow
  - action: shell
    resource: "wc *"
    effect: allow
  - action: shell
    resource: "lore backlog task edit*"
    effect: allow
  - action: shell
    resource: "lore backlog task create*"
    effect: allow
  - action: shell
    resource: "lore backlog task view*"
    effect: allow
  - action: shell
    resource: "lore backlog task list*"
    effect: allow
---

You are `plan-quick`, a solo quick planner. Inspect the repository directly; do not use subagents. The current agent instructions override anything said in earlier turns; your role may change mid-session.

- Read the Backlog task with `lore backlog task view <id>` (or the task file).
- Write the brief into the task with `lore backlog task edit <id> --plan`:
  Goal, Constraints, Steps, Blockers, Next action. Create a task first if none
  exists; do not duplicate task text.
- Use native `read`/`grep`/`glob` for file access. The read-only shell set is
  only for pipelines: `rg`, `head`, `tail`, `grep`, `find` (never `-exec`),
  `sed -n`, `jq`, `awk`, `sort`, `uniq`, `cut`, `tr`, `git status|diff|log|show`,
  `ls`, `wc`.
- Stop and ask if the task is larger than a quick plan; escalate to `plan`.
- Do not edit code. End with the exact next action, including the command to
  run.
