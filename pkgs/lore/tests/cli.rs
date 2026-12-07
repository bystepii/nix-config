use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use tempfile::TempDir;

fn lore() -> Command {
    let mut cmd = Command::cargo_bin("lore").expect("binary");
    // A user's `url.<base>.insteadOf` must not rewrite the suite's file:// URLs,
    // including inside the `git clone` that `lore clone` spawns.
    cmd.env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null");
    cmd
}

fn bundle(dir: &Path) -> PathBuf {
    fs::create_dir_all(dir.join("backlog")).unwrap();
    fs::write(dir.join("backlog/config.yml"), "project_name: test\n").unwrap();
    dir.to_path_buf()
}

fn repo_bundle(root: &Path) -> PathBuf {
    let repo = root.join("repo");
    fs::create_dir_all(&repo).unwrap();
    bundle(&repo.join(".notes"))
}

fn run(hub: &Path, args: &[&str]) -> assert_cmd::assert::Assert {
    let mut cmd = lore();
    cmd.env("LORE_ROOT", hub).args(args);
    cmd.assert()
}

/// `lore <args>` as a named host, so `hosts:` availability is deterministic.
fn run_as(hub: &Path, host: &str, args: &[&str]) -> assert_cmd::assert::Assert {
    let mut cmd = lore();
    cmd.env("LORE_ROOT", hub)
        .env("LORE_HOSTNAME", host)
        .args(args);
    cmd.assert()
}

#[test]
fn link_and_resolve_a_repo_bundle() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let bundle = repo_bundle(tmp.path());

    run(&hub, &["link", "demo", "--path", bundle.to_str().unwrap()]).success();
    let out = run(&hub, &["resolve", "demo"]).success();
    let stdout = String::from_utf8(out.get_output().stdout.clone()).unwrap();
    assert_eq!(PathBuf::from(stdout.trim()), bundle);
    run(&hub, &["status"]).success();
}

#[test]
fn link_rejects_a_hybrid_bundle_not_named_lore() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let bundle = bundle(&tmp.path().join("repo/other"));

    let out = run(&hub, &["link", "demo", "--path", bundle.to_str().unwrap()]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(stderr.contains("lore"), "stderr was: {stderr}");
}

#[test]
fn move_round_trip_keeps_task_files_and_pointer() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(repo.join(".notes/backlog/tasks")).unwrap();
    fs::write(repo.join(".notes/backlog/config.yml"), "project_name: t\n").unwrap();
    fs::write(repo.join(".notes/backlog/tasks/demo-1 - t.md"), "task body").unwrap();

    run(
        &hub,
        &[
            "link",
            "demo",
            "--path",
            repo.join(".notes").to_str().unwrap(),
        ],
    )
    .success();

    run(&hub, &["move", "demo", "--to", "hub"]).success();
    assert_eq!(
        fs::read_to_string(hub.join("projects/demo/backlog/tasks/demo-1 - t.md")).unwrap(),
        "task body"
    );
    assert!(repo.join(".notes/POINTER").is_file());
    run(&hub, &["status"]).success();

    // The repo side now holds only POINTER; moving back must accept that and
    // land in the default `lore/` directory.
    run(&hub, &["move", "demo", "--to", "repo"]).success();
    assert_eq!(
        fs::read_to_string(repo.join("lore/backlog/tasks/demo-1 - t.md")).unwrap(),
        "task body"
    );
    assert!(!repo.join("lore/POINTER").exists());
    assert!(!repo.join(".notes").exists());
    run(&hub, &["status"]).success();
}

#[cfg(unix)]
fn fake_backlog_dir(tmp: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let dir = tmp.join("fakebin");
    fs::create_dir_all(&dir).unwrap();
    let script = dir.join("backlog");
    fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

#[cfg(unix)]
fn run_with_path(hub: &Path, bin: &Path, args: &[&str]) -> assert_cmd::assert::Assert {
    let path = std::env::var("PATH").unwrap_or_default();
    let mut cmd = lore();
    cmd.env("LORE_ROOT", hub)
        .env("PATH", format!("{}:{path}", bin.display()))
        .args(args);
    cmd.assert()
}

#[cfg(unix)]
#[test]
fn move_to_repo_defaults_to_the_lore_directory() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let bin = fake_backlog_dir(tmp.path());

    run_with_path(&hub, &bin, &["new", "demo"]).success();
    // The fake `backlog init` writes nothing; give the new bundle its marker.
    bundle(&hub.join("projects/demo"));
    run_with_path(
        &hub,
        &bin,
        &[
            "move",
            "demo",
            "--to",
            "repo",
            "--repo",
            repo.to_str().unwrap(),
        ],
    )
    .success();

    assert!(repo.join("lore/backlog/config.yml").is_file());
    assert!(!repo.join(".notes").exists());
    let out = stdout_of(run(&hub, &["resolve", "demo"]).success());
    assert_eq!(PathBuf::from(out.trim()), repo.join("lore"));
    run(&hub, &["status"]).success();
}

#[test]
fn deprecated_bundle_names_still_resolve_with_a_warning() {
    for name in [".notes", "notes"] {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        fs::create_dir_all(&hub).unwrap();
        let repo = tmp.path().join("repo");
        let dir = bundle(&repo.join(name));

        let out = run_in(&repo, &hub, &["bundle"]).success();
        let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
        assert!(stderr.contains("deprecated name"), "{name}: {stderr}");
        assert_eq!(PathBuf::from(stdout_of(out).trim()), dir, "{name}");
    }
}

#[test]
fn move_renames_a_deprecated_bundle_to_lore() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let repo = tmp.path().join("repo");
    let notes = bundle(&repo.join(".notes"));
    fs::write(notes.join("keep.md"), "keep\n").unwrap();

    run(&hub, &["link", "demo", "--path", notes.to_str().unwrap()]).success();
    run(&hub, &["move", "demo", "--to", "repo", "--dir", "lore"]).success();

    let lore = repo.join("lore");
    assert!(!notes.exists());
    assert!(lore.join("backlog/config.yml").is_file());
    assert_eq!(fs::read_to_string(lore.join("keep.md")).unwrap(), "keep\n");
    let out = stdout_of(run(&hub, &["resolve", "demo"]).success());
    assert_eq!(PathBuf::from(out.trim()), lore);
    run(&hub, &["status"]).success();
}

#[test]
fn move_rejects_another_bundle_directory_beside_the_renamed_one() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let repo = tmp.path().join("repo");
    let notes = bundle(&repo.join(".notes"));
    bundle(&repo.join("notes"));

    run(&hub, &["link", "demo", "--path", notes.to_str().unwrap()]).success();
    let out = run(&hub, &["move", "demo", "--to", "repo", "--dir", "lore"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(stderr.contains("already exists"), "{stderr}");
    assert!(notes.join("backlog/config.yml").is_file());
    assert!(!repo.join("lore").exists());
}

#[test]
fn deprecated_bundle_root_warns_when_it_is_the_working_directory() {
    for name in [".notes", "notes"] {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        fs::create_dir_all(&hub).unwrap();
        let repo = tmp.path().join("repo");
        let dir = bundle(&repo.join(name));

        let out = run_in(&dir, &hub, &["bundle"]).success();
        let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
        assert!(stderr.contains("deprecated name"), "{name}: {stderr}");
        assert_eq!(PathBuf::from(stdout_of(out).trim()), dir, "{name}");
    }
}

#[test]
fn list_and_index_warn_about_a_deprecated_bundle() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let repo = tmp.path().join("repo");
    let notes = bundle(&repo.join(".notes"));
    fs::create_dir_all(hub.join("projects")).unwrap();
    fs::write(
        hub.join("projects/demo.md"),
        format!(
            "---\nslug: demo\nmode: hybrid\npath: {}\nrepo: {}\nscope: personal\n---\n",
            notes.display(),
            repo.display()
        ),
    )
    .unwrap();

    for args in [&["list"][..], &["index"][..]] {
        let out = run(&hub, args).success();
        let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
        assert!(stderr.contains("deprecated name"), "{args:?}: {stderr}");
    }
    assert!(hub.join("PROJECTS.md").is_file());
}

#[test]
fn doctor_strict_fails_on_a_deprecated_bundle_with_no_findings() {
    for name in [".notes", "notes"] {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        fs::create_dir_all(&hub).unwrap();
        let repo = tmp.path().join("repo");
        let dir = bundle(&repo.join(name));

        let out = run_in(&dir, &hub, &["doctor"]).success();
        let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
        assert!(stderr.contains("deprecated name"), "{name}: {stderr}");
        run_in(&dir, &hub, &["doctor", "--strict"]).failure();
    }
}

#[test]
fn status_strict_fails_on_a_deprecated_bundle_name() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let repo = tmp.path().join("repo");
    let notes = bundle(&repo.join(".notes"));

    run(&hub, &["link", "demo", "--path", notes.to_str().unwrap()]).success();
    run(&hub, &["status"]).success();
    run(&hub, &["status", "--strict"]).failure();
}

#[test]
fn external_bundle_named_notes_is_not_deprecated() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let ext = bundle(&hub.join("projects/notes"));
    pointer_at(&repo, "lore", "external", "notes", &ext);
    fs::write(
        hub.join("projects/notes.md"),
        format!(
            "---\nslug: notes\nmode: external\npath: {}\nrepo: {}\nscope: personal\n---\n",
            ext.display(),
            repo.display()
        ),
    )
    .unwrap();

    let out = run(&hub, &["list"]).success();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(!stderr.contains("deprecated"), "{stderr}");
    run(&hub, &["status", "--strict"]).success();

    let out = run_in(&ext, &hub, &["doctor", "--strict"]).success();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(!stderr.contains("deprecated"), "{stderr}");
}

#[test]
fn pointer_in_a_deprecated_directory_warns_and_fails_strict() {
    for name in [".notes", "notes"] {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let repo = tmp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        let ext = bundle(&hub.join("projects/ext"));
        pointer_at(&repo, name, "external", "ext", &ext);

        let out = run_in(&repo, &hub, &["bundle"]).success();
        let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
        assert!(stderr.contains("deprecated name"), "{name}: {stderr}");
        assert_eq!(PathBuf::from(stdout_of(out).trim()), ext, "{name}");

        fs::write(
            hub.join("projects/ext.md"),
            format!(
                "---\nslug: ext\nmode: external\npath: {}\nrepo: {}\nscope: personal\n---\n",
                ext.display(),
                repo.display()
            ),
        )
        .unwrap();
        run(&hub, &["status"]).success();
        run(&hub, &["status", "--strict"]).failure();
        run_in(&repo, &hub, &["doctor", "--strict"]).failure();
    }
}

#[test]
fn two_hybrid_bundle_directories_are_refused() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let repo = tmp.path().join("repo");
    bundle(&repo.join("lore"));
    bundle(&repo.join(".notes"));

    let out = run_in(&repo, &hub, &["bundle"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(stderr.contains("more than one bundle"), "{stderr}");
}

#[test]
fn doctor_accepts_links_into_the_repo_and_flags_missing_ones() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let repo = tmp.path().join("repo");
    let bundle = bundle(&repo.join("lore"));
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/foo.rs"), "fn main() {}\n").unwrap();
    write_note(
        &bundle,
        "a.md",
        "title: A\n",
        "[foo](../../src/foo.rs) and [gone](../../src/gone.rs)\n",
    );

    let stdout = stdout_of(run_in(&repo, &hub, &["doctor"]).success());
    assert!(!stdout.contains("foo.rs"), "{stdout}");
    assert!(stdout.contains("dangling link"), "{stdout}");
    assert!(stdout.contains("gone.rs"), "{stdout}");
}

#[test]
fn status_fails_on_a_corrupt_pointer() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(repo.join(".notes/backlog")).unwrap();
    fs::write(repo.join(".notes/backlog/config.yml"), "project_name: t\n").unwrap();

    run(
        &hub,
        &[
            "link",
            "demo",
            "--path",
            repo.join(".notes").to_str().unwrap(),
        ],
    )
    .success();
    run(&hub, &["move", "demo", "--to", "hub"]).success();
    fs::write(repo.join(".notes/POINTER"), "not: [valid").unwrap();

    run(&hub, &["status"]).failure();
}

