# Global agent contract

## Environment

- This machine runs NixOS. Never use `sudo`, `apt`, `dnf`, `pacman`,
  `pip install`, `npm -g`, or `cargo install`.
- Every project has a flake with a `devShells.default`. Run tools through
  `nix develop -c <command>` or an active direnv shell.
- If a tool is missing, add it to the project devShell and say so. Do not
  install it globally.
- Prefer project-local files and `flake.lock`; never mutate the system.

## Tool-first

Use the native tool for the job; the shell is for running programs, not for
reading files.

- File contents: `read` (use `offset`/`limit`; not `head`, `tail`, `sed -n`).
  Search with `grep`/`glob` (prefer these); `rg` stays available for
  `--files`/`-l`. List a directory: `read` on it or `ls`.
- Do not use shell `cat`, `head`, `tail`, `grep`, `find`, or `sed -n` for file
  access. `find` never with `-exec`.
- Use the shell tool's `workdir` instead of `cd` or `git -C`; `cd` only when unavoidable.
- Scripts: create with `edit`/`write`, then run `bash scripts/<name>` or a
  `just` recipe. Do not build scripts with `cat <<'EOF'` in the shell.
- Research: `webfetch`/`websearch` or the `defuddle` skill; no shell `curl`.
- Cluster and Pi: read with `kubectl-ro`/`pi-ro`; raw `kubectl`/`ssh` only for
  writes, at the normal ask.
- Never read `.env` files, keys, or secrets.
- Search first: before writing a helper, script, or command, look for an
  existing tool, skill, or `/command` that already does it (`search`, `glob`,
  `lore resolve`). Extend it; do not duplicate it.

## Workflow

- Start from a Backlog task (`lore backlog task list`, then
  `lore backlog task view <id>`). The task holds the description, acceptance
  criteria, implementation plan, and notes. Never key work by a repo-global
  plan file.
- Understand the current state, then plan before editing. The planning agent is
  read-only and must not modify code.
- Work in small steps. Keep changes to one concern. Commit only through
  `/commit`; never push. Other agents must not stage or commit.
- `/learn` captures one durable lesson into a note or skill; it never commits.
- Run the narrowest useful check after each step: formatter, linter, then tests.
- Definition of done: `nix flake check`, formatter clean, linter clean, tests
  pass, and real command output pasted in the report.
- Record milestones on the task with
  `lore backlog task edit <id> --append-notes "..."`, and add the final summary
  when done.
- Never run `home-manager switch` or `nixos-rebuild` unless explicitly asked;
  evaluate or build the target instead.
- When blocked, record the blocker on the task, then ask one one-line question.
  Do not guess.
- Compact at phase boundaries: after research or planning, after debugging,
  after abandoning an approach. Never mid-implementation. Persist the plan and
  the open decision on the task before compacting.

## Coordination

- `build` and `plan` delegate to subagents and never
  `read`/`edit`/`grep`/`glob`/`shell` the repo themselves; `fix` and `plan-quick`
  work solo and never spawn subagents.
- Subagents report blockers, findings, and failures. They never ask the user:
  `question` is denied in every subagent; the parent asks.
- One agent role per session or fork. Fork only to try an alternative within the
  same role, never to switch roles. Record the session and fork IDs in the task
  notes when a fork is opened.
- A child that returns empty or failed gets one fallback to the other free model
  (`explore-alt`, `verify-alt`, `ops-ro-alt`). If that also fails, stop and ask.
- Step budgets are hard stops. Report the blocker at the budget; do not take
  over the child's work.

## Tools

- Parallel tasks use one worktree per branch:
  `wt switch --create --execute <agent> <branch>`.
- If the project has `graphify-out/graph.json`, answer architecture and
  codebase questions from `graphify query` first.
- Lore bundles live in `<repo>/lore` (hybrid; the old `.notes`/`notes` names
  still read with a warning) or the hub (external);
  `lore resolve <slug>` finds one, `lore status [--strict]` validates stubs,
  pointers, and orphans. Capture decisions and gotchas as they happen with
  `lore capture "<one line>"`.
- `lore doctor` is a read-only health report (lifecycle frontmatter, stubs,
  pointers, orphans); `lore recall` rebuilds the `INDEX.md`/`MEMORY.md`
  surfaces; `lore redact --check --staged` gates secrets before a commit.
- Obsidian vault work: load `obsidian-markdown` for note syntax, `obsidian-bases`
  for `.base` views, `json-canvas` for `.canvas`, `obsidian-cli` for vault
  operations.
- Tasks are Backlog.md files inside a bundle; use `lore backlog`.
- Start a new repo with `newproj new <template> <name>`; in an empty directory
  `newproj new <template> <name> --here` scaffolds into it. Both attempt to
  create the `lore/` bundle (a failure warns and the scaffold continues), so
  Backlog tasks and decisions are available from the first commit when `lore`
  and `backlog` are installed.
- A repo with no bundle (created by hand): run `newproj adopt`; it defaults the
  slug to the directory basename and delegates to `lore new` + `lore move`.
- Decisions are Backlog decision records only:
  `lore backlog decision create "<title>" --context … --decision … --consequences …`.

## Boundaries

- Never touch secrets, `.env` files, or `*.key` files.
- A new dependency requires a decision (see the decision rule in the lore
  skill) and an explicit question before installation.
- Do not invent architecture, abstractions, protocols, or file layouts.
- If a task is underspecified, stop and ask instead of filling the gaps.
- Permissions are enforced. A denied command is a hard stop, not a prompt to
  find a workaround. Do not bypass it with `nix develop -c`, `sh -c`, `env`,
  `cargo run`, or another wrapper.

## Communication

- Be short. Cite `file:line`. No filler, no praise, no restating the prompt.
- Finish with: what changed, how it was verified, and what is next.
- Stack-specific rules live in skills. Load the relevant skill first.
