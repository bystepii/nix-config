// lore: keep project note bundles addressable regardless of where they live.
//
// A bundle is a directory with `backlog/config.yml` (a Backlog.md project).
// It lives either in the code repo (`<repo>/lore`) or in the hub
// (`~/lore/projects/<slug>`). The hub stub is the stable address: move the
// bundle, update the stub, and every `slug` reference still resolves. The
// deprecated repo names `notes` and `.notes` are still read.
use std::path::PathBuf;

use clap::{CommandFactory, Parser, Subcommand};

mod backlog;
mod commands;
mod context;
mod date;
mod error;
mod frontmatter;
mod fsutil;
mod model;
mod note_meta;
mod redact;
mod remote;

pub use error::{Error, Result};

use commands::{
    cmd_backlog, cmd_board, cmd_bundle, cmd_capture, cmd_clone, cmd_doctor, cmd_index, cmd_init,
    cmd_link, cmd_list, cmd_move, cmd_new, cmd_note, cmd_recall, cmd_redact, cmd_resolve,
    cmd_status, cmd_unlink, LinkSpec,
};
use context::Context;
use model::{Availability, Direction, Mode, NoteType};

/// `println!` panics when stdout is a closed pipe (`lore board | head`).
macro_rules! outln {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout().lock(), $($arg)*);
    }};
}

pub(crate) use outln;

#[derive(Parser)]
#[command(
    name = "lore",
    version,
    about = "Project note bundles across a hub and their repositories",
    after_help = "Environment: LORE_ROOT (default: $HOME/lore)"
)]
pub struct Cli {
    #[command(subcommand)]
    command: Command_,
}

