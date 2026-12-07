---
name: harness
description: "Use when defining or changing an agent's tools, permissions, observation format, or failure recovery in this OpenCode setup."
metadata:
  origin: ECC
  upstream: agent-harness-construction
---

# Harness Construction

Source: https://github.com/affaan-m/ECC/blob/main/skills/agent-harness-construction/SKILL.md

Quality is bounded by four things: action space, observation shape, recovery
contract, context budget. Design them together; prompt text cannot compensate
for a missing permission or an opaque result.

## Action space

- One tool, one job. Prefer the native tools (`read`, `grep`, `glob`, `shell`,
  `subagent`) over a catch-all wrapper.
- Stable names, narrow inputs. Arbitrary commands go through `shell`; do not
  add a second command tool with different quoting rules.
- Micro-tools for high-risk actions: activation, secrets, cluster writes,
  permission changes. Medium tools for the read/edit/search loop. Macro-tools
  only when round-trips dominate.
- Allowed inputs belong in
  `home/common/optional/opencode/settings.nix`:
  - `permissions` is ordered; the last match wins. `shell "*" = ask` is the
    default.
  - `policies` run after permissions, never prompt, and cannot be widened by
    an agent-level allow. Secret paths, `git push`, `sudo`, activation, and
    destructive git/cluster forms belong there.
  - An agent's own `permissions` may narrow or add `ask`; never rely on it to
    widen a policy.
- Delegation is a tool: `subagent` takes `agent`, `description`, `prompt`, and
  an optional `sessionID`. A child starts with fresh context, so the prompt
  must carry the task, constraints, and the report shape. `question` is denied
  in every subagent; children report blockers to the parent.

## Observation shape

A subagent final message, script result, or command summary uses four fields:

```
status:       success | warning | error
summary:      one line, what happened
next_actions: [] or concrete commands/paths
artifacts:    [file paths, ids]
```

- `status` is one of the three; no "done" without a check behind it.
- `summary` names the outcome, not the process.
- `next_actions` is empty on success and actionable on failure.
- `artifacts` are paths that exist; never "see output".
- Native tool output keeps its own shape; this contract is for the layer above
  it (subagent report, `agentctl`, written reports).

## Recovery contract

Every failure path states:

1. **Root cause hint** — the first real error line, not the wrapper.
2. **Safe retry** — one narrower command or one changed input.
3. **Stop condition** — what proves the retry failed, so the agent stops.

Repo example:

```
error:   `just test` fails in pkgs/agent-stack
hint:    read the first `error[E...]` line, not the test summary
retry:   nix develop -c cargo test --manifest-path pkgs/agent-stack/Cargo.toml <test>
stop:    the same assertion fails twice -> report file:line, do not edit blind
```

- A denied command is a stop, not a prompt to wrap it (`sh -c`, `env`,
  `nix develop -c`). Report the rule and the exact command.
- An empty or failed child gets one fallback (`explore-alt`, `verify-alt`,
  `ops-ro-alt`), then the parent stops.

## Context budget

- System prompt: `home/common/optional/agents/AGENTS.md` — invariant, short,
  harness-neutral.
- Skills load on demand from `home/common/optional/agents/skills/`; keep
  guidance there instead of inlining it in an agent prompt.
- Durable memory: `.agent/PLAN.md`, `.agent/PROGRESS.md`, `lore/`; reference
  them, do not paste them.
- Compact at phase boundaries (`settings.nix` `compaction`, 24k keep). A
  summary is a pointer, not evidence.
- A subagent prompt carries only the slice it needs; no full history dump.

## Completion check

Define the check before work starts. It is a command, not a claim: `just
check`, `just lint`, `just test`, `lore doctor`, or a specific `file:line`
assertion. Queue selection, execution, and validation stay separate so a
different agent or model can run the same check.

## Anti-patterns

- Two tools with overlapping semantics.
- A requirement that lives only in prompt text and is not enforced by a
  permission rule or a check.
- Output with no recovery hint and no artifact path.
- Delegating without the report shape, then guessing what the child did.
- Widening a policy to make one call pass.
