//! `agentctl` - control the local OpenCode server from the terminal.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use clap::{CommandFactory, Parser, Subcommand};
use clap_complete::Shell;
use opencode_api::plans::discover;
use opencode_api::{
    cost_label, human_epoch, human_time, message_preview, message_type, Client, Config, Decision,
    PermissionRule, SavedPermission, SessionInfo, StatsQuery,
};
use serde_json::Value;

#[derive(Debug, Parser)]
#[command(
    name = "agentctl",
    version,
    about = "Control the local OpenCode server",
    disable_help_subcommand = true
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// List sessions (active by default)
    Sessions {
        /// Include idle sessions, not just running ones
        #[arg(long)]
        all: bool,
        /// Maximum number of sessions to list with --all
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Print a session's permission ruleset
    Permissions {
        /// Session id
        id: String,
    },
    /// List saved permission approvals
    Saved,
    /// Remove a saved permission approval
    Forget {
        /// Saved permission id
        id: String,
    },
    /// Show one session: detail, recent messages, and pending permissions
    Show {
        /// Session id
        id: String,
    },
    /// Send a prompt to a session
    Prompt {
        /// Session id
        id: String,
        /// Prompt text (joined with spaces)
        #[arg(required = true, num_args = 1.., value_name = "TEXT")]
        text: Vec<String>,
    },
    /// Interrupt the running turn of a session
    Interrupt {
        /// Session id
        id: String,
    },
    /// Compact a session's history
    Compact {
        /// Session id
        id: String,
    },
    /// Approve a pending permission request
    Approve {
        /// Session id
        id: String,
        /// Permission request id
        request_id: String,
        /// Approve this request and all future identical requests
        #[arg(long)]
        always: bool,
    },
    /// Deny a pending permission request
    Deny {
        /// Session id
        id: String,
        /// Permission request id
        request_id: String,
    },
    /// Table of .agent/PLAN.md files under a directory
    Plans {
        /// Directory to search
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
    /// Aggregate session stats as JSON
    Stats {
        /// Include activity from this epoch-millisecond timestamp (inclusive)
        #[arg(long)]
        from: Option<i64>,
        /// Stop at this epoch-millisecond timestamp (exclusive)
        #[arg(long)]
        to: Option<i64>,
        /// Restrict to one project id
        #[arg(long)]
        project: Option<String>,
        /// IANA timezone for the activity buckets
        #[arg(long)]
        timezone: Option<String>,
        /// Tool detail: none, summary, or detail
        #[arg(long, value_parser = ["none", "summary", "detail"])]
        tools: Option<String>,
    },
    /// Export a session transcript as JSON
    Export {
        /// Session id
        id: String,
        /// Drop secrets and local paths from the export
        #[arg(long)]
        sanitize: bool,
        /// Write to this file instead of stdout
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Print the instruction entries a session loaded
    Instructions {
        /// Session id
        id: String,
    },
    /// Print shell completions
    Completions {
        #[arg(value_enum)]
        shell: Shell,
    },
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    if let Err(error) = run(cli).await {
        eprintln!("error: {error:#}");
        std::process::exit(1);
    }
}

async fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Command::Completions { shell } => {
            clap_complete::generate(
                shell,
                &mut Cli::command(),
                "agentctl",
                &mut std::io::stdout(),
            );
            Ok(())
        }
        Command::Plans { root } => plans(&root),
        command => remote(command).await,
    }
}

