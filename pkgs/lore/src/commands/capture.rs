use std::env;
use std::fs::{self, OpenOptions};
use std::io::{IsTerminal, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};

use crate::context::{reject_symlink, Context};
use crate::date;
use crate::error::{io_err, Error, Result};
use crate::frontmatter::{load_stub, require_bundle};
use crate::outln;
use crate::redact;

const INBOX: &str = "inbox.md";

/// Fold `\r\n` and runs of `\n` into one space, then trim. Inner spaces and
/// tabs stay as they are: the steward passes the body as one argv element.
fn fold_newlines(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    let mut in_break = false;
    for c in text.replace("\r\n", "\n").chars() {
        if c == '\n' {
            if !in_break {
                folded.push(' ');
                in_break = true;
            }
        } else {
            folded.push(c);
            in_break = false;
        }
    }
    folded.trim().to_string()
}

/// A record must not join the previous line when the file lacks a final `\n`.
fn needs_separator(path: &Path) -> Result<bool> {
    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(io_err(path, e)),
    };
    let len = file.metadata().map_err(|e| io_err(path, e))?.len();
    if len == 0 {
        return Ok(false);
    }
    file.seek(SeekFrom::End(-1)).map_err(|e| io_err(path, e))?;
    let mut last = [0u8; 1];
    file.read_exact(&mut last).map_err(|e| io_err(path, e))?;
    Ok(last[0] != b'\n')
}

pub(crate) fn cmd_capture(
    ctx: &Context,
    text: Option<String>,
    slug: Option<&str>,
    hub: bool,
    force: bool,
) -> Result<()> {
    let inbox = if hub {
        hub_inbox(ctx)?
    } else if let Some(slug) = slug {
        let stub = load_stub(ctx, slug)?;
        require_bundle(ctx, &stub.path)?;
        reject_symlink(&stub.path)?;
        stub.path.join(INBOX)
    } else {
        let cwd = env::current_dir().map_err(|e| Error::msg(format!("cwd: {e}")))?;
        match ctx.locate_bundle(&cwd)? {
            Some(located) => located.path.join(INBOX),
            None => hub_inbox(ctx)?,
        }
    };
    let raw = match text {
        Some(text) => text,
        None if !std::io::stdin().is_terminal() => {
            let mut buf = String::new();
            std::io::stdin()
                .read_to_string(&mut buf)
                .map_err(|e| Error::msg(format!("stdin: {e}")))?;
            buf
        }
        None => return Err(Error::msg("no text to capture (pass text or pipe stdin)")),
    };
    if !force && redact::looks_secret(&raw) {
        return Err(Error::msg(
            "refusing to capture: text looks like a secret (pass --force to store it anyway)",
        ));
    }
    let text = fold_newlines(&raw);
    if text.is_empty() {
        return Err(Error::msg("no text to capture (pass text or pipe stdin)"));
    }
    reject_symlink(&inbox)?;
    let separator = if needs_separator(&inbox)? { "\n" } else { "" };
    if let Some(parent) = inbox.parent() {
        fs::create_dir_all(parent).map_err(|e| io_err(parent, e))?;
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&inbox)
        .map_err(|e| io_err(&inbox, e))?;
    let record = format!("{separator}- {} {text}\n", date::now_rfc3339());
    file.write_all(record.as_bytes())
        .map_err(|e| io_err(&inbox, e))?;
    outln!("captured -> {}", inbox.display());
    Ok(())
}

fn hub_inbox(ctx: &Context) -> Result<PathBuf> {
    if !ctx.hub().is_dir() {
        return Err(Error::msg(format!(
            "no hub at {}; run lore init",
            ctx.hub().display()
        )));
    }
    Ok(ctx.hub().join(INBOX))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn fold_newlines_keeps_inner_spacing() {
        assert_eq!(fold_newlines("a b  c"), "a b  c");
        assert_eq!(fold_newlines("  a\tb  "), "a\tb");
        assert_eq!(fold_newlines("a\nb"), "a b");
        assert_eq!(fold_newlines("a\r\n\r\nb"), "a b");
        assert_eq!(fold_newlines("a\n\n\nb\t c"), "a b\t c");
    }

    #[test]
    fn needs_separator_only_for_a_nonempty_file_without_a_final_newline() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("inbox.md");
        assert!(!needs_separator(&path).unwrap());
        fs::write(&path, "old\n").unwrap();
        assert!(!needs_separator(&path).unwrap());
        fs::write(&path, "old").unwrap();
        assert!(needs_separator(&path).unwrap());
    }
}
