use std::fs;
use std::path::{Path, PathBuf};

use crate::context::Context;
use crate::error::{io_err, Result};
use crate::frontmatter::parse_frontmatter;
use crate::model::{Mode, Pointer, Stub, BUNDLE_MARKER, HYBRID_DIRS};
use crate::outln;

mod backlog;
mod capture;
mod clone;
mod doctor;
mod inspect;
mod lifecycle;
mod note;
mod recall;
mod redact;
mod relocate;

pub(crate) use backlog::cmd_backlog;
pub(crate) use capture::cmd_capture;
pub(crate) use clone::cmd_clone;
pub(crate) use doctor::cmd_doctor;
pub(crate) use inspect::{cmd_board, cmd_bundle, cmd_index, cmd_list, cmd_resolve, cmd_status};
pub(crate) use lifecycle::{cmd_init, cmd_link, cmd_new, cmd_unlink, LinkSpec};
pub(crate) use note::cmd_note;
pub(crate) use recall::cmd_recall;
pub(crate) use redact::cmd_redact;
pub(crate) use relocate::cmd_move;

pub(crate) fn print_git(hub: &Path, repo: Option<&Path>) {
    outln!("\n# commit it yourself:");
    if let Some(repo) = repo {
        outln!("git -C {} add -A", repo.display());
        outln!("git -C {} commit -m \"$(date -Iminutes)\"", repo.display());
    }
    outln!("git -C {} add -A", hub.display());
    outln!("git -C {} commit -m \"$(date -Iminutes)\"", hub.display());
}

pub(crate) fn check_stub(ctx: &Context, stub: &Stub) -> Vec<String> {
    // Stub validation happens in `load_stub`; only the on-disk state is checked
    // here. A remote stub's bundle is absent by design: callers skip it (see
    // `Stub::remote_on`) instead of asking for these problems.
    let mut problems = Vec::new();
    if !stub.path.exists() {
        problems.push("bundle path does not exist".to_string());
    } else if !stub.path.join(BUNDLE_MARKER).is_file() {
        problems.push(format!("no {BUNDLE_MARKER}"));
    }
    match stub.mode {
        Mode::Hybrid => {
            if stub.repo.is_none() {
                problems.push("hybrid mode without a repo path".to_string());
            } else if !stub.repo.as_ref().is_some_and(|r| r.is_dir()) {
                problems.push("repo path does not exist".to_string());
            }
            let name = stub.path.file_name().and_then(|n| n.to_str());
            if !name.is_some_and(|name| HYBRID_DIRS.contains(&name)) {
                problems.push("hybrid bundle is not named lore".to_string());
            }
        }
        Mode::External => {
            if stub.path != ctx.bundle_in_hub(&stub.slug) {
                problems.push("external bundle is not in projects/<slug>".to_string());
            }
            if let Some(repo) = &stub.repo {
                let pointer = Mode::pointer_path(repo);
                if !pointer.is_file() {
                    problems.push(format!("missing {}", pointer.display()));
                } else {
                    match parse_frontmatter::<Pointer>(&pointer) {
                        Ok(p) => {
                            if p.slug != stub.slug {
                                problems.push("POINTER slug does not match the stub".to_string());
                            }
                            if p.mode != Mode::External {
                                problems.push("POINTER mode is not external".to_string());
                            }
                            if p.path != stub.path {
                                problems.push("POINTER path does not match the stub".to_string());
                            }
                        }
                        Err(e) => problems.push(format!("bad POINTER: {e}")),
                    }
                }
            }
        }
    }
    problems
}

pub(crate) fn orphans(ctx: &Context) -> Result<usize> {
    let dir = ctx.stub_dir();
    if !dir.is_dir() {
        return Ok(0);
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(&dir)
        .map_err(|e| io_err(&dir, e))?
        .filter_map(std::result::Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    entries.sort();
    let mut warnings = 0usize;
    for path in entries {
        let Some(slug) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !ctx.stub_path(slug).exists() {
            warnings += 1;
            outln!("warn {slug}: bundle directory without a stub");
        }
    }
    Ok(warnings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frontmatter::write_frontmatter;
    use tempfile::TempDir;

    fn bundle(path: &Path) {
        fs::create_dir_all(path.join("backlog")).unwrap();
        fs::write(path.join(BUNDLE_MARKER), "").unwrap();
    }

    fn external_stub(hub: &Path, slug: &str, repo: Option<PathBuf>) -> Stub {
        Stub {
            slug: slug.to_string(),
            mode: Mode::External,
            path: hub.join("projects").join(slug),
            repo,
            scope: "personal".to_string(),
            hosts: Vec::new(),
            url: None,
        }
    }

    #[test]
    fn orphans_reports_a_bundle_directory_without_a_stub() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        fs::create_dir_all(hub.join("projects").join("ghost")).unwrap();
        assert_eq!(orphans(&Context { hub }).unwrap(), 1);
    }

    #[test]
    fn check_stub_flags_an_external_stub_without_a_pointer() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let stub = external_stub(&hub, "proj", Some(tmp.path().join("repo")));
        bundle(&stub.path);
        fs::create_dir_all(stub.repo.as_ref().unwrap()).unwrap();
        let problems = check_stub(&Context { hub }, &stub);
        assert!(
            problems
                .iter()
                .any(|p| p.starts_with("missing ") && p.ends_with("POINTER")),
            "{problems:?}"
        );
    }

    #[test]
    fn check_stub_accepts_a_valid_external_stub_with_a_pointer() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let repo = tmp.path().join("repo");
        let stub = external_stub(&hub, "proj", Some(repo.clone()));
        bundle(&stub.path);
        fs::create_dir_all(&repo).unwrap();
        write_frontmatter(
            &Mode::pointer_path(&repo),
            &Pointer {
                mode: Mode::External,
                slug: "proj".to_string(),
                path: stub.path.clone(),
            },
        )
        .unwrap();
        let problems = check_stub(&Context { hub }, &stub);
        assert!(problems.is_empty(), "{problems:?}");
    }
}