async fn remote(command: Command) -> Result<()> {
    let config = Config::discover()?;
    let client = Client::new(&config)?;

    match command {
        Command::Sessions { all, limit } => sessions(&client, all, limit).await,
        Command::Permissions { id } => permissions(&client, &id).await,
        Command::Saved => saved(&client).await,
        Command::Forget { id } => forget(&client, &id).await,
        Command::Show { id } => show(&client, &id).await,
        Command::Prompt { id, text } => prompt(&client, &id, &text).await,
        Command::Interrupt { id } => interrupt(&client, &id).await,
        Command::Compact { id } => compact(&client, &id).await,
        Command::Approve {
            id,
            request_id,
            always,
        } => {
            let decision = if always {
                Decision::Always
            } else {
                Decision::Once
            };
            reply(&client, &id, &request_id, decision).await
        }
        Command::Deny { id, request_id } => {
            reply(&client, &id, &request_id, Decision::Reject).await
        }
        Command::Stats {
            from,
            to,
            project,
            timezone,
            tools,
        } => {
            let query = StatsQuery {
                from,
                to,
                project,
                timezone,
                tools,
            };
            stats(&client, &query).await
        }
        Command::Export { id, sanitize, out } => {
            export(&client, &id, sanitize, out.as_deref()).await
        }
        Command::Instructions { id } => instructions(&client, &id).await,
        Command::Plans { .. } => unreachable!("plans is handled locally"),
        Command::Completions { .. } => unreachable!("completions is handled locally"),
    }
}

async fn sessions(client: &Client, all: bool, limit: usize) -> Result<()> {
    let active = client.active_sessions().await?;
    let sessions: Vec<SessionInfo> = if all {
        client.sessions(limit).await?
    } else {
        if active.is_empty() {
            println!("no active sessions");
            return Ok(());
        }
        let mut sessions = Vec::new();
        for id in &active {
            sessions.push(
                client
                    .session(id)
                    .await
                    .with_context(|| format!("fetching session {id}"))?,
            );
        }
        sessions
    };

    if sessions.is_empty() {
        println!("no sessions");
        return Ok(());
    }

    let mut rows: Vec<(i64, Vec<String>)> = Vec::new();
    for info in sessions {
        let status = if active.iter().any(|id| id == &info.id) {
            "running"
        } else {
            "idle"
        };
        rows.push((
            info.updated_at().unwrap_or(0),
            vec![
                info.id.clone(),
                info.title().to_string(),
                info.agent().to_string(),
                info.model(),
                info.updated_at()
                    .map(human_epoch)
                    .unwrap_or_else(|| "-".to_string()),
                cost_label(info.cost()),
                status.to_string(),
            ],
        ));
    }
    rows.sort_by_key(|row| std::cmp::Reverse(row.0));
    let rows: Vec<Vec<String>> = rows.into_iter().map(|(_, row)| row).collect();
    print_table(
        &["ID", "TITLE", "AGENT", "MODEL", "UPDATED", "COST", "STATUS"],
        &rows,
    );
    Ok(())
}

async fn show(client: &Client, id: &str) -> Result<()> {
    let info = client
        .session(id)
        .await
        .with_context(|| format!("fetching session {id}"))?;

    println!("id        {}", info.id);
    println!("title     {}", info.title());
    println!("agent     {}", info.agent());
    println!("model     {}", info.model());
    println!(
        "created   {}",
        info.time
            .as_ref()
            .and_then(|time| time.get("created"))
            .map(human_time)
            .unwrap_or_else(|| "-".to_string())
    );
    println!(
        "updated   {}",
        info.time
            .as_ref()
            .and_then(|time| time.get("updated"))
            .map(human_time)
            .unwrap_or_else(|| "-".to_string())
    );
    if let Some(location) = info.location.as_ref().filter(|value| !value.is_null()) {
        println!("location  {}", compact_json(location));
    }

    let messages = client
        .messages(id, 10)
        .await
        .with_context(|| format!("fetching messages for {id}"))?;
    let tail: Vec<&Value> = messages.iter().rev().collect();
    println!();
    if tail.is_empty() {
        println!("messages  none");
    } else {
        println!("messages  (last {})", tail.len());
        for message in tail {
            println!(
                "  {:<9} {}",
                message_type(message),
                message_preview(message, 100)
            );
        }
    }

    let permissions = client
        .permissions(id)
        .await
        .with_context(|| format!("fetching pending permissions for {id}"))?;
    println!();
    if permissions.is_empty() {
        println!("permissions  none pending");
    } else {
        println!("permissions  {} pending", permissions.len());
        for permission in permissions {
            println!("  {} -> {}", permission.action(), permission.resources());
            if let Some(message) = permission
                .message
                .as_deref()
                .filter(|m| !m.trim().is_empty())
            {
                println!("    {}", message.trim());
            }
            println!("    reply with: agentctl approve {id} {}", permission.id);
        }
    }

    println!();
    println!("tokens    {}", info.tokens_summary());
    println!("cost      {}", cost_label(info.cost()));
    Ok(())
}