#[derive(Subcommand)]
enum Command_ {
    /// Create the hub and its directories, then print the git commands
    Init,
    /// Create a hub-owned bundle and stub
    New {
        slug: String,
        #[arg(long, default_value = "personal")]
        scope: String,
        /// Hosts that hold the bundle (repeatable); defaults to every host
        #[arg(long = "host")]
        hosts: Vec<String>,
        /// Same as --host '*'
        #[arg(long, conflicts_with = "hosts")]
        all_hosts: bool,
        /// Remote URL for other hosts (no repo to detect it from)
        #[arg(long)]
        url: Option<String>,
    },
    /// Register an existing bundle (mode inferred from its location)
    Link {
        slug: String,
        #[arg(long)]
        path: PathBuf,
        #[arg(long)]
        repo: Option<PathBuf>,
        #[arg(long, value_enum)]
        mode: Option<Mode>,
        #[arg(long)]
        scope: Option<String>,
        /// Hosts that hold the bundle (repeatable); adds to the existing stub
        #[arg(long = "host")]
        hosts: Vec<String>,
        /// Same as --host '*'
        #[arg(long, conflicts_with = "hosts")]
        all_hosts: bool,
        /// Remote URL for other hosts; detected from the repo's origin when absent
        #[arg(long)]
        url: Option<String>,
        #[arg(long)]
        force: bool,
    },
    /// Remove the stub; the files are left alone
    Unlink { slug: String },
    /// Move a bundle between the hub and its repository
    Move {
        slug: String,
        #[arg(long, value_enum)]
        to: Direction,
        #[arg(long)]
        repo: Option<PathBuf>,
        /// Bundle directory inside the repo (applies to --to repo)
        #[arg(long, default_value = "lore", value_parser = ["lore"])]
        dir: String,
        /// Hosts that hold the bundle (repeatable); defaults to '*' into the
        /// hub, else this host
        #[arg(long = "host")]
        hosts: Vec<String>,
        /// Same as --host '*'
        #[arg(long, conflicts_with = "hosts")]
        all_hosts: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Clone a project's code repo from its stub's url
    Clone {
        /// Slug to clone; omit with --all
        #[arg(required_unless_present = "all", conflicts_with = "all")]
        slug: Option<String>,
        /// Clone into <dir> when no repo is recorded (a recorded repo wins)
        #[arg(long, conflicts_with = "all")]
        to: Option<PathBuf>,
        /// Clone every stub that records a url
        #[arg(long)]
        all: bool,
        /// Do not add this host to the stub's hosts
        #[arg(long)]
        no_host: bool,
        /// Print the plan; run no git and write nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Print the bundle path
    Resolve { slug: String },
    /// Print the bundle containing the working directory
    Bundle,
    /// List registered projects
    List,
    /// Check stubs, paths, and pointers
    Status {
        /// Treat warnings (orphan bundles) as failures
        #[arg(long)]
        strict: bool,
    },
    /// Report stale, superseded, dangling, orphan, and oversized notes
    Doctor {
        /// Registered project slug; defaults to the bundle containing the
        /// working directory, else the hub
        #[arg(long)]
        slug: Option<String>,
        /// Days after which an active note is stale
        #[arg(long, default_value_t = 180)]
        stale_days: i64,
        /// Treat warnings as failures
        #[arg(long)]
        strict: bool,
        /// Print the findings as JSON
        #[arg(long)]
        json: bool,
    },
    /// Regenerate <hub>/PROJECTS.md
    Index,
    /// Write the bundle's INDEX.md, and its bounded MEMORY.md roster
    Recall {
        /// Registered project slug; defaults to the bundle containing the
        /// working directory, else the hub
        #[arg(long)]
        slug: Option<String>,
        /// Also write MEMORY.md
        #[arg(long)]
        memory: bool,
        /// Entries in MEMORY.md (requires --memory)
        #[arg(long, default_value_t = 20, requires = "memory")]
        top_k: usize,
    },
    /// Render the current project's board, or every project outside a bundle
    Board,
    /// Run Backlog in the current bundle (or the hub)
    #[command(disable_help_flag = true)]
    Backlog {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Create a dated note in a project's bundle
    Note {
        /// Note title; omit for a timestamped note
        title: Option<String>,
        /// Registered project slug; defaults to the bundle containing the
        /// working directory, else the hub
        #[arg(long)]
        slug: Option<String>,
        #[arg(long = "type", value_enum, default_value = "note")]
        note_type: NoteType,
        /// Print the note instead of writing it
        #[arg(long)]
        print: bool,
    },
    /// Append a one-line entry to a bundle's inbox
    Capture {
        /// Text to capture (reads stdin when it is piped)
        text: Option<String>,
        /// Project slug; defaults to the bundle containing the working directory,
        /// else the hub inbox
        #[arg(long)]
        slug: Option<String>,
        /// Use the hub inbox instead of a project's
        #[arg(long, conflicts_with = "slug")]
        hub: bool,
        /// Store text that looks like a secret
        #[arg(long)]
        force: bool,
    },
    /// Check note content for secret-like values
    #[command(
        after_help = "Pre-commit hook (merge into an existing hook; do not overwrite):\n  lore redact --check --staged"
    )]
    Redact {
        /// Exit 1 when a finding is reported
        #[arg(long)]
        check: bool,
        /// Scan the git index instead of the working tree
        #[arg(long)]
        staged: bool,
        /// Allowlist file (default: <bundle>/redact-allowlist.txt)
        #[arg(long)]
        allowlist: Option<PathBuf>,
    },
    /// Print shell completions
    Completions {
        #[arg(value_enum)]
        shell: clap_complete::Shell,
    },
}

pub fn run(cli: Cli) -> Result<()> {
    if let Command_::Completions { shell } = &cli.command {
        clap_complete::generate(*shell, &mut Cli::command(), "lore", &mut std::io::stdout());
        return Ok(());
    }
    let ctx = Context::from_env()?;
    match cli.command {
        Command_::Init => cmd_init(&ctx),
        Command_::New {
            slug,
            scope,
            hosts,
            all_hosts,
            url,
        } => cmd_new(
            &ctx,
            &slug,
            &scope,
            Availability {
                hosts: &hosts,
                all_hosts,
                url: url.as_deref(),
            },
            &backlog::CommandBacklog,
        ),
        Command_::Link {
            slug,
            path,
            repo,
            mode,
            scope,
            hosts,
            all_hosts,
            url,
            force,
        } => cmd_link(
            &ctx,
            &slug,
            LinkSpec {
                path: &path,
                repo,
                mode,
                scope,
                availability: Availability {
                    hosts: &hosts,
                    all_hosts,
                    url: url.as_deref(),
                },
                force,
            },
        ),
        Command_::Unlink { slug } => cmd_unlink(&ctx, &slug),
        Command_::Move {
            slug,
            to,
            repo,
            dir,
            hosts,
            all_hosts,
            dry_run,
        } => cmd_move(
            &ctx,
            &slug,
            to,
            repo,
            &dir,
            Availability {
                hosts: &hosts,
                all_hosts,
                url: None,
            },
            dry_run,
        ),
        Command_::Clone {
            slug,
            to,
            all,
            no_host,
            dry_run,
        } => cmd_clone(&ctx, slug.as_deref(), to.as_deref(), all, no_host, dry_run),
        Command_::Resolve { slug } => cmd_resolve(&ctx, &slug),
        Command_::Bundle => cmd_bundle(&ctx),
        Command_::List => cmd_list(&ctx),
        Command_::Status { strict } => cmd_status(&ctx, strict),
        Command_::Doctor {
            slug,
            stale_days,
            strict,
            json,
        } => cmd_doctor(&ctx, slug.as_deref(), stale_days, strict, json),
        Command_::Index => cmd_index(&ctx),
        Command_::Recall {
            slug,
            memory,
            top_k,
        } => cmd_recall(&ctx, slug.as_deref(), memory, top_k),
        Command_::Board => cmd_board(&ctx),
        Command_::Backlog { args } => cmd_backlog(&ctx, &args),
        Command_::Note {
            title,
            slug,
            note_type,
            print,
        } => cmd_note(&ctx, title.as_deref(), slug.as_deref(), note_type, print),
        Command_::Capture {
            text,
            slug,
            hub,
            force,
        } => cmd_capture(&ctx, text, slug.as_deref(), hub, force),
        Command_::Redact {
            check,
            staged,
            allowlist,
        } => cmd_redact(&ctx, check, staged, allowlist.as_deref()),
        Command_::Completions { .. } => unreachable!("completions is handled above"),
    }
}