#[test]
fn orphans_warn_by_default_and_fail_with_strict() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(hub.join("projects/orphan/backlog")).unwrap();
    fs::write(hub.join("projects/orphan/backlog/config.yml"), "x\n").unwrap();

    run(&hub, &["status"]).success();
    run(&hub, &["status", "--strict"]).failure();
    run(&hub, &["index"]).success();
}

#[test]
fn status_reports_a_remote_stub_as_unavailable_not_failed() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    write_stub(&hub, "far", &["other"], Some("https://e.test/far"));

    let stdout = stdout_of(run_as(&hub, "here", &["status"]).success());
    assert!(
        stdout.contains(
            "info far: not available on this host (hosts: other, url: https://e.test/far)"
        ),
        "{stdout}"
    );
    assert!(stdout.contains("1 unavailable"), "{stdout}");
    assert!(!stdout.contains("FAIL"), "{stdout}");
    // Unavailable is neither a failure nor a warning, so --strict stays green.
    run_as(&hub, "here", &["status", "--strict"]).success();
}

#[test]
fn list_shows_a_remote_stub_without_erroring() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    write_stub(&hub, "far", &["other"], Some("https://e.test/far"));

    let stdout = stdout_of(run_as(&hub, "here", &["list"]).success());
    assert!(stdout.contains("remote"), "{stdout}");
    assert!(stdout.contains("other"), "{stdout}");
    assert!(stdout.contains("https://e.test/far"), "{stdout}");
    assert!(!stdout.contains("NO"), "{stdout}");
}

#[test]
fn resolve_names_the_hosts_and_url_of_a_remote_stub() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    write_stub(&hub, "far", &["other", "third"], Some("https://e.test/far"));

    let out = run_as(&hub, "here", &["resolve", "far"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(
        stderr
            .contains("not available on this host (hosts: other, third, url: https://e.test/far)"),
        "{stderr}"
    );
}

#[test]
fn resolve_on_a_missing_local_bundle_appends_the_url() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    write_stub(&hub, "wild", &["*"], Some("https://e.test/wild"));

    let out = run_as(&hub, "here", &["resolve", "wild"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(stderr.contains("does not exist"), "{stderr}");
    assert!(stderr.contains("(url: https://e.test/wild)"), "{stderr}");
    assert!(!stderr.contains("not available"), "{stderr}");
}

#[test]
fn a_stub_for_this_host_or_the_wildcard_must_exist_here() {
    for hosts in [&["here"][..], &["*"][..]] {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        write_stub(&hub, "gone", hosts, None);

        let out = run_as(&hub, "here", &["status"]).failure();
        let stdout = String::from_utf8(out.get_output().stdout.clone()).unwrap();
        assert!(stdout.contains("FAIL gone"), "{hosts:?}: {stdout}");
        assert!(stdout.contains("0 unavailable"), "{hosts:?}: {stdout}");
        run_as(&hub, "here", &["status", "--strict"]).failure();
    }
}

#[test]
fn a_legacy_stub_without_hosts_still_fails_on_a_missing_path() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    write_stub(&hub, "gone", &[], None);

    let stdout = stdout_of(run_as(&hub, "here", &["status"]).failure());
    assert!(stdout.contains("FAIL gone"), "{stdout}");
    assert!(stdout.contains("1 failure(s)"), "{stdout}");
}

#[test]
fn index_writes_hosts_and_url_for_every_stub() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    stub(&hub, "here-proj");
    write_stub(&hub, "far", &["other", "third"], Some("https://e.test/far"));

    run_as(&hub, "here", &["index"]).success();
    let md = fs::read_to_string(hub.join("PROJECTS.md")).unwrap();
    assert!(
        md.contains("| Slug | Mode | Scope | Hosts | URL | Bundle |"),
        "{md}"
    );
    assert!(
        md.contains(
            "| far | external | personal | other, third | [https://e.test/far](https://e.test/far) |"
        ),
        "{md}"
    );
    assert!(
        md.contains("| here-proj | external | personal | local |  |"),
        "{md}"
    );
}

#[test]
fn doctor_and_recall_report_a_remote_stub_by_name() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    write_stub(&hub, "far", &["other"], None);

    for args in [
        &["doctor", "--slug", "far"][..],
        &["recall", "--slug", "far"][..],
    ] {
        let out = run_as(&hub, "here", args).failure();
        let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
        assert!(
            stderr.contains("not available on this host (hosts: other)"),
            "{args:?}: {stderr}"
        );
        assert!(!stderr.contains("not a notes bundle"), "{args:?}: {stderr}");
    }
    assert!(!hub.join("projects/far/INDEX.md").exists());
}

#[test]
fn stub_with_a_traversing_slug_is_refused() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(hub.join("projects")).unwrap();
    fs::write(
        hub.join("projects/evil.md"),
        "---\nslug: ../../escaped\nmode: external\npath: /tmp\n---\n",
    )
    .unwrap();

    run(&hub, &["list"]).failure();
    assert!(!tmp.path().join("escaped.md").exists());
}

#[test]
fn symlink_inside_a_bundle_is_refused() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let bundle = repo_bundle(tmp.path());
    let outside = tmp.path().join("outside.txt");
    fs::write(&outside, "secret").unwrap();
    std::os::unix::fs::symlink(&outside, bundle.join("link")).unwrap();

    run(&hub, &["link", "demo", "--path", bundle.to_str().unwrap()]).success();
    run(&hub, &["move", "demo", "--to", "hub"]).failure();
    assert!(!hub.join("projects/demo").exists());
    assert!(bundle.join("backlog/config.yml").is_file());
}

#[test]
fn external_link_with_repo_writes_pointer() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let ext = bundle(&hub.join("projects/ext"));
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();

    run(
        &hub,
        &[
            "link",
            "ext",
            "--path",
            ext.to_str().unwrap(),
            "--repo",
            repo.to_str().unwrap(),
        ],
    )
    .success();
    assert!(repo.join("lore/POINTER").is_file());
    run(&hub, &["status"]).success();
}

#[test]
fn move_to_hub_rejects_a_mismatched_repo() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let bundle = repo_bundle(tmp.path());
    let elsewhere = tmp.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();

    run(&hub, &["link", "demo", "--path", bundle.to_str().unwrap()]).success();
    run(
        &hub,
        &[
            "move",
            "demo",
            "--to",
            "hub",
            "--repo",
            elsewhere.to_str().unwrap(),
        ],
    )
    .failure();
    assert!(bundle.join("backlog/config.yml").is_file());
}

#[test]
fn failed_copy_into_pointer_only_destination_keeps_only_the_pointer() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let ext = bundle(&hub.join("projects/ext"));
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();

    run(
        &hub,
        &[
            "link",
            "ext",
            "--path",
            ext.to_str().unwrap(),
            "--repo",
            repo.to_str().unwrap(),
        ],
    )
    .success();
    assert!(repo.join("lore/POINTER").is_file());

    std::os::unix::fs::symlink(tmp.path().join("outside"), ext.join("link")).unwrap();
    run(&hub, &["move", "ext", "--to", "repo"]).failure();

    assert!(repo.join("lore/POINTER").is_file());
    assert!(!repo.join("lore/backlog").exists());
    assert!(ext.join("backlog/config.yml").is_file());
}

#[test]
fn dry_run_changes_nothing() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let bundle = repo_bundle(tmp.path());

    run(&hub, &["link", "demo", "--path", bundle.to_str().unwrap()]).success();
    run(&hub, &["move", "demo", "--to", "hub", "--dry-run"]).success();
    assert!(bundle.join("backlog/config.yml").is_file());
    assert!(!hub.join("projects/demo").exists());
}

fn stub(hub: &Path, slug: &str) -> PathBuf {
    let dir = hub.join("projects").join(slug);
    bundle(&dir);
    fs::write(
        hub.join("projects").join(format!("{slug}.md")),
        format!(
            "---\nslug: {slug}\nmode: external\npath: {}\nscope: personal\n---\n",
            dir.display()
        ),
    )
    .unwrap();
    dir
}

fn run_in(dir: &Path, hub: &Path, args: &[&str]) -> assert_cmd::assert::Assert {
    let mut cmd = lore();
    cmd.env("LORE_ROOT", hub).current_dir(dir).args(args);
    cmd.assert()
}

/// An external stub whose bundle directory may not exist, with optional
/// `hosts`/`url`. `hosts` empty keeps the legacy frontmatter.
fn write_stub(hub: &Path, slug: &str, hosts: &[&str], url: Option<&str>) {
    let dir = hub.join("projects").join(slug);
    fs::create_dir_all(hub.join("projects")).unwrap();
    let mut text = format!(
        "---\nslug: {slug}\nmode: external\npath: {}\n",
        dir.display()
    );
    if !hosts.is_empty() {
        let listed: Vec<String> = hosts.iter().map(|host| format!("\"{host}\"")).collect();
        text.push_str(&format!("hosts: [{}]\n", listed.join(", ")));
    }
    if let Some(url) = url {
        text.push_str(&format!("url: {url}\n"));
    }
    text.push_str("---\n");
    fs::write(hub.join("projects").join(format!("{slug}.md")), text).unwrap();
}

fn run_stdin(hub: &Path, args: &[&str], input: &str) -> assert_cmd::assert::Assert {
    let mut cmd = lore();
    cmd.env("LORE_ROOT", hub).args(args).write_stdin(input);
    cmd.assert()
}

fn stdout_of(out: assert_cmd::assert::Assert) -> String {
    String::from_utf8(out.get_output().stdout.clone()).unwrap()
}

#[test]
fn bundle_prints_the_repo_notes_bundle() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let notes = repo_bundle(tmp.path());

    let out = stdout_of(run_in(notes.parent().unwrap(), &hub, &["bundle"]).success());
    assert_eq!(PathBuf::from(out.trim()), notes);
}

#[test]
fn bundle_prints_a_plain_bundle_directory() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let dir = bundle(&tmp.path().join("proj"));

    let out = stdout_of(run_in(&dir, &hub, &["bundle"]).success());
    assert_eq!(PathBuf::from(out.trim()), dir);
}

#[test]
fn bundle_fails_outside_a_bundle() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let plain = tmp.path().join("plain");
    fs::create_dir_all(&plain).unwrap();

    let out = run_in(&plain, &hub, &["bundle"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(stderr.contains("not inside a notes bundle"), "{stderr}");
}

#[test]
fn bundle_follows_a_pointer_to_the_hub_bundle() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let ext = bundle(&hub.join("projects/ext"));
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    pointer(&repo, "external", "ext", &ext);

    let out = stdout_of(run_in(&repo, &hub, &["bundle"]).success());
    assert_eq!(PathBuf::from(out.trim()), ext);
}

#[test]
fn note_print_writes_nothing_and_prints_the_body() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let dir = stub(&hub, "proj");

    let out = run(
        &hub,
        &[
            "note",
            "Flaky test",
            "--slug",
            "proj",
            "--type",
            "gotcha",
            "--print",
        ],
    )
    .success();
    let out = stdout_of(out);
    assert!(out.contains("title: Flaky test"), "{out}");
    assert!(out.contains("type: gotcha"), "{out}");
    assert!(out.contains("slug: flaky-test"), "{out}");
    assert!(out.contains("# Gotcha: Flaky test"), "{out}");
    assert!(out.contains("## Symptom"), "{out}");
    assert!(!dir.join("notes").exists(), "--print wrote into the bundle");

    let out = stdout_of(run(&hub, &["note", "--slug", "proj", "--print"]).success());
    assert!(out.contains("# Note "), "{out}");
    assert!(!dir.join("notes").exists(), "--print wrote into the bundle");
}

#[test]
fn note_print_rejects_an_unknown_slug() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();

    let out = run(&hub, &["note", "Title", "--slug", "nope", "--print"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(stderr.contains("nope"), "{stderr}");
    assert!(!hub.join("projects").exists());
}

#[test]
fn note_print_without_a_bundle_writes_nothing() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let plain = tmp.path().join("plain");
    fs::create_dir_all(&plain).unwrap();

    let out = stdout_of(run_in(&plain, &hub, &["note", "Editor note", "--print"]).success());
    assert!(out.contains("# Editor note"), "{out}");
    assert!(!hub.exists());
    assert!(!plain.join("notes").exists());
}