async fn prompt(client: &Client, id: &str, text: &[String]) -> Result<()> {
    let text = text.join(" ");
    if text.trim().is_empty() {
        bail!("prompt text is empty");
    }
    let message_id = client
        .prompt(id, &text)
        .await
        .with_context(|| format!("sending prompt to {id}"))?;
    println!("{message_id}");
    Ok(())
}

async fn interrupt(client: &Client, id: &str) -> Result<()> {
    let interrupted = client
        .interrupt(id)
        .await
        .with_context(|| format!("interrupting {id}"))?;
    if interrupted {
        println!("interrupted");
    } else {
        println!("no active execution");
    }
    Ok(())
}

async fn compact(client: &Client, id: &str) -> Result<()> {
    let message_id = client
        .compact(id)
        .await
        .with_context(|| format!("compacting {id}"))?;
    println!("{message_id}");
    Ok(())
}

async fn reply(client: &Client, id: &str, request_id: &str, decision: Decision) -> Result<()> {
    client
        .reply_permission(id, request_id, decision)
        .await
        .with_context(|| format!("replying to permission {request_id} in {id}"))?;
    println!("{request_id} -> {}", decision.as_str());
    Ok(())
}

async fn stats(client: &Client, query: &StatsQuery) -> Result<()> {
    let value = client
        .stats(query)
        .await
        .context("fetching session stats")?;
    println!("{}", serde_json::to_string_pretty(&value)?);
    Ok(())
}

async fn export(client: &Client, id: &str, sanitize: bool, out: Option<&Path>) -> Result<()> {
    let value = client
        .export(id, sanitize)
        .await
        .with_context(|| format!("exporting session {id}"))?;
    let text = serde_json::to_string_pretty(&value)?;
    match out {
        Some(path) => {
            std::fs::write(path, text)
                .with_context(|| format!("writing the export to {}", path.display()))?;
            println!("{}", path.display());
        }
        None => println!("{text}"),
    }
    Ok(())
}

async fn instructions(client: &Client, id: &str) -> Result<()> {
    let entries = client
        .instructions(id)
        .await
        .with_context(|| format!("fetching instructions for {id}"))?;
    if entries.is_empty() {
        println!("no instructions");
        return Ok(());
    }
    for entry in entries {
        println!("{}", entry.line());
    }
    Ok(())
}

async fn permissions(client: &Client, id: &str) -> Result<()> {
    let info = client
        .session(id)
        .await
        .with_context(|| format!("fetching session {id}"))?;
    let rules = info.permissions.as_deref().unwrap_or(&[]);
    println!("session  {}", info.id);
    if rules.is_empty() {
        println!("no session-level permission overrides");
        println!("effective rules come from the global config plus the selected agent");
        return Ok(());
    }
    println!("rules    {}", rules.len());
    print_table(&["ACTION", "RESOURCE", "EFFECT"], &rule_rows(rules));
    println!();
    println!("session overlay only: the effective decision is the last match across");
    println!("global, agent, and session rules.");
    Ok(())
}

fn rule_rows(rules: &[PermissionRule]) -> Vec<Vec<String>> {
    rules
        .iter()
        .map(|rule| {
            vec![
                field(&rule.action),
                field(&rule.resource),
                field(&rule.effect),
            ]
        })
        .collect()
}

