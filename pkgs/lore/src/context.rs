use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{io_err, Error, Result};
use crate::frontmatter::parse_frontmatter;
use crate::fsutil::canonical;
use crate::model::{
    deprecated_bundle_name, warn_deprecated_name, Mode, Pointer, BUNDLE_MARKER, HYBRID_DIRS,
    POINTER,
};

pub(crate) struct Context {
    pub(crate) hub: PathBuf,
}

/// A resolved bundle and the deprecated hybrid directory name the resolution
/// went through, if any.
#[derive(Debug)]
pub(crate) struct Located {
    pub(crate) path: PathBuf,
    pub(crate) deprecated: Option<String>,
}

impl Located {
    pub(crate) fn new(path: PathBuf, deprecated: Option<&str>) -> Self {
        Self {
            path,
            deprecated: deprecated.map(str::to_owned),
        }
    }
}

impl Context {
    /// `LORE_ROOT`, else `$HOME/lore`.
    pub fn from_env() -> Result<Self> {
        let hub = env::var_os("LORE_ROOT")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join("lore")))
            .ok_or_else(|| Error::msg("HOME is unset; set LORE_ROOT"))?;
        // A symlinked or relative hub must compare equal to its real path.
        let hub = canonical(&hub).unwrap_or(hub);
        Ok(Self { hub })
    }

    pub fn hub(&self) -> &Path {
        &self.hub
    }

    pub fn stub_dir(&self) -> PathBuf {
        stub_dir(self.hub())
    }

    pub fn stub_path(&self, slug: &str) -> PathBuf {
        stub_path(self.hub(), slug)
    }

    pub fn bundle_in_hub(&self, slug: &str) -> PathBuf {
        stub_dir(self.hub()).join(slug)
    }

    /// Nearest ancestor of `start` that is a bundle, holds one of
    /// `<dir>/{lore,notes,.notes}`, or points at one through a trusted
    /// `<dir>/{lore,notes,.notes}/POINTER`.
    pub(crate) fn locate_bundle(&self, start: &Path) -> Result<Option<Located>> {
        for dir in start.ancestors() {
            if dir.join(BUNDLE_MARKER).is_file() {
                reject_symlink(dir)?;
                let deprecated = self.deprecated_at(dir);
                warn_opt(deprecated);
                return Ok(Some(Located::new(dir.to_path_buf(), deprecated)));
            }
            let candidates = Mode::hybrid_candidates(dir);
            let bundles: Vec<&PathBuf> = candidates
                .iter()
                .filter(|path| path.join(BUNDLE_MARKER).is_file())
                .collect();
            if bundles.len() > 1 {
                let listed = bundles
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(Error::msg(format!(
                    "{}: more than one bundle ({listed}); keep one, named '{}'",
                    dir.display(),
                    HYBRID_DIRS[0]
                )));
            }
            if let Some(bundle) = bundles.first() {
                reject_symlink(bundle)?;
                let deprecated = deprecated_bundle_name(bundle);
                warn_opt(deprecated);
                return Ok(Some(Located::new((*bundle).clone(), deprecated)));
            }
            let mut pointers = Vec::new();
            for candidate in candidates {
                let pointer_path = candidate.join(POINTER);
                match fs::symlink_metadata(&pointer_path) {
                    Ok(_) => pointers.push(pointer_path),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(io_err(&pointer_path, e)),
                }
            }
            if pointers.len() > 1 {
                let listed = pointers
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(Error::msg(format!(
                    "{}: more than one POINTER ({listed})",
                    dir.display()
                )));
            }
            if let Some(pointer_path) = pointers.first() {
                let pointer: Pointer = parse_frontmatter(pointer_path)?;
                let at = pointer_path.display();
                if pointer.mode != Mode::External {
                    return Err(Error::msg(format!("{at}: POINTER mode must be external")));
                }
                if checked_slug(&pointer.slug).is_err() {
                    return Err(Error::msg(format!(
                        "{at}: invalid POINTER slug '{}'",
                        pointer.slug
                    )));
                }
                let bundle = self.stub_dir().join(&pointer.slug);
                if pointer.path != bundle {
                    return Err(Error::msg(format!(
                        "{at}: POINTER path must be {}",
                        bundle.display()
                    )));
                }
                if bundle.join(BUNDLE_MARKER).is_file() {
                    reject_symlink(&bundle)?;
                    let deprecated = pointer_path.parent().and_then(deprecated_bundle_name);
                    warn_opt(deprecated);
                    return Ok(Some(Located::new(bundle, deprecated)));
                }
                return Err(Error::msg(format!(
                    "{at}: {} is not a notes bundle",
                    bundle.display()
                )));
            }
        }
        Ok(None)
    }

    /// `path`'s deprecated hybrid name; an external hub bundle is keyed by its
    /// slug, so a bundle named `notes` under `<hub>/projects` is current.
    fn deprecated_at<'a>(&self, path: &'a Path) -> Option<&'a str> {
        if Mode::infer(path, self.hub()) == Mode::Hybrid {
            deprecated_bundle_name(path)
        } else {
            None
        }
    }
}

