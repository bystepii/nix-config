use std::env;
use std::fs::{self, OpenOptions};
use std::io::{IsTerminal, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;

use jiff::Zoned;
use serde::Serialize;

use crate::context::{reject_symlink, Context};
use crate::date;
use crate::error::{io_err, Error, Result};
use crate::frontmatter::{load_stub, render_frontmatter, require_bundle};
use crate::model::NoteType;
use crate::outln;

#[derive(Serialize)]
struct NoteFront<'a> {
    title: &'a str,
    #[serde(rename = "type")]
    kind: NoteType,
    date: String,
    slug: String,
}

/// Lowercase, non-alphanumeric runs become one `-`, then trim.
pub(crate) fn slugify(title: &str) -> String {
    let mut slug = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_end_matches('-').to_string()
}

pub(crate) fn template(kind: NoteType, title: &str) -> String {
    let (heading, sections): (String, &[&str]) = match kind {
        NoteType::Note => (title.to_string(), &[]),
        NoteType::Gotcha => (format!("Gotcha: {title}"), &["Symptom", "Cause", "Fix"]),
        NoteType::HowTo => (title.to_string(), &["Steps", "Notes"]),
        NoteType::Decision => (
            format!("Decision: {title}"),
            &["Context", "Decision", "Consequences"],
        ),
        NoteType::Spec => (
            title.to_string(),
            &["Requirements", "Design", "Open questions"],
        ),
    };
    let mut body = format!("# {heading}\n");
    for section in sections {
        body.push_str(&format!("\n## {section}\n"));
    }
    body
}

pub(crate) fn cmd_note(
    ctx: &Context,
    title: Option<&str>,
    slug: Option<&str>,
    kind: NoteType,
    print: bool,
) -> Result<()> {
    let untitled = title.is_none();
    // One clock read: the file name, frontmatter and heading must agree even
    // when the write crosses a minute or midnight.
    let now = Zoned::now();
    let date = date::local_date(&now);
    let (title, note_slug) = match title {
        Some(title) => {
            let slug = slugify(title);
            if slug.is_empty() {
                return Err(Error::msg("note title has no letters or digits"));
            }
            (title.to_string(), slug)
        }
        None => (
            format!("Note {date} {}", date::local_minutes(&now)),
            date::stamp(&now),
        ),
    };
    let front = NoteFront {
        title: &title,
        kind,
        date: date.clone(),
        slug: note_slug.clone(),
    };
    let text = format!("{}{}", render_frontmatter(&front)?, template(kind, &title));
    if print {
        // An explicit slug must still be checked; a typo should not look like
        // a successful render.
        if slug.is_some() {
            locate_bundle(ctx, slug)?;
        }
        let _ = std::io::stdout().lock().write_all(text.as_bytes());
        return Ok(());
    }
    let bundle = locate_bundle(ctx, slug)?;
    let dir = bundle.join("notes");
    reject_symlink(&dir)?;
    // shortcut: the directory lstat can still be raced by a local process that
    // swaps `notes/` for a symlink afterwards. Same single-user assumption as
    // `fsutil::reject_symlink`; the file-level race is closed by `create_new`.
    fs::create_dir_all(&dir).map_err(|e| io_err(&dir, e))?;
    let base = if untitled {
        note_slug
    } else {
        format!("{date}-{note_slug}")
    };
    // `create_new` fails on an existing entry, including a symlink, so the
    // check-then-write race is closed here rather than only by `exists()`.
    // Collisions step to `-2`, `-3`, ... instead of failing.
    let mut path = dir.join(format!("{base}.md"));
    let mut copy = 2u32;
    let mut file = loop {
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => break file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                path = dir.join(format!("{base}-{copy}.md"));
                copy += 1;
            }
            Err(e) => return Err(io_err(&path, e)),
        }
    };
    file.write_all(text.as_bytes())
        .map_err(|e| io_err(&path, e))?;
    if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
        edit(&path)?;
    }
    outln!("{}", path.display());
    Ok(())
}

fn locate_bundle(ctx: &Context, slug: Option<&str>) -> Result<PathBuf> {
    if let Some(slug) = slug {
        let stub = load_stub(ctx, slug)?;
        require_bundle(ctx, &stub.path)?;
        reject_symlink(&stub.path)?;
        return Ok(stub.path);
    }
    let cwd = env::current_dir().map_err(|e| Error::msg(format!("cwd: {e}")))?;
    if let Some(located) = ctx.locate_bundle(&cwd)? {
        return Ok(located.path);
    }
    if ctx.hub().is_dir() {
        return Ok(ctx.hub().to_path_buf());
    }
    Err(Error::msg(format!(
        "no hub at {}; run lore init",
        ctx.hub().display()
    )))
}

fn edit(path: &Path) -> Result<()> {
    let Some(editor) = std::env::var_os("EDITOR").or_else(|| std::env::var_os("VISUAL")) else {
        return Ok(());
    };
    let editor = editor.to_string_lossy().into_owned();
    let words = shell_words::split(&editor)
        .map_err(|e| Error::msg(format!("invalid editor {editor:?}: {e}")))?;
    let Some((program, args)) = words.split_first() else {
        return Ok(());
    };
    let status = Command::new(program)
        .args(args)
        .arg(path)
        .status()
        .map_err(|e| Error::msg(format!("{program}: {e}")))?;
    if !status.success() {
        return Err(Error::msg(format!("{program} exited with {status}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugify_lowercases_and_collapses() {
        assert_eq!(slugify("Fix: Flaky  Test!"), "fix-flaky-test");
        assert_eq!(slugify("C++ & Rust"), "c-rust");
        assert_eq!(slugify("  trailing -- "), "trailing");
        assert_eq!(slugify("!!!"), "");
    }

    #[test]
    fn templates_match_the_type() {
        let note = template(NoteType::Note, "Thing");
        assert_eq!(note, "# Thing\n");

        let gotcha = template(NoteType::Gotcha, "Thing");
        assert!(gotcha.starts_with("# Gotcha: Thing\n"));
        for section in ["## Symptom", "## Cause", "## Fix"] {
            assert!(gotcha.contains(section), "{gotcha}");
        }

        let how_to = template(NoteType::HowTo, "Thing");
        assert!(how_to.starts_with("# Thing\n"));
        for section in ["## Steps", "## Notes"] {
            assert!(how_to.contains(section), "{how_to}");
        }

        let decision = template(NoteType::Decision, "Thing");
        assert!(decision.starts_with("# Decision: Thing\n"));
        for section in ["## Context", "## Decision", "## Consequences"] {
            assert!(decision.contains(section), "{decision}");
        }

        let spec = template(NoteType::Spec, "Thing");
        assert!(spec.starts_with("# Thing\n"));
        for section in ["## Requirements", "## Design", "## Open questions"] {
            assert!(spec.contains(section), "{spec}");
        }
        assert!(!spec.contains("## Notes"), "{spec}");
    }

    #[test]
    fn serialized_type_is_kebab_case() {
        let yaml = render_frontmatter(&NoteFront {
            title: "T",
            kind: NoteType::HowTo,
            date: "2026-01-02".into(),
            slug: "t".into(),
        })
        .unwrap();
        assert!(yaml.contains("type: how-to"), "{yaml}");
    }
}
