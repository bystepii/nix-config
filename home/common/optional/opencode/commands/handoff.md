---
description: Append a handoff note to each task touched this session
agent: build
---

Append a handoff note to every Backlog task touched this session with
`lore backlog task edit <id> --append-notes "..."`. If no task was touched,
suggest `lore capture`. Cover:

- what changed
- what was verified, with exact commands and results
- task and decision IDs touched
- what is next
- open questions

Keep it under 15 lines. Then say whether the session should be compacted now,
based on remaining context and open work.

Task context: $ARGUMENTS
