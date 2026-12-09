//! `steward` - a deterministic Telegram bridge for the local OpenCode server.
//!
//! It never talks to a language model: every reply comes from `opencode-api`
//! or from the plan files under `--root`.

mod callback;
mod command;
mod form;
mod format;
mod watch;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use clap::{CommandFactory, Parser};
use clap_complete::Shell;
use opencode_api::plans::{discover, PlanHeader};
use opencode_api::{Client, Config, Decision, FormInfo, SessionInfo};
use teloxide::payloads::setters::*;
use teloxide::requests::Requester;
use teloxide::types::{
    CallbackQuery, ChatId, InlineKeyboardButton, InlineKeyboardMarkup, Message, MessageId,
    ParseMode, UpdateKind,
};
use teloxide::Bot;

use crate::callback::{Registry, WizardAction, WizardRef};
use crate::form::{Admission, Press, StepButton, Wizard, Wizards};
use crate::watch::{Alert, Watcher};

/// How often the local watcher runs.
const WATCH_INTERVAL: Duration = Duration::from_secs(30);
/// Telegram long-polling timeout, in seconds.
const POLL_TIMEOUT_SECS: u32 = 10;

#[derive(Debug, Parser)]
#[command(
    name = "steward",
    version,
    about = "Telegram steward for the local OpenCode server"
)]
struct Cli {
    /// Directory scanned for .agent/PLAN.md files
    #[arg(long, default_value = ".")]
    root: PathBuf,
    /// Run one watcher cycle, print what would be sent, and exit
    #[arg(long, conflicts_with = "check")]
    once: bool,
    /// Validate configuration and discovery, then exit
    #[arg(long)]
    check: bool,
    /// Send one read-only state digest to Telegram, then exit
    #[arg(long, conflicts_with_all = ["once", "check"])]
    digest: bool,
    /// Print shell completions for the given shell and exit
    #[arg(long, value_enum, value_name = "SHELL")]
    completions: Option<Shell>,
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
    if let Some(shell) = cli.completions {
        clap_complete::generate(
            shell,
            &mut Cli::command(),
            "steward",
            &mut std::io::stdout(),
        );
        return Ok(());
    }
    if cli.check {
        return check(&cli.root);
    }

    let config = Config::discover()?;
    let client = Client::new(&config)?;

    if cli.once {
        return once(&client, &cli.root).await;
    }
    if cli.digest {
        let telegram = telegram_config()?;
        return digest(&client, &cli.root, telegram.token, telegram.chat_id).await;
    }

    bot_loop(client, &cli.root, telegram_config()?).await
}

/// `--check`: validate the environment without contacting Telegram.
fn check(root: &Path) -> Result<()> {
    telegram_config()?;
    let config = Config::discover()?;
    Client::new(&config)?;
    if !root.is_dir() {
        bail!("{} is not a directory", root.display());
    }
    discover(root)?;
    println!("ok");
    Ok(())
}

/// The Telegram side of the configuration.
///
/// `chat_id` is the one group both bots post into (negative for groups);
/// `owner_id` is the only Telegram user allowed to send commands or press
/// buttons.
struct TelegramConfig {
    token: String,
    chat_id: i64,
    owner_id: i64,
}

fn telegram_config() -> Result<TelegramConfig> {
    let token = env_required("TELEGRAM_BOT_TOKEN")?;
    let chat_id = parse_chat_id(&env_required("TELEGRAM_CHAT_ID")?)?;
    let owner_id = parse_owner_id(&env_required("TELEGRAM_OWNER_ID")?)?;
    Ok(TelegramConfig {
        token,
        chat_id,
        owner_id,
    })
}

fn env_required(name: &str) -> Result<String> {
    required(name, std::env::var(name).ok())
}

/// A missing or blank value is a hard error, never a default.
fn required(name: &str, raw: Option<String>) -> Result<String> {
    raw.filter(|value| !value.trim().is_empty())
        .with_context(|| format!("{name} is not set"))
}

/// The chat is the shared group, so its id is negative.
fn parse_chat_id(raw: &str) -> Result<i64> {
    let id = parse_i64("TELEGRAM_CHAT_ID", raw)?;
    if id >= 0 {
        bail!("TELEGRAM_CHAT_ID must be the group chat id (negative), got {id}");
    }
    Ok(id)
}

/// The owner is a user, so its id is positive.
fn parse_owner_id(raw: &str) -> Result<i64> {
    let id = parse_i64("TELEGRAM_OWNER_ID", raw)?;
    if id <= 0 {
        bail!("TELEGRAM_OWNER_ID must be a positive user id, got {id}");
    }
    Ok(id)
}

fn parse_i64(name: &str, raw: &str) -> Result<i64> {
    raw.trim()
        .parse()
        .with_context(|| format!("{name} is not an integer"))
}

/// `--once`: one watcher cycle, printed locally, no Telegram traffic.
async fn once(client: &Client, root: &Path) -> Result<()> {
    let plans = discover(root)?;
    let sessions = fetch_sessions(client).await?;
    let pending = watch::fetch_pending(client).await?;
    let forms = watch::fetch_forms(client).await?;

    println!("root             {}", root.display());
    println!("plans            {}", plans.len());
    for plan in &plans {
        println!(
            "  {}  {}{}",
            plan.project,
            plan.status,
            if plan.needs_decision {
                "  needs decision"
            } else {
                ""
            }
        );
    }
    println!("active sessions  {}", sessions.len());
    for session in &sessions {
        println!("  {}  {}", session.id, session.title());
    }
    println!("pending perms    {}", pending.len());
    for item in &pending {
        println!(
            "  {}  {}  {}",
            item.session_title,
            item.request.action(),
            item.request.resources()
        );
    }
    println!("pending questions {}", forms.len());
    for item in &forms {
        println!(
            "  {} / {}  {}  ({} fields)",
            item.session(),
            item.id,
            item.title(),
            item.fields.len()
        );
    }

    let mut watcher = Watcher::new();
    let alerts = watcher.observe(&pending, &forms, &plans);
    println!("would alert      {}", alerts.len());
    for alert in &alerts {
        match alert {
            Alert::Permission(item) => println!(
                "  permission {}  {}",
                item.session_title,
                item.request.action()
            ),
            Alert::Form(item) => {
                println!("  form {} / {}  {}", item.session(), item.id, item.title())
            }
            Alert::Plan(plan) => println!("  plan {}", plan.path.display()),
        }
    }
    Ok(())
}