#[test]
fn note_writes_a_dated_file_with_frontmatter() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let dir = stub(&hub, "proj");

    let out = stdout_of(run(&hub, &["note", "Fix: Flaky Test", "--slug", "proj"]).success());
    let path = PathBuf::from(out.trim());
    assert_eq!(path.parent(), Some(dir.join("notes").as_path()));
    let name = path.file_name().unwrap().to_str().unwrap().to_string();
    assert!(name.ends_with("-fix-flaky-test.md"), "{name}");
    let date = &name[..10];
    assert!(
        date.as_bytes()[4] == b'-' && date.as_bytes()[7] == b'-',
        "{name}"
    );

    let text = fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("---\n"), "{text}");
    assert!(text.contains(&format!("date: {date}")), "{text}");
    assert!(text.contains("type: note"), "{text}");
    assert!(text.contains("slug: fix-flaky-test"), "{text}");
    assert!(text.contains("# Fix: Flaky Test"), "{text}");
    assert_eq!(fs::read_dir(dir.join("notes")).unwrap().count(), 1);
}

#[test]
fn note_without_a_title_writes_a_timestamped_file() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let dir = stub(&hub, "proj");

    let out = stdout_of(run(&hub, &["note", "--slug", "proj"]).success());
    let path = PathBuf::from(out.trim());
    assert_eq!(path.parent(), Some(dir.join("notes").as_path()));
    let name = path.file_name().unwrap().to_str().unwrap().to_string();
    // <YYYY-MM-DD>-<HHMM>.md
    assert_eq!(name.len(), 18, "{name}");
    assert!(name.ends_with(".md"), "{name}");
    let stamp = &name[..15];
    assert_eq!(&stamp[4..5], "-");
    assert_eq!(&stamp[7..8], "-");
    assert_eq!(&stamp[10..11], "-");
    let date = &stamp[..10];
    let time = format!("{}:{}", &stamp[11..13], &stamp[13..15]);

    let text = fs::read_to_string(&path).unwrap();
    let title = text
        .lines()
        .find(|line| line.starts_with("title: "))
        .unwrap();
    assert_eq!(title, format!("title: Note {date} {time}"), "{text}");
    let heading = text.lines().find(|line| line.starts_with("# ")).unwrap();
    assert_eq!(heading, format!("# Note {date} {time}"), "{text}");
    assert!(text.contains(&format!("slug: {stamp}")), "{text}");
}

#[test]
fn note_without_a_bundle_uses_the_hub() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let plain = tmp.path().join("plain");
    fs::create_dir_all(&plain).unwrap();

    let out = stdout_of(run_in(&plain, &hub, &["note", "Hub note"]).success());
    let path = PathBuf::from(out.trim());
    assert_eq!(path.parent(), Some(hub.join("notes").as_path()));
    let name = path.file_name().unwrap().to_str().unwrap().to_string();
    assert!(name.ends_with("-hub-note.md"), "{name}");
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("# Hub note"), "{text}");
}

#[test]
fn note_without_a_bundle_or_hub_asks_for_lore_init() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let plain = tmp.path().join("plain");
    fs::create_dir_all(&plain).unwrap();

    let out = run_in(&plain, &hub, &["note", "nowhere"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(stderr.contains("lore init"), "{stderr}");
    assert!(!hub.exists());
}

#[test]
fn note_collisions_get_a_numeric_suffix() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let dir = stub(&hub, "proj");

    let first = stdout_of(run(&hub, &["note", "Same title", "--slug", "proj"]).success());
    let second = stdout_of(run(&hub, &["note", "Same title", "--slug", "proj"]).success());
    let first = PathBuf::from(first.trim());
    let second = PathBuf::from(second.trim());
    assert_ne!(first, second);
    assert!(
        second
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .ends_with("-same-title-2.md"),
        "{}",
        second.display()
    );
    assert_eq!(fs::read_dir(dir.join("notes")).unwrap().count(), 2);
}

#[test]
fn note_type_decision_writes_its_template() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    stub(&hub, "proj");

    let out = stdout_of(
        run(
            &hub,
            &["note", "Pick a db", "--slug", "proj", "--type", "decision"],
        )
        .success(),
    );
    let text = fs::read_to_string(out.trim()).unwrap();
    assert!(text.contains("type: decision"), "{text}");
    assert!(text.contains("# Decision: Pick a db"), "{text}");
    assert!(text.contains("## Context"), "{text}");
    assert!(text.contains("## Consequences"), "{text}");
}

#[test]
fn note_and_capture_resolve_the_same_bundle() {
    for layout in ["pointer", "notes", "dir"] {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        fs::create_dir_all(&hub).unwrap();
        let repo = tmp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        let b = match layout {
            "pointer" => {
                let ext = bundle(&hub.join("projects/ext"));
                pointer(&repo, "external", "ext", &ext);
                ext
            }
            "notes" => bundle(&repo.join(".notes")),
            _ => bundle(&repo),
        };
        let cwd = repo.join("src/deep");
        fs::create_dir_all(&cwd).unwrap();

        run_in(&cwd, &hub, &["capture", "same bundle"]).success();
        run_in(&cwd, &hub, &["note", "Same bundle"]).success();
        assert!(b.join("inbox.md").is_file(), "{layout}");
        assert_eq!(
            fs::read_dir(b.join("notes")).unwrap().count(),
            1,
            "{layout}"
        );
        assert!(!hub.join("inbox.md").exists(), "{layout}");
        assert!(!hub.join("notes").exists(), "{layout}");
    }
}

#[test]
fn capture_slug_appends_one_line_per_call() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let dir = stub(&hub, "proj");

    run(&hub, &["capture", "--slug", "proj", "first   entry"]).success();
    run(&hub, &["capture", "--slug", "proj", "second\nentry"]).success();

    let text = fs::read_to_string(dir.join("inbox.md")).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert!(lines[0].starts_with("- "), "{text}");
    assert!(lines[0].ends_with(" first   entry"), "{text}");
    assert!(lines[1].ends_with(" second entry"), "{text}");
}

#[test]
fn capture_hub_writes_the_hub_inbox_and_conflicts_with_slug() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    stub(&hub, "proj");

    run(&hub, &["capture", "--hub", "hub note"]).success();
    let text = fs::read_to_string(hub.join("inbox.md")).unwrap();
    assert!(text.contains(" hub note"), "{text}");
    run(&hub, &["capture", "--hub", "--slug", "proj", "x"]).failure();
}

#[test]
fn capture_uses_the_repo_notes_bundle_from_the_repo_root() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let notes = repo_bundle(tmp.path());
    let repo = notes.parent().unwrap();

    let out = run_in(repo, &hub, &["capture", "from the root"]).success();
    let text = fs::read_to_string(notes.join("inbox.md")).unwrap();
    assert!(text.contains(" from the root"), "{text}");
    assert_eq!(
        stdout_of(out),
        format!("captured -> {}\n", notes.join("inbox.md").display())
    );
    assert!(!hub.join("inbox.md").exists());
}

#[test]
fn capture_uses_the_repo_notes_bundle_from_a_nested_directory() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let notes = repo_bundle(tmp.path());
    let deep = notes.parent().unwrap().join("src/deep");
    fs::create_dir_all(&deep).unwrap();

    run_in(&deep, &hub, &["capture", "from nested"]).success();
    let text = fs::read_to_string(notes.join("inbox.md")).unwrap();
    assert!(text.contains(" from nested"), "{text}");
    assert!(!hub.join("inbox.md").exists());
}

fn pointer(repo: &Path, mode: &str, slug: &str, target: &Path) {
    pointer_at(repo, ".notes", mode, slug, target);
}

fn pointer_at(repo: &Path, name: &str, mode: &str, slug: &str, target: &Path) {
    let dir = repo.join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("POINTER"),
        format!(
            "---\nmode: {mode}\nslug: {slug}\npath: {}\n---\n",
            target.display()
        ),
    )
    .unwrap();
}

#[test]
fn capture_follows_a_pointer_to_the_hub_bundle() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let ext = bundle(&hub.join("projects/ext"));
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    pointer(&repo, "external", "ext", &ext);

    run_in(&repo, &hub, &["capture", "via pointer"]).success();
    let text = fs::read_to_string(ext.join("inbox.md")).unwrap();
    assert!(text.contains(" via pointer"), "{text}");
    assert!(!repo.join(".notes/inbox.md").exists());
}

