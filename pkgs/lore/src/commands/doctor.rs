use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};

use jiff::civil::Date;
use jiff::Zoned;
use serde::Serialize;

use crate::context::{Context, Located};
use crate::error::{io_err, Error, Result};
use crate::frontmatter::{deprecated_stub_dir, load_stub, require_bundle, warn_deprecated_stub};
use crate::model::{current_host, BUNDLE_MARKER};
use crate::note_meta::{NoteMeta, Status};
use crate::outln;

const MAX_NOTE_BYTES: u64 = 64 * 1024;
pub(crate) const GENERATED: [&str; 2] = ["INDEX.md", "MEMORY.md"];

#[derive(Debug, Serialize)]
struct Finding {
    check: &'static str,
    severity: &'static str,
    path: String,
    message: String,
}

#[derive(Serialize)]
struct Summary {
    notes: usize,
    warnings: usize,
    infos: usize,
}

#[derive(Serialize)]
struct Report<'a> {
    findings: &'a [Finding],
    summary: Summary,
}

struct Link {
    target: PathBuf,
    exists: bool,
    label: String,
}

struct NoteFile {
    path: PathBuf,
    rel: String,
    meta: NoteMeta,
    links: Vec<Link>,
    size: u64,
}

pub(crate) fn cmd_doctor(
    ctx: &Context,
    slug: Option<&str>,
    stale_days: i64,
    strict: bool,
    json: bool,
) -> Result<()> {
    let located = locate(ctx, slug)?;
    let bundle = located.path;
    // The deprecation notice is printed where the bundle is resolved
    // (`locate_bundle` or `warn_deprecated_stub`); --strict turns it into a
    // failure.
    let deprecated = located.deprecated;
    let mut notes = Vec::new();
    walk(&bundle.join("notes"), &bundle, &mut notes)?;
    notes.sort_by(|a, b| a.path.cmp(&b.path));

    let findings = analyze(&notes, Zoned::now().date(), stale_days);
    let warnings = findings.iter().filter(|f| f.severity == "warn").count();
    let infos = findings.len() - warnings;

    if json {
        let report = Report {
            findings: &findings,
            summary: Summary {
                notes: notes.len(),
                warnings,
                infos,
            },
        };
        let text =
            serde_json::to_string(&report).map_err(|e| Error::msg(format!("doctor: json: {e}")))?;
        outln!("{text}");
    } else {
        for finding in &findings {
            outln!("{} {}: {}", finding.severity, finding.path, finding.message);
        }
        outln!(
            "\n{} notes, {warnings} warning(s), {infos} info(s)",
            notes.len()
        );
    }

    if strict {
        if warnings > 0 {
            return Err(Error::msg(format!(
                "{warnings} warning(s) and --strict was passed"
            )));
        }
        if let Some(name) = deprecated {
            return Err(Error::msg(format!(
                "bundle uses the deprecated name '{name}' and --strict was passed"
            )));
        }
    }
    Ok(())
}

pub(crate) fn locate(ctx: &Context, slug: Option<&str>) -> Result<Located> {
    if let Some(slug) = slug {
        let stub = load_stub(ctx, slug)?;
        // A bundle kept on another host is absent here by design, not corrupt.
        if stub.remote_on(current_host().as_deref()) && !stub.path.exists() {
            return Err(Error::msg(format!("{slug}: {}", stub.elsewhere())));
        }
        warn_deprecated_stub(&stub);
        require_bundle(ctx, &stub.path)?;
        let deprecated = deprecated_stub_dir(&stub).map(str::to_owned);
        return Ok(Located {
            path: stub.path,
            deprecated,
        });
    }
    let cwd = env::current_dir().map_err(|e| Error::msg(format!("cwd: {e}")))?;
    if let Some(located) = ctx.locate_bundle(&cwd)? {
        return Ok(located);
    }
    if ctx.hub().join(BUNDLE_MARKER).is_file() {
        return Ok(Located::new(ctx.hub().to_path_buf(), None));
    }
    Err(Error::msg(format!(
        "no notes bundle: pass --slug or run inside one (hub {} is not a bundle)",
        ctx.hub().display()
    )))
}

