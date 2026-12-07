---
name: lore
description: Use for project note bundles (lore), the shared multi-host lore hub, hybrid or external bundle ownership, hub stubs (hosts/url/POINTER), host availability, `lore clone`, typed notes with `lore note`, capturing one-liners with `lore capture`, the read-only `lore doctor` health report, the `lore recall` INDEX/MEMORY surfaces, the `lore redact` secret gate, and Backlog.md tasks inside a bundle.
---

# Lore

A **bundle** is a directory with `backlog/config.yml` (a Backlog.md project).
It lives in one of two places, recorded as `mode` in the hub stub:

- `hybrid`: `<repo>/lore` — the code repo owns the notes. The old `.notes`
  (and bare `notes`) directory name is deprecated: still readable, with a
  warning; new bundles are `lore`.
- `external`: `$LORE_ROOT/projects/<slug>` — the hub owns the notes.

`LORE_ROOT` defaults to `~/lore` (the hub moved from `~/notes`). One hub is
shared across the user's NixOS hosts, so a project may exist on only some of
them. The hub keeps a stub at `projects/<slug>.md` with `slug`, `mode`, `path`,
optional `repo`, `scope` (a label, not a permission), `hosts`, and optional
`url`:

- `hosts: []` (absent) — legacy/local: the bundle must exist on this host.
- `hosts: ["*"]` — every host.
- `hosts: [onyx, jade]` — only those hosts.

The current host is `LORE_HOSTNAME`, else `/etc/hostname`, else `HOSTNAME`.
`url` is the repo's origin remote, recorded so another host can clone it; it is
private and must never carry credentials (userinfo is stripped on write).
The hub is private too; `lore redact` scans notes for secret-like values. The
stub is the stable address, so a bundle can move without changing the slug.

When the bundle is external but a repo is known, the repo gets
`<repo>/lore/POINTER` with `mode: external`, `slug`, and `path`. The repo
directory therefore always exists and `lore/` always says where the real
bundle is. `lore status` validates stubs, pointer contents, and orphan bundle
directories. A corrupt stub or pointer is a failure, and so is a bundle that
should exist on this host but is missing. A stub whose `hosts` exclude this
host is reported as info (`unavailable`), never a failure, and its missing path
is not checked here. An orphan is a warning unless `--strict` is passed, which
makes warnings fail too.

## Commands

- `lore resolve <slug>` — print the bundle path (must be a real bundle). It
  works only where the bundle exists; a bundle kept on another host fails with
  `not available on this host (hosts: …, url: …)`.
- `lore status [--strict]` — validate stubs, pointers, availability, and
  orphans. Remote-missing is `info`/unavailable; local-missing is a failure.
  `--strict` makes warnings fail too.
- `lore doctor [--slug <slug>] [--stale-days <N>] [--strict] [--json]` — a
  read-only health report over `<bundle>/notes/**.md`: stale notes
  (`last_reviewed`, else `date`, older than 180 days by default), superseded
  notes still linked from an active one, dangling relative links, active notes
  with no inbound link (info), and notes over 64 KiB. Scope is `--slug`, else
  the cwd bundle, else the hub. `--strict` exits 1 on a warning; `--json`
  prints `{"findings":[...],"summary":{...}}`.
- `lore recall [--slug <slug>] [--memory] [--top-k <N>]` — write
  `<bundle>/INDEX.md`, grouped by `wing` then `room` (fallbacks `(no wing)` /
  `(no room)`), newest note first within a room. Archived notes are excluded;
  superseded and stale-suspect keep a badge. `--memory` also writes
  `<bundle>/MEMORY.md`: a bounded roster of the 20 most recent notes
  (`--top-k`, requires `--memory`), superseded last. Scope is `--slug`, else
  the cwd bundle, else the hub. Both files are generated; edit the notes, and
  rerun recall. Nothing refreshes them automatically.
- `lore move <slug> --to hub|repo [--repo <dir>] [--host <h>]… [--all-hosts]
  [--dry-run]` — copy the bundle, then delete the source, and rewrite the stub.
  It never runs git; it prints the `git -C <dir> add -A` and commit commands.
  Task ids and file contents are preserved. `--to hub` defaults `hosts` to
  `["*"]`; `--to repo` defaults to the current host. `--host` is repeatable;
  `--all-hosts` is the same as `--host '*'` and wins. The URL is auto-detected
  from `origin` when absent.