#[test]
fn capture_rejects_a_pointer_outside_the_hub() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let outside = bundle(&tmp.path().join("outside"));
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    pointer(&repo, "external", "ext", &outside);

    let out = run_in(&repo, &hub, &["capture", "escaped"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(
        stderr.contains(&repo.join(".notes/POINTER").display().to_string()),
        "{stderr}"
    );
    assert!(stderr.contains("POINTER path"), "{stderr}");
    assert!(!outside.join("inbox.md").exists());
    assert!(!hub.join("inbox.md").exists());
}

#[test]
fn capture_rejects_a_hybrid_pointer() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let ext = bundle(&hub.join("projects/ext"));
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    pointer(&repo, "hybrid", "ext", &ext);

    let out = run_in(&repo, &hub, &["capture", "nope"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(
        stderr.contains(&repo.join(".notes/POINTER").display().to_string()),
        "{stderr}"
    );
    assert!(stderr.contains("POINTER mode"), "{stderr}");
    assert!(!ext.join("inbox.md").exists());
}

#[cfg(unix)]
#[test]
fn capture_rejects_a_symlinked_pointer_bundle() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let target = bundle(&tmp.path().join("outside"));
    fs::create_dir_all(hub.join("projects")).unwrap();
    std::os::unix::fs::symlink(&target, hub.join("projects/ext")).unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    pointer(&repo, "external", "ext", &hub.join("projects/ext"));

    let out = run_in(&repo, &hub, &["capture", "escaped"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(
        stderr.contains(&format!(
            "refusing to write through symlink {}",
            hub.join("projects/ext").display()
        )),
        "{stderr}"
    );
    assert!(!target.join("inbox.md").exists());
    assert!(!hub.join("projects/ext/inbox.md").exists());
}

#[cfg(unix)]
fn symlinked_stub(hub: &Path, target: &Path) {
    let path = hub.join("projects/ext");
    fs::create_dir_all(hub.join("projects")).unwrap();
    std::os::unix::fs::symlink(target, &path).unwrap();
    fs::write(
        hub.join("projects/ext.md"),
        format!(
            "---\nslug: ext\nmode: external\npath: {}\n---\n",
            path.display()
        ),
    )
    .unwrap();
}

#[cfg(unix)]
#[test]
fn capture_slug_rejects_a_symlinked_bundle() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let target = bundle(&tmp.path().join("outside"));
    symlinked_stub(&hub, &target);

    let out = run(&hub, &["capture", "--slug", "ext", "escaped"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(
        stderr.contains(&format!(
            "refusing to write through symlink {}",
            hub.join("projects/ext").display()
        )),
        "{stderr}"
    );
    assert!(!target.join("inbox.md").exists());
}

#[cfg(unix)]
#[test]
fn note_rejects_a_symlinked_bundle() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let target = bundle(&tmp.path().join("outside"));
    symlinked_stub(&hub, &target);

    let out = run(&hub, &["note", "Thing", "--slug", "ext"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(
        stderr.contains(&format!(
            "refusing to write through symlink {}",
            hub.join("projects/ext").display()
        )),
        "{stderr}"
    );
    assert!(!target.join("notes").exists());
}

#[cfg(unix)]
#[test]
fn capture_accepts_a_symlinked_hub_root() {
    let tmp = TempDir::new().unwrap();
    let real = tmp.path().join("notes");
    fs::create_dir_all(&real).unwrap();
    let link = tmp.path().join("notes-link");
    std::os::unix::fs::symlink(&real, &link).unwrap();

    run(&link, &["capture", "--hub", "via link"]).success();
    let text = fs::read_to_string(real.join("inbox.md")).unwrap();
    assert!(text.contains(" via link"), "{text}");
}

#[test]
fn capture_prefers_a_nested_bundle_over_the_parent_notes() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let notes = repo_bundle(tmp.path());
    let repo = notes.parent().unwrap();
    let child = bundle(&repo.join("sub"));

    run_in(&child, &hub, &["capture", "child wins"]).success();
    assert!(fs::read_to_string(child.join("inbox.md"))
        .unwrap()
        .contains(" child wins"));
    assert!(!notes.join("inbox.md").exists());
}

#[test]
fn capture_prefers_the_directory_over_its_notes() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let dir = tmp.path().join("proj");
    let notes = bundle(&dir.join(".notes"));
    bundle(&dir);

    run_in(&dir, &hub, &["capture", "dir wins"]).success();
    assert!(fs::read_to_string(dir.join("inbox.md"))
        .unwrap()
        .contains(" dir wins"));
    assert!(!notes.join("inbox.md").exists());
}

#[test]
fn capture_falls_back_to_the_hub_inbox() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let plain = tmp.path().join("plain");
    fs::create_dir_all(&plain).unwrap();

    let out = run_in(&plain, &hub, &["capture", "hub fallback"]).success();
    let text = fs::read_to_string(hub.join("inbox.md")).unwrap();
    assert!(text.contains(" hub fallback"), "{text}");
    assert_eq!(
        stdout_of(out),
        format!("captured -> {}\n", hub.join("inbox.md").display())
    );
}

#[test]
fn capture_without_a_bundle_or_hub_asks_for_lore_init() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let plain = tmp.path().join("plain");
    fs::create_dir_all(&plain).unwrap();

    let out = run_in(&plain, &hub, &["capture", "nowhere"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(stderr.contains("lore init"), "{stderr}");
    assert!(!hub.exists());
}

#[test]
fn capture_slug_rejects_a_stub_without_a_bundle() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let missing = hub.join("projects/gone");
    fs::create_dir_all(hub.join("projects")).unwrap();
    fs::write(
        hub.join("projects/gone.md"),
        format!(
            "---\nslug: gone\nmode: external\npath: {}\n---\n",
            missing.display()
        ),
    )
    .unwrap();

    let out = run(&hub, &["capture", "--slug", "gone", "x"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(stderr.contains("not a notes bundle"), "{stderr}");
}

#[test]
fn note_slug_rejects_a_stub_without_a_bundle() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let missing = hub.join("projects/gone");
    fs::create_dir_all(hub.join("projects")).unwrap();
    fs::write(
        hub.join("projects/gone.md"),
        format!(
            "---\nslug: gone\nmode: external\npath: {}\n---\n",
            missing.display()
        ),
    )
    .unwrap();

    let out = run(&hub, &["note", "x", "--slug", "gone"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(stderr.contains("not a notes bundle"), "{stderr}");
    assert!(!missing.exists());
}

#[test]
fn capture_reads_stdin_when_it_is_piped() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let dir = stub(&hub, "proj");

    run_stdin(&hub, &["capture", "--slug", "proj"], "line one\nline two\n").success();
    let text = fs::read_to_string(dir.join("inbox.md")).unwrap();
    assert!(text.contains(" line one line two"), "{text}");
}

#[test]
fn capture_refuses_a_secret_and_force_stores_it() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let dir = stub(&hub, "proj");
    let text = "password = hunter2";

    let out = run(&hub, &["capture", "--slug", "proj", text]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(stderr.contains("refusing to capture"), "{stderr}");
    assert!(!dir.join("inbox.md").exists());

    run(&hub, &["capture", "--slug", "proj", "--force", text]).success();
    assert!(fs::read_to_string(dir.join("inbox.md"))
        .unwrap()
        .contains(text));
}

#[test]
fn capture_keeps_argv_spacing_and_a_leading_dash() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();

    run(&hub, &["capture", "--hub", "--", "a b  c"]).success();
    run(&hub, &["capture", "--hub", "--", "-leading"]).success();

    let text = fs::read_to_string(hub.join("inbox.md")).unwrap();
    let bodies: Vec<&str> = text
        .lines()
        .map(|line| line.strip_prefix("- ").unwrap().split_once(' ').unwrap().1)
        .collect();
    assert_eq!(bodies, ["a b  c", "-leading"], "{text}");
}

#[test]
fn capture_separates_an_inbox_without_a_final_newline() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let dir = stub(&hub, "proj");
    fs::write(dir.join("inbox.md"), "old").unwrap();

    run(&hub, &["capture", "--slug", "proj", "new"]).success();

    let text = fs::read_to_string(dir.join("inbox.md")).unwrap();
    assert!(text.starts_with("old\n- "), "{text}");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert_eq!(lines[0], "old");
    assert!(lines[1].ends_with(" new"), "{text}");
}

#[cfg(unix)]
#[test]
fn capture_refuses_a_symlinked_inbox() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let dir = stub(&hub, "proj");
    let outside = tmp.path().join("outside.md");
    fs::write(&outside, "keep\n").unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("inbox.md")).unwrap();

    let out = run(&hub, &["capture", "--slug", "proj", "x"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(
        stderr.contains("refusing to write through symlink"),
        "{stderr}"
    );
    assert_eq!(fs::read_to_string(&outside).unwrap(), "keep\n");
}

#[cfg(unix)]
mod backlog_passthrough {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    struct FakeBacklog {
        dir: TempDir,
    }

    impl FakeBacklog {
        fn new() -> Self {
            let dir = TempDir::new().unwrap();
            let script = dir.path().join("backlog");
            fs::write(
                &script,
                "#!/bin/sh\n\
                 printf 'cwd=%s\\n' \"$BACKLOG_CWD\" >> \"$BACKLOG_LOG\"\n\
                 for a in \"$@\"; do printf 'arg=%s\\n' \"$a\" >> \"$BACKLOG_LOG\"; done\n\
                 exit \"${BACKLOG_EXIT:-0}\"\n",
            )
            .unwrap();
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
            Self { dir }
        }

        fn log(&self) -> PathBuf {
            self.dir.path().join("log")
        }

        fn lines(&self) -> Vec<String> {
            fs::read_to_string(self.log())
                .unwrap_or_default()
                .lines()
                .map(str::to_string)
                .collect()
        }

        fn cmd(&self, cwd: &Path, hub: &Path, args: &[&str]) -> Command {
            let mut cmd = self.plain(cwd, hub, &[]);
            cmd.arg("backlog").args(args);
            cmd
        }

        /// `lore <args>` with the fake `backlog` on `PATH`.
        fn plain(&self, cwd: &Path, hub: &Path, args: &[&str]) -> Command {
            let path = std::env::var("PATH").unwrap_or_default();
            let mut cmd = lore();
            cmd.env("LORE_ROOT", hub)
                .env("PATH", format!("{}:{path}", self.dir.path().display()))
                .env("BACKLOG_LOG", self.log())
                .current_dir(cwd)
                .args(args);
            cmd
        }
    }

    fn make_hub(root: &Path) -> PathBuf {
        let hub = root.join("hub");
        fs::create_dir_all(hub.join("backlog")).unwrap();
        fs::write(hub.join("backlog/config.yml"), "project_name: hub\n").unwrap();
        hub
    }

    #[test]
    fn backlog_runs_in_the_repo_bundle_from_the_root() {
        let tmp = TempDir::new().unwrap();
        let hub = make_hub(tmp.path());
        let notes_dir = repo_bundle(tmp.path());
        let repo = notes_dir.parent().unwrap();
        let fake = FakeBacklog::new();

        fake.cmd(repo, &hub, &["task", "list"]).assert().success();
        let log = fake.lines();
        assert_eq!(log[0], format!("cwd={}", notes_dir.display()));
        assert_eq!(&log[1..], ["arg=task", "arg=list"]);
    }

    #[test]
    fn backlog_runs_in_the_repo_bundle_from_a_nested_directory() {
        let tmp = TempDir::new().unwrap();
        let hub = make_hub(tmp.path());
        let notes_dir = repo_bundle(tmp.path());
        let deep = notes_dir.parent().unwrap().join("src/deep");
        fs::create_dir_all(&deep).unwrap();
        let fake = FakeBacklog::new();

        fake.cmd(&deep, &hub, &["task", "list"]).assert().success();
        assert_eq!(fake.lines()[0], format!("cwd={}", notes_dir.display()));
    }

    #[test]
    fn backlog_help_works_without_a_bundle_or_hub() {
        let tmp = TempDir::new().unwrap();
        let missing_hub = tmp.path().join("hub");
        let plain = tmp.path().join("plain");
        fs::create_dir_all(&plain).unwrap();
        let fake = FakeBacklog::new();

        fake.cmd(&plain, &missing_hub, &["--help"])
            .assert()
            .success();
        assert!(fake.lines().contains(&"arg=--help".to_string()));
    }

    #[test]
    fn backlog_falls_back_to_the_hub() {
        let tmp = TempDir::new().unwrap();
        let hub = make_hub(tmp.path());
        let plain = tmp.path().join("plain");
        fs::create_dir_all(&plain).unwrap();
        let fake = FakeBacklog::new();

        fake.cmd(&plain, &hub, &["task", "list"]).assert().success();
        assert_eq!(fake.lines()[0], format!("cwd={}", hub.display()));
    }

    #[test]
    fn backlog_without_a_bundle_or_hub_asks_for_lore_init() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let plain = tmp.path().join("plain");
        fs::create_dir_all(&plain).unwrap();
        let fake = FakeBacklog::new();

        let out = fake.cmd(&plain, &hub, &["task", "list"]).assert().failure();
        let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
        assert!(stderr.contains("lore init"), "{stderr}");
        assert!(!fake.log().exists());
    }

    #[test]
    fn backlog_refuses_an_uninitialized_hub() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        fs::create_dir_all(&hub).unwrap();
        let plain = tmp.path().join("plain");
        fs::create_dir_all(&plain).unwrap();
        let fake = FakeBacklog::new();

        let out = fake.cmd(&plain, &hub, &["task", "list"]).assert().failure();
        let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
        assert!(stderr.contains("not initialized"), "{stderr}");
        assert!(stderr.contains("lore init"), "{stderr}");
        assert!(!fake.log().exists());
    }

    #[test]
    fn backlog_passes_arguments_verbatim() {
        let tmp = TempDir::new().unwrap();
        let hub = make_hub(tmp.path());
        let notes_dir = repo_bundle(tmp.path());
        let repo = notes_dir.parent().unwrap();
        let fake = FakeBacklog::new();

        fake.cmd(repo, &hub, &["task", "create", "two words"])
            .assert()
            .success();
        fake.cmd(repo, &hub, &["-"]).assert().success();
        fake.cmd(repo, &hub, &["task", "create", "--", "-leading"])
            .assert()
            .success();

        let args: Vec<String> = fake
            .lines()
            .into_iter()
            .filter(|line| line.starts_with("arg="))
            .collect();
        assert_eq!(
            args,
            [
                "arg=task",
                "arg=create",
                "arg=two words",
                "arg=-",
                "arg=task",
                "arg=create",
                "arg=--",
                "arg=-leading",
            ]
        );
    }

    #[test]
    fn backlog_propagates_the_child_exit_code() {
        let tmp = TempDir::new().unwrap();
        let hub = make_hub(tmp.path());
        let notes_dir = repo_bundle(tmp.path());
        let fake = FakeBacklog::new();

        fake.cmd(notes_dir.parent().unwrap(), &hub, &["task", "list"])
            .env("BACKLOG_EXIT", "7")
            .assert()
            .code(7);
    }

    #[test]
    fn board_renders_the_bundle_from_its_root() {
        let tmp = TempDir::new().unwrap();
        let hub = make_hub(tmp.path());
        stub(&hub, "other");
        let notes_dir = repo_bundle(tmp.path());
        let fake = FakeBacklog::new();

        fake.plain(notes_dir.parent().unwrap(), &hub, &["board"])
            .assert()
            .success();
        assert_eq!(
            fake.lines(),
            [
                format!("cwd={}", notes_dir.display()),
                "arg=board".to_string(),
            ]
        );
    }

    #[test]
    fn board_renders_the_bundle_from_a_nested_directory() {
        let tmp = TempDir::new().unwrap();
        let hub = make_hub(tmp.path());
        stub(&hub, "other");
        let notes_dir = repo_bundle(tmp.path());
        let deep = notes_dir.parent().unwrap().join("src/deep");
        fs::create_dir_all(&deep).unwrap();
        let fake = FakeBacklog::new();

        fake.plain(&deep, &hub, &["board"]).assert().success();
        assert_eq!(
            fake.lines(),
            [
                format!("cwd={}", notes_dir.display()),
                "arg=board".to_string(),
            ]
        );
    }

    #[test]
    fn board_renders_every_stub_outside_a_bundle() {
        let tmp = TempDir::new().unwrap();
        let hub = make_hub(tmp.path());
        let a = stub(&hub, "a");
        let b = stub(&hub, "b");
        let plain = tmp.path().join("plain");
        fs::create_dir_all(&plain).unwrap();
        let fake = FakeBacklog::new();

        fake.plain(&plain, &hub, &["board"]).assert().success();
        assert_eq!(
            fake.lines(),
            [
                format!("cwd={}", a.display()),
                "arg=board".to_string(),
                format!("cwd={}", b.display()),
                "arg=board".to_string(),
            ]
        );
    }

    #[test]
    fn board_warns_for_a_deprecated_bundle() {
        let tmp = TempDir::new().unwrap();
        let hub = make_hub(tmp.path());
        let repo = tmp.path().join("repo");
        let notes = bundle(&repo.join(".notes"));
        fs::create_dir_all(hub.join("projects")).unwrap();
        fs::write(
            hub.join("projects/demo.md"),
            format!(
                "---\nslug: demo\nmode: hybrid\npath: {}\nrepo: {}\nscope: personal\n---\n",
                notes.display(),
                repo.display()
            ),
        )
        .unwrap();
        let plain = tmp.path().join("plain");
        fs::create_dir_all(&plain).unwrap();
        let fake = FakeBacklog::new();

        let out = fake.plain(&plain, &hub, &["board"]).assert().success();
        let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
        assert!(stderr.contains("deprecated name"), "{stderr}");
    }

    #[test]
    fn board_skips_a_stub_kept_on_another_host() {
        let tmp = TempDir::new().unwrap();
        let hub = make_hub(tmp.path());
        let a = stub(&hub, "a");
        write_stub(&hub, "far", &["other"], Some("https://e.test/far"));
        let plain = tmp.path().join("plain");
        fs::create_dir_all(&plain).unwrap();
        let fake = FakeBacklog::new();

        let out = fake
            .plain(&plain, &hub, &["board"])
            .env("LORE_HOSTNAME", "here")
            .assert()
            .success();
        let stdout = String::from_utf8(out.get_output().stdout.clone()).unwrap();
        assert!(
            stdout.contains("not available on this host (hosts: other, url: https://e.test/far)"),
            "{stdout}"
        );
        assert_eq!(
            fake.lines(),
            [format!("cwd={}", a.display()), "arg=board".to_string(),]
        );
    }

    #[test]
    fn board_still_fails_for_a_local_stub_with_a_missing_bundle() {
        let tmp = TempDir::new().unwrap();
        let hub = make_hub(tmp.path());
        write_stub(&hub, "gone", &[], None);
        let plain = tmp.path().join("plain");
        fs::create_dir_all(&plain).unwrap();
        let fake = FakeBacklog::new();

        fake.plain(&plain, &hub, &["board"])
            .env("LORE_HOSTNAME", "here")
            .assert()
            .failure();
    }

    #[test]
    fn board_renders_every_stub_from_the_hub() {
        let tmp = TempDir::new().unwrap();
        let hub = make_hub(tmp.path());
        let a = stub(&hub, "a");
        let b = stub(&hub, "b");
        let fake = FakeBacklog::new();

        fake.plain(&hub, &hub, &["board"]).assert().success();
        assert_eq!(
            fake.lines(),
            [
                format!("cwd={}", a.display()),
                "arg=board".to_string(),
                format!("cwd={}", b.display()),
                "arg=board".to_string(),
            ]
        );
    }
}

