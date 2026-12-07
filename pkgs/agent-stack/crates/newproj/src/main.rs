//! `newproj` - scaffold a project from a template directory.

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;

use anyhow::{bail, Context, Result};
use clap::{CommandFactory, Parser, Subcommand};
use clap_complete::Shell;
use walkdir::WalkDir;

#[derive(Debug, Parser)]
#[command(
    name = "newproj",
    version,
    about = "Scaffold a project from a template",
    disable_help_subcommand = true
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// List available templates
    List {
        /// Template directory root
        #[arg(long, value_name = "DIR")]
        templates: Option<PathBuf>,
    },
    /// Create a project from a template
    New {
        /// Template name
        template: String,
        /// Project name (kebab-case); defaults to the directory name with --here
        name: Option<String>,
        /// Parent directory of the new project (defaults to the current directory)
        #[arg(long, value_name = "DIR")]
        dir: Option<PathBuf>,
        /// Scaffold into the current directory (must be empty)
        #[arg(long, conflicts_with = "dir")]
        here: bool,
        /// Project description
        #[arg(long, default_value = "")]
        description: String,
        /// Skip git init, add, and commit
        #[arg(long)]
        no_git: bool,
        /// Do not sign the initial commit
        #[arg(long)]
        no_sign: bool,
        /// Skip lore bundle bootstrap
        #[arg(long)]
        no_notes: bool,
        /// Template directory root
        #[arg(long, value_name = "DIR")]
        templates: Option<PathBuf>,
    },
    /// Add a lore bundle to an existing repository
    Adopt {
        /// Project slug (kebab-case); defaults to the directory basename
        name: Option<String>,
        /// Repository to adopt (defaults to the current directory)
        #[arg(long, value_name = "DIR")]
        dir: Option<PathBuf>,
        /// Print the lore commands instead of running them
        #[arg(long)]
        dry_run: bool,
    },
    /// Print shell completions
    Completions {
        #[arg(value_enum)]
        shell: Shell,
    },
}

fn main() {
    let cli = Cli::parse();
    if let Err(error) = run(cli) {
        eprintln!("error: {error:#}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Command::Completions { shell } => {
            clap_complete::generate(
                shell,
                &mut Cli::command(),
                "newproj",
                &mut std::io::stdout(),
            );
            Ok(())
        }
        Command::List { templates } => list(templates.as_deref()),
        Command::Adopt { name, dir, dry_run } => adopt(name, dir, dry_run),
        Command::New {
            template,
            name,
            dir,
            here,
            description,
            no_git,
            no_sign,
            no_notes,
            templates,
        } => {
            let (dest, name) = resolve_dest(here, dir, name, &env::current_dir()?)?;
            let git = if no_git {
                Git::None
            } else if no_sign {
                Git::Unsigned
            } else {
                Git::Signed
            };
            let scaffold = Scaffold {
                template,
                name,
                dest,
                must_be_empty: here,
                description,
                author: author(),
                date: chrono::Local::now().format("%Y-%m-%d").to_string(),
                templates_root: template_root(templates.as_deref())?,
                git,
                bootstrap_notes: !no_notes,
                notes_bin: "lore".to_string(),
            };
            let dest = scaffold.run()?;
            println!();
            println!("Next:");
            println!("  cd {}", dest.display());
            println!("  direnv allow");
            println!("  opencode");
            Ok(())
        }
    }
}