fn warn_opt(deprecated: Option<&str>) {
    if let Some(name) = deprecated {
        warn_deprecated_name(name);
    }
}

/// Refuse to follow a symlink at a directory or file we are about to write
/// through.
///
/// shortcut: the check is one lstat; a local process racing it could still
/// swap the entry. Same accepted limit as `fsutil.rs` (single-user bundles);
/// closing it needs descriptor-relative no-follow I/O.
pub(crate) fn reject_symlink(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(Error::msg(format!(
            "refusing to write through symlink {}",
            path.display()
        ))),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_err(path, e)),
    }
}

pub(crate) fn stub_dir(hub: &Path) -> PathBuf {
    hub.join("projects")
}

pub(crate) fn stub_path(hub: &Path, slug: &str) -> PathBuf {
    stub_dir(hub).join(format!("{slug}.md"))
}

pub(crate) fn valid_slug(slug: &str) -> bool {
    let mut chars = slug.chars();
    match chars.next() {
        Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

pub(crate) fn checked_slug(slug: &str) -> Result<()> {
    if valid_slug(slug) {
        Ok(())
    } else {
        Err(Error::msg(format!(
            "invalid slug '{slug}': use lowercase letters, digits, '-' or '_'"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn slugs_reject_traversal() {
        assert!(valid_slug("nix-config"));
        assert!(valid_slug("a1"));
        assert!(!valid_slug("../etc"));
        assert!(!valid_slug("Nix"));
        assert!(!valid_slug(""));
    }

    fn bundle(path: &Path) {
        fs::create_dir_all(path.join("backlog")).unwrap();
        fs::write(path.join(BUNDLE_MARKER), "").unwrap();
    }

    fn ctx(hub: &Path) -> Context {
        Context {
            hub: hub.to_path_buf(),
        }
    }

    #[test]
    fn locate_bundle_finds_repo_notes_from_the_root_and_below() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let repo = tmp.path().join("repo");
        let notes = repo.join(".notes");
        bundle(&notes);
        let deep = repo.join("src/deep");
        fs::create_dir_all(&deep).unwrap();
        assert_eq!(
            ctx(&hub).locate_bundle(&deep).unwrap().unwrap().path,
            notes.clone()
        );
        let located = ctx(&hub).locate_bundle(&repo).unwrap().unwrap();
        assert_eq!(located.path, notes);
        assert_eq!(located.deprecated.as_deref(), Some(".notes"));
        assert!(ctx(&hub).locate_bundle(tmp.path()).unwrap().is_none());
    }

    #[test]
    fn locate_bundle_finds_lore_and_notes_directories() {
        for name in ["lore", "notes"] {
            let tmp = TempDir::new().unwrap();
            let hub = tmp.path().join("hub");
            let repo = tmp.path().join("repo");
            let dir = repo.join(name);
            bundle(&dir);
            let deep = repo.join("src");
            fs::create_dir_all(&deep).unwrap();
            assert_eq!(
                ctx(&hub).locate_bundle(&deep).unwrap().unwrap().path,
                dir,
                "{name}"
            );
        }
    }

    #[test]
    fn locate_bundle_rejects_two_bundles_in_one_directory() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let repo = tmp.path().join("repo");
        bundle(&repo.join("lore"));
        bundle(&repo.join(".notes"));
        let err = ctx(&hub).locate_bundle(&repo).unwrap_err().to_string();
        assert!(err.contains("more than one bundle"), "{err}");
        assert!(err.contains("lore") && err.contains(".notes"), "{err}");
    }

    #[test]
    fn locate_bundle_prefers_the_directory_itself() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let outer = tmp.path().join("outer");
        let inner = outer.join("inner");
        bundle(&outer);
        bundle(&inner);
        assert_eq!(
            ctx(&hub).locate_bundle(&inner).unwrap().unwrap().path,
            inner
        );
        assert_eq!(
            ctx(&hub).locate_bundle(&outer).unwrap().unwrap().path,
            outer
        );
    }

    fn pointer(repo: &Path, mode: &str, slug: &str, target: &Path) -> PathBuf {
        let path = repo.join(".notes").join(POINTER);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            format!(
                "---\nmode: {mode}\nslug: {slug}\npath: {}\n---\n",
                target.display()
            ),
        )
        .unwrap();
        path
    }

    #[test]
    fn locate_bundle_follows_a_valid_pointer() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let hub_bundle = hub.join("projects/proj");
        bundle(&hub_bundle);
        let repo = tmp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        pointer(&repo, "external", "proj", &hub_bundle);
        let located = ctx(&hub).locate_bundle(&repo).unwrap().unwrap();
        assert_eq!(located.path, hub_bundle);
        assert_eq!(located.deprecated.as_deref(), Some(".notes"));
    }

    #[test]
    fn locate_bundle_does_not_deprecate_an_external_bundle_named_notes() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let hub_bundle = hub.join("projects/notes");
        bundle(&hub_bundle);
        let repo = tmp.path().join("repo");
        let dir = repo.join("lore");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(POINTER),
            format!(
                "---\nmode: external\nslug: notes\npath: {}\n---\n",
                hub_bundle.display()
            ),
        )
        .unwrap();

        let located = ctx(&hub).locate_bundle(&repo).unwrap().unwrap();
        assert_eq!(located.path, hub_bundle);
        assert_eq!(located.deprecated, None);
        // A bundle at the external path itself is not deprecated either.
        assert_eq!(
            ctx(&hub)
                .locate_bundle(&hub_bundle)
                .unwrap()
                .unwrap()
                .deprecated,
            None
        );
    }

    fn pointer_error(repo: &Path, hub: &Path) -> (PathBuf, String) {
        let path = repo.join(".notes").join(POINTER);
        let err = ctx(hub).locate_bundle(repo).unwrap_err().to_string();
        assert!(err.starts_with(&format!("{}:", path.display())), "{err}");
        (path, err)
    }

    #[test]
    fn locate_bundle_rejects_untrusted_pointer_fields() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let hub_bundle = hub.join("projects/proj");
        bundle(&hub_bundle);
        let repo = tmp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();

        pointer(&repo, "hybrid", "proj", &hub_bundle);
        let (_, err) = pointer_error(&repo, &hub);
        assert!(err.contains("POINTER mode"), "{err}");

        let outside = tmp.path().join("outside");
        bundle(&outside);
        pointer(&repo, "external", "proj", &outside);
        let (_, err) = pointer_error(&repo, &hub);
        assert!(err.contains("POINTER path"), "{err}");

        pointer(&repo, "external", "../evil", &hub_bundle);
        let (_, err) = pointer_error(&repo, &hub);
        assert!(err.contains("invalid POINTER slug"), "{err}");
    }

    #[test]
    fn locate_bundle_rejects_a_pointer_to_a_missing_bundle() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let repo = tmp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        pointer(&repo, "external", "gone", &hub.join("projects/gone"));
        let (_, err) = pointer_error(&repo, &hub);
        assert!(err.contains("is not a notes bundle"), "{err}");
    }

    #[test]
    fn locate_bundle_names_an_invalid_pointer() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let repo = tmp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        pointer(&repo, "external", "proj", &hub.join("projects/proj"));
        fs::write(repo.join(".notes/POINTER"), "not: [valid").unwrap();
        let (_, err) = pointer_error(&repo, &hub);
        assert!(!err.is_empty(), "{err}");
    }
}