- `lore clone <slug> [--to <dir>] [--all] [--no-host] [--dry-run]` — clone a
  project's code repo from its stub `url` with `git clone`. Target order:
  the stub's recorded `repo`, else `--to`, else `~/dev/<repo name from url>`.
  The current host is added to the stub's `hosts` unless `--no-host` (or the
  stub already has `*`). `--all` clones every stub with a URL and continues
  past failures; `--to` conflicts with `--all`. It skips a bundle already
  present and never overwrites an existing directory. Cloning is always
  explicit; nothing clones automatically.
- `lore list`, `lore index`, `lore board` — overview, `PROJECTS.md`, and the
  current project's Backlog.md board; from the hub or outside a bundle it
  renders every registered project's board. `lore list` shows `AVAIL`
  (`yes`/`remote`/`NO`), `HOSTS`, and `URL`; `lore index` writes
  `<hub>/PROJECTS.md` with `Hosts` and `URL` columns. `lore board` skips a
  bundle kept on another host and prints why.
- `lore note [title] [--slug <slug>] [--type note|gotcha|how-to|decision|spec]
  [--print]` — create a dated note in the bundle's `notes/`; without a title it
  makes a timestamped note. It picks the same bundle as `capture`: `--slug`,
  else the bundle containing the working directory, else the hub.
- `lore capture [text] [--slug <slug>] [--hub]` — append one line to an inbox.
- `lore redact [--check] [--staged] [--allowlist <path>]` — scan
  `<bundle>/notes/**.md` for secret-like values, one line at a time (the same
  heuristic as `capture`). `--staged` reads the git index blobs instead; it
  needs a git repository and only runs read-only git commands. `--check` exits 1
  when anything is found. Findings print `<path>:<line>: secret-like value`
  without the value. False positives go in `<bundle>/redact-allowlist.txt`
  (or `--allowlist`): one literal substring per line, blank lines and `#`
  comments ignored. No hook is installed and nothing is masked.

  Pre-commit hook (merge into an existing hook; do not overwrite):
  ```sh
  lore redact --check --staged
  ```
  The CLI only prints this snippet; it never installs or overwrites hooks.
- `lore backlog <args…>` — run Backlog in the resolved bundle (or the hub).
- `lore init`, `lore new`, `lore link`, `lore unlink` — set up the hub and
  register projects. `new` refuses an existing bundle directory; `link` refuses
  an existing stub and a hybrid bundle not named `lore` (the deprecated
  `.notes`/`notes` names are still accepted); `--force` replaces a
  stub and keeps its existing `scope` unless `--scope` is given. Both take
  `--host <h>` (repeatable), `--all-hosts`, and `--url <url>`: `link` defaults
  `hosts` to the current host, `new` defaults the hub to `["*"]`, and a relink
  adds `--host` to the stub's existing hosts instead of dropping them. The URL
  is auto-detected from the repo's `origin` for `link` (and `move`) when
  `--url` is absent. For an existing repo run `newproj adopt`, which chains
  `new` + `move`.

Always address a bundle through its slug or stub. Do not infer a path from the
repo, and do not create or remove `POINTER` by hand.

Before non-trivial work in a repo, read the bundle's `INDEX.md` when it exists:
it is the map of the notes, grouped by wing and room with each note's type and
status. `MEMORY.md`, when present, is only the bounded roster of the most
recent notes. Both are generated by `lore recall` and never refreshed by
`note` or `capture`, so rerun recall after adding notes. Neither file replaces
reading the note itself.

## Notes and the inbox

`lore note` writes `<bundle>/notes/<YYYY-MM-DD>-<slugified-title>.md` with
frontmatter (`title`, `type`, `date`, `slug`) and a body template. A second
note with the same title gets `-2`, `-3`, …. Without a title it writes
`<bundle>/notes/<YYYY-MM-DD-HHMM>.md` with `title: Note <YYYY-MM-DD HH:MM>`,
`slug: <YYYY-MM-DD-HHMM>`, and heading `# Note <YYYY-MM-DD HH:MM>`. Dates and
times in a note are local, so the file keeps the day the author saw; capture
lines stay UTC. It opens `$EDITOR` (fallback `$VISUAL`) only when stdin and
stdout are both a terminal; otherwise it writes the file and prints the path,
so an agent never blocks in an editor. `--print` renders the note to stdout and
writes nothing.

