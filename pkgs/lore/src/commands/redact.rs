use std::env;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::context::Context;
use crate::error::{io_err, Error, Result};
use crate::outln;
use crate::redact::looks_secret;

const ALLOWLIST: &str = "redact-allowlist.txt";

struct Allowlist(Vec<String>);

impl Allowlist {
    fn parse(text: &str) -> Self {
        Self(
            text.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                .map(str::to_string)
                .collect(),
        )
    }

    /// A finding is suppressed when an entry is a substring of the line.
    fn allows(&self, line: &str) -> bool {
        self.0.iter().any(|entry| line.contains(entry.as_str()))
    }
}

struct Finding {
    path: String,
    line: usize,
}

pub(crate) fn cmd_redact(
    ctx: &Context,
    check: bool,
    staged: bool,
    allowlist: Option<&Path>,
) -> Result<()> {
    let cwd = env::current_dir().map_err(|e| Error::msg(format!("cwd: {e}")))?;
    let bundle = ctx
        .locate_bundle(&cwd)?
        .ok_or_else(|| Error::msg("redact: not inside a notes bundle"))?
        .path;
    let allow = load_allowlist(&bundle, allowlist)?;
    let mut findings = if staged {
        staged_findings(&bundle, &allow)?
    } else {
        working_tree_findings(&bundle, &allow)?
    };
    findings.sort_by(|a, b| (a.path.as_str(), a.line).cmp(&(b.path.as_str(), b.line)));

    for finding in &findings {
        outln!("{}:{}: secret-like value", finding.path, finding.line);
    }
    outln!("{} finding(s)", findings.len());

    if check && !findings.is_empty() {
        return Err(Error::msg(format!(
            "redact: {} secret-like value(s)",
            findings.len()
        )));
    }
    Ok(())
}

fn load_allowlist(bundle: &Path, explicit: Option<&Path>) -> Result<Allowlist> {
    let path = explicit.map_or_else(|| bundle.join(ALLOWLIST), Path::to_path_buf);
    match fs::read_to_string(&path) {
        Ok(text) => Ok(Allowlist::parse(&text)),
        Err(e) if explicit.is_none() && e.kind() == std::io::ErrorKind::NotFound => {
            Ok(Allowlist(Vec::new()))
        }
        Err(e) => Err(io_err(&path, e)),
    }
}

fn working_tree_findings(bundle: &Path, allow: &Allowlist) -> Result<Vec<Finding>> {
    let mut findings = Vec::new();
    walk(&bundle.join("notes"), bundle, allow, &mut findings)?;
    Ok(findings)
}

fn walk(dir: &Path, bundle: &Path, allow: &Allowlist, out: &mut Vec<Finding>) -> Result<()> {
    let meta = match fs::symlink_metadata(dir) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(io_err(dir, e)),
    };
    // Fail closed: a skipped or unreadable path can hide a secret, so a clean
    // exit would lie about what was scanned.
    if meta.file_type().is_symlink() {
        return Err(Error::msg(format!(
            "refusing to scan symlink {}",
            dir.display()
        )));
    }
    if !meta.is_dir() {
        return Ok(());
    }
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| io_err(dir, e))? {
        entries.push(entry.map_err(|e| io_err(dir, e))?);
    }
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        let file_type = entry.file_type().map_err(|e| io_err(&path, e))?;
        if file_type.is_symlink() {
            return Err(Error::msg(format!(
                "refusing to scan symlink {}",
                path.display()
            )));
        }
        if file_type.is_dir() {
            walk(&path, bundle, allow, out)?;
            continue;
        }
        if !file_type.is_file() || path.extension().is_none_or(|ext| ext != "md") {
            continue;
        }
        let bytes = fs::read(&path).map_err(|e| io_err(&path, e))?;
        let rel = path
            .strip_prefix(bundle)
            .unwrap_or(&path)
            .display()
            .to_string();
        match String::from_utf8(bytes) {
            Ok(text) => out.extend(findings_for(&rel, &text, allow)),
            Err(_) => outln!("info: skip {rel}: not UTF-8"),
        }
    }
    Ok(())
}

