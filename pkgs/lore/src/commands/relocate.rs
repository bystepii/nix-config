use std::fs;
use std::path::{Path, PathBuf};

use crate::context::Context;
use crate::error::{io_err, Error, Result};
use crate::frontmatter::{load_stub, parse_frontmatter, require_bundle, write_frontmatter};
use crate::fsutil::{canonical, expand, move_bundle, pointer_only, Destination};
use crate::model::{
    current_host, resolve_hosts, Availability, Direction, Mode, Pointer, Stub, POINTER,
};
use crate::outln;
use crate::remote::origin_url;

use super::print_git;

pub(crate) fn cmd_move(
    ctx: &Context,
    slug: &str,
    to: Direction,
    repo: Option<PathBuf>,
    dir: &str,
    availability: Availability<'_>,
    dry_run: bool,
) -> Result<()> {
    let mut stub = load_stub(ctx, slug)?;
    let default_hosts = match to {
        Direction::Hub => vec!["*".to_string()],
        Direction::Repo => current_host().into_iter().collect(),
    };
    stub.hosts = resolve_hosts(availability.hosts, availability.all_hosts, default_hosts)?;
    let repo_override = match repo {
        Some(repo) => Some(canonical(&expand(&repo))?),
        None => None,
    };
    match to {
        Direction::Hub => {
            if stub.mode == Mode::External {
                outln!("{slug} is already hub-owned");
                return Ok(());
            }
            move_to_hub(ctx, slug, stub, repo_override, dry_run)?;
        }
        Direction::Repo => match stub.mode {
            Mode::External => move_to_repo(ctx, slug, stub, repo_override, dir, dry_run)?,
            Mode::Hybrid => rename_hybrid(ctx, slug, stub, repo_override, dir, dry_run)?,
        },
    }
    if dry_run {
        outln!("(dry run: nothing changed)");
    }
    Ok(())
}

fn move_to_hub(
    ctx: &Context,
    slug: &str,
    mut stub: Stub,
    repo_override: Option<PathBuf>,
    dry_run: bool,
) -> Result<()> {
    if let Some(override_repo) = &repo_override {
        if stub.repo.as_ref() != Some(override_repo) {
            return Err(Error::msg(
                "--repo must match the repo recorded in the stub",
            ));
        }
    }
    let src = stub.path.clone();
    require_bundle(ctx, &src)?;
    let dst = ctx.bundle_in_hub(slug);
    if src == dst {
        return Err(Error::msg("source and destination are the same"));
    }
    let repo = repo_override
        .or_else(|| stub.repo.clone())
        .or_else(|| src.parent().map(Path::to_path_buf))
        .ok_or_else(|| Error::msg("cannot infer the code repo; pass --repo"))?;
    outln!("move {} -> {}", src.display(), dst.display());
    if !dry_run {
        move_bundle(&src, Destination::Hub(dst.clone()))?;
        write_frontmatter(
            &src.join(POINTER),
            &Pointer {
                mode: Mode::External,
                slug: slug.to_string(),
                path: dst.clone(),
            },
        )?;
        stub.mode = Mode::External;
        stub.path = dst;
        stub.repo = Some(repo.clone());
        if stub.url.is_none() {
            stub.url = origin_url(&repo);
        }
        write_frontmatter(&ctx.stub_path(slug), &stub)?;
    }
    print_git(ctx.hub(), Some(&repo));
    Ok(())
}

