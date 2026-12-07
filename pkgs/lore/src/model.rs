use std::path::{Path, PathBuf};

use clap::ValueEnum;
use serde::{Deserialize, Serialize};

use crate::context::{checked_slug, stub_dir, stub_path};
use crate::error::{Error, Result};

pub const POINTER: &str = "POINTER";
pub const BUNDLE_MARKER: &str = "backlog/config.yml";
/// Accepted hybrid bundle directory names, preferred first. Only `lore` is
/// current; `notes` and `.notes` stay readable until migrated.
pub const HYBRID_DIRS: [&str; 3] = ["lore", "notes", ".notes"];
pub const DEPRECATED_HYBRID_DIRS: [&str; 2] = ["notes", ".notes"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Bundle lives in the code repo at <repo>/lore
    Hybrid,
    /// Bundle lives in the hub at projects/<slug>
    External,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Hybrid => "hybrid",
            Mode::External => "external",
        }
    }

    pub fn hybrid_path(repo: &Path) -> PathBuf {
        Self::hybrid_candidates(repo)
            .into_iter()
            .find(|dir| dir.join(BUNDLE_MARKER).is_file() || dir.join(POINTER).is_file())
            .unwrap_or_else(|| repo.join(HYBRID_DIRS[0]))
    }

    /// Every accepted hybrid directory under `repo`, preferred first.
    pub fn hybrid_candidates(repo: &Path) -> [PathBuf; HYBRID_DIRS.len()] {
        HYBRID_DIRS.map(|name| repo.join(name))
    }

    pub fn external_path(hub: &Path, slug: &str) -> PathBuf {
        stub_dir(hub).join(slug)
    }

    pub fn pointer_path(repo: &Path) -> PathBuf {
        Mode::hybrid_path(repo).join(POINTER)
    }

    pub fn infer(path: &Path, hub: &Path) -> Self {
        if path.starts_with(stub_dir(hub)) {
            Mode::External
        } else {
            Mode::Hybrid
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum NoteType {
    /// A plain observation
    Note,
    /// A trap you hit and its fix
    Gotcha,
    /// A repeatable procedure
    HowTo,
    /// A choice with context and consequences
    Decision,
    /// A requirement and design sketch
    Spec,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum Direction {
    Hub,
    Repo,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Stub {
    pub slug: String,
    pub mode: Mode,
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<PathBuf>,
    #[serde(default = "default_scope")]
    pub scope: String,
    /// Hosts that hold this bundle. Empty means legacy/local: it must exist
    /// here. `*` means every host; otherwise these host names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
    /// Where to find the bundle from another host (display only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// How `link`, `new`, and `move` set a stub's availability.
pub(crate) struct Availability<'a> {
    pub hosts: &'a [String],
    pub all_hosts: bool,
    pub url: Option<&'a str>,
}

/// `--all-hosts` wins, then the trimmed, deduped `--host` values, then
/// `default`. A wildcard swallows the other names.
pub(crate) fn resolve_hosts(
    hosts: &[String],
    all_hosts: bool,
    default: Vec<String>,
) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if !all_hosts {
        for host in hosts {
            let host = host.trim();
            if host.is_empty() {
                return Err(Error::msg("--host must not be empty"));
            }
            if !out.iter().any(|h| h == host) {
                out.push(host.to_string());
            }
        }
    }
    if all_hosts || out.iter().any(|host| host == "*") {
        return Ok(vec!["*".to_string()]);
    }
    Ok(if out.is_empty() { default } else { out })
}

/// `LORE_HOSTNAME`, else `/etc/hostname`, else `HOSTNAME`; trimmed, and a
/// blank value is skipped so an empty override falls back.
pub fn current_host() -> Option<String> {
    if let Some(host) = non_empty(std::env::var("LORE_HOSTNAME").ok()) {
        return Some(host);
    }
    non_empty(std::fs::read_to_string("/etc/hostname").ok())
        .or_else(|| non_empty(std::env::var("HOSTNAME").ok()))
}

fn non_empty(value: Option<String>) -> Option<String> {
    value
        .map(|host| host.trim().to_string())
        .filter(|host| !host.is_empty())
}

impl Stub {
    /// Whether the bundle is expected on `host`; a legacy stub without `hosts`
    /// is local.
    pub fn available_on(&self, host: Option<&str>) -> bool {
        self.hosts.is_empty()
            || self.hosts.iter().any(|h| h == "*")
            || host.is_some_and(|host| self.hosts.iter().any(|h| h == host))
    }

    /// The stub names other hosts and not this one. Without a hostname there
    /// is nothing to match, so the stub is not classified as remote.
    pub fn remote_on(&self, host: Option<&str>) -> bool {
        host.is_some() && !self.hosts.is_empty() && !self.available_on(host)
    }

    /// Why a remote stub cannot be used here, for CLI messages.
    pub fn elsewhere(&self) -> String {
        let hosts = self.hosts.join(", ");
        match &self.url {
            Some(url) => format!("not available on this host (hosts: {hosts}, url: {url})"),
            None => format!("not available on this host (hosts: {hosts})"),
        }
    }

    pub fn validate(&self, hub: &Path, slug: &str) -> Result<()> {
        let file = stub_path(hub, slug);
        checked_slug(&self.slug)?;
        if self.slug != slug {
            return Err(Error::msg(format!(
                "{}: slug '{}' does not match the file name",
                file.display(),
                self.slug
            )));
        }
        match self.mode {
            Mode::Hybrid => {
                let repo = self.repo.as_ref().ok_or_else(|| {
                    Error::msg(format!(
                        "{}: hybrid stub without a repo path",
                        file.display()
                    ))
                })?;
                if !Mode::hybrid_candidates(repo).contains(&self.path) {
                    return Err(Error::msg(format!(
                        "{}: hybrid path must be <repo>/lore (notes and .notes are deprecated)",
                        file.display()
                    )));
                }
            }
            Mode::External => {
                if self.path != Mode::external_path(hub, slug) {
                    return Err(Error::msg(format!(
                        "{}: external path must {}/projects/{slug}",
                        file.display(),
                        hub.display()
                    )));
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Pointer {
    pub mode: Mode,
    pub slug: String,
    pub path: PathBuf,
}

pub(crate) fn default_scope() -> String {
    "personal".to_string()
}

/// The deprecated bundle directory name `path` ends in, if any.
pub(crate) fn deprecated_bundle_name(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?;
    DEPRECATED_HYBRID_DIRS.contains(&name).then_some(name)
}

pub(crate) fn warn_deprecated_name(name: &str) {
    eprintln!(
        "warning: bundle uses the deprecated name '{name}'; run 'lore move --to repo --dir lore'"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn stub(slug: &str, mode: Mode, path: PathBuf, repo: Option<PathBuf>) -> Stub {
        Stub {
            slug: slug.to_string(),
            mode,
            path,
            repo,
            scope: default_scope(),
            hosts: Vec::new(),
            url: None,
        }
    }

    #[test]
    fn hosts_decide_whether_a_stub_is_available_here() {
        let base = stub("proj", Mode::External, PathBuf::from("/h/p"), None);
        assert!(!base.remote_on(Some("here"))); // legacy: local
        let mut wildcard = Stub {
            hosts: vec!["*".to_string()],
            ..base
        };
        assert!(!wildcard.remote_on(Some("here")));
        wildcard.hosts = vec!["here".to_string()];
        assert!(!wildcard.remote_on(Some("here")));
        wildcard.hosts = vec!["other".to_string(), "third".to_string()];
        assert!(wildcard.remote_on(Some("here")));
        assert_eq!(
            wildcard.elsewhere(),
            "not available on this host (hosts: other, third)"
        );
        wildcard.url = Some("https://e.test/x".to_string());
        assert_eq!(
            wildcard.elsewhere(),
            "not available on this host (hosts: other, third, url: https://e.test/x)"
        );
    }

    #[test]
    fn a_blank_hostname_is_skipped() {
        assert_eq!(non_empty(Some("  \n".to_string())), None);
        assert_eq!(
            non_empty(Some(" here \n".to_string())).as_deref(),
            Some("here")
        );
        assert_eq!(non_empty(None), None);
    }

    #[test]
    fn an_unknown_hostname_makes_a_stub_local_not_remote() {
        let mut remote = stub("proj", Mode::External, PathBuf::from("/h/p"), None);
        remote.hosts = vec!["other".to_string()];
        assert!(remote.remote_on(Some("here")));
        // With no hostname the stub is a local failure, not an info line.
        assert!(!remote.remote_on(None));
    }

    #[test]
    fn validate_accepts_a_hybrid_stub_at_lore() {
        let tmp = TempDir::new().unwrap();
        let repo = tmp.path().join("repo");
        let stub = stub(
            "proj",
            Mode::Hybrid,
            Mode::hybrid_path(&repo),
            Some(repo.clone()),
        );
        assert_eq!(stub.path, repo.join("lore"));
        assert!(stub.validate(tmp.path(), "proj").is_ok());
    }

    #[test]
    fn validate_accepts_the_deprecated_hybrid_names() {
        let tmp = TempDir::new().unwrap();
        let repo = tmp.path().join("repo");
        for name in ["notes", ".notes"] {
            let stub = stub("proj", Mode::Hybrid, repo.join(name), Some(repo.clone()));
            assert!(stub.validate(tmp.path(), "proj").is_ok(), "{name}");
        }
    }

    #[test]
    fn validate_accepts_an_external_stub_in_projects() {
        let tmp = TempDir::new().unwrap();
        let path = Mode::external_path(tmp.path(), "proj");
        let stub = stub("proj", Mode::External, path, None);
        assert!(stub.validate(tmp.path(), "proj").is_ok());
    }

    #[test]
    fn validate_rejects_a_hybrid_stub_without_a_repo() {
        let tmp = TempDir::new().unwrap();
        let repo = tmp.path().join("repo");
        let stub = stub("proj", Mode::Hybrid, Mode::hybrid_path(&repo), None);
        assert!(stub.validate(tmp.path(), "proj").is_err());
    }

    #[test]
    fn validate_rejects_a_hybrid_stub_at_another_directory() {
        let tmp = TempDir::new().unwrap();
        let repo = tmp.path().join("repo");
        let stub = stub("proj", Mode::Hybrid, repo.join("other"), Some(repo.clone()));
        assert!(stub.validate(tmp.path(), "proj").is_err());
    }

    fn marker(dir: &Path) {
        fs::create_dir_all(dir.join("backlog")).unwrap();
        fs::write(dir.join(BUNDLE_MARKER), "").unwrap();
    }

    #[test]
    fn hybrid_path_prefers_an_existing_dir_and_defaults_to_lore() {
        let tmp = TempDir::new().unwrap();
        let repo = tmp.path().join("repo");
        marker(&repo.join(".notes"));
        assert_eq!(Mode::hybrid_path(&repo), repo.join(".notes"));

        marker(&repo.join("notes"));
        assert_eq!(Mode::hybrid_path(&repo), repo.join("notes"));

        marker(&repo.join("lore"));
        assert_eq!(Mode::hybrid_path(&repo), repo.join("lore"));
        assert_eq!(deprecated_bundle_name(&repo.join("notes")), Some("notes"));
        assert_eq!(deprecated_bundle_name(&repo.join("lore")), None);
    }

    #[test]
    fn validate_rejects_an_external_stub_outside_projects() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("projects").join("other");
        let stub = stub("proj", Mode::External, path, None);
        assert!(stub.validate(tmp.path(), "proj").is_err());
    }

    #[test]
    fn validate_rejects_a_slug_that_differs_from_the_file_name() {
        let tmp = TempDir::new().unwrap();
        let repo = tmp.path().join("repo");
        let stub = stub(
            "other",
            Mode::Hybrid,
            Mode::hybrid_path(&repo),
            Some(repo.clone()),
        );
        let err = stub.validate(tmp.path(), "proj").unwrap_err();
        assert!(err.to_string().contains("does not match"), "{err}");
    }
}