fn staged_findings(bundle: &Path, allow: &Allowlist) -> Result<Vec<Finding>> {
    let root = git_root(bundle)?;
    let bundle = fs::canonicalize(bundle).map_err(|e| io_err(bundle, e))?;
    let prefix = bundle.strip_prefix(&root).map_err(|_| {
        Error::msg(format!(
            "redact: bundle {} is not inside git root {}",
            bundle.display(),
            root.display()
        ))
    })?;
    let prefix = prefix.to_string_lossy();
    let pathspec = if prefix.is_empty() {
        "."
    } else {
        prefix.as_ref()
    };

    // Skip staged deletions; `git show :<path>` has no blob for them.
    let diff = git(
        &root,
        &[
            OsStr::new("diff"),
            OsStr::new("--cached"),
            OsStr::new("--name-only"),
            OsStr::new("-z"),
            OsStr::new("--diff-filter=ACMR"),
            OsStr::new("--"),
            OsStr::new(pathspec),
        ],
    )?;

    let mut findings = Vec::new();
    for raw in diff.split(|b| *b == 0).filter(|p| !p.is_empty()) {
        let Ok(path) = std::str::from_utf8(raw) else {
            outln!("info: skip a staged path that is not UTF-8");
            continue;
        };
        let rel = path
            .strip_prefix(prefix.as_ref())
            .unwrap_or(path)
            .trim_start_matches('/');
        if !rel.starts_with("notes/") || !rel.ends_with(".md") {
            continue;
        }
        let spec = format!(":{path}");
        let blob = git(&root, &[OsStr::new("show"), OsStr::new(&spec)])?;
        match std::str::from_utf8(&blob) {
            Ok(text) => findings.extend(findings_for(rel, text, allow)),
            Err(_) => outln!("info: skip {rel}: staged blob is not UTF-8"),
        }
    }
    Ok(findings)
}

fn git(root: &Path, args: &[&OsStr]) -> Result<Vec<u8>> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|e| Error::msg(format!("redact: cannot run git (is it installed?): {e}")))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(Error::msg(format!(
            "redact: git {} failed: {}",
            args.iter()
                .map(|a| a.to_string_lossy())
                .collect::<Vec<_>>()
                .join(" "),
            stderr.trim()
        )));
    }
    Ok(out.stdout)
}

fn git_root(bundle: &Path) -> Result<PathBuf> {
    let out = git(
        bundle,
        &[OsStr::new("rev-parse"), OsStr::new("--show-toplevel")],
    )?;
    let text = String::from_utf8_lossy(&out);
    let path = Path::new(text.trim());
    if path.as_os_str().is_empty() {
        return Err(Error::msg(format!(
            "redact: git found no repository root for {}",
            bundle.display()
        )));
    }
    fs::canonicalize(path).map_err(|e| io_err(path, e))
}

fn findings_for(rel: &str, text: &str, allow: &Allowlist) -> Vec<Finding> {
    // shortcut: detection is line-level. A multi-line secret (a PEM block, a
    // value continued on the next line) is caught only when its header or
    // value line matches; there is no span masking. Upgrade to a multi-line
    // scanner if that gap matters.
    text.lines()
        .enumerate()
        .filter(|(_, line)| looks_secret(line) && !allow.allows(line))
        .map(|(i, _)| Finding {
            path: rel.to_string(),
            line: i + 1,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_ignores_blanks_and_comments_and_matches_substrings() {
        let allow = Allowlist::parse("# example\n\n  hunter2  \nghp_example\n");
        assert!(allow.allows("password = hunter2"));
        assert!(allow.allows("x ghp_example y"));
        assert!(!allow.allows("password = other"));
        assert!(!allow.allows("hunter.*"), "no regex support");
    }

    #[test]
    fn findings_report_line_numbers_across_line_endings() {
        let text = "clean\npassword = hunter2\r\ntoken: abc123\n";
        let lines: Vec<usize> = findings_for("notes/a.md", text, &Allowlist::parse(""))
            .iter()
            .map(|f| f.line)
            .collect();
        assert_eq!(lines, vec![2, 3]);
    }

    #[test]
    fn findings_skip_clean_and_allowlisted_lines() {
        let allow = Allowlist::parse("hunter2");
        assert!(findings_for("notes/a.md", "password = hunter2\n", &allow).is_empty());
        assert!(findings_for("notes/a.md", "the secret is safe\n", &allow).is_empty());
        let found = findings_for("notes/a.md", "password = other\n", &allow);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, "notes/a.md");
    }
}