fn walk(dir: &Path, bundle: &Path, out: &mut Vec<NoteFile>) -> Result<()> {
    // lstat, not `is_dir()`: a symlinked `notes` dir would scan Markdown outside
    // the selected bundle.
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(Error::msg(format!(
                "refusing to scan through symlink {}",
                dir.display()
            )));
        }
        Ok(meta) if !meta.is_dir() => return Ok(()),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(io_err(dir, e)),
    }
    let mut entries: Vec<fs::DirEntry> = fs::read_dir(dir)
        .map_err(|e| io_err(dir, e))?
        .filter_map(std::result::Result::ok)
        .collect();
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        let file_type = entry.file_type().map_err(|e| io_err(&path, e))?;
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            walk(&path, bundle, out)?;
            continue;
        }
        if !file_type.is_file() || path.extension().is_none_or(|ext| ext != "md") {
            continue;
        }
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| GENERATED.contains(&name))
        {
            continue;
        }
        let text = fs::read_to_string(&path).map_err(|e| io_err(&path, e))?;
        let meta = NoteMeta::parse(&text, &path)?;
        let links = links_from(&text, &path, bundle);
        let rel = path
            .strip_prefix(bundle)
            .unwrap_or(&path)
            .display()
            .to_string();
        out.push(NoteFile {
            path,
            rel,
            meta,
            links,
            size: text.len() as u64,
        });
    }
    Ok(())
}

fn links_from(text: &str, note: &Path, bundle: &Path) -> Vec<Link> {
    scan_links(text)
        .iter()
        .filter_map(|raw| relative_target(raw))
        .map(decode_percent)
        .filter_map(|target| {
            resolve_target(note, bundle, &target).map(|path| Link {
                exists: path.exists(),
                label: path
                    .strip_prefix(bundle)
                    .unwrap_or(&path)
                    .display()
                    .to_string(),
                target: path,
            })
        })
        .collect()
}

/// Inline Markdown links only, skipping fenced code, inline code, and images.
///
/// shortcut: this is a line scanner, not a parser; reference-style links
/// (`[a]: b`), raw HTML links (`<a href>`), nested brackets, and code spans
/// crossing a block boundary are not understood. Do not grow the scanner
/// further; swap in a Markdown parser if notes need exact link rules.
fn scan_links(text: &str) -> Vec<String> {
    let mut links = Vec::new();
    let mut fence: Option<(u8, usize)> = None;
    let mut segment: Vec<&str> = Vec::new();
    for line in text.lines() {
        let candidate = fence_candidate(line);
        if let Some((marker, len)) = fence {
            if candidate.is_some_and(|line| closes_fence(line, marker, len)) {
                fence = None;
            }
            continue;
        }
        if let Some(open) = candidate.and_then(opens_fence) {
            scan_segment(&segment, &mut links);
            segment.clear();
            fence = Some(open);
            continue;
        }
        segment.push(line);
    }
    scan_segment(&segment, &mut links);
    links
}

fn scan_segment(lines: &[&str], links: &mut Vec<String>) {
    for line in mask_code_spans(lines) {
        let bytes = line.as_bytes();
        let mut from = 0;
        while let Some(pos) = line[from..].find("](") {
            let close = from + pos;
            if let Some(open) = line[..close].rfind('[') {
                let image = open > 0 && bytes[open - 1] == b'!';
                let start = close + 2;
                if !image {
                    if let Some(end) = line[start..].find(')') {
                        links.push(line[start..start + end].to_string());
                        from = start + end + 1;
                        continue;
                    }
                }
            }
            from = close + 2;
        }
    }
}

/// The content after a fence's indent: only 0-3 leading spaces may precede a
/// fence marker, so 4-space-indented code never toggles a fence.
fn fence_candidate(line: &str) -> Option<&str> {
    let spaces = line.bytes().take_while(|b| *b == b' ').count();
    (spaces <= 3).then(|| &line[spaces..])
}

/// An opening fence: 3+ backticks or tildes, then an optional info string.
fn opens_fence(trimmed: &str) -> Option<(u8, usize)> {
    let marker = *trimmed.as_bytes().first()?;
    if marker != b'`' && marker != b'~' {
        return None;
    }
    let len = trimmed.bytes().take_while(|b| *b == marker).count();
    (len >= 3).then_some((marker, len))
}

