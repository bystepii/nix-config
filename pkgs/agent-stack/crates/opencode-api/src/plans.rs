//! Discovery of `<repo>/.agent/PLAN.md` files and their frontmatter.
//!
//! Shared by `agentctl plans` and the `steward` watcher.

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};

/// Frontmatter of a project plan, plus its display path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanHeader {
    pub project: String,
    pub status: String,
    pub needs_decision: bool,
    pub updated: String,
    /// Path relative to the discovery root when the plan lives under it.
    pub path: PathBuf,
}

impl Default for PlanHeader {
    fn default() -> Self {
        Self {
            project: "-".to_string(),
            status: "-".to_string(),
            needs_decision: false,
            updated: "-".to_string(),
            path: PathBuf::new(),
        }
    }
}

/// Find every `.agent/PLAN.md` under `root`, pruned and sorted by path.
pub fn discover(root: &Path) -> Result<Vec<PlanHeader>> {
    if !root.is_dir() {
        bail!("{} is not a directory", root.display());
    }

    let mut plans = Vec::new();
    let walk = walkdir::WalkDir::new(root)
        .into_iter()
        .filter_entry(|entry| !is_skipped(entry));

    for entry in walk.filter_map(Result::ok) {
        if !entry.file_type().is_file() || entry.file_name() != "PLAN.md" {
            continue;
        }
        let path = entry.path();
        if path.parent().and_then(Path::file_name) != Some(std::ffi::OsStr::new(".agent")) {
            continue;
        }

        // A plan being rewritten, or one that is not valid UTF-8, must not
        // abort the whole scan.
        let Ok(raw) = std::fs::read_to_string(path) else {
            continue;
        };
        let mut header = parse_frontmatter(&raw);
        header.path = path.strip_prefix(root).unwrap_or(path).to_path_buf();
        plans.push(header);
    }

    plans.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(plans)
}

fn is_skipped(entry: &walkdir::DirEntry) -> bool {
    if entry.depth() == 0 || !entry.file_type().is_dir() {
        return false;
    }
    matches!(
        entry.file_name().to_str(),
        Some(".git" | "node_modules" | "result" | ".direnv")
    )
}

/// Parse the YAML frontmatter of a `PLAN.md`.
///
/// A missing or malformed block yields defaults rather than an error: a plan
/// that is being edited mid-write must not break discovery.
pub fn parse_frontmatter(raw: &str) -> PlanHeader {
    let mut header = PlanHeader::default();
    let mut lines = raw.lines();
    if lines.next().map(str::trim) != Some("---") {
        return header;
    }

    let mut block = String::new();
    for line in lines {
        if line.trim() == "---" {
            break;
        }
        block.push_str(line);
        block.push('\n');
    }

    let Ok(parsed) = serde_yaml::from_str::<serde_yaml::Value>(&block) else {
        return header;
    };

    header.project = scalar(&parsed, "project");
    header.status = scalar(&parsed, "status");
    header.needs_decision = flag(&parsed, "needs_decision");
    header.updated = scalar(&parsed, "updated");
    header
}

fn scalar(value: &serde_yaml::Value, key: &str) -> String {
    match value.get(key) {
        Some(serde_yaml::Value::String(text)) => text.trim().to_string(),
        Some(serde_yaml::Value::Bool(flag)) => flag.to_string(),
        Some(serde_yaml::Value::Number(number)) => number.to_string(),
        Some(serde_yaml::Value::Null) | None => "-".to_string(),
        Some(other) => format!("{other:?}"),
    }
}

fn flag(value: &serde_yaml::Value, key: &str) -> bool {
    match value.get(key) {
        Some(serde_yaml::Value::Bool(flag)) => *flag,
        Some(serde_yaml::Value::String(text)) => matches!(text.trim(), "true" | "yes" | "y"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("opencode-api-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn parses_plan_frontmatter() {
        let raw = "---\nproject: nix-config/opencode\nstatus: active\nneeds_decision: false\nupdated: 2026-11-13\n---\n\n# Goal\n";
        let header = parse_frontmatter(raw);
        assert_eq!(header.project, "nix-config/opencode");
        assert_eq!(header.status, "active");
        assert!(!header.needs_decision);
        assert_eq!(header.updated, "2026-11-13");
    }

    #[test]
    fn parses_true_needs_decision() {
        let raw = "---\nproject: p\nneeds_decision: true\n---\n";
        assert!(parse_frontmatter(raw).needs_decision);
    }

    #[test]
    fn missing_frontmatter_yields_defaults() {
        let header = parse_frontmatter("# no frontmatter\n");
        assert_eq!(header.project, "-");
        assert_eq!(header.status, "-");
        assert!(!header.needs_decision);
        assert_eq!(header.updated, "-");
    }

    #[test]
    fn discover_prunes_and_reports_relative_paths() {
        let dir = temp_root("discover");
        for skipped in [".git", "node_modules", "result", ".direnv"] {
            let plan = dir.join(skipped).join(".agent").join("PLAN.md");
            std::fs::create_dir_all(plan.parent().expect("parent")).expect("mkdir");
            std::fs::write(&plan, "---\nproject: ignored\n---\n").expect("write plan");
        }
        let kept = dir.join("repo").join(".agent").join("PLAN.md");
        std::fs::create_dir_all(kept.parent().expect("parent")).expect("mkdir");
        std::fs::write(&kept, "---\nproject: kept\n---\n").expect("write plan");

        let plans = discover(&dir).expect("discover");
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].project, "kept");
        assert_eq!(plans[0].path, Path::new("repo/.agent/PLAN.md"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn discover_skips_unreadable_plans() {
        let dir = temp_root("unreadable");
        let bad = dir.join("bad").join(".agent").join("PLAN.md");
        std::fs::create_dir_all(bad.parent().expect("parent")).expect("mkdir");
        std::fs::write(&bad, [0xff, 0xfe]).expect("write invalid utf8");

        let kept = dir.join("repo").join(".agent").join("PLAN.md");
        std::fs::create_dir_all(kept.parent().expect("parent")).expect("mkdir");
        std::fs::write(&kept, "---\nproject: kept\n---\n").expect("write plan");

        let plans = discover(&dir).expect("discover");
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].project, "kept");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn discover_rejects_a_missing_root() {
        let error = discover(Path::new("/nonexistent/plan/root")).expect_err("must fail");
        assert!(error.to_string().contains("not a directory"));
    }
}
