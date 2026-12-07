use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::context::Context;
use crate::error::{io_err, Error, Result};
use crate::frontmatter::{all_stubs, load_stub, write_frontmatter};
use crate::fsutil::expand;
use crate::model::{current_host, Mode, Stub};
use crate::outln;
use crate::remote::sanitize_url;

pub(crate) fn cmd_clone(
    ctx: &Context,
    slug: Option<&str>,
    to: Option<&Path>,
    all: bool,
    no_host: bool,
    dry_run: bool,
) -> Result<()> {
    let mut cloned = false;
    if all {
        let mut failed = 0usize;
        for mut stub in all_stubs(ctx)? {
            if stub.url.is_none() {
                continue;
            }
            match clone_one(ctx, &mut stub, to, no_host, dry_run) {
                Ok(done) => cloned |= done,
                Err(e) => {
                    failed += 1;
                    outln!("fail {}: {e}", stub.slug);
                }
            }
        }
        if failed > 0 {
            return Err(Error::msg(format!("{failed} clone(s) failed")));
        }
    } else if let Some(slug) = slug {
        let mut stub = load_stub(ctx, slug)?;
        cloned = clone_one(ctx, &mut stub, to, no_host, dry_run)?;
    }
    if cloned {
        outln!("\nnext: lore index && lore status");
    }
    Ok(())
}

fn clone_one(
    ctx: &Context,
    stub: &mut Stub,
    to: Option<&Path>,
    no_host: bool,
    dry_run: bool,
) -> Result<bool> {
    let url = stub.url.as_deref().ok_or_else(|| {
        Error::msg(format!(
            "{}: no url recorded; run `lore link {} --url <url>`",
            stub.slug, stub.slug
        ))
    })?;
    let url = sanitize_url(url)?;
    let target = target_for(stub, to, &url)?;
    if dry_run {
        outln!("{}: git clone {url} {}", stub.slug, target.display());
        return Ok(false);
    }
    // An external bundle lives in the hub; its clone only brings the code repo.
    let (present, at) = match stub.mode {
        Mode::Hybrid => (stub.path.exists(), stub.path.clone()),
        Mode::External => (target.is_dir(), target.clone()),
    };
    if present {
        outln!("skip {}: already present at {}", stub.slug, at.display());
        if !no_host {
            record_host(ctx, stub)?;
        }
        return Ok(false);
    }
    if target.exists() {
        return Err(Error::msg(format!(
            "{} already exists; not overwriting. Move it aside or pass --to <dir>",
            target.display()
        )));
    }
    clone_repo(&url, &target)?;
    outln!("cloned {} -> {}", stub.slug, target.display());
    if !stub.path.exists() {
        outln!("cloned, but no bundle at {}", stub.path.display());
    }
    if !no_host {
        record_host(ctx, stub)?;
    }
    Ok(true)
}

/// The recorded repo, else `--to`, else `<HOME>/dev/<url repo name>`.
fn target_for(stub: &Stub, to: Option<&Path>, url: &str) -> Result<PathBuf> {
    if let Some(repo) = &stub.repo {
        return Ok(repo.clone());
    }
    if let Some(to) = to {
        return Ok(expand(to));
    }
    let name = repo_name(url)
        .ok_or_else(|| Error::msg(format!("cannot derive a repo name from {url}; pass --to")))?;
    let home = env::var_os("HOME").ok_or_else(|| Error::msg("HOME is unset; pass --to"))?;
    Ok(PathBuf::from(home).join("dev").join(name))
}

/// The last segment of a URL without `.git`, including `git@host:owner/repo`.
fn repo_name(url: &str) -> Option<&str> {
    let rest = url.trim().trim_end_matches('/');
    let name = rest.rsplit(['/', ':']).next()?.trim_end_matches(".git");
    (!name.is_empty()).then_some(name)
}

/// Add this host to the stub and save it, unless it is already covered.
fn record_host(ctx: &Context, stub: &mut Stub) -> Result<()> {
    if stub.hosts.iter().any(|host| host == "*") {
        return Ok(());
    }
    let Some(host) = current_host() else {
        return Ok(());
    };
    if stub.hosts.iter().any(|h| h == &host) {
        return Ok(());
    }
    stub.hosts.push(host);
    write_frontmatter(&ctx.stub_path(&stub.slug), stub)
}

fn clone_repo(url: &str, target: &Path) -> Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| io_err(parent, e))?;
    }
    let out = Command::new("git")
        .args(["clone", "--"])
        .arg(url)
        .arg(target)
        .output()
        .map_err(|e| Error::msg(format!("git clone: {e}")))?;
    if !out.status.success() {
        return Err(Error::msg(format!(
            "git clone failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repo_names_come_from_the_last_url_segment() {
        assert_eq!(repo_name("https://host/owner/repo.git"), Some("repo"));
        assert_eq!(repo_name("git@github.com:owner/repo.git"), Some("repo"));
        assert_eq!(repo_name("file:///tmp/x/src"), Some("src"));
    }
}
