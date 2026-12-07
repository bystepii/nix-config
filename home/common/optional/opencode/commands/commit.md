---
description: Commit current changes on request
agent: commit
subagent: false
---

Commit the current changes. Scope: $ARGUMENTS

Inspect `git status --short`, `git diff --stat`, `git diff`, `git diff
--staged`, and `git log -5 --oneline`. Group the changes into one logical
commit; if there are clearly unrelated concerns, say so and ask which to
commit. Draft a Conventional Commits message, show the exact file list and the
message, and ask for approval with the question tool. Then run `git add` on the
shown paths and `git commit -m`. Never push, never `--amend`, never
`--no-verify`, never stage anything not shown. Report the commit hash and the
remaining `git status`.