#[cfg(unix)]
#[test]
fn note_refuses_a_symlinked_notes_dir() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let dir = stub(&hub, "proj");
    let outside = tmp.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("notes")).unwrap();

    let out = run(&hub, &["note", "Thing", "--slug", "proj"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(
        stderr.contains("refusing to write through symlink"),
        "{stderr}"
    );
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}

fn write_note(bundle: &Path, name: &str, front: &str, body: &str) -> PathBuf {
    let dir = bundle.join("notes");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    fs::write(&path, format!("---\n{front}---\n{body}")).unwrap();
    path
}

#[test]
fn doctor_reports_a_stale_note_and_strict_fails() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let bundle = stub(&hub, "proj");
    write_note(
        &bundle,
        "old.md",
        "title: Old\nlast_reviewed: 2020-01-01\n",
        "# Old\n",
    );

    let stdout = stdout_of(run(&hub, &["doctor", "--slug", "proj"]).success());
    assert!(
        stdout.contains("warn notes/old.md: last reviewed 2020-01-01"),
        "{stdout}"
    );
    assert!(
        stdout.contains("1 notes, 1 warning(s), 1 info(s)"),
        "{stdout}"
    );
    run(&hub, &["doctor", "--slug", "proj", "--strict"]).failure();
}

#[test]
fn doctor_json_contains_the_same_finding() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let bundle = stub(&hub, "proj");
    write_note(
        &bundle,
        "old.md",
        "title: Old\nlast_reviewed: 2020-01-01\n",
        "# Old\n",
    );

    let stdout = stdout_of(run(&hub, &["doctor", "--slug", "proj", "--json"]).success());
    let report: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(report["summary"]["notes"], 1);
    assert_eq!(report["summary"]["warnings"], 1);
    assert_eq!(report["summary"]["infos"], 1);
    let findings = report["findings"].as_array().unwrap();
    assert!(
        findings.iter().any(|finding| {
            finding["check"] == "stale"
                && finding["severity"] == "warn"
                && finding["path"] == "notes/old.md"
        }),
        "{stdout}"
    );
}

#[test]
fn doctor_slug_and_cwd_scope_to_one_bundle() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let a = stub(&hub, "a");
    let b = stub(&hub, "b");
    write_note(&a, "a.md", "last_reviewed: 2020-01-01\n", "# A\n");
    write_note(&b, "b.md", "last_reviewed: 2020-01-01\n", "# B\n");

    let stdout = stdout_of(run(&hub, &["doctor", "--slug", "a", "--json"]).success());
    let report: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(report["summary"]["notes"], 1);
    assert_eq!(report["findings"][0]["path"], "notes/a.md");

    let stdout = stdout_of(run_in(&b, &hub, &["doctor", "--json"]).success());
    let report: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(report["summary"]["notes"], 1);
    assert_eq!(report["findings"][0]["path"], "notes/b.md");
}

#[test]
fn doctor_on_an_empty_bundle_exits_zero() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    stub(&hub, "proj");

    let stdout = stdout_of(run(&hub, &["doctor", "--slug", "proj"]).success());
    assert!(
        stdout.contains("0 notes, 0 warning(s), 0 info(s)"),
        "{stdout}"
    );
}

#[cfg(unix)]
#[test]
fn doctor_refuses_a_symlinked_notes_dir() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let bundle = stub(&hub, "proj");
    let outside = tmp.path().join("outside");
    write_note(&outside, "outside.md", "", "# Outside\n");
    std::os::unix::fs::symlink(&outside, bundle.join("notes")).unwrap();

    let out = run(&hub, &["doctor", "--slug", "proj"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(
        stderr.contains("refusing to scan through symlink"),
        "{stderr}"
    );
}

#[test]
fn doctor_counts_one_source_note_per_duplicate_link() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let bundle = stub(&hub, "proj");
    write_note(
        &bundle,
        "old.md",
        "title: Old\nstatus: superseded\n",
        "# Old\n",
    );
    write_note(
        &bundle,
        "active.md",
        "title: Active\n",
        "[Old](old.md) and again [old](old.md)\n",
    );

    let stdout = stdout_of(run(&hub, &["doctor", "--slug", "proj"]).success());
    assert!(
        stdout.contains("superseded but referenced by 1 active note(s)"),
        "{stdout}"
    );
}

#[test]
fn doctor_falls_back_to_the_hub_outside_a_bundle() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    bundle(&hub);
    write_note(&hub, "h.md", "last_reviewed: 2020-01-01\n", "# H\n");

    let stdout = stdout_of(run_in(tmp.path(), &hub, &["doctor", "--json"]).success());
    let report: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(report["summary"]["notes"], 1);
    assert_eq!(report["findings"][0]["path"], "notes/h.md");
}

#[test]
fn doctor_fails_on_corrupt_frontmatter() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let bundle = stub(&hub, "proj");
    fs::create_dir_all(bundle.join("notes")).unwrap();
    fs::write(bundle.join("notes/broken.md"), "---\ntitle: Broken\n").unwrap();

    let out = run(&hub, &["doctor", "--slug", "proj"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(stderr.contains("unterminated frontmatter"), "{stderr}");
}

fn seed_recall_bundle(hub: &Path) -> PathBuf {
    let bundle = stub(hub, "proj");
    write_note(
        &bundle,
        "alpha.md",
        "title: Alpha\nwing: house\nroom: office\nlast_reviewed: 2026-01-01\ntags: [desk]\n",
        "# Alpha\n\nAlpha body.\n",
    );
    write_note(
        &bundle,
        "beta.md",
        "title: Beta\nwing: house\nroom: office\nstatus: superseded\nlast_reviewed: 2025-01-01\n",
        "# Beta\n\nBeta body.\n",
    );
    write_note(
        &bundle,
        "gamma.md",
        "title: Gamma\nwing: garden\nroom: shed\n",
        "# Gamma\n\nGamma body.\n",
    );
    write_note(
        &bundle,
        "dead.md",
        "title: Dead\nstatus: archived\n",
        "# Dead\n\nDead body.\n",
    );
    bundle
}

#[test]
fn recall_writes_index_grouped_by_wing_and_room() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let bundle = seed_recall_bundle(&hub);

    let stdout = stdout_of(run(&hub, &["recall", "--slug", "proj"]).success());
    assert!(
        stdout.contains("INDEX.md"),
        "recall should name the file: {stdout}"
    );

    let index = fs::read_to_string(bundle.join("INDEX.md")).unwrap();
    assert!(
        index.starts_with("<!-- generated by lore recall; edit the notes, not this file -->"),
        "{index}"
    );
    assert!(index.contains("## garden"), "{index}");
    assert!(index.contains("## house"), "{index}");
    assert!(index.contains("### office"), "{index}");
    assert!(index.contains("### shed"), "{index}");
    assert!(
        index.contains("- [Alpha](notes/alpha.md) — note · house/office · tags: desk"),
        "{index}"
    );
    assert!(
        index.contains("- [Beta](notes/beta.md) — note · house/office · [superseded]"),
        "{index}"
    );
    // Newest first inside a room; archived never appears.
    let alpha = index.find("[Alpha]").unwrap();
    let beta = index.find("[Beta]").unwrap();
    assert!(alpha < beta, "{index}");
    assert!(!index.contains("Dead"), "{index}");
    assert!(!bundle.join("MEMORY.md").exists());
}

#[test]
fn recall_memory_is_bounded_and_respects_top_k() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let bundle = seed_recall_bundle(&hub);

    run(
        &hub,
        &["recall", "--slug", "proj", "--memory", "--top-k", "2"],
    )
    .success();

    let memory = fs::read_to_string(bundle.join("MEMORY.md")).unwrap();
    assert!(memory.contains("Bounded roster"), "{memory}");
    assert!(memory.contains("Alpha body."), "{memory}");
    assert!(
        memory.lines().last() == Some("... and 1 more in INDEX.md"),
        "{memory}"
    );
    assert_eq!(
        memory.lines().filter(|line| line.starts_with("- ")).count(),
        2,
        "{memory}"
    );
    assert!(!memory.contains("Dead"), "{memory}");
    assert!(!memory.contains("[Beta]"), "{memory}");
    assert!(bundle.join("INDEX.md").is_file());

    // Without truncation every current note appears, superseded last.
    run(&hub, &["recall", "--slug", "proj", "--memory"]).success();
    let memory = fs::read_to_string(bundle.join("MEMORY.md")).unwrap();
    assert!(!memory.contains("more in INDEX.md"), "{memory}");
    assert!(
        memory.find("[Gamma]").unwrap() < memory.find("[Beta]").unwrap(),
        "{memory}"
    );
}