fn list(root: Option<&Path>) -> Result<()> {
    let root = template_root(root)?;
    let entries =
        fs::read_dir(&root).with_context(|| format!("reading template root {}", root.display()))?;
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.with_context(|| format!("reading template root {}", root.display()))?;
        if entry.file_type()?.is_dir() {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    names.sort();
    for name in names {
        println!("{name}");
    }
    Ok(())
}

/// Resolve the template root: flag, then `NEWPROJ_TEMPLATES`, then
/// `$XDG_CONFIG_HOME/newproj/templates`, then `$HOME/.config/newproj/templates`.
fn template_root(explicit: Option<&Path>) -> Result<PathBuf> {
    if let Some(dir) = explicit {
        return Ok(dir.to_path_buf());
    }
    if let Some(dir) = env::var_os("NEWPROJ_TEMPLATES") {
        return Ok(PathBuf::from(dir));
    }
    let config_home = match env::var_os("XDG_CONFIG_HOME") {
        Some(dir) => PathBuf::from(dir),
        None => match env::var_os("HOME") {
            Some(home) => PathBuf::from(home).join(".config"),
            None => bail!("cannot find templates: set --templates, NEWPROJ_TEMPLATES, XDG_CONFIG_HOME, or HOME"),
        },
    };
    Ok(config_home.join("newproj").join("templates"))
}

fn author() -> String {
    if let Ok(output) = ProcessCommand::new("git")
        .args(["config", "user.name"])
        .output()
    {
        if output.status.success() {
            let name = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !name.is_empty() {
                return name;
            }
        }
    }
    env::var("USER")
        .ok()
        .filter(|user| !user.is_empty())
        .unwrap_or_else(|| "unknown".to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Git {
    Signed,
    Unsigned,
    None,
}

#[derive(Debug)]
struct Scaffold {
    template: String,
    name: String,
    dest: PathBuf,
    must_be_empty: bool,
    description: String,
    author: String,
    date: String,
    templates_root: PathBuf,
    git: Git,
    bootstrap_notes: bool,
    notes_bin: String,
}

impl Scaffold {
    fn run(&self) -> Result<PathBuf> {
        if !is_kebab_case(&self.name) {
            bail!(
                "invalid project name {:?}: use kebab-case ([a-z0-9]+(-[a-z0-9]+)*)",
                self.name
            );
        }
        let source = template_dir(&self.templates_root, &self.template)?;
        if self.must_be_empty {
            let mut entries = fs::read_dir(&self.dest)
                .with_context(|| format!("reading {}", self.dest.display()))?;
            let entry = entries
                .next()
                .transpose()
                .with_context(|| format!("reading {}", self.dest.display()))?;
            if entry.is_some() {
                bail!(
                    "directory is not empty: {}; scaffold into a new dir, or add the bundle manually",
                    self.dest.display()
                );
            }
        } else if self.dest.exists() {
            bail!("destination already exists: {}", self.dest.display());
        }

        let context = Placeholders::new(&self.name, &self.description, &self.author, &self.date);
        fs::create_dir_all(&self.dest)
            .with_context(|| format!("creating {}", self.dest.display()))?;
        let mut created = Vec::new();
        if let Err(error) = copy_tree(&source, &self.dest, &context, &mut created) {
            remove_created(&created);
            if !self.must_be_empty {
                let _ = fs::remove_dir(&self.dest);
            }
            return Err(error);
        }

        if self.bootstrap_notes {
            if let Err(error) = bootstrap_notes(&self.notes_bin, &self.name, &self.dest) {
                eprintln!("{}", notes_warning(&error, &self.name, &self.dest));
            }
        }

        run_post_create(&self.dest);

        match self.git {
            Git::None => {}
            git => {
                git_run(&["init", "-b", "main"], &self.dest)?;
                git_run(&["add", "-A"], &self.dest)?;
                let message = format!("chore: scaffold from {}", self.template);
                let mut args = Vec::new();
                if git == Git::Unsigned {
                    args.extend(["-c", "commit.gpgsign=false"]);
                }
                args.extend(["commit", "-m", &message]);
                git_run(&args, &self.dest)?;
            }
        }

        println!("Created {} from {}", self.dest.display(), self.template);
        Ok(self.dest.clone())
    }
}

/// Resolve the scaffold destination and project name.
fn resolve_dest(
    here: bool,
    dir: Option<PathBuf>,
    name: Option<String>,
    cwd: &Path,
) -> Result<(PathBuf, String)> {
    if here {
        let name = match name {
            Some(name) => name,
            None => {
                let basename = cwd
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if !is_kebab_case(&basename) {
                    bail!(
                        "invalid project name {basename:?}: use kebab-case, or pass a name: newproj new <template> <name> --here"
                    );
                }
                basename
            }
        };
        return Ok((cwd.to_path_buf(), name));
    }
    let name = name.ok_or_else(|| anyhow::anyhow!("missing project name"))?;
    Ok((dir.unwrap_or_else(|| PathBuf::from(".")).join(&name), name))
}

fn is_kebab_case(name: &str) -> bool {
    !name.is_empty()
        && name.split('-').all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
}

fn template_dir(root: &Path, name: &str) -> Result<PathBuf> {
    if name.is_empty() || name == "." || name == ".." || name.contains('/') {
        bail!("invalid template name: {name:?}");
    }
    let dir = root.join(name);
    if !dir.is_dir() {
        bail!(
            "template {name:?} not found: {} (template root {})",
            dir.display(),
            root.display()
        );
    }
    Ok(dir)
}

#[derive(Debug)]
struct Placeholders {
    project: String,
    description: String,
    author: String,
    year: String,
    date: String,
}

impl Placeholders {
    fn new(project: &str, description: &str, author: &str, date: &str) -> Self {
        let year = date.split('-').next().unwrap_or(date).to_string();
        Self {
            project: project.to_string(),
            description: description.to_string(),
            author: author.to_string(),
            year,
            date: date.to_string(),
        }
    }

    fn render(&self, text: &str) -> String {
        text.replace("{{project}}", &self.project)
            .replace("{{description}}", &self.description)
            .replace("{{author}}", &self.author)
            .replace("{{year}}", &self.year)
            .replace("{{date}}", &self.date)
    }
}

fn copy_tree(
    source: &Path,
    dest: &Path,
    context: &Placeholders,
    created: &mut Vec<PathBuf>,
) -> Result<()> {
    for entry in WalkDir::new(source).sort_by_file_name() {
        let entry = entry.with_context(|| format!("walking {}", source.display()))?;
        let relative = entry
            .path()
            .strip_prefix(source)
            .with_context(|| format!("resolving {}", entry.path().display()))?;
        if relative.as_os_str().is_empty() {
            continue;
        }
        let target = dest.join(relative);
        let file_type = entry.file_type();
        if file_type.is_dir() {
            match fs::create_dir(&target) {
                Ok(()) => created.push(target),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => {
                    return Err(error).with_context(|| format!("creating {}", target.display()))
                }
            }
        } else if file_type.is_file() {
            let bytes = fs::read(entry.path())
                .with_context(|| format!("reading {}", entry.path().display()))?;
            let rendered = match String::from_utf8(bytes) {
                Ok(text) => Some(context.render(&text)),
                Err(_) => None,
            };
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
                .with_context(|| format!("creating {}", target.display()))?;
            created.push(target.clone());
            match rendered {
                Some(text) => file
                    .write_all(text.as_bytes())
                    .with_context(|| format!("writing {}", target.display()))?,
                None => {
                    let mut source = fs::File::open(entry.path())
                        .with_context(|| format!("reading {}", entry.path().display()))?;
                    std::io::copy(&mut source, &mut file)
                        .with_context(|| format!("writing {}", target.display()))?;
                }
            }
        } else {
            bail!(
                "template contains an unsupported entry: {}",
                entry.path().display()
            );
        }
    }
    Ok(())
}

/// Remove the paths `copy_tree` created, files first, then directories, newest
/// first. A pre-existing path that caused a collision is never tracked.
fn remove_created(created: &[PathBuf]) {
    for path in created.iter().rev().filter(|path| !path.is_dir()) {
        let _ = fs::remove_file(path);
    }
    for path in created.iter().rev().filter(|path| path.is_dir()) {
        let _ = fs::remove_dir(path);
    }
}

enum NotesError {
    New(anyhow::Error),
    Move(anyhow::Error),
}

impl std::fmt::Display for NotesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::New(error) | Self::Move(error) => write!(f, "{error:#}"),
        }
    }
}

