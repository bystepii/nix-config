---
description: Security review of the current diff or repo
agent: review
subagent: false
---

Review for security. Scope: $ARGUMENTS

Read the `security` skill first. Inspect the staged and unstaged diff, or the
paths named above if given. Report severity-ranked findings with `file:line`,
the impact, and the minimal fix. No fixes, no secret values. If clean, say
"no findings".
