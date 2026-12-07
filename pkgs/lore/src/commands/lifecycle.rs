use std::fs;
use std::path::{Path, PathBuf};

use crate::backlog::{prefix_for, Backlog, CommandBacklog};
use crate::context::{checked_slug, Context};
use crate::error::{io_err, Error, Result};
use crate::frontmatter::{parse_frontmatter, require_bundle, write_frontmatter};
use crate::fsutil::{canonical, expand};
use crate::model::{
    current_host, default_scope, resolve_hosts, Availability, Mode, Pointer, Stub, BUNDLE_MARKER,
};
use crate::outln;
use crate::remote::{origin_url, sanitize_url};

pub(crate) fn cmd_init(ctx: &Context) -> Result<()> {
    let hub = ctx.hub();
    let backlog = CommandBacklog;
    for sub in ["projects", "notes", "attachments", "diagrams"] {
        let dir = hub.join(sub);
        fs::create_dir_all(&dir).map_err(|e| io_err(&dir, e))?;
    }
    if !hub.join(BUNDLE_MARKER).is_file() {
        let name = hub.file_name().and_then(|n| n.to_str()).unwrap_or("lore");
        backlog.init(hub, name, "HUB")?;
    }
    outln!("hub: {}", hub.display());
    outln!("\n# commit it yourself:");
    if !hub.join(".git").is_dir() {
        outln!("git init -b main {}", hub.display());
    }
    outln!("git -C {} add -A", hub.display());
    outln!("git -C {} commit -m \"$(date -Iminutes)\"", hub.display());
    if !hub.join(".git").is_dir() {
        outln!("\n# no remote yet?");
        outln!(
            "gh repo create {} --private --source {} --push",
            hub.file_name().and_then(|n| n.to_str()).unwrap_or("lore"),
            hub.display()
        );
    }
    Ok(())
}

pub(crate) fn cmd_new(
    ctx: &Context,
    slug: &str,
    scope: &str,
    availability: Availability<'_>,
    backlog: &dyn Backlog,
) -> Result<()> {
    checked_slug(slug)?;
    if ctx.stub_path(slug).exists() {
        return Err(Error::msg(format!("{slug} is already registered")));
    }
    let dir = ctx.bundle_in_hub(slug);
    if dir.exists() {
        return Err(Error::msg(format!(
            "{} already exists; use `lore link {slug} --path {}`",
            dir.display(),
            dir.display()
        )));
    }
    fs::create_dir_all(dir.join("notes")).map_err(|e| io_err(&dir, e))?;
    // A relative LORE_ROOT would otherwise be recorded in the stub and then
    // rejected once the hub is canonicalized.
    let dir = canonical(&dir).unwrap_or(dir);
    if let Err(e) = backlog.init(&dir, slug, &prefix_for(slug)) {
        let _ = fs::remove_dir_all(&dir);
        return Err(e);
    }
    let stub = Stub {
        slug: slug.to_string(),
        mode: Mode::External,
        path: dir.clone(),
        repo: None,
        scope: scope.to_string(),
        // The hub is shared, so a new bundle is every host's by default.
        hosts: resolve_hosts(
            availability.hosts,
            availability.all_hosts,
            vec!["*".to_string()],
        )?,
        url: availability
            .url
            .map(sanitize_url)
            .transpose()?
            .filter(|url| !url.is_empty()),
    };
    write_frontmatter(&ctx.stub_path(slug), &stub)?;
    outln!("created hub-owned bundle: {}", dir.display());
    outln!("stub: {}", ctx.stub_path(slug).display());
    outln!("\n# later, once the repo exists:");
    outln!("lore move {slug} --to repo --repo <repo>");
    Ok(())
}

/// Everything `lore link` records beyond the slug.
pub(crate) struct LinkSpec<'a> {
    pub path: &'a Path,
    pub repo: Option<PathBuf>,
    pub mode: Option<Mode>,
    pub scope: Option<String>,
    pub availability: Availability<'a>,
    pub force: bool,
}