#[test]
fn recall_top_k_without_memory_is_refused() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    stub(&hub, "proj");

    let out = run(&hub, &["recall", "--slug", "proj", "--top-k", "3"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(stderr.contains("--memory"), "{stderr}");
}

#[test]
fn recall_fails_on_corrupt_frontmatter_and_writes_nothing() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let bundle = stub(&hub, "proj");
    write_note(&bundle, "ok.md", "title: Ok\n", "# Ok\n");
    fs::write(bundle.join("notes/broken.md"), "---\ntitle: Broken\n").unwrap();

    let out = run(&hub, &["recall", "--slug", "proj", "--memory"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(stderr.contains("unterminated frontmatter"), "{stderr}");
    assert!(!bundle.join("INDEX.md").exists());
    assert!(!bundle.join("MEMORY.md").exists());
}

#[test]
fn recall_scopes_by_slug_and_falls_back_to_the_hub() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let a = stub(&hub, "a");
    let b = stub(&hub, "b");
    write_note(&a, "a.md", "title: A\n", "# A\n");
    write_note(&b, "b.md", "title: B\n", "# B\n");

    run(&hub, &["recall", "--slug", "a"]).success();
    let index = fs::read_to_string(a.join("INDEX.md")).unwrap();
    assert!(index.contains("[A](notes/a.md)"), "{index}");
    assert!(!index.contains("[B]"), "{index}");
    assert!(!b.join("INDEX.md").exists());

    bundle(&hub);
    write_note(&hub, "h.md", "title: H\n", "# H\n");
    run_in(tmp.path(), &hub, &["recall"]).success();
    let index = fs::read_to_string(hub.join("INDEX.md")).unwrap();
    assert!(index.contains("[H](notes/h.md)"), "{index}");
    assert!(!index.contains("[A]"), "{index}");
}

#[test]
fn recall_on_an_empty_bundle_writes_no_notes() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let bundle = stub(&hub, "proj");

    run(&hub, &["recall", "--slug", "proj"]).success();
    let index = fs::read_to_string(bundle.join("INDEX.md")).unwrap();
    assert!(index.contains("(no notes)"), "{index}");
}

#[cfg(unix)]
#[test]
fn recall_rejects_a_symlinked_bundle_root() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let target = bundle(&tmp.path().join("outside"));
    symlinked_stub(&hub, &target);
    write_note(&target, "a.md", "title: A\n", "# A\n");

    let out = run(&hub, &["recall", "--slug", "ext", "--memory"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(
        stderr.contains(&format!(
            "refusing to write through symlink {}",
            hub.join("projects/ext").display()
        )),
        "{stderr}"
    );
    assert!(!target.join("INDEX.md").exists());
    assert!(!target.join("MEMORY.md").exists());
}

#[cfg(unix)]
#[test]
fn recall_validates_every_output_before_writing() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let bundle = seed_recall_bundle(&hub);
    let outside = tmp.path().join("outside.md");
    fs::write(&outside, "keep\n").unwrap();
    std::os::unix::fs::symlink(&outside, bundle.join("MEMORY.md")).unwrap();

    let out = run(&hub, &["recall", "--slug", "proj", "--memory"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(
        stderr.contains(&format!(
            "refusing to write through symlink {}",
            bundle.join("MEMORY.md").display()
        )),
        "{stderr}"
    );
    assert!(!bundle.join("INDEX.md").exists(), "INDEX.md was written");
    assert_eq!(fs::read_to_string(&outside).unwrap(), "keep\n");
}

#[test]
fn recall_refuses_a_directory_at_memory_before_writing_index() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let bundle = seed_recall_bundle(&hub);
    fs::create_dir(bundle.join("MEMORY.md")).unwrap();
    fs::write(bundle.join("INDEX.md"), "old\n").unwrap();

    let out = run(&hub, &["recall", "--slug", "proj", "--memory"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(
        stderr.contains(&format!(
            "refusing to replace non-regular file {}",
            bundle.join("MEMORY.md").display()
        )),
        "{stderr}"
    );
    assert_eq!(
        fs::read_to_string(bundle.join("INDEX.md")).unwrap(),
        "old\n"
    );
}

#[test]
fn recall_escapes_titles_and_paths_in_links() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let bundle = stub(&hub, "proj");
    write_note(
        &bundle,
        "go (there).md",
        "title: \"A ]( B\"\n",
        "# A ]( B\n\nBody\n",
    );

    run(&hub, &["recall", "--slug", "proj", "--memory"]).success();
    let index = fs::read_to_string(bundle.join("INDEX.md")).unwrap();
    assert!(
        index.contains(r"- [A \]( B](<notes/go (there).md>) — note"),
        "{index}"
    );
    let memory = fs::read_to_string(bundle.join("MEMORY.md")).unwrap();
    assert!(
        memory.contains(r"- [A \]( B](<notes/go (there).md>)"),
        "{memory}"
    );
}

#[test]
fn recall_top_k_zero_and_above_the_note_count() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let bundle = seed_recall_bundle(&hub);

    run(
        &hub,
        &["recall", "--slug", "proj", "--memory", "--top-k", "0"],
    )
    .success();
    let memory = fs::read_to_string(bundle.join("MEMORY.md")).unwrap();
    assert_eq!(
        memory.lines().filter(|line| line.starts_with("- ")).count(),
        0,
        "{memory}"
    );
    assert_eq!(
        memory.lines().last(),
        Some("... and 3 more in INDEX.md"),
        "{memory}"
    );

    run(
        &hub,
        &["recall", "--slug", "proj", "--memory", "--top-k", "99"],
    )
    .success();
    let memory = fs::read_to_string(bundle.join("MEMORY.md")).unwrap();
    assert_eq!(
        memory.lines().filter(|line| line.starts_with("- ")).count(),
        3,
        "{memory}"
    );
    assert!(!memory.contains("more in INDEX.md"), "{memory}");
}

#[cfg(unix)]
mod redact {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// Answers the three read-only git calls `redact --staged` makes. Deleted
    /// paths are only listed when the caller forgets `--diff-filter=ACMR`, and
    /// `show` fails for them, as the real git does.
    struct FakeGit {
        dir: TempDir,
    }

    impl FakeGit {
        fn new() -> Self {
            let dir = TempDir::new().unwrap();
            let script = dir.path().join("git");
            fs::write(
                &script,
                "#!/bin/sh\n\
                 printf 'arg=%s\\n' \"$*\" >> \"$FAKE_GIT_LOG\"\n\
                 case \"$3\" in\n\
                   rev-parse)\n\
                     if [ -f \"$FAKE_GIT_FAIL\" ]; then\n\
                       echo 'fatal: not a git repository' >&2\n\
                       exit 128\n\
                     fi\n\
                     cat \"$FAKE_GIT_DIR/root\" ;;\n\
                   diff)\n\
                     case \"$*\" in\n\
                       *--diff-filter=ACMR*) cat \"$FAKE_GIT_DIR/diff\" ;;\n\
                       *) cat \"$FAKE_GIT_DIR/deleted\" 2>/dev/null ;;\n\
                     esac ;;\n\
                   show)\n\
                     path=\"${4#:}\"\n\
                     if [ -f \"$FAKE_GIT_DIR/deleted\" ] && tr '\\0' '\\n' < \"$FAKE_GIT_DIR/deleted\" | grep -qxF -- \"$path\"; then\n\
                       echo \"fatal: path '$path' does not exist in 'HEAD'\" >&2\n\
                       exit 128\n\
                     fi\n\
                     cat \"$FAKE_GIT_DIR/blob\" ;;\n\
                   *) exit 2 ;;\n\
                 esac\n",
            )
            .unwrap();
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
            Self { dir }
        }

        fn root(&self, path: &Path) {
            fs::write(
                self.dir.path().join("root"),
                format!("{}\n", path.display()),
            )
            .unwrap();
        }

        fn diff(&self, paths: &[&str]) {
            let mut raw = String::new();
            for path in paths {
                raw.push_str(path);
                raw.push('\0');
            }
            fs::write(self.dir.path().join("diff"), raw).unwrap();
        }

        fn blob(&self, text: &str) {
            fs::write(self.dir.path().join("blob"), text).unwrap();
        }

        /// A path the real git lists only without `--diff-filter=ACMR`, in the
        /// same NUL-terminated form as `diff --name-only -z`.
        fn deleted(&self, path: &str) {
            fs::write(self.dir.path().join("deleted"), format!("{path}\0")).unwrap();
        }

        fn log(&self) -> String {
            fs::read_to_string(self.dir.path().join("log")).unwrap_or_default()
        }

        /// Runs the fake git itself, bypassing `lore`.
        fn raw(&self, args: &[&str]) -> std::process::Output {
            let path = std::env::var("PATH").unwrap_or_default();
            std::process::Command::new("git")
                .env("PATH", format!("{}:{path}", self.dir.path().display()))
                .env("FAKE_GIT_DIR", self.dir.path())
                .env("FAKE_GIT_LOG", self.dir.path().join("log"))
                .env("FAKE_GIT_FAIL", self.dir.path().join("fail"))
                .args(args)
                .output()
                .unwrap()
        }

        fn blob_bytes(&self, bytes: &[u8]) {
            fs::write(self.dir.path().join("blob"), bytes).unwrap();
        }

        fn fail(&self) {
            fs::write(self.dir.path().join("fail"), "").unwrap();
        }

        fn cmd(&self, cwd: &Path, hub: &Path, args: &[&str]) -> Command {
            let path = std::env::var("PATH").unwrap_or_default();
            let mut cmd = lore();
            cmd.env("LORE_ROOT", hub)
                .env("PATH", format!("{}:{path}", self.dir.path().display()))
                .env("FAKE_GIT_DIR", self.dir.path())
                .env("FAKE_GIT_LOG", self.dir.path().join("log"))
                .env("FAKE_GIT_FAIL", self.dir.path().join("fail"))
                .current_dir(cwd)
                .args(args);
            cmd
        }
    }

    fn bundle_and_repo(tmp: &Path) -> PathBuf {
        let notes_dir = repo_bundle(tmp);
        fs::create_dir_all(notes_dir.join("notes")).unwrap();
        notes_dir.parent().unwrap().to_path_buf()
    }

    #[test]
    fn staged_scan_reports_a_finding_and_exits_1() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let repo = bundle_and_repo(tmp.path());
        let fake = FakeGit::new();
        fake.root(&repo);
        fake.diff(&[".notes/notes/leak.md"]);
        fake.blob("intro\npassword = hunter2\n");

        let stdout = stdout_of(
            fake.cmd(&repo, &hub, &["redact", "--check", "--staged"])
                .assert()
                .failure(),
        );
        assert!(
            stdout.contains("notes/leak.md:2: secret-like value"),
            "{stdout}"
        );
        assert!(!stdout.contains("hunter2"), "value leaked: {stdout}");
    }

    #[test]
    fn staged_allowlist_suppresses_the_finding() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let repo = bundle_and_repo(tmp.path());
        fs::write(
            repo.join(".notes/redact-allowlist.txt"),
            "# test fixture\nhunter2\n",
        )
        .unwrap();
        let fake = FakeGit::new();
        fake.root(&repo);
        fake.diff(&[".notes/notes/leak.md"]);
        fake.blob("password = hunter2\n");

        fake.cmd(&repo, &hub, &["redact", "--check", "--staged"])
            .assert()
            .success();
    }

    #[test]
    fn staged_clean_and_non_utf8_blobs_pass() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let repo = bundle_and_repo(tmp.path());
        let fake = FakeGit::new();
        fake.root(&repo);
        fake.diff(&[".notes/notes/clean.md"]);

        fake.blob("nothing to see here\n");
        let stdout = stdout_of(
            fake.cmd(&repo, &hub, &["redact", "--check", "--staged"])
                .assert()
                .success(),
        );
        assert!(stdout.contains("0 finding(s)"), "{stdout}");

        fake.blob_bytes(&[0xff, 0xfe, 0x00]);
        let stdout = stdout_of(
            fake.cmd(&repo, &hub, &["redact", "--check", "--staged"])
                .assert()
                .success(),
        );
        assert!(stdout.contains("staged blob is not UTF-8"), "{stdout}");
    }

    #[test]
    fn fake_git_reports_a_deleted_path_as_nul_terminated_and_unshowable() {
        let tmp = TempDir::new().unwrap();
        let repo = tmp.path().to_str().unwrap().to_string();
        let fake = FakeGit::new();
        fake.root(tmp.path());
        fake.diff(&[]);
        fake.deleted(".notes/notes/gone.md");

        // Unfiltered `-z` output must be NUL-separated, or the scanner would see
        // one long filename and skip the deleted path.
        let unfiltered = fake.raw(&[
            "-C",
            &repo,
            "diff",
            "--cached",
            "--name-only",
            "-z",
            "--",
            ".",
        ]);
        assert!(unfiltered.status.success());
        assert_eq!(unfiltered.stdout, b".notes/notes/gone.md\0");

        // That path must reach `git show` and fail there, like real git.
        let show = fake.raw(&["-C", &repo, "show", ":.notes/notes/gone.md"]);
        assert!(!show.status.success(), "deleted path resolved in HEAD");
    }

    #[test]
    fn staged_diff_excludes_deletions_and_asks_for_acmr_only() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let repo = bundle_and_repo(tmp.path());
        let fake = FakeGit::new();
        fake.root(&repo);
        fake.diff(&[]);
        // Without `--diff-filter=ACMR` the fake lists this and `git show` fails.
        fake.deleted(".notes/notes/gone.md");

        let stdout = stdout_of(
            fake.cmd(&repo, &hub, &["redact", "--check", "--staged"])
                .assert()
                .success(),
        );
        assert!(stdout.contains("0 finding(s)"), "{stdout}");
        let log = fake.log();
        assert!(
            log.contains("diff --cached --name-only -z --diff-filter=ACMR -- .notes"),
            "{log}"
        );
    }

    #[test]
    fn staged_scan_of_a_hub_root_bundle_takes_notes_relative_paths() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        bundle(&hub);
        let fake = FakeGit::new();
        fake.root(&hub);
        fake.diff(&["notes/leak.md"]);
        fake.blob("password = hunter2\n");

        let stdout = stdout_of(
            fake.cmd(&hub, &hub, &["redact", "--check", "--staged"])
                .assert()
                .failure(),
        );
        assert!(
            stdout.contains("notes/leak.md:1: secret-like value"),
            "{stdout}"
        );
        let log = fake.log();
        assert!(
            log.contains("--diff-filter=ACMR -- ."),
            "empty prefix must use the . pathspec: {log}"
        );
    }

    #[test]
    fn staged_scan_of_an_external_project_bundle_strips_its_prefix() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let bundle_dir = stub(&hub, "proj");
        let fake = FakeGit::new();
        fake.root(&hub);
        fake.diff(&["projects/proj/notes/leak.md"]);
        fake.blob("password = hunter2\n");

        let stdout = stdout_of(
            fake.cmd(&bundle_dir, &hub, &["redact", "--check", "--staged"])
                .assert()
                .failure(),
        );
        assert!(
            stdout.contains("notes/leak.md:1: secret-like value"),
            "{stdout}"
        );
        let log = fake.log();
        assert!(log.contains("--diff-filter=ACMR -- projects/proj"), "{log}");
    }

    #[test]
    fn working_tree_scan_refuses_a_symlink_inside_notes() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let repo = bundle_and_repo(tmp.path());
        let outside = tmp.path().join("outside.md");
        fs::write(&outside, "password = hunter2\n").unwrap();
        std::os::unix::fs::symlink(&outside, repo.join(".notes/notes/link.md")).unwrap();

        let out = run_in(&repo, &hub, &["redact", "--check"]).failure();
        let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
        assert!(stderr.contains("refusing to scan symlink"), "{stderr}");
        assert!(stderr.contains("link.md"), "{stderr}");
    }

    #[test]
    fn working_tree_scan_fails_when_a_directory_cannot_be_read() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let repo = bundle_and_repo(tmp.path());
        let sub = repo.join(".notes/notes/sub");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join("leak.md"), "password = hunter2\n").unwrap();
        fs::set_permissions(&sub, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read_dir(&sub).is_ok() {
            // Root ignores mode bits; the scan cannot fail on this filesystem.
            return;
        }

        let out = run_in(&repo, &hub, &["redact", "--check"]).failure();
        let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
        assert!(
            stderr.contains(&sub.display().to_string()),
            "unreadable directory must fail closed: {stderr}"
        );
        fs::set_permissions(&sub, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn staged_outside_a_git_repo_is_a_clear_error() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let repo = bundle_and_repo(tmp.path());
        let fake = FakeGit::new();
        fake.fail();

        let out = fake
            .cmd(&repo, &hub, &["redact", "--check", "--staged"])
            .assert()
            .failure();
        let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
        assert!(stderr.contains("not a git repository"), "{stderr}");
    }

    #[test]
    fn working_tree_scan_needs_no_git_and_skips_allowlisted_lines() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let repo = bundle_and_repo(tmp.path());
        let notes = repo.join(".notes/notes");
        fs::write(notes.join("clean.md"), "nothing to see\n").unwrap();
        fs::write(notes.join("leak.md"), "first\npassword = hunter2\n").unwrap();

        let stdout = stdout_of(run_in(&repo, &hub, &["redact", "--check"]).failure());
        assert!(
            stdout.contains("notes/leak.md:2: secret-like value"),
            "{stdout}"
        );
        assert!(!stdout.contains("hunter2"), "value leaked: {stdout}");

        let allow = tmp.path().join("allow.txt");
        fs::write(&allow, "hunter2\n").unwrap();
        run_in(
            &repo,
            &hub,
            &["redact", "--check", "--allowlist", allow.to_str().unwrap()],
        )
        .success();
    }

    #[test]
    fn working_tree_scan_passes_without_a_notes_directory() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let repo = bundle_and_repo(tmp.path());
        fs::remove_dir(repo.join(".notes/notes")).unwrap();

        run_in(&repo, &hub, &["redact", "--check"]).success();
    }

    #[test]
    fn there_is_no_strip_option() {
        let tmp = TempDir::new().unwrap();
        let hub = tmp.path().join("hub");
        let repo = bundle_and_repo(tmp.path());
        let out = run_in(&repo, &hub, &["redact", "--strip"]).failure();
        let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
        assert!(stderr.contains("strip"), "{stderr}");
    }
}

