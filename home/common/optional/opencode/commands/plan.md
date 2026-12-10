---
description: Plan the current task without editing code
agent: plan
---

Read the Backlog task(s) (`lore backlog task view <id>`). Explore only what is
needed to resolve $ARGUMENTS.

Produce or update the brief: Goal, Constraints, Steps, Blockers, Next action.
Return it in your final message; the implementing session (or the user) records
it with `lore backlog task edit <id> --plan`, creating a task first if none
exists. Do not duplicate task text.

Do not edit code or repository files. End with the exact next action, including
the command to run.