async fn saved(client: &Client) -> Result<()> {
    let items = client.saved_permissions().await?;
    if items.is_empty() {
        println!("no saved permissions");
        return Ok(());
    }
    print_table(
        &["ID", "ACTION", "RESOURCE", "UPDATED"],
        &saved_rows(&items),
    );
    Ok(())
}

fn saved_rows(items: &[SavedPermission]) -> Vec<Vec<String>> {
    items
        .iter()
        .map(|item| {
            vec![
                field(&item.id),
                field(item.action.as_deref().unwrap_or_default()),
                field(item.resource.as_deref().unwrap_or_default()),
                item.updated_at()
                    .map(human_epoch)
                    .unwrap_or_else(|| "-".to_string()),
            ]
        })
        .collect()
}

/// A table cell: `-` when the server sent nothing usable.
fn field(value: &str) -> String {
    if value.trim().is_empty() {
        "-".to_string()
    } else {
        value.to_string()
    }
}

async fn forget(client: &Client, id: &str) -> Result<()> {
    client
        .delete_saved(id)
        .await
        .with_context(|| format!("removing saved permission {id}"))?;
    println!("removed {id}");
    Ok(())
}

fn plans(root: &Path) -> Result<()> {
    let plans = discover(root)?;
    if plans.is_empty() {
        println!("no .agent/PLAN.md under {}", root.display());
        return Ok(());
    }

    let rows: Vec<Vec<String>> = plans
        .iter()
        .map(|plan| {
            vec![
                plan.project.clone(),
                plan.status.clone(),
                if plan.needs_decision { "yes" } else { "no" }.to_string(),
                plan.updated.clone(),
                plan.path.display().to_string(),
            ]
        })
        .collect();

    print_table(&["PROJECT", "STATUS", "NEEDS", "UPDATED", "PATH"], &rows);
    Ok(())
}

fn compact_json(value: &Value) -> String {
    let text = value.to_string();
    if text.chars().count() <= 120 {
        text
    } else {
        let mut out: String = text.chars().take(119).collect();
        out.push('…');
        out
    }
}

fn print_table(headers: &[&str], rows: &[Vec<String>]) {
    let mut widths: Vec<usize> = headers.iter().map(|header| header.len()).collect();
    for row in rows {
        for (index, cell) in row.iter().enumerate() {
            if let Some(width) = widths.get_mut(index) {
                *width = (*width).max(cell.chars().count());
            }
        }
    }

    let render = |cells: &[String]| {
        let mut line = String::new();
        for (index, cell) in cells.iter().enumerate() {
            if index > 0 {
                line.push_str("  ");
            }
            line.push_str(cell);
            if index + 1 < cells.len() {
                let pad = widths[index] - cell.chars().count();
                line.extend(std::iter::repeat_n(' ', pad));
            }
        }
        line
    };

    let header_cells: Vec<String> = headers.iter().map(|header| header.to_string()).collect();
    println!("{}", render(&header_cells));
    for row in rows {
        println!("{}", render(row));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_rows_keep_server_order() {
        let rules = vec![
            PermissionRule {
                action: "shell".to_string(),
                resource: "cat *".to_string(),
                effect: "allow".to_string(),
            },
            PermissionRule::default(),
        ];
        let rows = rule_rows(&rules);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0], ["shell", "cat *", "allow"]);
        assert_eq!(rows[1], ["-", "-", "-"]);
    }

    #[test]
    fn saved_rows_fill_missing_columns() {
        let items = vec![
            SavedPermission {
                id: "per_1".to_string(),
                action: Some("shell".to_string()),
                resource: Some("cat *".to_string()),
                ..SavedPermission::default()
            },
            SavedPermission::default(),
        ];
        let rows = saved_rows(&items);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][0], "per_1");
        assert_eq!(rows[0][1], "shell");
        assert_eq!(rows[0][2], "cat *");
        assert_eq!(rows[0][3], "-");
        assert_eq!(rows[1], ["-", "-", "-", "-"]);
    }
}