/// `--digest`: one read-only snapshot, sent to Telegram.
///
/// A separate timer that ran `agentctl stats` plus the retro agent would add a
/// model call and a second sender for the same message; this reuses the
/// steward's existing Telegram path and never mutates the server.
async fn digest(client: &Client, root: &Path, token: String, chat_id: i64) -> Result<()> {
    let plans = discover(root)?;
    let sessions = fetch_sessions(client).await?;
    let pending = watch::fetch_pending(client).await?;
    let forms = watch::fetch_forms(client).await?;
    let text = format::digest(&plans, &sessions, pending.len(), forms.len());
    Bot::new(token)
        .send_message(ChatId(chat_id), text)
        .await
        .context("sending the digest")?;
    Ok(())
}

async fn fetch_sessions(client: &Client) -> Result<Vec<SessionInfo>> {
    let ids = client.active_sessions().await?;
    let mut sessions = Vec::new();
    for id in ids {
        sessions.push(
            client
                .session(&id)
                .await
                .with_context(|| format!("fetching session {id}"))?,
        );
    }
    sessions.sort_by_key(|session| std::cmp::Reverse(session.updated_at().unwrap_or(0)));
    Ok(sessions)
}

async fn bot_loop(client: Client, root: &Path, telegram: TelegramConfig) -> Result<()> {
    let TelegramConfig {
        token,
        chat_id,
        owner_id,
    } = telegram;
    let bot = Bot::new(token.clone());
    let mut delay = Duration::from_secs(1);
    for attempt in 0..5 {
        match bot.delete_webhook().await {
            Ok(_) => break,
            Err(error) if attempt == 4 => {
                eprintln!(
                    "warning: delete_webhook failed: {}",
                    redact(&format!("{error:#}"), &token)
                );
            }
            Err(_) => {
                tokio::time::sleep(delay).await;
                delay *= 2;
            }
        }
    }
    eprintln!("steward: watching {}", root.display());

    let mut watcher = Watcher::new();
    let mut registry = Registry::default();
    let mut wizards = Wizards::default();
    let mut titles: HashMap<String, String> = HashMap::new();
    let mut offset = 0i32;
    let mut next_watch = tokio::time::Instant::now();
    let mut plans_cache: Vec<PlanHeader> = Vec::new();
    let mut forms_cache: Vec<FormInfo> = Vec::new();

    loop {
        if tokio::time::Instant::now() >= next_watch {
            let plans = match discover(root) {
                Ok(plans) => {
                    plans_cache = plans.clone();
                    plans
                }
                Err(error) => {
                    eprintln!("plans: {}", redact(&format!("{error:#}"), &token));
                    plans_cache.clone()
                }
            };
            let forms = match watch::fetch_forms(&client).await {
                Ok(forms) => {
                    forms_cache = forms.clone();
                    forms
                }
                Err(error) => {
                    eprintln!("forms: {}", redact(&format!("{error:#}"), &token));
                    forms_cache.clone()
                }
            };
            if let Err(error) = watch_cycle(
                &bot,
                &client,
                &plans,
                &forms,
                chat_id,
                &mut watcher,
                &mut registry,
                &mut titles,
                &mut wizards,
                &token,
            )
            .await
            {
                eprintln!("watch: {}", redact(&format!("{error:#}"), &token));
            }
            next_watch = tokio::time::Instant::now() + WATCH_INTERVAL;
        }

        let polled = tokio::select! {
            result = bot.get_updates().offset(offset).timeout(POLL_TIMEOUT_SECS) => result,
            _ = tokio::signal::ctrl_c() => break,
        };
        let updates = match polled {
            Ok(updates) => updates,
            Err(error) => {
                eprintln!("telegram: {}", redact(&format!("{error}"), &token));
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }
        };

        for update in updates {
            offset = (update.id.0 + 1) as i32;
            let result = match update.kind {
                UpdateKind::Message(message) => {
                    on_message(
                        &bot,
                        &client,
                        chat_id,
                        owner_id,
                        root,
                        &message,
                        &mut registry,
                        &mut wizards,
                        &mut titles,
                        &mut watcher,
                    )
                    .await
                }
                UpdateKind::CallbackQuery(query) => {
                    on_callback(
                        &bot,
                        &client,
                        chat_id,
                        owner_id,
                        &query,
                        &mut registry,
                        &mut wizards,
                        &mut titles,
                        &mut watcher,
                    )
                    .await
                }
                _ => Ok(()),
            };
            if let Err(error) = result {
                let text = redact(&format!("error: {error:#}"), &token);
                eprintln!("update: {text}");
                let _ = bot.send_message(ChatId(chat_id), format::clamp(text)).await;
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn watch_cycle(
    bot: &Bot,
    client: &Client,
    plans: &[PlanHeader],
    forms: &[FormInfo],
    chat_id: i64,
    watcher: &mut Watcher,
    registry: &mut Registry,
    titles: &mut HashMap<String, String>,
    wizards: &mut Wizards,
    token: &str,
) -> Result<()> {
    // The permission list is the base of the alert state. If it cannot be
    // fetched, skip the cycle rather than prune the remembered ids and
    // re-alert every pending request on the next successful cycle.
    let pending = match watch::fetch_pending(client).await {
        Ok(pending) => pending,
        Err(error) => {
            eprintln!("permissions: {}", redact(&format!("{error:#}"), token));
            return Ok(());
        }
    };
    let alerts = watcher.observe(&pending, forms, plans);
    let mut sent = Vec::new();
    for alert in alerts {
        match send_alert(
            bot, client, chat_id, &alert, registry, titles, wizards, watcher,
        )
        .await
        {
            Ok(()) => sent.push(alert),
            Err(error) => eprintln!("alert: {}", redact(&format!("{error:#}"), token)),
        }
    }
    watcher.mark_sent(&sent);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn send_alert(
    bot: &Bot,
    client: &Client,
    chat_id: i64,
    alert: &Alert,
    registry: &mut Registry,
    titles: &mut HashMap<String, String>,
    wizards: &mut Wizards,
    watcher: &mut Watcher,
) -> Result<()> {
    match alert {
        Alert::Permission(item) => {
            let token = callback::token(&item.session_id, &item.request.id);
            registry.insert_permission(
                token.clone(),
                callback::PermissionRef {
                    session_id: item.session_id.clone(),
                    request_id: item.request.id.clone(),
                },
            );
            let keyboard = InlineKeyboardMarkup::new([[
                InlineKeyboardButton::callback(
                    "Allow once",
                    callback::encode(Decision::Once, &token),
                ),
                InlineKeyboardButton::callback(
                    "Always",
                    callback::encode(Decision::Always, &token),
                ),
                InlineKeyboardButton::callback("Deny", callback::encode(Decision::Reject, &token)),
            ]]);
            send_html(bot, chat_id, format::permission_alert(item), Some(keyboard))
                .await
                .context("sending a permission alert")?;
        }
        Alert::Plan(plan) => {
            send_html(bot, chat_id, format::plan_alert(plan), None)
                .await
                .context("sending a plan alert")?;
        }
        Alert::Form(info) => {
            // The same form can come back in an alert after a send failed
            // before the question reached the chat; resend that one instead
            // of losing it or queuing it behind nothing.
            if wizards.contains(info.session(), &info.id) {
                let unsent = wizards.active().is_some_and(|wizard| {
                    wizard.form.id == info.id && wizard.message_id == MessageId(0)
                });
                if unsent {
                    return start_next(bot, client, chat_id, wizards, registry, titles, watcher)
                        .await;
                }
                return Ok(());
            }
            let wizard = match Wizard::new(info) {
                Ok(wizard) => wizard,
                Err(blocked) => {
                    let title = if info.session().is_empty() {
                        String::new()
                    } else {
                        session_title(client, titles, info.session()).await
                    };
                    let text = format::blocked_alert(info, &title, &blocked);
                    send_html(bot, chat_id, text, None)
                        .await
                        .context("sending a form alert")?;
                    return Ok(());
                }
            };
            let title = session_title(client, titles, info.session()).await;
            match wizards.push(wizard) {
                Admission::Active => {
                    return start_next(bot, client, chat_id, wizards, registry, titles, watcher)
                        .await
                }
                Admission::Queued => {
                    let text = format::queued_notice(info, &title);
                    return reply(bot, chat_id, text).await;
                }
                Admission::Duplicate => {}
            }
        }
    }
    Ok(())
}

/// Fetch a session title once and keep it for later alerts.
async fn session_title(
    client: &Client,
    cache: &mut HashMap<String, String>,
    session_id: &str,
) -> String {
    if let Some(title) = cache.get(session_id) {
        return title.clone();
    }
    let title = match client.session(session_id).await {
        Ok(session) => session.title().to_string(),
        Err(error) => {
            eprintln!("session {session_id}: {error:#}");
            "(untitled)".to_string()
        }
    };
    cache.insert(session_id.to_string(), title.clone());
    title
}

/// Inbound updates are accepted only from the configured chat and the owner.
///
/// A group id is negative and a sender id is always positive, so the pair is
/// compared as two `i64`s; a missing chat or sender is rejected.
fn authorized(chat: Option<i64>, sender: Option<u64>, expected_chat: i64, owner: i64) -> bool {
    chat == Some(expected_chat) && sender.and_then(|id| i64::try_from(id).ok()) == Some(owner)
}

/// Strip the bot token from a diagnostic line before printing it.
fn redact(text: &str, token: &str) -> String {
    if token.is_empty() {
        return text.to_string();
    }
    text.replace(token, "<redacted>")
}

/// Strip the bot token out of a Telegram API URL.
///
/// `teloxide` and `reqwest` errors carry the whole request URL, and that URL is
/// `https://api.telegram.org/bot<token>/<method>`. Not every log site has the
/// token in hand, so the URL itself is redacted instead.
fn redact_bot_url(text: &str) -> String {
    const MARKER: &str = "/bot";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(index) = rest.find(MARKER) {
        let (before, after) = rest.split_at(index + MARKER.len());
        out.push_str(before);
        let end = after
            .find(|ch: char| ch == '/' || ch.is_whitespace() || matches!(ch, ')' | '"' | '\''))
            .unwrap_or(after.len());
        if end == 0 {
            // No token follows the marker; leave the rest untouched.
            out.push_str(after);
            return out;
        }
        out.push_str("<redacted>");
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

/// Whether a reply failure means the request is already settled.
///
/// `opencode-api` formats HTTP failures as `... failed: HTTP <status>: ...` and
/// does not expose a typed status, so this check is string-based on purpose.
/// `404` is `Form.NotFoundError`; `409` is `Form.AlreadySettledError`.
fn is_settled_error(error: &anyhow::Error) -> bool {
    let text = format!("{error:#}");
    text.contains("HTTP 404") || text.contains("HTTP 409")
}

/// Whether a reply failure is the server refusing the answer itself.
fn is_bad_request(error: &anyhow::Error) -> bool {
    format!("{error:#}").contains("HTTP 400")
}

/// The server's own explanation of a `400`.
///
/// The formatted error is
/// `POST <url> failed: HTTP 400 Bad Request: <body>`; only the body after the
/// reason phrase is user-facing, because the URL contains the form id.
fn bad_request_reason(error: &anyhow::Error) -> Option<String> {
    let text = format!("{error:#}");
    let (_, rest) = text.split_once("HTTP 400")?;
    let (_, body) = rest.trim_start().split_once(':')?;
    let body = body.trim();
    (!body.is_empty()).then(|| body.to_string())
}

/// Telegram answers an edit that would not change the message with a 400.
fn is_not_modified(error: &teloxide::RequestError) -> bool {
    matches!(
        error,
        teloxide::RequestError::Api(teloxide::ApiError::MessageNotModified)
    )
}

/// What a failed `POST .../reply` means for the wizard.
fn classify_reply(error: &anyhow::Error) -> Submit {
    if is_settled_error(error) {
        Submit::Settled
    } else if is_bad_request(error) {
        Submit::Refused
    } else {
        Submit::Retry
    }
}

/// What one DM means to the steward.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Incoming<'a> {
    /// A well-formed command; commands always take precedence.
    Command(command::Command),
    /// Text for the active wizard: a value when a field waits for text,
    /// otherwise the "use the buttons" hint.
    Wizard(&'a str),
    /// Slash-prefixed text that is not a command and cannot be an answer.
    UnknownCommand,
    /// Nothing to do.
    Ignore,
}

/// Decide what a message is without touching the bot.
///
/// A field that waits for text accepts slash-prefixed values such as
/// `/etc/hosts`; a known command name still wins, and a known name with bad
/// arguments is an error rather than a value.
fn classify(text: &str, wizard_active: bool, awaiting_text: bool) -> Incoming<'_> {
    if let Some(command) = command::parse(text) {
        return Incoming::Command(command);
    }
    let slash = text.trim_start().starts_with('/');
    if wizard_active && (!slash || (awaiting_text && !command::is_known(text))) {
        return Incoming::Wizard(text);
    }
    if slash {
        return Incoming::UnknownCommand;
    }
    Incoming::Ignore
}

#[allow(clippy::too_many_arguments)]
async fn on_message(
    bot: &Bot,
    client: &Client,
    chat_id: i64,
    owner_id: i64,
    root: &Path,
    message: &Message,
    registry: &mut Registry,
    wizards: &mut Wizards,
    titles: &mut HashMap<String, String>,
    watcher: &mut Watcher,
) -> Result<()> {
    let sender = message.from.as_ref().map(|user| user.id.0);
    if !authorized(Some(message.chat.id.0), sender, chat_id, owner_id) {
        return Ok(());
    }
    let Some(text) = message.text() else {
        return Ok(());
    };

    let active = wizards.active();
    let command = match classify(
        text,
        active.is_some(),
        active.is_some_and(|wizard| wizard.awaiting_text.is_some()),
    ) {
        Incoming::Command(command) => command,
        Incoming::Wizard(text) => {
            return answer_text(
                bot, client, chat_id, wizards, registry, titles, watcher, text,
            )
            .await
        }
        Incoming::UnknownCommand => {
            return reply(bot, chat_id, "Unknown command. Try /help".to_string()).await
        }
        Incoming::Ignore => return Ok(()),
    };

    match command {
        command::Command::Help => reply(bot, chat_id, command::help()).await,
        command::Command::Status => {
            let plans = discover(root)?;
            let sessions = fetch_sessions(client).await?;
            let pending = watch::fetch_pending(client).await?;
            let forms = watch::fetch_forms(client).await?;
            let active = wizards.active().map(Wizard::progress);
            reply(
                bot,
                chat_id,
                format::status(
                    &plans,
                    &sessions,
                    pending.len(),
                    forms.len(),
                    active.as_ref(),
                ),
            )
            .await
        }
        command::Command::Sessions => {
            let sessions = fetch_sessions(client).await?;
            reply(bot, chat_id, format::sessions(&sessions)).await
        }
        command::Command::Show(query) => {
            let id = resolve_session(client, &query).await?;
            let info = client
                .session(&id)
                .await
                .with_context(|| format!("fetching session {id}"))?;
            let messages = client
                .messages(&id, 10)
                .await
                .with_context(|| format!("fetching messages for {id}"))?;
            let permissions = client
                .permissions(&id)
                .await
                .with_context(|| format!("fetching pending permissions for {id}"))?;
            for permission in &permissions {
                registry.insert_permission(
                    callback::token(&id, &permission.id),
                    callback::PermissionRef {
                        session_id: id.clone(),
                        request_id: permission.id.clone(),
                    },
                );
            }
            reply(bot, chat_id, format::show(&info, &messages, &permissions)).await
        }
        command::Command::Approve {
            session,
            request,
            always,
        } => {
            let id = resolve_session(client, &session).await?;
            let decision = if always {
                Decision::Always
            } else {
                Decision::Once
            };
            client
                .reply_permission(&id, &request, decision)
                .await
                .with_context(|| format!("replying to permission {request} in {id}"))?;
            reply(bot, chat_id, format!("{request} -> {}", decision.as_str())).await
        }
        command::Command::Deny { session, request } => {
            let id = resolve_session(client, &session).await?;
            client
                .reply_permission(&id, &request, Decision::Reject)
                .await
                .with_context(|| format!("rejecting permission {request} in {id}"))?;
            reply(bot, chat_id, format!("{request} -> reject")).await
        }
        command::Command::Stop(session) => {
            let id = resolve_session(client, &session).await?;
            let interrupted = client
                .interrupt(&id)
                .await
                .with_context(|| format!("interrupting {id}"))?;
            let text = if interrupted {
                "interrupted"
            } else {
                "no active execution"
            };
            reply(bot, chat_id, text.to_string()).await
        }
        command::Command::Compact(session) => {
            let id = resolve_session(client, &session).await?;
            let message_id = client
                .compact(&id)
                .await
                .with_context(|| format!("compacting {id}"))?;
            reply(bot, chat_id, message_id).await
        }
        command::Command::Note(body) => {
            let text = if body.trim().is_empty() {
                "Usage: /note <text>".to_string()
            } else {
                capture_note(body.as_str())
            };
            reply(bot, chat_id, text).await
        }
    }
}

/// What a submit attempt left behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Submit {
    /// The form was answered, gone, or cancelled: the wizard was cleared.
    Settled,
    /// The server refused the answer and the question was shown again.
    Refused,
    /// A transport or server failure; the wizard is untouched.
    Retry,
}

/// Send the active wizard's question when needed, settle it if it needs no
/// input, and promote queued forms after each settled one.
#[allow(clippy::too_many_arguments)]
async fn start_next(
    bot: &Bot,
    client: &Client,
    chat_id: i64,
    wizards: &mut Wizards,
    registry: &mut Registry,
    titles: &mut HashMap<String, String>,
    watcher: &mut Watcher,
) -> Result<()> {
    loop {
        let Some(wizard) = wizards.active() else {
            return Ok(());
        };
        if wizard.message_id != MessageId(0) && !wizard.complete() {
            return Ok(());
        }
        let session_id = wizard.session_id.clone();
        let form_id = wizard.form.id.clone();
        registry.insert_wizard(
            callback::token(&session_id, &form_id),
            WizardRef {
                session_id: session_id.clone(),
                form_id: form_id.clone(),
            },
        );
        let title = session_title(client, titles, &session_id).await;
        let unsent = wizards
            .active()
            .is_some_and(|wizard| wizard.message_id == MessageId(0));
        if unsent {
            let Some(wizard) = wizards.active() else {
                return Ok(());
            };
            let text = format::question(wizard, &title);
            let keyboard = wizard_keyboard(wizard);
            match send_html_message(bot, chat_id, text, keyboard).await {
                Ok(message) => {
                    if let Some(wizard) = wizards.active_mut() {
                        wizard.message_id = message.id;
                    }
                }
                Err(error) => {
                    // A queued form was marked sent when its notice went out,
                    // so a failed first send would leave the question invisible
                    // until a restart. Drop this wizard without promoting the
                    // queue, and re-arm the form so the next watcher cycle
                    // queues it again.
                    wizards.abandon();
                    watcher.rearm_form(&form_id);
                    eprintln!(
                        "question {form_id}: {}",
                        redact_bot_url(&format!("{error:#}"))
                    );
                    return Err(error).context("sending a question");
                }
            }
        }
        if !wizards.active().is_some_and(Wizard::complete) {
            return Ok(());
        }
        if submit_active(bot, client, chat_id, wizards, registry, titles).await? != Submit::Settled
        {
            return Ok(());
        }
    }
}

/// Post the collected answers once every question is answered.
#[allow(clippy::too_many_arguments)]
async fn submit_active(
    bot: &Bot,
    client: &Client,
    chat_id: i64,
    wizards: &mut Wizards,
    registry: &mut Registry,
    titles: &mut HashMap<String, String>,
) -> Result<Submit> {
    let Some(wizard) = wizards.active() else {
        return Ok(Submit::Retry);
    };
    let answer = wizard.answer();
    let session_id = wizard.session_id.clone();
    let form_id = wizard.form.id.clone();
    let message_id = wizard.message_id;
    let token = callback::token(&session_id, &form_id);

    match client.reply_form(&session_id, &form_id, answer).await {
        Ok(()) => {
            settle(
                bot, chat_id, wizards, registry, &token, message_id, "answered",
            )
            .await?;
            Ok(Submit::Settled)
        }
        Err(error) => {
            eprintln!("form reply: {error:#}");
            match classify_reply(&error) {
                Submit::Settled => {
                    settle(
                        bot,
                        chat_id,
                        wizards,
                        registry,
                        &token,
                        message_id,
                        "That question is gone; the answer was not delivered.",
                    )
                    .await?;
                    Ok(Submit::Settled)
                }
                Submit::Refused => {
                    // The server refused a value. Show the question again
                    // with its reason; the wizard keeps every answer so far.
                    let reason = bad_request_reason(&error)
                        .unwrap_or_else(|| "the server rejected this answer".to_string());
                    let title = session_title(client, titles, &session_id).await;
                    let Some(wizard) = wizards.active() else {
                        return Ok(Submit::Retry);
                    };
                    let text = format::question_with_error(wizard, &title, &reason);
                    edit_wizard(bot, chat_id, wizard, text).await?;
                    Ok(Submit::Refused)
                }
                Submit::Retry => {
                    reply(
                        bot,
                        chat_id,
                        "The answer was not delivered; the question is still open. Try again."
                            .to_string(),
                    )
                    .await?;
                    Ok(Submit::Retry)
                }
            }
        }
    }
}

/// Replace the question message with a settled line and clear the wizard.
async fn settle(
    bot: &Bot,
    chat_id: i64,
    wizards: &mut Wizards,
    registry: &mut Registry,
    token: &str,
    message_id: MessageId,
    text: &str,
) -> Result<()> {
    // A deleted or already-edited message must not keep a settled wizard
    // alive; the form is gone either way, so log the edit and move on.
    if let Err(error) = edit_plain(bot, chat_id, message_id, text).await {
        eprintln!("edit question: {}", redact_bot_url(&format!("{error:#}")));
    }
    registry.forget_wizard(token);
    wizards.finish();
    Ok(())
}

/// Delete the active form and move on.
#[allow(clippy::too_many_arguments)]
async fn cancel_active(
    bot: &Bot,
    client: &Client,
    chat_id: i64,
    wizards: &mut Wizards,
    registry: &mut Registry,
    titles: &mut HashMap<String, String>,
    watcher: &mut Watcher,
) -> Result<()> {
    let Some(wizard) = wizards.active() else {
        return Ok(());
    };
    let session_id = wizard.session_id.clone();
    let form_id = wizard.form.id.clone();
    let message_id = wizard.message_id;
    let token = callback::token(&session_id, &form_id);

    let settled = match client
        .cancel_form(&session_id, &form_id, Some("cancelled from Telegram"))
        .await
    {
        Ok(()) => Some("cancelled"),
        Err(error) if is_settled_error(&error) => {
            eprintln!("form cancel: {error:#}");
            Some("That question is gone.")
        }
        Err(error) => {
            eprintln!("form cancel: {error:#}");
            None
        }
    };
    match settled {
        Some(text) => {
            settle(bot, chat_id, wizards, registry, &token, message_id, text).await?;
            start_next(bot, client, chat_id, wizards, registry, titles, watcher).await
        }
        None => {
            reply(
                bot,
                chat_id,
                "The question was not cancelled; tap Cancel again.".to_string(),
            )
            .await
        }
    }
}

/// Show the next question, or submit when nothing is left.
#[allow(clippy::too_many_arguments)]
async fn advance(
    bot: &Bot,
    client: &Client,
    chat_id: i64,
    wizards: &mut Wizards,
    registry: &mut Registry,
    titles: &mut HashMap<String, String>,
    watcher: &mut Watcher,
    error: Option<String>,
) -> Result<()> {
    let Some(wizard) = wizards.active() else {
        return Ok(());
    };
    if wizard.complete() {
        return match submit_active(bot, client, chat_id, wizards, registry, titles).await? {
            Submit::Settled => {
                start_next(bot, client, chat_id, wizards, registry, titles, watcher).await
            }
            Submit::Refused | Submit::Retry => Ok(()),
        };
    }
    let session_id = wizard.session_id.clone();
    let title = session_title(client, titles, &session_id).await;
    let text = match &error {
        Some(error) => format::question_with_error(wizard, &title, error),
        None => format::question(wizard, &title),
    };
    edit_wizard(bot, chat_id, wizard, text).await
}

/// Spend one DM on the question that is waiting for typed text.
#[allow(clippy::too_many_arguments)]
async fn answer_text(
    bot: &Bot,
    client: &Client,
    chat_id: i64,
    wizards: &mut Wizards,
    registry: &mut Registry,
    titles: &mut HashMap<String, String>,
    watcher: &mut Watcher,
    text: &str,
) -> Result<()> {
    let Some(wizard) = wizards.active() else {
        return Ok(());
    };
    if wizard.awaiting_text.is_none() {
        let custom = wizard.step().is_some_and(|step| {
            step.buttons
                .iter()
                .any(|button| button.action == WizardAction::Custom)
        });
        let text = if custom {
            "Use the buttons on the question, or tap Custom… to type an answer."
        } else {
            "Answer with the buttons on the question."
        };
        return reply(bot, chat_id, text.to_string()).await;
    }
    let result = match wizards.active_mut() {
        Some(wizard) => wizard.text(text),
        None => return Ok(()),
    };
    match result {
        Ok(_) => {
            advance(
                bot, client, chat_id, wizards, registry, titles, watcher, None,
            )
            .await
        }
        Err(message) => {
            // Keep the same question open and show why the text was refused.
            let Some(wizard) = wizards.active() else {
                return Ok(());
            };
            let session_id = wizard.session_id.clone();
            let title = session_title(client, titles, &session_id).await;
            let text = format::question_with_error(wizard, &title, &message);
            edit_wizard(bot, chat_id, wizard, text).await
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn on_callback(
    bot: &Bot,
    client: &Client,
    chat_id: i64,
    owner_id: i64,
    query: &CallbackQuery,
    registry: &mut Registry,
    wizards: &mut Wizards,
    titles: &mut HashMap<String, String>,
    watcher: &mut Watcher,
) -> Result<()> {
    let origin_chat = query.message.as_ref().map(|message| message.chat().id.0);
    if !authorized(origin_chat, Some(query.from.id.0), chat_id, owner_id) {
        return Ok(());
    }

    let Some(data) = query.data.as_deref() else {
        return Ok(());
    };

    if let Some(action) = callback::parse(data) {
        return answer_permission_callback(bot, client, chat_id, query, registry, &action).await;
    }
    if let Some(action) = callback::parse_wizard(data) {
        return answer_wizard_callback(
            bot, client, chat_id, query, registry, wizards, titles, watcher, &action,
        )
        .await;
    }
    answer(bot, query, "unknown action").await;
    Ok(())
}

async fn answer_permission_callback(
    bot: &Bot,
    client: &Client,
    chat_id: i64,
    query: &CallbackQuery,
    registry: &Registry,
    action: &callback::CallbackAction,
) -> Result<()> {
    let Some(target) = registry.permission(&action.token).cloned() else {
        answer(bot, query, "expired; use /show").await;
        return Ok(());
    };

    let result = client
        .reply_permission(&target.session_id, &target.request_id, action.decision)
        .await;
    let settled = match &result {
        Ok(()) => true,
        Err(error) => is_settled_error(error),
    };
    let (answer_text, line) = match &result {
        Ok(()) => ("ok", format!("→ {}", action.decision.as_str())),
        Err(error) if settled => ("failed", format!("→ failed: {error:#}")),
        Err(error) => ("failed", format!("→ failed, retry the button: {error:#}")),
    };
    answer(bot, query, answer_text).await;

    // Keep the keyboard on a transport/5xx failure so the decision can be
    // retried from the same alert.
    if settled {
        if let Some(message) = query.message.as_ref() {
            let original = message
                .regular_message()
                .and_then(Message::text)
                .map(format::strip_html)
                .unwrap_or_else(|| "Permission request".to_string());
            let cleared = InlineKeyboardMarkup::new(Vec::<Vec<InlineKeyboardButton>>::new());
            if let Err(_error) = bot
                .edit_message_text(ChatId(chat_id), message.id(), original)
                .reply_markup(cleared)
                .await
            {
                eprintln!("edit message failed");
            }
        }
    }

    // Keep the confirmation short and separate so clamping the original alert
    // cannot truncate it.
    let _ = reply(bot, chat_id, line).await;

    if let Err(error) = &result {
        eprintln!("permission reply: {error:#}");
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn answer_wizard_callback(
    bot: &Bot,
    client: &Client,
    chat_id: i64,
    query: &CallbackQuery,
    registry: &mut Registry,
    wizards: &mut Wizards,
    titles: &mut HashMap<String, String>,
    watcher: &mut Watcher,
    action: &callback::WizardCallback,
) -> Result<()> {
    let Some(target) = registry.wizard(&action.token).cloned() else {
        answer(bot, query, "expired").await;
        return Ok(());
    };
    let matches = wizards.active().is_some_and(|wizard| {
        wizard.session_id == target.session_id && wizard.form.id == target.form_id
    });
    if !matches {
        answer(bot, query, "expired").await;
        return Ok(());
    }

    let press = match wizards.active_mut() {
        Some(wizard) => wizard.press(action.field, action.action),
        None => return Ok(()),
    };
    match press {
        Press::Stale => {
            answer(
                bot,
                query,
                "stale question; use the buttons on the latest message",
            )
            .await;
            Ok(())
        }
        Press::Toggled => {
            answer(bot, query, "ok").await;
            advance(
                bot, client, chat_id, wizards, registry, titles, watcher, None,
            )
            .await
        }
        Press::Typing => {
            answer(bot, query, "type the answer").await;
            advance(
                bot, client, chat_id, wizards, registry, titles, watcher, None,
            )
            .await
        }
        Press::Answered => {
            answer(bot, query, "ok").await;
            advance(
                bot, client, chat_id, wizards, registry, titles, watcher, None,
            )
            .await
        }
        Press::Cancel => {
            answer(bot, query, "cancelling").await;
            cancel_active(bot, client, chat_id, wizards, registry, titles, watcher).await
        }
    }
}

/// The keyboard for the current question.
///
/// One button per row keeps long option labels readable. Without a question
/// (a form that only carries hidden defaults) Retry resubmits and Cancel is
/// the only other path.
fn wizard_keyboard(wizard: &Wizard) -> Option<InlineKeyboardMarkup> {
    let token = callback::token(&wizard.session_id, &wizard.form.id);
    let (field_index, buttons) = match wizard.step() {
        Some(step) => (step.field_index, step.buttons),
        None => (
            0,
            vec![
                StepButton {
                    label: "Retry".to_string(),
                    action: WizardAction::Retry,
                },
                StepButton {
                    label: "Cancel".to_string(),
                    action: WizardAction::Cancel,
                },
            ],
        ),
    };
    let rows: Vec<Vec<InlineKeyboardButton>> = buttons
        .into_iter()
        .map(|button| {
            vec![InlineKeyboardButton::callback(
                button.label,
                callback::encode_wizard(&token, field_index, button.action),
            )]
        })
        .collect();
    Some(InlineKeyboardMarkup::new(rows))
}

/// Edit the question message into the next question.
async fn edit_wizard(bot: &Bot, chat_id: i64, wizard: &Wizard, text: String) -> Result<()> {
    let mut request = bot
        .edit_message_text(ChatId(chat_id), wizard.message_id, format::clamp_html(text))
        .parse_mode(ParseMode::Html);
    if let Some(keyboard) = wizard_keyboard(wizard) {
        request = request.reply_markup(keyboard);
    }
    match request.await {
        Ok(_) => Ok(()),
        Err(error) if is_not_modified(&error) => Ok(()),
        Err(error) => Err(error).context("editing a question"),
    }
}

/// Replace a settled question with a short plain line and drop its keyboard.
async fn edit_plain(bot: &Bot, chat_id: i64, message_id: MessageId, text: &str) -> Result<()> {
    let cleared = InlineKeyboardMarkup::new(Vec::<Vec<InlineKeyboardButton>>::new());
    match bot
        .edit_message_text(ChatId(chat_id), message_id, text.to_string())
        .reply_markup(cleared)
        .await
    {
        Ok(_) => Ok(()),
        Err(error) if is_not_modified(&error) => Ok(()),
        Err(error) => Err(error).context("editing a settled question"),
    }
}

async fn answer(bot: &Bot, query: &CallbackQuery, text: &str) {
    if let Err(_error) = bot
        .answer_callback_query(query.id.clone())
        .text(text.to_string())
        .await
    {
        eprintln!("answer callback failed");
    }
}

async fn reply(bot: &Bot, chat_id: i64, text: String) -> Result<()> {
    bot.send_message(ChatId(chat_id), format::clamp(text))
        .await
        .context("sending a message")?;
    Ok(())
}

async fn send_html(
    bot: &Bot,
    chat_id: i64,
    text: String,
    keyboard: Option<InlineKeyboardMarkup>,
) -> Result<()> {
    send_html_message(bot, chat_id, text, keyboard).await?;
    Ok(())
}

async fn send_html_message(
    bot: &Bot,
    chat_id: i64,
    text: String,
    keyboard: Option<InlineKeyboardMarkup>,
) -> Result<Message> {
    let mut request = bot
        .send_message(ChatId(chat_id), format::clamp_html(text))
        .parse_mode(ParseMode::Html);
    if let Some(keyboard) = keyboard {
        request = request.reply_markup(keyboard);
    }
    request.await.context("sending a message")
}

async fn resolve_session(client: &Client, query: &str) -> Result<String> {
    // A full id is valid even when the session is idle; only prefixes need the
    // active-session list for disambiguation.
    if query.starts_with("ses_") && query.len() > 4 {
        return Ok(query.to_string());
    }
    let ids = client.active_sessions().await?;
    command::resolve_session(query, &ids)
        .with_context(|| format!("no active session matches `{query}`"))
}

/// Append one line to the lore inbox.
///
/// Fail-open: a missing binary or a failed capture becomes reply text.
fn capture_note(body: &str) -> String {
    let bin = std::env::var("LORE_BIN").unwrap_or_else(|_| "lore".into());
    capture_note_with(&bin, body)
}

fn capture_note_with(bin: &str, body: &str) -> String {
    match std::process::Command::new(bin)
        .args(["capture", "--hub", "--", body])
        .output()
    {
        Ok(output) if output.status.success() => {
            let line = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if line.is_empty() {
                "saved".to_string()
            } else {
                line
            }
        }
        Ok(output) => format!(
            "not saved: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ),
        Err(error) => format!("not saved: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telegram_ids_must_be_well_formed_and_signed() {
        let missing = required("TELEGRAM_CHAT_ID", None).unwrap_err().to_string();
        assert!(missing.contains("TELEGRAM_CHAT_ID"), "{missing}");
        let blank = required("TELEGRAM_CHAT_ID", Some("  ".to_string()))
            .unwrap_err()
            .to_string();
        assert!(blank.contains("not set"), "{blank}");
        assert!(required("TELEGRAM_CHAT_ID", Some("-100".to_string())).is_ok());

        assert!(parse_chat_id("abc").is_err(), "malformed chat id");
        assert!(parse_chat_id("0").is_err(), "zero is not a group");
        let positive = parse_chat_id("42").unwrap_err().to_string();
        assert!(positive.contains("TELEGRAM_CHAT_ID"), "{positive}");
        assert!(positive.contains("negative"), "{positive}");
        assert_eq!(
            parse_chat_id("-1001234567890").unwrap(),
            -1001234567890,
            "a negative group id is accepted"
        );

        assert!(parse_owner_id("abc").is_err(), "malformed owner id");
        assert!(parse_owner_id("0").is_err(), "zero is not a user");
        let negative = parse_owner_id("-42").unwrap_err().to_string();
        assert!(negative.contains("TELEGRAM_OWNER_ID"), "{negative}");
        assert!(negative.contains("positive"), "{negative}");
        assert_eq!(parse_owner_id("42").unwrap(), 42);
    }

    #[test]
    fn only_the_configured_chat_and_owner_are_authorized() {
        let group = -1001234567890;
        assert!(
            authorized(Some(group), Some(42), group, 42),
            "group + owner"
        );
        assert!(
            !authorized(Some(group), Some(43), group, 42),
            "group + another member"
        );
        assert!(
            !authorized(Some(-1009999), Some(42), group, 42),
            "owner in another chat"
        );
        assert!(authorized(Some(42), Some(42), 42, 42), "private + owner");
        assert!(
            !authorized(Some(42), Some(43), 42, 42),
            "private + non-owner"
        );
        assert!(!authorized(None, Some(42), group, 42), "no chat");
        assert!(!authorized(Some(group), None, group, 42), "no sender");
    }

    #[test]
    fn callbacks_need_the_configured_chat_and_the_owner() {
        let group = -1001234567890;
        assert!(authorized(Some(group), Some(42), group, 42));
        assert!(
            !authorized(Some(group), Some(43), group, 42),
            "another member pressing a button"
        );
        assert!(
            !authorized(None, Some(42), group, 42),
            "an inaccessible origin message is rejected"
        );
        assert!(
            !authorized(Some(42), Some(42), group, 42),
            "the owner in a private chat is not the configured group"
        );
    }

    #[test]
    fn redacts_the_bot_token_from_diagnostics() {
        let text = "error sending request for url (https://api.telegram.org/bot123:abc/getUpdates)";
        let redacted = redact(text, "123:abc");
        assert!(!redacted.contains("123:abc"));
        assert!(redacted.contains("<redacted>"));
        assert_eq!(redact("plain", ""), "plain");
    }

    #[test]
    fn redacts_the_bot_token_inside_telegram_urls() {
        let text = "RequestError: error sending request for url \
                    (https://api.telegram.org/bot123456:AAH-secret/editMessageText): closed";
        let redacted = redact_bot_url(text);
        assert!(!redacted.contains("123456:AAH-secret"), "{redacted}");
        assert!(
            redacted.contains("https://api.telegram.org/bot<redacted>/editMessageText"),
            "{redacted}"
        );
        assert!(redacted.contains("closed"), "{redacted}");
        assert_eq!(redact_bot_url("plain diagnostic"), "plain diagnostic");
        assert_eq!(redact_bot_url("/bot"), "/bot");

        let two = "https://x/bot1:a/send and https://x/bot2:b/edit";
        let redacted = redact_bot_url(two);
        assert!(!redacted.contains("1:a"), "{redacted}");
        assert!(!redacted.contains("2:b"), "{redacted}");
        assert_eq!(redacted.matches("<redacted>").count(), 2, "{redacted}");
    }

    #[test]
    fn slash_prefixed_text_is_a_value_only_while_a_field_waits() {
        assert_eq!(
            classify("/etc/hosts", true, true),
            Incoming::Wizard("/etc/hosts")
        );
        assert_eq!(classify("/api", true, true), Incoming::Wizard("/api"));
        assert_eq!(
            classify("/status", true, true),
            Incoming::Command(command::Command::Status)
        );
        assert_eq!(
            classify("/help", true, true),
            Incoming::Command(command::Command::Help)
        );
        assert_eq!(
            classify("/show ses_1", true, true),
            Incoming::Command(command::Command::Show("ses_1".to_string())),
            "a known command keeps precedence over the text slot"
        );
        assert_eq!(
            classify("/status extra", true, true),
            Incoming::UnknownCommand,
            "a known name with bad arguments is not an answer"
        );
        assert_eq!(
            classify("/etc/hosts", true, false),
            Incoming::UnknownCommand,
            "without a text slot it stays an unknown command"
        );
        assert_eq!(classify("hello", true, false), Incoming::Wizard("hello"));
        assert_eq!(classify("hello", false, false), Incoming::Ignore);
        assert_eq!(classify("/api", false, false), Incoming::UnknownCommand);
    }

    #[cfg(unix)]
    #[test]
    fn capture_note_passes_text_as_one_argument() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("steward-note-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let write_script = |name: &str, body: &str| {
            let path = dir.join(name);
            std::fs::write(&path, body).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path.to_string_lossy().into_owned()
        };

        let ok = write_script(
            "lore",
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.args\"\nprintf 'captured -> /tmp/inbox.md\\n'\n",
        );
        assert_eq!(
            capture_note_with(&ok, "a b  c"),
            "captured -> /tmp/inbox.md"
        );
        let argv = std::fs::read_to_string(dir.join("lore.args")).unwrap();
        assert_eq!(argv, "capture\n--hub\n--\na b  c\n");

        let quiet = write_script("quiet-lore", "#!/bin/sh\nexit 0\n");
        assert_eq!(capture_note_with(&quiet, "x"), "saved");

        let bad = write_script("bad-lore", "#!/bin/sh\necho 'hub missing' >&2\nexit 1\n");
        assert_eq!(capture_note_with(&bad, "x"), "not saved: hub missing");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settled_errors_are_the_404_and_409_http_failures() {
        assert!(is_settled_error(&anyhow::anyhow!(
            "POST http://127.0.0.1/x failed: HTTP 404 Not Found: form not found"
        )));
        assert!(is_settled_error(&anyhow::anyhow!(
            "POST http://127.0.0.1/x failed: HTTP 409 Conflict: already settled"
        )));
        assert!(
            !is_settled_error(&anyhow::anyhow!(
                "POST http://127.0.0.1/x failed: HTTP 500 Internal Server Error"
            )),
            "a 5xx must keep the pending state"
        );
        assert!(
            !is_settled_error(&anyhow::anyhow!("error sending request for url")),
            "a transport failure must keep the pending state"
        );

        let wrapped = anyhow::anyhow!("HTTP 409 Conflict: settled").context("answering form frm_1");
        assert!(
            is_settled_error(&wrapped),
            "the context chain still exposes the status"
        );
    }

    #[test]
    fn a_400_is_retryable_and_keeps_the_wizard() {
        let refused = anyhow::anyhow!(
            "POST http://127.0.0.1/api/session/ses_1/form/frm_1/reply failed: HTTP 400 Bad Request: \
             {{\"message\":\"Value must be at most 20 characters\"}}"
        );
        assert!(is_bad_request(&refused));
        assert!(!is_settled_error(&refused));
        assert_eq!(
            bad_request_reason(&refused),
            Some("{\"message\":\"Value must be at most 20 characters\"}".to_string())
        );

        let transport = anyhow::anyhow!("error sending request for url");
        assert!(!is_bad_request(&transport));
        assert_eq!(bad_request_reason(&transport), None);

        let no_body = anyhow::anyhow!("HTTP 400 Bad Request");
        assert!(is_bad_request(&no_body));
        assert_eq!(bad_request_reason(&no_body), None);
    }

    #[test]
    fn a_failed_reply_is_settled_refused_or_retried() {
        assert_eq!(
            classify_reply(&anyhow::anyhow!(
                "POST http://x failed: HTTP 404 Not Found: form not found"
            )),
            Submit::Settled
        );
        assert_eq!(
            classify_reply(&anyhow::anyhow!(
                "POST http://x failed: HTTP 409 Conflict: already settled"
            )),
            Submit::Settled
        );
        assert_eq!(
            classify_reply(&anyhow::anyhow!(
                "POST http://x failed: HTTP 400 Bad Request: bad value"
            )),
            Submit::Refused
        );
        assert_eq!(
            classify_reply(&anyhow::anyhow!(
                "POST http://x failed: HTTP 500 Internal Server Error"
            )),
            Submit::Retry
        );
        assert_eq!(
            classify_reply(&anyhow::anyhow!("error sending request for url")),
            Submit::Retry
        );
    }

    #[test]
    fn a_duplicate_edit_is_not_an_error() {
        assert!(is_not_modified(&teloxide::RequestError::Api(
            teloxide::ApiError::MessageNotModified
        )));
        assert!(!is_not_modified(&teloxide::RequestError::Api(
            teloxide::ApiError::MessageIsTooLong
        )));
    }
}