fn notes_warning(error: &NotesError, name: &str, dest: &Path) -> String {
    let dest = dest.display();
    match error {
        NotesError::New(error) => format!(
            "warning: lore bootstrap skipped ({error:#})\n  run later:\n    lore new {name}\n    lore move {name} --to repo --repo {dest}"
        ),
        NotesError::Move(error) => format!(
            "warning: lore bundle created in the hub but not moved ({error:#})\n  run: lore move {name} --to repo --repo {dest}"
        ),
    }
}

fn notes_command(notes_bin: &str, args: &[&str]) -> Result<()> {
    let output = ProcessCommand::new(notes_bin)
        .args(args)
        .output()
        .with_context(|| format!("running {notes_bin} {}", args.join(" ")))?;
    if !output.status.success() {
        bail!(
            "{notes_bin} {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

fn bootstrap_notes(notes_bin: &str, name: &str, dest: &Path) -> Result<(), NotesError> {
    let repo = dest.to_string_lossy();
    notes_command(notes_bin, &["new", name]).map_err(NotesError::New)?;
    notes_command(
        notes_bin,
        &["move", name, "--to", "repo", "--repo", repo.as_ref()],
    )
    .map_err(NotesError::Move)?;
    println!("lore: {name} bundle at {}", dest.join("lore").display());
    Ok(())
}

fn notes_passthrough(notes_bin: &str, args: &[&OsStr]) -> Result<()> {
    let display = args
        .iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(" ");
    let status = ProcessCommand::new(notes_bin)
        .args(args)
        .status()
        .with_context(|| format!("running {notes_bin} {display}"))?;
    if !status.success() {
        bail!("{notes_bin} {display} failed: {status}");
    }
    Ok(())
}

/// Quote a path for a printed shell command. Display only; execution gets the
/// raw `OsStr`.
// shortcut: non-UTF-8 paths are displayed lossily; execution passes the raw OsStr.
fn shell_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

/// Add a lore bundle to an existing repository through `lore new` + `lore move`.
fn adopt(name: Option<String>, dir: Option<PathBuf>, dry_run: bool) -> Result<()> {
    let repo = match dir {
        Some(dir) => dir,
        None => env::current_dir().context("reading the current directory")?,
    };
    if !repo.is_dir() {
        bail!("not a directory: {}", repo.display());
    }
    let name = match name {
        Some(name) => name,
        None => repo
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
    };
    if !is_kebab_case(&name) {
        bail!(
            "invalid project name {name:?}: use kebab-case ([a-z0-9]+(-[a-z0-9]+)*) or pass NAME"
        );
    }
    if let Some(bundle) = ["lore", "notes", ".notes"]
        .map(|name| repo.join(name))
        .into_iter()
        .find(|path| path.exists())
    {
        bail!(
            "{} already has a lore bundle at {}; see `lore status`",
            repo.display(),
            bundle.display()
        );
    }
    let repo_display = shell_quote(&repo);
    if dry_run {
        println!("lore new {name}");
        println!("lore move {name} --to repo --repo {repo_display}");
        return Ok(());
    }
    notes_passthrough("lore", &[OsStr::new("new"), OsStr::new(&name)])?;
    notes_passthrough(
        "lore",
        &[
            OsStr::new("move"),
            OsStr::new(&name),
            OsStr::new("--to"),
            OsStr::new("repo"),
            OsStr::new("--repo"),
            repo.as_os_str(),
        ],
    )
    .with_context(|| format!("run: lore move {name} --to repo --repo {repo_display}"))?;
    println!("adopted {name} at {}", repo.join("lore").display());
    Ok(())
}

/// Run the template's optional `scripts/post-new.sh` hook. Failures warn and
/// never abort the scaffold.
fn run_post_create(dest: &Path) {
    let script = dest.join("scripts").join("post-new.sh");
    if !script.is_file() {
        return;
    }
    match ProcessCommand::new("sh")
        .arg("scripts/post-new.sh")
        .current_dir(dest)
        .status()
    {
        Ok(status) if status.success() => {}
        Ok(status) => {
            eprintln!("warning: scripts/post-new.sh exited with {status}; the scaffold continued")
        }
        Err(error) => eprintln!(
            "warning: scripts/post-new.sh could not run ({error}); the scaffold continued"
        ),
    }
}

fn git_run(args: &[&str], dir: &Path) -> Result<()> {
    let output = ProcessCommand::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .with_context(|| format!("running git {}", args.join(" ")))?;
    if !output.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    static NEXT: AtomicU32 = AtomicU32::new(0);
    /// PATH is process-global; every test that mutates it holds this lock.
    static PATH_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .subsec_nanos();
            let path = env::temp_dir().join(format!(
                "newproj-test-{label}-{}-{nanos}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::SeqCst)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn scaffold(root: &Path, name: &str, git: Git) -> Scaffold {
        Scaffold {
            template: "demo".to_string(),
            name: name.to_string(),
            dest: root.join("parent").join(name),
            must_be_empty: false,
            description: "a demo project".to_string(),
            author: "Test User".to_string(),
            date: "2026-11-15".to_string(),
            templates_root: root.join("templates"),
            git,
            bootstrap_notes: false,
            notes_bin: "lore".to_string(),
        }
    }

    #[cfg(unix)]
    fn fake_notes(dir: &Path, body: &str) -> PathBuf {
        fake_notes_named(dir, "fake-lore", body)
    }

    #[cfg(unix)]
    fn fake_notes_named(dir: &Path, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let path = dir.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// Run `f` with a fake `lore` shim first on PATH; PATH is shared by
    /// concurrent tests, so the lock covers the whole mutation.
    #[cfg(unix)]
    fn with_fake_notes<R>(temp: &TempDir, body: &str, f: impl FnOnce() -> R) -> R {
        let bin = temp.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        fake_notes_named(&bin, "lore", body);
        let _guard = PATH_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let old_path = env::var_os("PATH");
        let path = match &old_path {
            Some(path) => format!("{}:{}", bin.display(), path.to_string_lossy()),
            None => bin.display().to_string(),
        };
        env::set_var("PATH", path);
        let result = f();
        match &old_path {
            Some(path) => env::set_var("PATH", path),
            None => env::remove_var("PATH"),
        }
        result
    }

    fn demo_template(root: &Path) {
        let template = root.join("templates").join("demo");
        fs::create_dir_all(template.join("src")).unwrap();
        fs::write(
            template.join("Cargo.toml"),
            "[package]\nname = \"{{project}}\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        fs::write(
            template.join("src/main.rs"),
            "// {{project}} - {{description}} ({{author}}, {{year}} {{date}})\n",
        )
        .unwrap();
        fs::write(template.join(".gitignore"), "/target\n").unwrap();
    }

    #[test]
    fn kebab_case_names_are_valid() {
        for name in ["a", "tool", "foo-bar", "a1-b2-c3", "0"] {
            assert!(is_kebab_case(name), "{name} should be valid");
        }
    }

    #[test]
    fn other_names_are_invalid() {
        for name in [
            "", "-", "--", "-foo", "foo-", "Foo", "foo_bar", "foo--bar", "foo bar",
        ] {
            assert!(!is_kebab_case(name), "{name:?} should be invalid");
        }
    }

    #[test]
    fn placeholders_are_substituted() {
        let context = Placeholders::new("demo", "does things", "Test User", "2026-11-15");
        assert_eq!(
            context.render("{{project}} {{description}} {{author}} {{year}} {{date}}"),
            "demo does things Test User 2026 2026-11-15"
        );
        assert_eq!(context.render("no placeholders"), "no placeholders");
    }

    #[test]
    fn template_is_copied_with_substitutions() {
        let temp = TempDir::new("copy");
        demo_template(temp.path());
        let scaffold = scaffold(temp.path(), "my-tool", Git::None);
        let dest = scaffold.run().unwrap();

        let cargo = fs::read_to_string(dest.join("Cargo.toml")).unwrap();
        assert!(cargo.contains("name = \"my-tool\""));
        let main = fs::read_to_string(dest.join("src/main.rs")).unwrap();
        assert_eq!(
            main,
            "// my-tool - a demo project (Test User, 2026 2026-11-15)\n"
        );
        assert_eq!(
            fs::read_to_string(dest.join(".gitignore")).unwrap(),
            "/target\n"
        );
        assert!(!dest.join(".git").exists());
    }

    #[test]
    #[cfg(unix)]
    fn post_create_hook_runs() {
        let temp = TempDir::new("post-new");
        demo_template(temp.path());
        let scripts = temp.path().join("templates/demo/scripts");
        fs::create_dir_all(&scripts).unwrap();
        fs::write(scripts.join("post-new.sh"), "touch hook-ran\n").unwrap();
        let scaffold = scaffold(temp.path(), "my-tool", Git::None);

        let dest = scaffold.run().unwrap();

        assert!(dest.join("hook-ran").is_file());
    }

    #[test]
    #[cfg(unix)]
    fn post_create_failure_does_not_abort() {
        let temp = TempDir::new("post-new-fail");
        demo_template(temp.path());
        let scripts = temp.path().join("templates/demo/scripts");
        fs::create_dir_all(&scripts).unwrap();
        fs::write(scripts.join("post-new.sh"), "exit 1\n").unwrap();
        let scaffold = scaffold(temp.path(), "my-tool", Git::None);

        let dest = scaffold.run().unwrap();

        assert!(dest.join("Cargo.toml").is_file());
    }

    #[test]
    fn resolve_dest_joins_dir_and_name() {
        let dir = Path::new("/tmp/projects");
        let (dest, name) = resolve_dest(
            false,
            Some(dir.to_path_buf()),
            Some("my-tool".to_string()),
            Path::new("/cwd"),
        )
        .unwrap();
        assert_eq!(dest, dir.join("my-tool"));
        assert_eq!(name, "my-tool");
    }

    #[test]
    fn resolve_dest_requires_a_name_without_here() {
        let error = resolve_dest(false, None, None, Path::new("/cwd"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("missing project name"), "{error}");
    }

    #[test]
    fn resolve_dest_here_keeps_an_explicit_name() {
        let cwd = Path::new("/tmp/some-dir");
        let (dest, name) = resolve_dest(true, None, Some("my-tool".to_string()), cwd).unwrap();
        assert_eq!(dest, cwd);
        assert_eq!(name, "my-tool");
    }

    #[test]
    fn resolve_dest_here_derives_the_kebab_case_basename() {
        let cwd = Path::new("/tmp/storage-benchmark");
        let (dest, name) = resolve_dest(true, None, None, cwd).unwrap();
        assert_eq!(dest, cwd);
        assert_eq!(name, "storage-benchmark");
    }

    #[test]
    fn resolve_dest_here_rejects_a_non_kebab_case_basename() {
        let error = resolve_dest(true, None, None, Path::new("/tmp/storage_benchmark"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("invalid project name"), "{error}");
        assert!(error.contains("--here"), "{error}");
    }

    #[test]
    fn here_scaffolds_into_the_destination_itself() {
        let temp = TempDir::new("here");
        demo_template(temp.path());
        let dest = temp.path().join("here");
        fs::create_dir_all(&dest).unwrap();
        let mut scaffold = scaffold(temp.path(), "my-tool", Git::None);
        scaffold.dest = dest.clone();
        scaffold.must_be_empty = true;

        let created = scaffold.run().unwrap();

        assert_eq!(created, dest);
        assert!(dest.join("Cargo.toml").is_file());
        assert!(!dest.join("my-tool").exists());
    }

    #[test]
    fn non_empty_destination_with_must_be_empty_is_refused() {
        let temp = TempDir::new("non-empty");
        demo_template(temp.path());
        let dest = temp.path().join("here");
        fs::create_dir_all(dest.join(".git")).unwrap();
        let mut scaffold = scaffold(temp.path(), "my-tool", Git::None);
        scaffold.dest = dest.clone();
        scaffold.must_be_empty = true;

        let error = scaffold.run().unwrap_err().to_string();

        assert!(error.contains("directory is not empty"), "{error}");
        assert!(!dest.join("Cargo.toml").exists());
    }

    #[test]
    #[cfg(unix)]
    fn here_failure_keeps_the_directory_and_removes_created_files() {
        use std::os::unix::fs::symlink;

        let temp = TempDir::new("here-fail");
        demo_template(temp.path());
        symlink("missing", temp.path().join("templates/demo/link")).unwrap();
        let dest = temp.path().join("here");
        fs::create_dir_all(&dest).unwrap();
        let mut scaffold = scaffold(temp.path(), "my-tool", Git::None);
        scaffold.dest = dest.clone();
        scaffold.must_be_empty = true;

        let error = scaffold.run().unwrap_err().to_string();

        assert!(error.contains("unsupported entry"), "{error}");
        assert!(dest.is_dir(), "the --here directory was removed");
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
    }

    #[test]
    fn copy_tree_refuses_a_raced_file() {
        let temp = TempDir::new("race");
        demo_template(temp.path());
        let dest = temp.path().join("here");
        fs::create_dir_all(&dest).unwrap();
        let existing = dest.join("Cargo.toml");
        fs::write(&existing, "keep me").unwrap();
        let context = Placeholders::new("my-tool", "a demo project", "Test User", "2026-11-15");
        let mut created = Vec::new();

        let error = copy_tree(
            &temp.path().join("templates/demo"),
            &dest,
            &context,
            &mut created,
        )
        .unwrap_err();
        remove_created(&created);

        let kind = error
            .downcast_ref::<std::io::Error>()
            .map(std::io::Error::kind);
        assert_eq!(kind, Some(std::io::ErrorKind::AlreadyExists));
        assert_eq!(fs::read_to_string(&existing).unwrap(), "keep me");
        assert!(!dest.join(".gitignore").exists());
    }

    #[test]
    fn existing_destination_is_refused() {
        let temp = TempDir::new("exists");
        demo_template(temp.path());
        let scaffold = scaffold(temp.path(), "my-tool", Git::None);
        fs::create_dir_all(temp.path().join("parent/my-tool")).unwrap();

        let error = scaffold.run().unwrap_err().to_string();
        assert!(error.contains("destination already exists"), "{error}");
    }

    #[test]
    fn invalid_project_name_is_refused() {
        let temp = TempDir::new("name");
        demo_template(temp.path());
        let scaffold = scaffold(temp.path(), "My_Tool", Git::None);

        let error = scaffold.run().unwrap_err().to_string();
        assert!(error.contains("invalid project name"), "{error}");
    }

    #[test]
    fn unknown_template_is_refused() {
        let temp = TempDir::new("template");
        demo_template(temp.path());
        let mut scaffold = scaffold(temp.path(), "my-tool", Git::None);
        scaffold.template = "missing".to_string();

        let error = scaffold.run().unwrap_err().to_string();
        assert!(error.contains("not found"), "{error}");
        assert!(!temp.path().join("parent/my-tool").exists());
    }

    #[test]
    #[cfg(unix)]
    fn no_notes_skips_the_notes_binary() {
        let temp = TempDir::new("no-notes");
        demo_template(temp.path());
        let sentinel = temp.path().join("notes-called");
        let fake = fake_notes(temp.path(), &format!("touch '{}'\n", sentinel.display()));
        let mut scaffold = scaffold(temp.path(), "my-tool", Git::None);
        scaffold.notes_bin = fake.to_string_lossy().into_owned();

        let dest = scaffold.run().unwrap();

        assert!(dest.join("Cargo.toml").is_file());
        assert!(!dest.join(".notes").exists());
        assert!(!sentinel.exists());
    }

    #[test]
    #[cfg(unix)]
    fn notes_are_bootstrapped_with_new_then_move() {
        let temp = TempDir::new("notes-ok");
        demo_template(temp.path());
        let log = temp.path().join("calls.log");
        let fake = fake_notes(
            temp.path(),
            &format!("printf '%s\\n' \"$@\" >> '{}'\n", log.display()),
        );
        let mut scaffold = scaffold(temp.path(), "my-tool", Git::None);
        scaffold.notes_bin = fake.to_string_lossy().into_owned();
        scaffold.bootstrap_notes = true;

        let dest = scaffold.run().unwrap();

        assert_eq!(
            fs::read_to_string(&log).unwrap(),
            format!(
                "new\nmy-tool\nmove\nmy-tool\n--to\nrepo\n--repo\n{}\n",
                dest.display()
            )
        );
    }

    #[test]
    #[cfg(unix)]
    fn here_notes_argv_uses_the_cwd() {
        let temp = TempDir::new("notes-here");
        demo_template(temp.path());
        let log = temp.path().join("calls.log");
        let bin = temp.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        fake_notes_named(
            &bin,
            "lore",
            &format!("printf '%s\\n' \"$@\" >> '{}'\n", log.display()),
        );
        let _guard = PATH_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let old_path = env::var_os("PATH");
        let path = match &old_path {
            Some(path) => format!("{}:{}", bin.display(), path.to_string_lossy()),
            None => bin.display().to_string(),
        };
        env::set_var("PATH", path);
        let dest = temp.path().join("here");
        fs::create_dir_all(&dest).unwrap();
        let mut scaffold = scaffold(temp.path(), "my-tool", Git::None);
        scaffold.dest = dest.clone();
        scaffold.must_be_empty = true;
        scaffold.bootstrap_notes = true;

        let result = scaffold.run();
        match &old_path {
            Some(path) => env::set_var("PATH", path),
            None => env::remove_var("PATH"),
        }
        let dest = result.unwrap();

        assert_eq!(
            fs::read_to_string(&log).unwrap(),
            format!(
                "new\nmy-tool\nmove\nmy-tool\n--to\nrepo\n--repo\n{}\n",
                dest.display()
            )
        );
    }

    #[test]
    fn bootstrap_notes_reports_a_missing_binary() {
        let temp = TempDir::new("notes-missing");
        let missing = temp.path().join("no-such-notes");

        let error = bootstrap_notes(missing.to_str().unwrap(), "my-tool", temp.path())
            .unwrap_err()
            .to_string();

        assert!(error.contains("running"), "{error}");
    }

    #[test]
    #[cfg(unix)]
    fn scaffold_survives_missing_and_failing_notes() {
        let temp = TempDir::new("notes-fail");
        demo_template(temp.path());

        let mut missing = scaffold(temp.path(), "missing-tool", Git::None);
        missing.bootstrap_notes = true;
        missing.notes_bin = temp
            .path()
            .join("no-such-notes")
            .to_string_lossy()
            .into_owned();
        let dest = missing.run().unwrap();
        assert!(dest.join("Cargo.toml").is_file());

        let failing_bin = fake_notes(temp.path(), "exit 1\n");
        let mut failing = scaffold(temp.path(), "failing-tool", Git::None);
        failing.bootstrap_notes = true;
        failing.notes_bin = failing_bin.to_string_lossy().into_owned();
        let dest = failing.run().unwrap();
        assert!(dest.join("Cargo.toml").is_file());
    }

    #[test]
    #[cfg(unix)]
    fn move_failure_warns_with_move_only() {
        let temp = TempDir::new("notes-move-fail");
        demo_template(temp.path());
        let fake = fake_notes(
            temp.path(),
            "if [ \"$1\" = new ]; then exit 0; fi\necho 'move failed' >&2\nexit 1\n",
        );

        let mut scaffold = scaffold(temp.path(), "my-tool", Git::None);
        scaffold.notes_bin = fake.to_string_lossy().into_owned();
        scaffold.bootstrap_notes = true;
        let dest = scaffold.run().unwrap();

        assert!(dest.join("Cargo.toml").is_file());
        assert!(!dest.join(".notes").exists());

        let error = bootstrap_notes(&scaffold.notes_bin, "my-tool", &dest).unwrap_err();
        assert!(matches!(&error, NotesError::Move(_)));
        let warning = notes_warning(&error, "my-tool", &dest);
        assert!(warning.contains("lore move my-tool --to repo --repo"));
        assert!(!warning.contains("lore new"), "{warning}");
    }

    #[test]
    fn shell_quote_escapes_single_quotes() {
        assert_eq!(shell_quote(Path::new("/a b/it's")), "'/a b/it'\\''s'");
    }

    #[cfg(unix)]
    fn adopt_repo(temp: &TempDir) -> PathBuf {
        let repo = temp.path().join("my-repo");
        fs::create_dir_all(&repo).unwrap();
        repo
    }

    #[test]
    #[cfg(unix)]
    fn adopt_derives_the_name_from_the_directory_basename() {
        let temp = TempDir::new("adopt-default");
        let repo = adopt_repo(&temp);
        let log = temp.path().join("calls.log");

        with_fake_notes(
            &temp,
            &format!("printf '%s\\n' \"$@\" >> '{}'\n", log.display()),
            || adopt(None, Some(repo.clone()), false),
        )
        .unwrap();

        assert_eq!(
            fs::read_to_string(&log).unwrap(),
            format!(
                "new\nmy-repo\nmove\nmy-repo\n--to\nrepo\n--repo\n{}\n",
                repo.display()
            )
        );
    }

    #[test]
    #[cfg(unix)]
    fn adopt_keeps_an_explicit_name() {
        let temp = TempDir::new("adopt-name");
        let repo = adopt_repo(&temp);
        let log = temp.path().join("calls.log");

        with_fake_notes(
            &temp,
            &format!("printf '%s\\n' \"$@\" >> '{}'\n", log.display()),
            || adopt(Some("other-name".to_string()), Some(repo.clone()), false),
        )
        .unwrap();

        let calls = fs::read_to_string(&log).unwrap();
        assert!(calls.starts_with("new\nother-name\n"), "{calls}");
    }

    #[test]
    #[cfg(unix)]
    fn adopt_rejects_a_non_kebab_case_name() {
        let temp = TempDir::new("adopt-bad-name");
        let repo = adopt_repo(&temp);
        let log = temp.path().join("calls.log");

        let error = with_fake_notes(
            &temp,
            &format!("printf '%s\\n' \"$@\" >> '{}'\n", log.display()),
            || adopt(Some("Bad_Name".to_string()), Some(repo.clone()), false),
        )
        .unwrap_err()
        .to_string();

        assert!(error.contains("invalid project name"), "{error}");
        assert!(!log.exists());
    }

    #[test]
    fn adopt_rejects_a_missing_directory() {
        let temp = TempDir::new("adopt-missing");

        let error = adopt(None, Some(temp.path().join("missing")), false)
            .unwrap_err()
            .to_string();

        assert!(error.contains("not a directory"), "{error}");
    }

    #[test]
    #[cfg(unix)]
    fn adopt_refuses_an_existing_bundle() {
        for bundle in ["lore", "notes", ".notes"] {
            let temp = TempDir::new("adopt-existing");
            let repo = adopt_repo(&temp);
            fs::create_dir_all(repo.join(bundle)).unwrap();
            fs::write(repo.join(bundle).join("keep"), "keep").unwrap();
            let log = temp.path().join("calls.log");

            let error = with_fake_notes(
                &temp,
                &format!("printf '%s\\n' \"$@\" >> '{}'\n", log.display()),
                || adopt(None, Some(repo.clone()), false),
            )
            .unwrap_err()
            .to_string();

            assert!(
                error.contains("already has a lore bundle"),
                "{bundle}: {error}"
            );
            assert!(error.contains("lore status"), "{bundle}: {error}");
            assert!(!log.exists(), "{bundle}: lore was invoked");
            assert_eq!(
                fs::read_to_string(repo.join(bundle).join("keep")).unwrap(),
                "keep"
            );
        }
    }

    #[test]
    #[cfg(unix)]
    fn adopt_runs_new_then_move_with_the_repo() {
        let temp = TempDir::new("adopt-ok");
        let repo = adopt_repo(&temp);
        let log = temp.path().join("calls.log");

        with_fake_notes(
            &temp,
            &format!("printf '%s\\n' \"$@\" >> '{}'\n", log.display()),
            || adopt(None, Some(repo.clone()), false),
        )
        .unwrap();

        assert_eq!(
            fs::read_to_string(&log).unwrap(),
            format!(
                "new\nmy-repo\nmove\nmy-repo\n--to\nrepo\n--repo\n{}\n",
                repo.display()
            )
        );
    }

    #[test]
    #[cfg(unix)]
    fn adopt_move_failure_carries_the_retry_hint() {
        let temp = TempDir::new("adopt-move-fail");
        let repo = adopt_repo(&temp);
        let log = temp.path().join("calls.log");

        let error = with_fake_notes(
            &temp,
            &format!(
                "printf '%s\\n' \"$@\" >> '{}'\nif [ \"$1\" = new ]; then exit 0; fi\nexit 1\n",
                log.display()
            ),
            || adopt(None, Some(repo.clone()), false),
        )
        .unwrap_err();

        let text = format!("{error:#}");
        assert!(
            text.contains(&format!(
                "run: lore move my-repo --to repo --repo '{}'",
                repo.display()
            )),
            "{text}"
        );
        assert!(!repo.join(".notes").exists());
    }

    #[test]
    #[cfg(unix)]
    fn adopt_dry_run_runs_nothing() {
        let temp = TempDir::new("adopt-dry");
        let repo = adopt_repo(&temp);
        let sentinel = temp.path().join("called");

        with_fake_notes(&temp, &format!("touch '{}'\n", sentinel.display()), || {
            adopt(None, Some(repo.clone()), true)
        })
        .unwrap();

        assert!(!sentinel.exists());
        assert!(!repo.join(".notes").exists());
    }
}