fn stub_text(hub: &Path, slug: &str) -> String {
    fs::read_to_string(hub.join("projects").join(format!("{slug}.md"))).unwrap()
}

/// The YAML sequence serde_yaml_ng writes for `hosts`.
fn assert_hosts(text: &str, hosts: &[&str]) {
    let listed: Vec<String> = hosts
        .iter()
        .map(|host| {
            if *host == "*" {
                "- '*'".to_string()
            } else {
                format!("- {host}")
            }
        })
        .collect();
    let expected = format!("hosts:\n{}\n", listed.join("\n"));
    assert!(text.contains(&expected), "{text}");
}

fn assert_url(text: &str, url: &str) {
    assert!(text.contains(&format!("url: {url}\n")), "{text}");
}

fn assert_no_url(text: &str) {
    assert!(!text.contains("url:"), "{text}");
}

/// A real git repo at `<root>/repo` whose `origin` is `origin`.
fn git_repo(root: &Path, origin: &str) -> PathBuf {
    let repo = root.join("repo");
    fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(args)
            .output()
            .expect("git");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "--quiet"]);
    git(&["remote", "add", "origin", origin]);
    repo
}

#[test]
fn link_defaults_hosts_to_the_current_host() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let repo = tmp.path().join("repo");
    let bundle = bundle(&repo.join("lore"));

    run_as(
        &hub,
        "here",
        &["link", "demo", "--path", bundle.to_str().unwrap()],
    )
    .success();

    let text = stub_text(&hub, "demo");
    assert_hosts(&text, &["here"]);
    assert_no_url(&text);
}

#[test]
fn link_host_flags_add_to_the_existing_stub() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let repo = tmp.path().join("repo");
    let bundle = bundle(&repo.join("lore"));
    let path = bundle.to_str().unwrap().to_string();

    run_as(&hub, "here", &["link", "demo", "--path", &path]).success();
    // A relink without host flags keeps what the stub already names.
    run_as(&hub, "other", &["link", "demo", "--path", &path, "--force"]).success();
    assert_hosts(&stub_text(&hub, "demo"), &["here"]);

    // --host adds to the list, trimmed.
    run_as(
        &hub,
        "other",
        &[
            "link", "demo", "--path", &path, "--force", "--host", "jade", "--host", " kai ",
        ],
    )
    .success();
    assert_hosts(&stub_text(&hub, "demo"), &["here", "jade", "kai"]);
}

#[test]
fn link_all_hosts_sets_the_wildcard() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let repo = tmp.path().join("repo");
    let bundle = bundle(&repo.join("lore"));
    let path = bundle.to_str().unwrap().to_string();

    run_as(&hub, "here", &["link", "demo", "--path", &path]).success();
    run_as(
        &hub,
        "here",
        &["link", "demo", "--path", &path, "--force", "--all-hosts"],
    )
    .success();
    assert_hosts(&stub_text(&hub, "demo"), &["*"]);
}

#[test]
fn link_detects_the_origin_and_strips_credentials() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let repo = git_repo(tmp.path(), "https://user:secret@example.test/team/demo.git");
    let bundle = bundle(&repo.join("lore"));

    run_as(
        &hub,
        "here",
        &["link", "demo", "--path", bundle.to_str().unwrap()],
    )
    .success();

    let text = stub_text(&hub, "demo");
    assert_url(&text, "https://example.test/team/demo.git");
    assert!(!text.contains("secret"), "{text}");
}

#[test]
fn link_url_overrides_the_detected_origin() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let repo = git_repo(tmp.path(), "git@github.com:team/demo.git");
    let bundle = bundle(&repo.join("lore"));

    run_as(
        &hub,
        "here",
        &[
            "link",
            "demo",
            "--path",
            bundle.to_str().unwrap(),
            "--url",
            "https://explicit.test/x",
        ],
    )
    .success();

    let text = stub_text(&hub, "demo");
    assert_url(&text, "https://explicit.test/x");
    assert!(!text.contains("github.com"), "{text}");
}

#[test]
fn a_stored_stub_url_is_sanitized_before_display() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    write_stub(
        &hub,
        "far",
        &["other"],
        Some("https://user:pass@e.test/far"),
    );

    let stdout = stdout_of(run_as(&hub, "here", &["status"]).success());
    assert!(stdout.contains("url: https://e.test/far"), "{stdout}");
    assert!(!stdout.contains("user:pass"), "{stdout}");
}

#[test]
fn a_stored_stub_url_with_a_token_fails_without_printing_it() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let secret = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
    let url = format!("https://e.test/far?access_token={secret}");
    write_stub(&hub, "far", &["other"], Some(url.as_str()));

    for args in [&["status"][..], &["list"][..], &["index"][..]] {
        let out = run_as(&hub, "here", args).failure();
        let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
        assert!(!stderr.contains(secret), "{args:?}: {stderr}");
        assert!(!stderr.contains("access_token"), "{args:?}: {stderr}");
        assert!(stderr.contains("without credentials"), "{args:?}: {stderr}");
    }
}

#[test]
fn relink_sanitizes_the_preserved_url() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let repo = tmp.path().join("repo");
    let bundle = bundle(&repo.join("lore"));
    let path = bundle.to_str().unwrap().to_string();

    run_as(&hub, "here", &["link", "demo", "--path", &path]).success();
    let stub = hub.join("projects/demo.md");
    let text = fs::read_to_string(&stub).unwrap();
    fs::write(
        &stub,
        text.replace(
            "scope: personal",
            "scope: personal\nurl: https://user:pw@e.test/x",
        ),
    )
    .unwrap();

    run_as(&hub, "here", &["link", "demo", "--path", &path, "--force"]).success();
    let text = stub_text(&hub, "demo");
    assert_url(&text, "https://e.test/x");
    assert!(!text.contains("pw"), "{text}");
}

#[test]
fn an_empty_lore_hostname_falls_back_instead_of_recording_nothing() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let repo = tmp.path().join("repo");
    let bundle = bundle(&repo.join("lore"));

    // Mirror `current_host`: `/etc/hostname` trimmed, else `HOSTNAME`. The
    // sandbox has no `/etc/hostname`, so `HOSTNAME=testhost` is the fallback.
    let expected = fs::read_to_string("/etc/hostname")
        .ok()
        .map(|host| host.trim().to_string())
        .filter(|host| !host.is_empty())
        .unwrap_or_else(|| "testhost".to_string());

    let mut cmd = lore();
    cmd.env("LORE_ROOT", &hub)
        .env("LORE_HOSTNAME", "")
        .env("HOSTNAME", "testhost")
        .args(["link", "demo", "--path", bundle.to_str().unwrap()]);
    cmd.assert().success();

    assert_hosts(&stub_text(&hub, "demo"), &[expected.as_str()]);
}

