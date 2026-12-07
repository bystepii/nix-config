---
name: Planning
description: Use when starting a project session, updating plan/progress files, or handing off work before compaction.
---

# Planning

- PLAN is the brief: goal, constraints, task IDs, blockers, next action.
- Tasks live in Backlog; `lore backlog task list` lists them. Link task IDs;
  do not duplicate task text in PLAN.
- PLAN front matter: `project`, `status`, `needs_decision`, `updated`; steward
  and agentctl read it.
- Read the plan and progress at the start of every session.
- Update the brief at milestones and before ending a session.
- Project decisions follow the decision rule in the lore skill.
- Write a handoff entry in `PROGRESS.md` before compaction.
- One session per task; do not interleave unrelated work.
- Coordinate, do not work: delegate recon to `explore` and design to `design`
  (strict `plan`) or inspect directly (`plan-quick`). Subagents report blockers
  and never ask (`question` denied); a child that returns empty or fails gets
  one free-model fallback, then stop and ask. One role per session/fork; step
  budgets are hard stops.

## Eval first

- Before the change, write the done signal as a check: a capability eval (does
  the new thing work) and a regression eval (did the old thing break). Prefer
  a command whose output you can paste.
- Decompose into agent-sized units: each independently verifiable, one
  dominant risk, a clear done condition. One unit per task.
- Batching is planning, not speed: batch reads and checks, keep writes
  sequenced.

## Parallel lanes

Turn the task into a dependency graph before starting work.

- Split into lanes; mark each `parallel`, `sequential`, or `gated`.
- Only parallel lanes whose write surfaces do not collide: separate files,
  worktrees (`wt switch --create`), branches, or services.
- Record it in PLAN before delegating:

  ```text
  Lane | Parallel? | Write surface | Risk | Verification
  ```

- Run independent reads and checks together; batch them.
- If a lane finds a blocker that changes the plan, pause dependent lanes and
  update the matrix.
- Merge only after the lanes' outputs are shown compatible, and end with a
  verification table (lane, check, real result). "Fast" is not done before
  correctness is proven; a skipped check is never a pass.
- Do not parallelize destructive commands, migrations, or writes to the same
  target without a gate.