/// A closing fence: same marker, at least as long, then only whitespace.
fn closes_fence(trimmed: &str, marker: u8, open_len: usize) -> bool {
    let len = trimmed.bytes().take_while(|b| *b == marker).count();
    len >= open_len && trimmed[len..].trim().is_empty()
}

/// Replace inline code spans with spaces so `](` inside them is not a link.
/// A span may open on one line and close on a later one; an opener that never
/// closes anywhere in the segment is literal text.
fn mask_code_spans(lines: &[&str]) -> Vec<String> {
    let mut masked: Vec<Vec<u8>> = lines.iter().map(|line| line.as_bytes().to_vec()).collect();
    let (mut line_no, mut at) = (0, 0);
    while let Some(line) = lines.get(line_no) {
        let bytes = line.as_bytes();
        if at == 0 && fence_candidate(line).is_none() {
            // Indented code: its backticks are not span delimiters.
            line_no += 1;
            continue;
        }
        if at >= bytes.len() {
            line_no += 1;
            at = 0;
            continue;
        }
        if bytes[at] != b'`' {
            at += 1;
            continue;
        }
        let start = at;
        let len = bytes[at..].iter().take_while(|b| **b == b'`').count();
        match find_run(lines, line_no, at + len, len) {
            Some((end_line, end)) => {
                mask_span(&mut masked, line_no, start, end_line, end);
                line_no = end_line;
                at = end;
            }
            None => at += len,
        }
    }
    masked
        .into_iter()
        .map(|line| String::from_utf8(line).expect("masking code spans keeps utf-8"))
        .collect()
}

/// A backtick run of exactly `len` at or after `(line, at)`.
fn find_run(lines: &[&str], mut line: usize, mut at: usize, len: usize) -> Option<(usize, usize)> {
    while let Some(text) = lines.get(line) {
        if at == 0 && fence_candidate(text).is_none() {
            line += 1;
            continue;
        }
        let bytes = text.as_bytes();
        while at < bytes.len() {
            if bytes[at] != b'`' {
                at += 1;
                continue;
            }
            let run = bytes[at..].iter().take_while(|b| **b == b'`').count();
            if run == len {
                return Some((line, at + run));
            }
            at += run;
        }
        line += 1;
        at = 0;
    }
    None
}

/// Blank `start_line:start .. end_line:end`.
fn mask_span(masked: &mut [Vec<u8>], start_line: usize, start: usize, end_line: usize, end: usize) {
    if start_line == end_line {
        masked[start_line][start..end].fill(b' ');
        return;
    }
    masked[start_line][start..].fill(b' ');
    for line in &mut masked[start_line + 1..end_line] {
        line.fill(b' ');
    }
    masked[end_line][..end].fill(b' ');
}