pub(crate) fn cmd_link(ctx: &Context, slug: &str, spec: LinkSpec<'_>) -> Result<()> {
    let LinkSpec {
        path,
        repo,
        mode,
        scope,
        availability,
        force,
    } = spec;
    let hub = ctx.hub();
    checked_slug(slug)?;
    let path = expand(path);
    require_bundle(ctx, &path)?;
    let path = canonical(&path)?;
    let hub_bundle = ctx.bundle_in_hub(slug);
    let mode = match mode {
        Some(mode) => mode,
        None => Mode::infer(&path, hub),
    };
    let repo = match (repo, mode) {
        (Some(repo), _) => Some(canonical(&expand(&repo))?),
        (None, Mode::Hybrid) => path.parent().map(Path::to_path_buf),
        (None, Mode::External) => None,
    };
    if mode == Mode::Hybrid && repo != path.parent().map(Path::to_path_buf) {
        return Err(Error::msg(
            "hybrid bundles derive their repo from <repo>/lore; drop --repo",
        ));
    }
    if mode == Mode::Hybrid
        && !Mode::hybrid_candidates(path.parent().unwrap_or(&path)).contains(&path)
    {
        return Err(Error::msg(format!(
            "hybrid bundles must live at <repo>/lore (notes and .notes are deprecated); got {}. \
             Put the bundle there, or keep it in the hub as external mode.",
            path.display()
        )));
    }
    if mode == Mode::External && path != hub_bundle {
        return Err(Error::msg(format!(
            "external mode means the bundle lives at {}; got {}",
            hub_bundle.display(),
            path.display()
        )));
    }
    let existing = ctx.stub_path(slug);
    if existing.exists() && !force {
        return Err(Error::msg(format!(
            "{} already exists; pass --force to replace it",
            existing.display()
        )));
    }
    let previous = parse_frontmatter::<Stub>(&existing).ok();
    let scope = scope
        .or_else(|| previous.as_ref().map(|s| s.scope.clone()))
        .unwrap_or_else(default_scope);
    // A relink must not drop another host's availability or the URL; --host
    // adds to what the stub already names.
    let mut wanted = previous
        .as_ref()
        .map(|s| s.hosts.clone())
        .unwrap_or_default();
    wanted.extend(availability.hosts.iter().cloned());
    let hosts = resolve_hosts(
        &wanted,
        availability.all_hosts,
        current_host().into_iter().collect(),
    )?;
    // A preserved URL from an older stub must be sanitized on relink too; a
    // relink with no new URL keeps what the stub already names.
    let previous_url = previous
        .as_ref()
        .and_then(|stub| stub.url.as_deref())
        .map(sanitize_url)
        .transpose()?
        .filter(|url| !url.is_empty());
    let url = availability
        .url
        .map(sanitize_url)
        .transpose()?
        .filter(|url| !url.is_empty())
        .or(previous_url)
        .or_else(|| repo.as_deref().and_then(origin_url));
    let stub = Stub {
        slug: slug.to_string(),
        mode,
        path,
        repo,
        scope,
        hosts,
        url,
    };
    if let (Mode::External, Some(repo)) = (mode, stub.repo.as_ref()) {
        let notes_dir = Mode::hybrid_path(repo);
        fs::create_dir_all(&notes_dir).map_err(|e| io_err(&notes_dir, e))?;
        write_frontmatter(
            &Mode::pointer_path(repo),
            &Pointer {
                mode: Mode::External,
                slug: slug.to_string(),
                path: stub.path.clone(),
            },
        )?;
    }
    write_frontmatter(&existing, &stub)?;
    outln!("linked {slug} ({}): {}", mode.as_str(), existing.display());
    Ok(())
}

pub(crate) fn cmd_unlink(ctx: &Context, slug: &str) -> Result<()> {
    checked_slug(slug)?;
    let file = ctx.stub_path(slug);
    if !file.exists() {
        return Err(Error::msg(format!("{slug} is not registered")));
    }
    fs::remove_file(&file).map_err(|e| io_err(&file, e))?;
    outln!("unlinked {slug}; its notes were not touched");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    struct FailingBacklog;

    impl Backlog for FailingBacklog {
        fn init(&self, _dir: &Path, _name: &str, _prefix: &str) -> Result<()> {
            Err(Error::msg("init failed"))
        }

        fn board(&self, _dir: &Path) -> Result<()> {
            Ok(())
        }
    }

    #[test]
    fn cmd_new_removes_the_bundle_when_backlog_init_fails() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        fs::create_dir_all(&hub).unwrap();
        let ctx = Context { hub };
        let err = cmd_new(
            &ctx,
            "proj",
            "personal",
            Availability {
                hosts: &[],
                all_hosts: false,
                url: None,
            },
            &FailingBacklog,
        )
        .unwrap_err();
        assert!(err.to_string().contains("init failed"), "{err}");
        assert!(!ctx.bundle_in_hub("proj").exists());
        assert!(!ctx.stub_path("proj").exists());
    }
}
