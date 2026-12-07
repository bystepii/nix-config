use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::context::{checked_slug, stub_dir, Context};
use crate::error::{io_err, Error, Result};
use crate::model::{
    deprecated_bundle_name, warn_deprecated_name, Mode, Pointer, Stub, BUNDLE_MARKER,
    DEPRECATED_HYBRID_DIRS, POINTER,
};
use crate::remote::sanitize_url;

pub(crate) fn parse_frontmatter<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T> {
    let text = fs::read_to_string(path).map_err(|e| io_err(path, e))?;
    parse_frontmatter_str(&text, path)
}

pub(crate) fn parse_frontmatter_str<T: for<'de> Deserialize<'de>>(
    text: &str,
    path: &Path,
) -> Result<T> {
    let rest = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
        .ok_or_else(|| Error::msg(format!("{}: missing frontmatter", path.display())))?;
    let end = closing_delimiter(rest)
        .ok_or_else(|| Error::msg(format!("{}: unterminated frontmatter", path.display())))?;
    serde_yaml_ng::from_str(&rest[..end]).map_err(|source| Error::Yaml {
        path: path.to_path_buf(),
        source,
    })
}

/// Offset of the `---` line that closes the frontmatter (LF or CRLF).
fn closing_delimiter(rest: &str) -> Option<usize> {
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        let content = line.strip_suffix('\n').unwrap_or(line);
        let content = content.strip_suffix('\r').unwrap_or(content);
        if content == "---" {
            return Some(offset);
        }
        offset += line.len();
    }
    None
}

pub(crate) fn render_frontmatter<T: Serialize>(value: &T) -> Result<String> {
    let yaml =
        serde_yaml_ng::to_string(value).map_err(|e| Error::msg(format!("frontmatter: {e}")))?;
    Ok(format!("---\n{yaml}---\n"))
}

pub(crate) fn write_frontmatter<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let body = render_frontmatter(value)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| io_err(parent, e))?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, body).map_err(|e| io_err(&tmp, e))?;
    fs::rename(&tmp, path).map_err(|e| io_err(path, e))
}

pub(crate) fn load_stub(ctx: &Context, slug: &str) -> Result<Stub> {
    checked_slug(slug)?;
    let path = ctx.stub_path(slug);
    let mut stub: Stub = parse_frontmatter(&path)?;
    stub.validate(ctx.hub(), slug)?;
    // A URL from an older stub may still hold credentials; never display it.
    if let Some(url) = &stub.url {
        let url = sanitize_url(url).map_err(|e| Error::msg(format!("{}: {e}", path.display())))?;
        stub.url = (!url.is_empty()).then_some(url);
    }
    Ok(stub)
}

pub(crate) fn all_stubs(ctx: &Context) -> Result<Vec<Stub>> {
    let dir = stub_dir(ctx.hub());
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut names: Vec<String> = fs::read_dir(&dir)
        .map_err(|e| io_err(&dir, e))?
        .filter_map(std::result::Result::ok)
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "md"))
        .filter_map(|e| {
            e.path()
                .file_stem()
                .and_then(|s| s.to_str())
                .map(str::to_owned)
        })
        .collect();
    names.sort();
    let mut out = Vec::new();
    for name in names {
        out.push(load_stub(ctx, &name)?);
    }
    Ok(out)
}

/// The deprecated `<repo>/{notes,.notes}` directory that supplies `stub`'s
/// bundle: its own hybrid directory name, or the legacy POINTER directory that
/// resolves an external bundle. An external bundle's slug is not a directory
/// name, so an external bundle called `notes` is current.
pub(crate) fn deprecated_stub_dir(stub: &Stub) -> Option<&str> {
    match stub.mode {
        Mode::Hybrid => deprecated_bundle_name(&stub.path),
        Mode::External => {
            let repo = stub.repo.as_deref()?;
            DEPRECATED_HYBRID_DIRS.into_iter().find(|name| {
                parse_frontmatter::<Pointer>(&repo.join(name).join(POINTER))
                    .is_ok_and(|p| p.mode == Mode::External && p.path == stub.path)
            })
        }
    }
}

pub(crate) fn warn_deprecated_stub(stub: &Stub) {
    if let Some(name) = deprecated_stub_dir(stub) {
        warn_deprecated_name(name);
    }
}

pub(crate) fn require_bundle(ctx: &Context, path: &Path) -> Result<()> {
    if path.join(BUNDLE_MARKER).is_file() {
        // Only a repo-owned `<repo>/{notes,.notes}` is deprecated; an external
        // bundle under `<hub>/projects` is keyed by slug, not by name.
        if Mode::infer(path, ctx.hub()) == Mode::Hybrid {
            if let Some(name) = deprecated_bundle_name(path) {
                warn_deprecated_name(name);
            }
        }
        Ok(())
    } else {
        Err(Error::msg(format!(
            "{} is not a notes bundle (no {BUNDLE_MARKER})",
            path.display()
        )))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::model::Mode;

    #[test]
    fn frontmatter_roundtrip() {
        let dir = std::env::temp_dir().join(format!("notes-unit-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("stub.md");
        let stub = Stub {
            slug: "x".into(),
            mode: Mode::Hybrid,
            path: "/tmp/a b".into(),
            repo: Some("/tmp".into()),
            scope: "personal".into(),
            hosts: Vec::new(),
            url: None,
        };
        write_frontmatter(&file, &stub).unwrap();
        let parsed: Stub = parse_frontmatter(&file).unwrap();
        assert_eq!(parsed.path, PathBuf::from("/tmp/a b"));
        assert_eq!(parsed.mode, Mode::Hybrid);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn frontmatter_accepts_crlf_delimiters() {
        let dir = std::env::temp_dir().join(format!("notes-crlf-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("stub.md");
        fs::write(
            &file,
            "---\r\nslug: x\r\nmode: hybrid\r\npath: /tmp/a b\r\nrepo: /tmp\r\nscope: personal\r\n---\r\n",
        )
        .unwrap();
        let parsed: Stub = parse_frontmatter(&file).unwrap();
        assert_eq!(parsed.slug, "x");
        assert_eq!(parsed.mode, Mode::Hybrid);
        assert!(parsed.hosts.is_empty(), "legacy stub gained hosts");
        assert_eq!(parsed.url, None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn frontmatter_omits_empty_hosts_and_url() {
        let dir = std::env::temp_dir().join(format!("notes-sparse-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("stub.md");
        let stub = Stub {
            slug: "x".into(),
            mode: Mode::External,
            path: "/tmp/x".into(),
            repo: None,
            scope: "personal".into(),
            hosts: Vec::new(),
            url: None,
        };
        write_frontmatter(&file, &stub).unwrap();

        let text = fs::read_to_string(&file).unwrap();
        assert!(!text.contains("hosts:"), "{text}");
        assert!(!text.contains("url:"), "{text}");
        let parsed: Stub = parse_frontmatter(&file).unwrap();
        assert!(parsed.hosts.is_empty());
        assert_eq!(parsed.url, None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn frontmatter_requires_an_exact_closing_delimiter_line() {
        let dir = std::env::temp_dir().join(format!("notes-unterminated-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("stub.md");
        fs::write(&file, "---\nslug: x\n---junk\n").unwrap();
        assert!(parse_frontmatter::<Stub>(&file).is_err());
        fs::write(&file, "---\nslug: x\n").unwrap();
        assert!(parse_frontmatter::<Stub>(&file).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
