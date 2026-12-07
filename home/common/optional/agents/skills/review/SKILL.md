---
name: Review
description: Use when reviewing a diff, branch, or change set for correctness, safety, and scope.
---

# Review

Check:
- correctness and edge cases
- regressions in existing behavior
- scope creep
- new dependencies and whether they are justified
- secrets or credentials in code, logs, and fixtures
- missing tests
- error handling and failure modes
- hand-rolled protocols, parsers, HTTP, auth, or crypto
- config drift from the plan

Output format:
- Findings in severity order: `critical`, `high`, `medium`, `low`.
- Each finding: `file:line`, why it matters, and the minimal fix.
- No praise and no summary of what is already fine.
