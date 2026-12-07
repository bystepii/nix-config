#![cfg(unix)]

use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const BIN: &str = env!("CARGO_BIN_EXE_newproj");

static NEXT: AtomicU32 = AtomicU32::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .subsec_nanos();
        let path = env::temp_dir().join(format!(
            "newproj-adopt-{label}-{}-{nanos}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn repo(&self) -> PathBuf {
        let repo = self.path().join("my-repo");
        fs::create_dir_all(&repo).unwrap();
        repo
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Write a fake `lore` on PATH and return the PATH value including it.
fn notes_on_path(temp: &TempDir, body: &str) -> String {
    let bin = temp.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let path = bin.join("lore");
    fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    match env::var_os("PATH") {
        Some(paths) => format!("{}:{}", bin.display(), paths.to_string_lossy()),
        None => bin.display().to_string(),
    }
}

fn adopt(temp: &TempDir, runtime: &Path, args: &[&str]) -> std::process::Output {
    let path = notes_on_path(temp, &format!("touch '{}'\n", runtime.display()));
    Command::new(BIN)
        .arg("adopt")
        .args(args)
        .env("PATH", path)
        .output()
        .unwrap()
}

#[test]
fn adopt_runs_new_then_move() {
    let temp = TempDir::new("ok");
    let repo = temp.repo();
    let log = temp.path().join("calls.log");
    let path = notes_on_path(
        &temp,
        &format!("printf '%s\\n' \"$@\" >> '{}'\n", log.display()),
    );

    let output = Command::new(BIN)
        .arg("adopt")
        .arg("--dir")
        .arg(&repo)
        .env("PATH", path)
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert_eq!(
        fs::read_to_string(&log).unwrap(),
        format!(
            "new\nmy-repo\nmove\nmy-repo\n--to\nrepo\n--repo\n{}\n",
            repo.display()
        )
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains(&format!(
            "adopted my-repo at {}",
            repo.join("lore").display()
        )),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn dry_run_mutates_nothing() {
    let temp = TempDir::new("dry");
    let repo = temp.repo();
    let sentinel = temp.path().join("called");

    let output = adopt(
        &temp,
        &sentinel,
        &["--dir", repo.to_str().unwrap(), "--dry-run"],
    );

    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(output.status.success(), "{stdout}");
    assert!(stdout.contains("lore new my-repo"), "{stdout}");
    assert!(
        stdout.contains(&format!(
            "lore move my-repo --to repo --repo '{}'",
            repo.display()
        )),
        "{stdout}"
    );
    assert!(!sentinel.exists());
    assert!(!repo.join(".notes").exists());
}

#[test]
fn dry_run_quotes_a_path_with_spaces() {
    let temp = TempDir::new("spaces");
    let repo = temp.path().join("my repo");
    fs::create_dir_all(&repo).unwrap();
    let sentinel = temp.path().join("called");

    let output = adopt(
        &temp,
        &sentinel,
        &["my-repo", "--dir", repo.to_str().unwrap(), "--dry-run"],
    );

    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(output.status.success(), "{stdout}");
    assert!(
        stdout.contains(&format!("--repo '{}'", repo.display())),
        "{stdout}"
    );
    assert!(!repo.join(".notes").exists());
}

#[test]
fn existing_bundle_fails() {
    let temp = TempDir::new("existing");
    let repo = temp.repo();
    fs::create_dir_all(repo.join(".notes")).unwrap();
    let sentinel = temp.path().join("called");

    let output = adopt(&temp, &sentinel, &["--dir", repo.to_str().unwrap()]);

    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("already"), "{stderr}");
    assert!(!sentinel.exists());
}