/// Percent-decode a link target path; invalid escapes stay literal.
fn decode_percent(target: &str) -> String {
    let bytes = target.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if let (Some(hi), Some(lo)) = (
                bytes.get(i + 1).and_then(|b| hex(*b)),
                bytes.get(i + 2).and_then(|b| hex(*b)),
            ) {
                out.push(hi << 4 | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| target.to_string())
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Drop anchors, absolute paths, URLs, and wikilinks; keep a relative path.
fn relative_target(raw: &str) -> Option<&str> {
    let raw = raw.trim();
    let raw = raw
        .strip_prefix('<')
        .and_then(|rest| rest.strip_suffix('>'))
        .unwrap_or(raw);
    // `[text](path "title")`: the title is not part of the target.
    let raw = raw.split_whitespace().next().unwrap_or(raw);
    if raw.is_empty()
        || raw.starts_with('#')
        || raw.starts_with('/')
        || raw.starts_with("[[")
        || raw.contains("://")
        || raw.starts_with("mailto:")
    {
        return None;
    }
    let cut = raw.find(['#', '?']).unwrap_or(raw.len());
    let path = &raw[..cut];
    if path.is_empty() {
        None
    } else {
        Some(path)
    }
}

/// Lexical resolution against the note's directory; `None` when the target
/// leaves the repo (the bundle's parent). Links may point into the repo, so
/// `../../src/foo.rs` from `<repo>/lore/notes` is a finding only when missing.
fn resolve_target(note: &Path, bundle: &Path, target: &str) -> Option<PathBuf> {
    let mut resolved = note.parent()?.to_path_buf();
    for component in Path::new(target).components() {
        match component {
            Component::Normal(part) => resolved.push(part),
            Component::ParentDir => {
                if !resolved.pop() {
                    return None;
                }
            }
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    let root = bundle.parent().unwrap_or(bundle);
    resolved.starts_with(root).then_some(resolved)
}

fn analyze(notes: &[NoteFile], today: Date, stale_days: i64) -> Vec<Finding> {
    let known: HashSet<&Path> = notes.iter().map(|note| note.path.as_path()).collect();
    let mut inbound: HashMap<&Path, Vec<Status>> = HashMap::new();
    for note in notes {
        // One source note counts once, however many times it links a target.
        let mut seen = HashSet::new();
        for link in &note.links {
            if link.target != note.path
                && known.contains(link.target.as_path())
                && seen.insert(link.target.as_path())
            {
                inbound
                    .entry(link.target.as_path())
                    .or_default()
                    .push(note.meta.status);
            }
        }
    }

    let mut findings = Vec::new();
    for note in notes {
        let incoming = inbound
            .get(note.path.as_path())
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        for link in note.links.iter().filter(|link| !link.exists) {
            findings.push(Finding {
                check: "dangling-link",
                severity: "warn",
                path: note.rel.clone(),
                message: format!("dangling link: {}", link.label),
            });
        }
        if note.size > MAX_NOTE_BYTES {
            findings.push(Finding {
                check: "note-size",
                severity: "warn",
                path: note.rel.clone(),
                message: format!(
                    "{0} bytes exceeds {MAX_NOTE_BYTES}; split the note",
                    note.size
                ),
            });
        }
        match note.meta.status {
            Status::Archived => {}
            Status::Superseded => {
                let active = incoming.iter().filter(|status| status.is_active()).count();
                if active > 0 {
                    findings.push(Finding {
                        check: "superseded-referenced",
                        severity: "warn",
                        path: note.rel.clone(),
                        message: format!("superseded but referenced by {active} active note(s)"),
                    });
                }
            }
            Status::Active | Status::StaleSuspect => {
                if let Some(reviewed) = note.meta.reviewed() {
                    let days = i64::from((today - reviewed).get_days());
                    if days > stale_days {
                        findings.push(Finding {
                            check: "stale",
                            severity: "warn",
                            path: note.rel.clone(),
                            message: format!(
                                "last reviewed {reviewed} ({days} days ago, limit {stale_days})"
                            ),
                        });
                    }
                }
                if note.meta.status.is_active() && incoming.is_empty() {
                    findings.push(Finding {
                        check: "orphan",
                        severity: "info",
                        path: note.rel.clone(),
                        message: "no inbound links from other notes".to_string(),
                    });
                }
            }
        }
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note_meta::parse_date;

    fn note(rel: &str, status: Status, reviewed: Option<&str>) -> NoteFile {
        NoteFile {
            path: PathBuf::from("/b").join(rel),
            rel: rel.to_string(),
            meta: NoteMeta {
                status,
                last_reviewed: reviewed.map(str::to_string),
                ..NoteMeta::default()
            },
            links: Vec::new(),
            size: 1,
        }
    }

    fn link(from: &mut NoteFile, to: &NoteFile, exists: bool) {
        from.links.push(Link {
            target: to.path.clone(),
            exists,
            label: to.rel.clone(),
        });
    }

    #[test]
    fn scanner_skips_images_anchors_and_fenced_code() {
        let text = "A [rel](other.md) and [anchor](#x) and ![img](pic.png) \
                    and [ext](https://e.test) and [mail](mailto:a@b.test).\n\
                    ```\n[code](skip.md)\n```\n\
                    [titled](x.md \"t\")\n";
        assert_eq!(
            scan_links(text),
            [
                "other.md",
                "#x",
                "https://e.test",
                "mailto:a@b.test",
                "x.md \"t\""
            ]
        );
    }

    #[test]
    fn scanner_tracks_fence_marker_and_length() {
        let text = "````\n[a](in1.md)\n```\n[b](in2.md)\n````\n[c](out1.md)\n\
                    ~~~\n[d](in3.md)\n```\n[e](in4.md)\n~~~~~\n[f](out2.md)\n";
        assert_eq!(scan_links(text), ["out1.md", "out2.md"]);
    }

    #[test]
    fn scanner_skips_inline_code_spans() {
        let text = "`[a](one.md)` and ``[b](two.md)`` and [`x`](three.md) and [c](four.md)\n";
        assert_eq!(scan_links(text), ["three.md", "four.md"]);
    }

    #[test]
    fn indented_fence_markers_do_not_hide_links() {
        let text = "    ```\n[shown](real.md)\n    ```\n\
                    ```\n[hidden](no.md)\n```\n";
        assert_eq!(scan_links(text), ["real.md"]);
    }

    #[test]
    fn scanner_masks_code_spans_across_lines() {
        let text = "Before `start\n[hidden](no.md)\nend` after [shown](yes.md)\n";
        assert_eq!(scan_links(text), ["yes.md"]);
    }

    #[test]
    fn an_unmatched_backtick_does_not_hide_later_links() {
        let text = "a stray ` tick\n[later](yes.md)\n";
        assert_eq!(scan_links(text), ["yes.md"]);
    }

    #[test]
    fn percent_encoded_targets_are_decoded() {
        assert_eq!(decode_percent("a%20b.md"), "a b.md");
        assert_eq!(decode_percent("a%23b.md"), "a#b.md");
        assert_eq!(decode_percent("a%2Fb.md"), "a/b.md");
        // Invalid escapes stay literal.
        assert_eq!(decode_percent("a%zzb.md"), "a%zzb.md");
        assert_eq!(decode_percent("a%2"), "a%2");
        assert_eq!(decode_percent("100%.md"), "100%.md");
    }

    #[test]
    fn percent_encoded_links_resolve_against_the_note_dir() {
        let tmp = tempfile::TempDir::new().unwrap();
        let bundle = tmp.path();
        let notes_dir = bundle.join("notes");
        fs::create_dir_all(&notes_dir).unwrap();
        fs::write(notes_dir.join("a b.md"), "# B\n").unwrap();

        let links = links_from("[b](a%20b.md)\n", &notes_dir.join("from.md"), bundle);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].label, "notes/a b.md");
        assert!(links[0].exists);
    }

    #[test]
    fn one_source_note_counts_once_for_superseded_notes() {
        let mut active = note("notes/active.md", Status::Active, Some("2026-06-01"));
        let superseded = note("notes/old.md", Status::Superseded, None);
        link(&mut active, &superseded, true);
        link(&mut active, &superseded, true);

        let findings = analyze(
            &[active, superseded],
            parse_date("2026-06-30").unwrap(),
            180,
        );
        let finding = findings
            .iter()
            .find(|f| f.check == "superseded-referenced")
            .unwrap_or_else(|| panic!("{findings:?}"));
        assert_eq!(
            finding.message,
            "superseded but referenced by 1 active note(s)"
        );
    }

    #[test]
    fn relative_targets_keep_only_local_paths() {
        assert_eq!(relative_target("other.md"), Some("other.md"));
        assert_eq!(relative_target("other.md#part"), Some("other.md"));
        assert_eq!(relative_target("other.md?raw=1"), Some("other.md"));
        assert_eq!(relative_target("../other.md"), Some("../other.md"));
        assert_eq!(relative_target("<other.md>"), Some("other.md"));
        assert_eq!(relative_target("#only-an-anchor"), None);
        assert_eq!(relative_target("/absolute.md"), None);
        assert_eq!(relative_target("https://e.test"), None);
        assert_eq!(relative_target("mailto:a@b.test"), None);
        assert_eq!(relative_target("[[wiki]]"), None);
    }

    #[test]
    fn targets_cannot_escape_the_repo() {
        let bundle = Path::new("/repo/lore");
        let note = Path::new("/repo/lore/notes/a.md");
        assert_eq!(
            resolve_target(note, bundle, "../other.md"),
            Some(PathBuf::from("/repo/lore/other.md"))
        );
        assert_eq!(
            resolve_target(note, bundle, "../../src/foo.rs"),
            Some(PathBuf::from("/repo/src/foo.rs"))
        );
        assert_eq!(
            resolve_target(note, bundle, "b.md"),
            Some(PathBuf::from("/repo/lore/notes/b.md"))
        );
        assert_eq!(resolve_target(note, bundle, "../../../out.md"), None);
        assert_eq!(resolve_target(note, bundle, "/etc/passwd"), None);
    }

    #[test]
    fn links_into_the_repo_resolve_when_the_target_exists() {
        let tmp = tempfile::TempDir::new().unwrap();
        let bundle = tmp.path().join("lore");
        fs::create_dir_all(bundle.join("notes")).unwrap();
        fs::create_dir_all(tmp.path().join("src")).unwrap();
        fs::write(tmp.path().join("src/foo.rs"), "fn main() {}\n").unwrap();

        let links = links_from(
            "[foo](../../src/foo.rs) and [gone](../../src/gone.rs)\n",
            &bundle.join("notes/a.md"),
            &bundle,
        );
        let found: Vec<(&str, bool)> = links
            .iter()
            .map(|link| (link.target.to_str().unwrap(), link.exists))
            .collect();
        assert_eq!(
            found,
            [
                (tmp.path().join("src/foo.rs").to_str().unwrap(), true),
                (tmp.path().join("src/gone.rs").to_str().unwrap(), false),
            ]
        );
    }

    #[test]
    fn stale_is_strictly_older_than_the_limit() {
        let today = parse_date("2026-06-30").unwrap();
        let mut notes = vec![note("notes/a.md", Status::Active, Some("2026-01-01"))];
        // 2026-01-01 + 180 days = 2026-06-30: not stale yet.
        assert!(analyze(&notes, today, 180)
            .iter()
            .all(|f| f.check != "stale"));

        notes[0].meta.last_reviewed = Some("2025-12-31".to_string());
        let findings = analyze(&notes, today, 180);
        assert!(
            findings
                .iter()
                .any(|f| f.check == "stale" && f.path == "notes/a.md"),
            "{:?}",
            findings.iter().map(|f| f.check).collect::<Vec<_>>()
        );
    }

    #[test]
    fn archived_notes_are_not_stale_or_orphans() {
        let notes = vec![note("notes/a.md", Status::Archived, Some("2000-01-01"))];
        assert!(analyze(&notes, parse_date("2026-06-30").unwrap(), 180).is_empty());
    }

    #[test]
    fn inbound_links_decide_orphans_and_superseded_references() {
        let mut active = note("notes/active.md", Status::Active, Some("2026-06-01"));
        let superseded = note("notes/old.md", Status::Superseded, None);
        let mut archived = note("notes/dead.md", Status::Archived, None);
        // active -> superseded (counts), archived -> superseded (does not).
        link(&mut active, &superseded, true);
        link(&mut archived, &superseded, true);

        let notes = vec![active, superseded, archived];
        let findings = analyze(&notes, parse_date("2026-06-30").unwrap(), 180);

        assert!(
            findings
                .iter()
                .any(|f| f.check == "superseded-referenced" && f.path == "notes/old.md"),
            "{findings:?}",
        );
        // active has no inbound link, so it is an orphan.
        assert!(
            findings
                .iter()
                .any(|f| f.check == "orphan" && f.path == "notes/active.md"),
            "{findings:?}",
        );
        assert!(
            findings
                .iter()
                .all(|f| f.check != "orphan" || f.path != "notes/old.md"),
            "{findings:?}",
        );
    }

    #[test]
    fn dangling_links_are_reported() {
        let mut active = note("notes/active.md", Status::Active, None);
        let mut missing = note("notes/missing.md", Status::Active, None);
        missing.path = PathBuf::from("/b/notes/gone.md");
        missing.rel = "notes/gone.md".to_string();
        link(&mut active, &missing, false);

        let findings = analyze(&[active], parse_date("2026-06-30").unwrap(), 180);
        assert!(
            findings
                .iter()
                .any(|f| f.check == "dangling-link" && f.message.contains("notes/gone.md")),
            "{findings:?}",
        );
    }
}
