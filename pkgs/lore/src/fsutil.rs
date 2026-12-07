use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{io_err, Error, Result};
use crate::model::POINTER;

pub(crate) fn expand(path: &Path) -> PathBuf {
    let Some(raw) = path.to_str() else {
        return path.to_path_buf();
    };
    match raw.strip_prefix("~/") {
        Some(rest) => env::var_os("HOME")
            .map(|h| PathBuf::from(h).join(rest))
            .unwrap_or_else(|| path.to_path_buf()),
        None => path.to_path_buf(),
    }
}

pub(crate) fn canonical(path: &Path) -> Result<PathBuf> {
    fs::canonicalize(path).map_err(|e| io_err(path, e))
}

pub enum Destination {
    Hub(PathBuf),
    Repo(PathBuf),
}

impl Destination {
    pub fn path(&self) -> &Path {
        match self {
            Destination::Hub(path) | Destination::Repo(path) => path,
        }
    }

    /// A repo destination may hold a lone `POINTER` from an earlier move.
    pub fn allow_pointer_only(&self) -> bool {
        matches!(self, Destination::Repo(_))
    }
}

/// A symlinked bundle root would copy and delete the link's target instead.
///
/// shortcut: roots are checked once, so a local process racing this move could
/// still swap an entry between the check and the copy. Closing that needs
/// descriptor-relative no-follow I/O (openat/O_NOFOLLOW); upgrade if bundles
/// ever live on a shared host or are owned by another user.
fn reject_symlink(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(Error::msg(format!(
            "refusing to move symlink {}",
            path.display()
        ))),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_err(path, e)),
    }
}

/// Copy everything from `src` into `dst`, then delete the source entries.
/// A failure while copying removes the destination (whole, when we created it)
/// and leaves `src` untouched. A lone stale `POINTER` is removed only after a
/// successful copy, so a failed move never loses it.
pub fn move_bundle(src: &Path, dst: Destination) -> Result<()> {
    let allow_pointer_only = dst.allow_pointer_only();
    let dst = dst.path();
    reject_symlink(src)?;
    reject_symlink(dst)?;
    let created = !dst.exists();
    let had_pointer = prepare_destination(dst, allow_pointer_only)?;
    fs::create_dir_all(dst).map_err(|e| io_err(dst, e))?;
    let mut copied: Vec<OsString> = Vec::new();
    let mut failure: Option<Error> = None;
    match fs::read_dir(src) {
        Err(e) => failure = Some(io_err(src, e)),
        Ok(entries) => {
            for entry in entries {
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(e) => {
                        failure = Some(io_err(src, e));
                        break;
                    }
                };
                let name = entry.file_name();
                if name == POINTER {
                    continue;
                }
                let to = dst.join(&name);
                if to.exists() {
                    failure = Some(Error::msg(format!("{} already exists", to.display())));
                    break;
                }
                if let Err(e) = copy_tree(&entry.path(), &to) {
                    failure = Some(e);
                    break;
                }
                copied.push(name);
            }
        }
    }
    if let Some(e) = failure {
        cleanup_failed(dst, created);
        return Err(e);
    }
    if had_pointer {
        let pointer = dst.join(POINTER);
        fs::remove_file(&pointer).map_err(|e| io_err(&pointer, e))?;
    }
    for name in &copied {
        remove_tree(&src.join(name))?;
    }
    Ok(())
}

/// Remove a failed move's destination: the whole tree when we created it,
/// otherwise everything except a lone stale `POINTER`.
fn cleanup_failed(dst: &Path, created: bool) {
    if created {
        let _ = fs::remove_dir_all(dst);
    } else if let Ok(entries) = fs::read_dir(dst) {
        for entry in entries.flatten() {
            if entry.file_name() != POINTER {
                let _ = remove_tree(&entry.path());
            }
        }
    }
}

/// True when `dir` holds exactly one entry and that entry is `POINTER`.
pub(crate) fn pointer_only(dir: &Path) -> bool {
    let Ok(mut entries) = fs::read_dir(dir) else {
        return false;
    };
    let first = entries.next();
    first.is_some()
        && entries.next().is_none()
        && first
            .and_then(std::result::Result::ok)
            .is_some_and(|entry| entry.file_name() == POINTER)
}

/// Returns whether the destination held a lone `POINTER` (left in place until
/// the copy succeeds).
fn prepare_destination(dst: &Path, allow_pointer_only: bool) -> Result<bool> {
    if !dst.exists() {
        return Ok(false);
    }
    if allow_pointer_only && pointer_only(dst) {
        Ok(true)
    } else {
        Err(Error::msg(format!(
            "{} already exists and is not empty",
            dst.display()
        )))
    }
}

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(from).map_err(|e| io_err(from, e))?;
    if meta.file_type().is_symlink() {
        return Err(Error::msg(format!(
            "refusing to copy symlink {}",
            from.display()
        )));
    }
    if meta.is_dir() {
        fs::create_dir_all(to).map_err(|e| io_err(to, e))?;
        for entry in fs::read_dir(from).map_err(|e| io_err(from, e))? {
            let entry = entry.map_err(|e| io_err(from, e))?;
            copy_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        fs::copy(from, to).map(|_| ()).map_err(|e| Error::Io {
            path: from.to_path_buf(),
            source: e,
        })
    }
}