fn move_to_repo(
    ctx: &Context,
    slug: &str,
    mut stub: Stub,
    repo_override: Option<PathBuf>,
    dir: &str,
    dry_run: bool,
) -> Result<()> {
    let src = stub.path.clone();
    require_bundle(ctx, &src)?;
    let repo = repo_override
        .or_else(|| stub.repo.clone())
        .ok_or_else(|| Error::msg("no repo recorded; pass --repo <path>"))?;
    if !repo.is_dir() {
        return Err(Error::msg(format!("{} is not a directory", repo.display())));
    }
    let dst = repo.join(dir);
    reject_other_candidates(&repo, &dst)?;
    outln!("move {} -> {}", src.display(), dst.display());
    if !dry_run {
        move_bundle(&src, Destination::Repo(dst.clone()))?;
        let _ = fs::remove_dir(&src);
        stub.mode = Mode::Hybrid;
        stub.path = dst.clone();
        stub.repo = Some(repo.clone());
        if stub.url.is_none() {
            stub.url = origin_url(&repo);
        }
        write_frontmatter(&ctx.stub_path(slug), &stub)?;
        remove_stale_pointers(&repo, &src, &dst)?;
    }
    print_git(ctx.hub(), Some(&repo));
    Ok(())
}

/// Rename a hybrid bundle from a deprecated name to `dir`.
fn rename_hybrid(
    ctx: &Context,
    slug: &str,
    mut stub: Stub,
    repo_override: Option<PathBuf>,
    dir: &str,
    dry_run: bool,
) -> Result<()> {
    let src = stub.path.clone();
    let repo = repo_override
        .or_else(|| stub.repo.clone())
        .ok_or_else(|| Error::msg("no repo recorded; pass --repo <path>"))?;
    if src.parent() != Some(repo.as_path()) {
        return Err(Error::msg(format!(
            "{slug} is at {}, outside the target repo {}",
            src.display(),
            repo.display()
        )));
    }
    let dst = repo.join(dir);
    if src == dst {
        outln!("{slug} is already repo-owned");
        return Ok(());
    }
    require_bundle(ctx, &src)?;
    // A second accepted bundle directory would make `lore bundle` ambiguous.
    for candidate in Mode::hybrid_candidates(&repo) {
        if candidate != src && candidate.exists() {
            return Err(Error::msg(format!(
                "{} already exists; move or remove it first",
                candidate.display()
            )));
        }
    }
    outln!("move {} -> {}", src.display(), dst.display());
    if !dry_run {
        move_bundle(&src, Destination::Repo(dst.clone()))?;
        remove_emptied(&src)?;
        stub.path = dst.clone();
        stub.repo = Some(repo.clone());
        if stub.url.is_none() {
            stub.url = origin_url(&repo);
        }
        write_frontmatter(&ctx.stub_path(slug), &stub)?;
        remove_stale_pointers(&repo, &src, &dst)?;
    }
    print_git(ctx.hub(), Some(&repo));
    Ok(())
}

/// A repo half-moved into `dst` must not already hold another bundle directory.
/// A lone `POINTER` is the residue of an earlier move and is allowed.
fn reject_other_candidates(repo: &Path, dst: &Path) -> Result<()> {
    for candidate in Mode::hybrid_candidates(repo) {
        if candidate != dst && candidate.is_dir() && !pointer_only(&candidate) {
            return Err(Error::msg(format!(
                "{} already exists; move or remove it first",
                candidate.display()
            )));
        }
    }
    Ok(())
}

/// `move_bundle` skips a source `POINTER`, so remove the emptied directory.
fn remove_emptied(dir: &Path) -> Result<()> {
    if pointer_only(dir) {
        fs::remove_dir_all(dir).map_err(|e| io_err(dir, e))?;
    } else {
        let _ = fs::remove_dir(dir);
    }
    Ok(())
}

/// Drop lone-`POINTER` directories left under `repo` by earlier moves of this
/// bundle.
fn remove_stale_pointers(repo: &Path, old: &Path, new: &Path) -> Result<()> {
    for candidate in Mode::hybrid_candidates(repo) {
        if candidate == new || !pointer_only(&candidate) {
            continue;
        }
        let pointer = candidate.join(POINTER);
        let stale = parse_frontmatter::<Pointer>(&pointer)
            .is_ok_and(|pointer| pointer.path == old || pointer.path == new);
        if stale {
            fs::remove_dir_all(&candidate).map_err(|e| io_err(&candidate, e))?;
        }
    }
    Ok(())
}