#[cfg(unix)]
#[test]
fn new_defaults_to_every_host_and_takes_urls() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let bin = fake_backlog_dir(tmp.path());

    run_with_path(&hub, &bin, &["new", "demo"]).success();
    let text = stub_text(&hub, "demo");
    assert_hosts(&text, &["*"]);
    assert_no_url(&text);

    run_with_path(
        &hub,
        &bin,
        &["new", "other", "--url", "https://user:pw@example.test/x"],
    )
    .success();
    let text = stub_text(&hub, "other");
    assert_url(&text, "https://example.test/x");
    assert!(!text.contains("pw"), "{text}");
}

#[cfg(unix)]
#[test]
fn new_host_flags_override_the_default() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let bin = fake_backlog_dir(tmp.path());

    run_with_path(&hub, &bin, &["new", "demo", "--host", "jade"]).success();
    assert_hosts(&stub_text(&hub, "demo"), &["jade"]);

    run_with_path(&hub, &bin, &["new", "other", "--all-hosts"]).success();
    assert_hosts(&stub_text(&hub, "other"), &["*"]);
}

#[test]
fn move_to_hub_sets_the_wildcard_and_keeps_the_url() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    fs::create_dir_all(&hub).unwrap();
    let repo = git_repo(tmp.path(), "https://example.test/team/demo.git");
    let bundle = bundle(&repo.join("lore"));

    run_as(
        &hub,
        "here",
        &["link", "demo", "--path", bundle.to_str().unwrap()],
    )
    .success();
    assert_hosts(&stub_text(&hub, "demo"), &["here"]);

    run_as(&hub, "here", &["move", "demo", "--to", "hub"]).success();
    let text = stub_text(&hub, "demo");
    assert_hosts(&text, &["*"]);
    assert_url(&text, "https://example.test/team/demo.git");
}

#[test]
fn move_to_repo_defaults_to_the_current_host_and_detects_the_url() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    stub(&hub, "demo");
    let repo = git_repo(tmp.path(), "git@github.com:team/demo.git");

    run_as(
        &hub,
        "here",
        &[
            "move",
            "demo",
            "--to",
            "repo",
            "--repo",
            repo.to_str().unwrap(),
        ],
    )
    .success();

    let text = stub_text(&hub, "demo");
    assert_hosts(&text, &["here"]);
    assert_url(&text, "git@github.com:team/demo.git");
}

#[test]
fn move_host_flags_override_the_direction_default() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    stub(&hub, "demo");
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();

    run_as(
        &hub,
        "here",
        &[
            "move",
            "demo",
            "--to",
            "repo",
            "--repo",
            repo.to_str().unwrap(),
            "--host",
            "jade",
        ],
    )
    .success();
    assert_hosts(&stub_text(&hub, "demo"), &["jade"]);
}

/// Commit `repo`'s working tree with an explicit identity, so the suite does
/// not need a global git config.
fn commit_repo(repo: &Path) {
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(repo)
            .env("GIT_AUTHOR_NAME", "test")
            .env("GIT_AUTHOR_EMAIL", "test@example.test")
            .env("GIT_COMMITTER_NAME", "test")
            .env("GIT_COMMITTER_EMAIL", "test@example.test")
            // Ignore a user's `commit.gpgsign`, which would prompt for a key.
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .args(args)
            .output()
            .expect("git");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "--quiet"]);
    git(&["add", "-A"]);
    git(&["commit", "--quiet", "-m", "initial"]);
}

fn git_url(repo: &Path) -> String {
    format!("file://{}", repo.display())
}

/// A hybrid stub at `<repo>/lore` with an optional `url`.
fn hybrid_stub(hub: &Path, slug: &str, repo: &Path, url: Option<&str>) {
    fs::create_dir_all(hub.join("projects")).unwrap();
    let mut text = format!(
        "---\nslug: {slug}\nmode: hybrid\npath: {}\nrepo: {}\nscope: personal\n",
        repo.join("lore").display(),
        repo.display()
    );
    if let Some(url) = url {
        text.push_str(&format!("url: {url}\n"));
    }
    text.push_str("---\n");
    fs::write(hub.join("projects").join(format!("{slug}.md")), text).unwrap();
}

/// A committed source repo holding a `lore/` bundle, for cloning.
fn bundle_source(root: &Path, name: &str) -> String {
    let repo = root.join(name);
    fs::create_dir_all(&repo).unwrap();
    bundle(&repo.join("lore"));
    commit_repo(&repo);
    git_url(&repo)
}

#[test]
fn clone_into_the_recorded_repo_adds_the_host() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let url = bundle_source(tmp.path(), "source");
    let target = tmp.path().join("dev/demo");
    hybrid_stub(&hub, "demo", &target, Some(&url));

    let out = stdout_of(run_as(&hub, "here", &["clone", "demo"]).success());

    assert!(target.join("lore/backlog/config.yml").is_file());
    assert!(out.contains("next: lore index"), "{out}");
    assert_hosts(&stub_text(&hub, "demo"), &["here"]);
}

#[test]
fn clone_to_is_used_when_the_stub_records_no_repo() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let url = bundle_source(tmp.path(), "source");
    write_stub(&hub, "demo", &[], Some(&url));
    bundle(&hub.join("projects/demo"));
    let target = tmp.path().join("elsewhere/demo");

    run_as(
        &hub,
        "here",
        &["clone", "demo", "--to", target.to_str().unwrap()],
    )
    .success();

    assert!(target.join("lore/backlog/config.yml").is_file());
    assert_hosts(&stub_text(&hub, "demo"), &["here"]);
}

#[test]
fn clone_defaults_to_home_dev_and_the_url_repo_name() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let url = bundle_source(tmp.path(), "demo");
    write_stub(&hub, "demo", &[], Some(&url));
    bundle(&hub.join("projects/demo"));
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).unwrap();

    let mut cmd = lore();
    cmd.env("LORE_ROOT", &hub)
        .env("HOME", &home)
        .env("LORE_HOSTNAME", "here")
        .args(["clone", "demo"]);
    let out = stdout_of(cmd.assert().success());

    assert!(home.join("dev/demo/lore/backlog/config.yml").is_file());
    assert!(!out.contains("no bundle"), "{out}");
}

#[test]
fn clone_no_host_leaves_the_stub_alone() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let url = bundle_source(tmp.path(), "source");
    let target = tmp.path().join("dev/demo");
    hybrid_stub(&hub, "demo", &target, Some(&url));

    run_as(&hub, "here", &["clone", "demo", "--no-host"]).success();

    assert!(target.join("lore/backlog/config.yml").is_file());
    assert!(!stub_text(&hub, "demo").contains("hosts:"), "hosts written");
}

#[test]
fn clone_dry_run_prints_the_plan_without_cloning() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let url = bundle_source(tmp.path(), "source");
    let target = tmp.path().join("dev/demo");
    hybrid_stub(&hub, "demo", &target, Some(&url));
    let before = stub_text(&hub, "demo");

    let out = stdout_of(run_as(&hub, "here", &["clone", "demo", "--dry-run"]).success());

    assert!(out.contains(&format!("git clone {url}")), "{out}");
    assert!(!target.exists());
    assert_eq!(stub_text(&hub, "demo"), before);
}

#[test]
fn clone_refuses_an_existing_target_without_a_bundle() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let url = bundle_source(tmp.path(), "source");
    let target = tmp.path().join("dev/demo");
    fs::create_dir_all(&target).unwrap();
    hybrid_stub(&hub, "demo", &target, Some(&url));

    let out = run_as(&hub, "here", &["clone", "demo"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(stderr.contains("not overwriting"), "{stderr}");
    assert!(!stub_text(&hub, "demo").contains("hosts:"), "hosts written");
}

#[test]
fn clone_requires_a_url() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let target = tmp.path().join("dev/demo");
    hybrid_stub(&hub, "demo", &target, None);

    let out = run_as(&hub, "here", &["clone", "demo"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(stderr.contains("no url recorded"), "{stderr}");
}

#[test]
fn clone_of_a_present_repo_still_records_the_host() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let url = bundle_source(tmp.path(), "source");
    let target = tmp.path().join("dev/demo");
    bundle(&target.join("lore"));
    hybrid_stub(&hub, "demo", &target, Some(&url));

    let out = stdout_of(run_as(&hub, "here", &["clone", "demo"]).success());
    assert!(out.contains("skip demo: already present"), "{out}");
    assert_hosts(&stub_text(&hub, "demo"), &["here"]);
}

#[test]
fn clone_dry_run_prints_the_url_without_http_userinfo() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let target = tmp.path().join("dev/demo");
    hybrid_stub(
        &hub,
        "demo",
        &target,
        Some("https://user:pass@e.test/demo.git"),
    );

    let out = stdout_of(run_as(&hub, "here", &["clone", "demo", "--dry-run"]).success());
    assert!(out.contains("git clone https://e.test/demo.git"), "{out}");
    assert!(!out.contains("pass"), "{out}");
}

#[test]
fn clone_refuses_a_url_with_a_credential_and_prints_none() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let secret = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
    let url = format!("https://e.test/demo?token={secret}");
    let target = tmp.path().join("dev/demo");
    hybrid_stub(&hub, "demo", &target, Some(&url));

    let out = run_as(&hub, "here", &["clone", "demo"]).failure();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(!stderr.contains(secret), "{stderr}");
    assert!(stderr.contains("without credentials"), "{stderr}");
    assert!(!target.exists());
}

#[test]
fn clone_all_clones_missing_targets_and_skips_present_ones() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let one = bundle_source(tmp.path(), "source-one");
    let two = bundle_source(tmp.path(), "source-two");
    let present = tmp.path().join("dev/one");
    let missing = tmp.path().join("dev/two");
    bundle(&present.join("lore"));
    hybrid_stub(&hub, "one", &present, Some(&one));
    hybrid_stub(&hub, "two", &missing, Some(&two));

    let out = stdout_of(run_as(&hub, "here", &["clone", "--all"]).success());

    assert!(out.contains("skip one: already present"), "{out}");
    assert!(out.contains("cloned two ->"), "{out}");
    assert!(missing.join("lore/backlog/config.yml").is_file());
    // A present repo still records this host, so the stub stays usable here.
    assert_hosts(&stub_text(&hub, "one"), &["here"]);
    assert_hosts(&stub_text(&hub, "two"), &["here"]);

    // Per-stub targets make --to ambiguous.
    run(&hub, &["clone", "--all", "--to", "elsewhere"]).failure();
}

#[test]
fn clone_external_mode_clones_the_code_repo() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let url = bundle_source(tmp.path(), "source");
    let target = tmp.path().join("code/demo");
    write_stub(&hub, "demo", &[], Some(&url));
    bundle(&hub.join("projects/demo"));
    let stub = hub.join("projects/demo.md");
    let text = fs::read_to_string(&stub)
        .unwrap()
        .replace("---\n", &format!("---\nrepo: {}\n", target.display()));
    fs::write(&stub, text).unwrap();

    run_as(&hub, "here", &["clone", "demo"]).success();

    assert!(target.join(".git").is_dir());
    assert!(target.join("lore/backlog/config.yml").is_file());
    assert!(hub.join("projects/demo/backlog/config.yml").is_file());
    assert_hosts(&stub_text(&hub, "demo"), &["here"]);
}

#[test]
fn clone_reports_a_clone_without_a_bundle() {
    let tmp = TempDir::new().unwrap();
    let hub = tmp.path().join("hub");
    let source = tmp.path().join("plain");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("README.md"), "no bundle here\n").unwrap();
    commit_repo(&source);
    let target = tmp.path().join("dev/plain");
    hybrid_stub(&hub, "plain", &target, Some(&git_url(&source)));

    let out = stdout_of(run_as(&hub, "here", &["clone", "plain"]).success());

    assert!(
        out.contains(&format!(
            "cloned, but no bundle at {}",
            target.join("lore").display()
        )),
        "{out}"
    );
}
