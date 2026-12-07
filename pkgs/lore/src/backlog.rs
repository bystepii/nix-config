use std::path::Path;
use std::process::Command;

use crate::error::{Error, Result};
use crate::fsutil::canonical;
use crate::outln;

pub trait Backlog {
    fn init(&self, dir: &Path, name: &str, prefix: &str) -> Result<()>;
    fn board(&self, dir: &Path) -> Result<()>;
}

pub struct CommandBacklog;

impl Backlog for CommandBacklog {
    fn init(&self, dir: &Path, name: &str, prefix: &str) -> Result<()> {
        // A relative hub would otherwise be resolved twice by Backlog.md
        // (current_dir + BACKLOG_CWD) and point at a nonexistent nested path.
        let dir = canonical(dir).unwrap_or_else(|_| dir.to_path_buf());
        let status = Command::new("backlog")
            .current_dir(&dir)
            .env("BACKLOG_CWD", &dir)
            .args([
                "init",
                name,
                "--defaults",
                "--integration-mode",
                "none",
                "--task-prefix",
                prefix,
                "--no-git",
            ])
            .status()
            .map_err(|e| Error::msg(format!("cannot run backlog (is it on PATH?): {e}")))?;
        if status.success() {
            Ok(())
        } else {
            Err(Error::msg(format!(
                "backlog init failed in {}",
                dir.display()
            )))
        }
    }

    fn board(&self, dir: &Path) -> Result<()> {
        match Command::new("backlog")
            .current_dir(dir)
            .env("BACKLOG_CWD", dir)
            .args(["board"])
            .status()
        {
            Ok(s) if s.success() => Ok(()),
            Ok(_) => Err(Error::msg(format!(
                "backlog board failed in {}",
                dir.display()
            ))),
            Err(e) => {
                // Printed here so `lore board` output is unchanged; the caller counts.
                let msg = format!("cannot run backlog: {e}");
                outln!("({msg})");
                Err(Error::msg(msg))
            }
        }
    }
}

pub(crate) fn prefix_for(slug: &str) -> String {
    let mut prefix: String = slug
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .take(8)
        .collect::<String>()
        .to_uppercase();
    if prefix.is_empty() {
        prefix.push_str("NOTE");
    }
    if prefix.len() < 2 {
        prefix.push('X');
    }
    prefix
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_is_letters_only() {
        assert_eq!(prefix_for("nix-config"), "NIXCONFI");
        assert_eq!(prefix_for("123"), "NOTE");
        assert_eq!(prefix_for("a"), "AX");
    }
}