fn remove_tree(path: &Path) -> Result<()> {
    if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
    .map_err(|e| io_err(path, e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn hub_destination_rejects_a_pointer_only_directory() {
        let tmp = TempDir::new().unwrap();
        let src = tmp.path().join("src");
        let dst = tmp.path().join("dst");
        write(&src.join("backlog/config.yml"), "x");
        write(&dst.join(POINTER), "pointer");
        assert!(move_bundle(&src, Destination::Hub(dst.clone())).is_err());
        assert!(dst.join(POINTER).is_file());
        assert!(src.join("backlog/config.yml").is_file());
    }

    #[test]
    fn repo_destination_accepts_a_pointer_only_directory() {
        let tmp = TempDir::new().unwrap();
        let src = tmp.path().join("src");
        let dst = tmp.path().join("dst");
        write(&src.join("notes/a.md"), "x");
        write(&src.join(POINTER), "stale");
        write(&dst.join(POINTER), "pointer");
        move_bundle(&src, Destination::Repo(dst.clone())).unwrap();
        assert!(dst.join("notes/a.md").is_file());
        assert!(!dst.join(POINTER).exists());
        assert!(!src.join("notes").exists());
    }

    #[test]
    fn destinations_reject_other_non_empty_directories() {
        for repo_dst in [false, true] {
            let tmp = TempDir::new().unwrap();
            let src = tmp.path().join("src");
            let dst = tmp.path().join("dst");
            write(&src.join("notes/a.md"), "x");
            write(&dst.join("notes/a.md"), "x");
            let destination = if repo_dst {
                Destination::Repo(dst.clone())
            } else {
                Destination::Hub(dst.clone())
            };
            assert!(move_bundle(&src, destination).is_err(), "repo={repo_dst}");
            assert!(dst.join("notes/a.md").is_file());
        }
    }

    #[cfg(unix)]
    #[test]
    fn move_bundle_refuses_a_symlink_and_removes_its_new_destination() {
        use std::os::unix::fs::symlink;

        let tmp = TempDir::new().unwrap();
        let src = tmp.path().join("src");
        let dst = tmp.path().join("dst");
        write(&src.join("notes/keep.md"), "x");
        symlink("keep.md", src.join("notes/link.md")).unwrap();
        let err = move_bundle(&src, Destination::Hub(dst.clone())).unwrap_err();
        assert!(err.to_string().contains("symlink"), "{err}");
        assert!(!dst.exists());
        assert!(src.join("notes/keep.md").is_file());
        assert!(fs::symlink_metadata(src.join("notes/link.md")).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn failed_copy_into_pointer_only_repo_destination_keeps_the_pointer() {
        use std::os::unix::fs::symlink;

        let tmp = TempDir::new().unwrap();
        let src = tmp.path().join("src");
        let dst = tmp.path().join("dst");
        write(&src.join("one.md"), "x");
        symlink("one.md", src.join("link.md")).unwrap();
        write(&dst.join(POINTER), "pointer");
        assert!(move_bundle(&src, Destination::Repo(dst.clone())).is_err());
        let names: Vec<OsString> = fs::read_dir(&dst)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![OsString::from(POINTER)]);
        assert!(src.join("one.md").is_file());
    }

    #[test]
    fn cleanup_failed_keeps_only_a_stale_pointer() {
        let tmp = TempDir::new().unwrap();
        let dst = tmp.path();
        write(&dst.join(POINTER), "stale");
        write(&dst.join("backlog/config.yml"), "x");
        write(&dst.join("notes/a.md"), "x");

        cleanup_failed(dst, false);

        let names: Vec<OsString> = fs::read_dir(dst)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![OsString::from(POINTER)]);
        assert_eq!(fs::read_to_string(dst.join(POINTER)).unwrap(), "stale");
    }

    #[test]
    fn cleanup_failed_removes_a_created_destination() {
        let tmp = TempDir::new().unwrap();
        let dst = tmp.path().join("moved");
        write(&dst.join("backlog/config.yml"), "x");

        cleanup_failed(&dst, true);

        assert!(!dst.exists());
    }

    #[cfg(unix)]
    #[test]
    fn move_bundle_refuses_symlink_roots() {
        use std::os::unix::fs::symlink;

        let tmp = TempDir::new().unwrap();
        let src = tmp.path().join("src");
        let dst = tmp.path().join("dst");
        let link = tmp.path().join("link");
        write(&src.join("backlog/config.yml"), "x");
        symlink(&src, &link).unwrap();

        let err = move_bundle(&link, Destination::Hub(dst.clone())).unwrap_err();
        assert!(err.to_string().contains("symlink"), "{err}");
        assert!(!dst.exists());
        assert!(src.join("backlog/config.yml").is_file());

        assert!(move_bundle(&src, Destination::Hub(link.clone())).is_err());
        assert!(src.join("backlog/config.yml").is_file());
    }
}