| Type | Use it for |
|---|---|
| `note` | a plain observation: context, a link, something learned |
| `gotcha` | a trap you hit and its fix (`Symptom`, `Cause`, `Fix`) |
| `how-to` | a repeatable procedure (`Steps`, `Notes`) |
| `decision` | a choice with its context and consequences (`Context`, `Decision`, `Consequences`) |
| `spec` | requirements and design before building (`Requirements`, `Design`, `Open questions`) |

That table is the whole set of note types. A task belongs in Backlog.md, a
plan in `.agent/PLAN.md`, active work on the board, and durable documentation
in the repo's own docs; none of those are note types.

Template:

```markdown
---
title: <title>
type: <type>
date: <YYYY-MM-DD>
slug: <slugified-title>
---

# <title>
# gotcha uses "# Gotcha: <title>"; decision uses "# Decision: <title>"
```

Lifecycle frontmatter is optional; `lore doctor` and `lore recall` read these
fields and `lore note` never writes them:

```yaml
status: active            # active | stale-suspect | superseded | archived
last_reviewed: 2026-12-01 # YYYY-MM-DD
provenance: imported
sources: [https://example.test]
wing: home
room: office
tags: [nix]
```

`lore capture` appends `- <RFC3339 UTC> <text>` to `inbox.md` and prints
`captured -> <inbox path>`. Target order: `--hub` (hub inbox), else `--slug`
(`<bundle>/inbox.md`), else the nearest ancestor of the working directory that
is a bundle (`<dir>/backlog/config.yml`), owns one
(`<dir>/lore/backlog/config.yml`), or points at one through
`<dir>/lore/POINTER` (the deprecated `.notes` equivalents still resolve, with a
warning); with no such ancestor it falls back to the hub inbox. A
pointer is trusted only when it is `mode: external`, carries a valid slug, and
its `path` is exactly `<hub>/projects/<slug>`; any other pointer, and a missing
hub (`run lore init`), is an error naming the file. A symlinked bundle root is
refused rather than followed. Text comes from the argument, else piped stdin;
newlines fold to one line and spacing is preserved. Text that looks like a
secret is refused unless `--force` is passed.

The zsh aliases split the two entry points: `c` is `lore capture --` for a
one-liner, and `n` is `lore note`, which opens the full note in `$EDITOR`.
Use `c` for a thought that fits one line; use `n` when it needs structure or a
type. Triage the inbox weekly into notes, tasks, or decisions, and delete what
does not survive.

Links between notes are relative Markdown links, never `[[wikilinks]]`, even
inside an Obsidian vault. For a bundle in `lore/`, the vault root is the repo
itself, so a link from `lore/notes/2026-12-03-example.md` to a code file is
`[src/main.rs](../../src/main.rs)`, and a sibling note is `./2026-12-01-other.md`.
Backlog task files are not Obsidian notes; manage them with `lore backlog`.

## Tasks

Tasks are Backlog.md Markdown files inside a bundle. `lore backlog <args…>`
runs Backlog in the resolved bundle from anywhere (the same resolution as
`lore note`/`capture`: the cwd bundle, else the hub), with `BACKLOG_CWD` set.

`lore bundle` prints the bundle containing the working directory and fails
with "not inside a lore bundle"; it never falls back to the hub. Interactive
zsh defines a `backlog` function that sets `BACKLOG_CWD` from `lore bundle`
for that invocation only; nothing is exported, so child shells and agents are
unaffected. Use `lore backlog`, or set `BACKLOG_CWD` yourself, in agents,
scripts, and non-interactive shells. `bl` is a function over `lore backlog`.

For the task workflow run `lore backlog instructions overview`.

## Decisions

One decision, one home; never create a second log. The global contract carries
the short rule; this section is the detail.

- If `<repo>/.agent/DECISIONS.md` exists, append there. Legacy repos only; do
  not create a new one.
- Otherwise record it in the repo's Backlog bundle:
  `lore backlog decision create "<title>" --context … --decision … --consequences … --alternatives …`.
- Cross-project or personal decisions: `lore note --type decision` in the hub.

## Where each thing goes

| Thing | Home |
|---|---|
| Task | Backlog (`lore backlog`) |
| Project decision | `.agent/DECISIONS.md` (legacy only) or a Backlog decision |
| Project doc | Backlog doc, or the repo's `docs/` |
| Personal note | typed note (`lore note --type ...`) |
| Plan | `.agent/PLAN.md` (brief) |
| Session log | `.agent/PROGRESS.md` (append-only) |
| Session retro | typed note via `lore note`; the raw export stays in `~/.cache/opencode-retros/` |
