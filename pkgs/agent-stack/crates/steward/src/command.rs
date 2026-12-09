//! Telegram command parsing and session-id resolution.
//!
//! Pure functions only, so the rules can be tested without a bot.

/// A command the steward understands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Status,
    Sessions,
    Show(String),
    Approve {
        session: String,
        request: String,
        always: bool,
    },
    Deny {
        session: String,
        request: String,
    },
    Stop(String),
    Compact(String),
    Note(String),
    Help,
}

/// Drop a `@botname` mention from the first token of a command.
///
/// With group privacy on, Telegram delivers `/status@jade_steward_bot`; only a
/// token that starts with `/` is touched, so arguments may keep their `@`.
fn strip_mention(head: &str) -> &str {
    if !head.starts_with('/') {
        return head;
    }
    head.split_once('@').map_or(head, |(name, _)| name)
}

/// Parse `/command` text, tolerating a `@botname` suffix and extra spaces.
///
/// Returns `None` for anything that is not a known command, including a known
/// command with the wrong number of arguments.
pub fn parse(text: &str) -> Option<Command> {
    let text = text.trim();
    let (head, rest) = match text.split_once(char::is_whitespace) {
        Some((head, rest)) => (head, rest),
        None => (text, ""),
    };
    let head = strip_mention(head);
    let name = head.strip_prefix('/')?;
    // Note bodies keep their internal spacing, so they bypass the word split.
    if name == "note" {
        return Some(Command::Note(rest.trim().to_string()));
    }
    let args: Vec<&str> = rest.split_whitespace().collect();

    match (name, args.as_slice()) {
        ("status", []) => Some(Command::Status),
        ("sessions", []) => Some(Command::Sessions),
        ("help", []) => Some(Command::Help),
        ("show", [session]) => Some(Command::Show((*session).to_string())),
        ("stop", [session]) => Some(Command::Stop((*session).to_string())),
        ("compact", [session]) => Some(Command::Compact((*session).to_string())),
        ("approve", [session, request]) => Some(Command::Approve {
            session: (*session).to_string(),
            request: (*request).to_string(),
            always: false,
        }),
        ("approve", [session, request, "once"]) => Some(Command::Approve {
            session: (*session).to_string(),
            request: (*request).to_string(),
            always: false,
        }),
        ("approve", [session, request, "always"]) => Some(Command::Approve {
            session: (*session).to_string(),
            request: (*request).to_string(),
            always: true,
        }),
        ("deny", [session, request]) => Some(Command::Deny {
            session: (*session).to_string(),
            request: (*request).to_string(),
        }),
        _ => None,
    }
}

/// The command name in `text`, without the leading slash or a `@botname`
/// suffix.
fn name(text: &str) -> Option<&str> {
    let text = text.trim();
    let head = text
        .split_once(char::is_whitespace)
        .map_or(text, |(head, _)| head);
    let head = strip_mention(head);
    head.strip_prefix('/').filter(|name| !name.is_empty())
}

/// Whether the first word of `text` names a command the steward knows.
///
/// Unlike [`parse`] this ignores the arguments, so slash-prefixed free text
/// (`/etc/hosts`, `/api`) can be told apart from a mistyped command.
pub fn is_known(text: &str) -> bool {
    matches!(
        name(text),
        Some(
            "status"
                | "sessions"
                | "help"
                | "show"
                | "stop"
                | "compact"
                | "approve"
                | "deny"
                | "note"
        )
    )
}

/// Resolve a full id or a unique short prefix against the active sessions.
pub fn resolve_session(query: &str, ids: &[String]) -> Option<String> {
    if query.is_empty() {
        return None;
    }
    if let Some(id) = ids.iter().find(|id| id.as_str() == query) {
        return Some(id.clone());
    }
    let matches: Vec<&String> = ids
        .iter()
        .filter(|id| {
            id.starts_with(query)
                || id
                    .strip_prefix("ses_")
                    .is_some_and(|bare| bare.starts_with(query))
        })
        .collect();
    match matches.as_slice() {
        [id] => Some((*id).clone()),
        _ => None,
    }
}

/// The `/help` text.
pub fn help() -> String {
    [
        "Steward commands",
        "/status - plan summary, active sessions, pending permissions and questions",
        "/sessions - active sessions in detail",
        "/show <id> - session detail, last 10 messages, pending permissions",
        "/approve <id> <request-id> [always] - allow once or always",
        "/deny <id> <request-id> - reject a permission request",
        "/stop <id> - interrupt the running turn",
        "/compact <id> - compact the session history",
        "/note <text> — capture a one-liner to the hub inbox (~/lore/inbox.md)",
        "/help - this text",
        "Forms: answer one question at a time with the buttons, or type when asked.",
    ]
    .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> Vec<String> {
        vec![
            "ses_abc123def456".to_string(),
            "ses_abc999".to_string(),
            "ses_xyz".to_string(),
        ]
    }

    #[test]
    fn parses_plain_commands() {
        assert_eq!(parse("/status"), Some(Command::Status));
        assert_eq!(parse("  /sessions  "), Some(Command::Sessions));
        assert_eq!(
            parse("/show@my_bot ses_1"),
            Some(Command::Show("ses_1".to_string()))
        );
        assert_eq!(
            parse("/stop ses_1"),
            Some(Command::Stop("ses_1".to_string()))
        );
        assert_eq!(
            parse("/compact ses_1"),
            Some(Command::Compact("ses_1".to_string()))
        );
    }

    #[test]
    fn parses_approve_and_deny() {
        assert_eq!(
            parse("/approve ses_1 per_2"),
            Some(Command::Approve {
                session: "ses_1".to_string(),
                request: "per_2".to_string(),
                always: false,
            })
        );
        assert_eq!(
            parse("/approve ses_1 per_2 once"),
            Some(Command::Approve {
                session: "ses_1".to_string(),
                request: "per_2".to_string(),
                always: false,
            })
        );
        assert_eq!(
            parse("/approve ses_1 per_2 always"),
            Some(Command::Approve {
                session: "ses_1".to_string(),
                request: "per_2".to_string(),
                always: true,
            })
        );
        assert_eq!(
            parse("/deny ses_1 per_2"),
            Some(Command::Deny {
                session: "ses_1".to_string(),
                request: "per_2".to_string(),
            })
        );
    }

    #[test]
    fn parses_note_bodies_with_their_spacing() {
        assert_eq!(
            parse("/note a b  c"),
            Some(Command::Note("a b  c".to_string()))
        );
        assert_eq!(parse("/note"), Some(Command::Note(String::new())));
        assert_eq!(parse("  /note  "), Some(Command::Note(String::new())));
        assert_eq!(
            parse("/note@my_bot x"),
            Some(Command::Note("x".to_string()))
        );
        assert!(is_known("/note"));
        assert!(is_known("/note x"));
    }

    #[test]
    fn rejects_unknown_and_malformed_commands() {
        assert_eq!(parse("hello"), None);
        assert_eq!(parse("/"), None);
        assert_eq!(parse("/status extra"), None);
        assert_eq!(parse("/show"), None);
        assert_eq!(parse("/approve ses_1"), None);
        assert_eq!(parse("/approve ses_1 per_2 sometimes"), None);
        assert_eq!(parse("/unknown"), None);
    }

    #[test]
    fn knows_command_names_even_with_bad_arguments() {
        assert!(is_known("/status"));
        assert!(is_known("/status extra"));
        assert!(is_known("  /show@my_bot"));
        assert!(is_known("/help"));
        assert!(!is_known("/etc/hosts"), "a path is not a command");
        assert!(!is_known("/api"), "a path is not a command");
        assert!(!is_known("/unknown"));
        assert!(!is_known("/"));
        assert!(!is_known("hello"));
    }

    #[test]
    fn strips_a_group_mention_from_the_first_token_only() {
        assert_eq!(parse("/status@jade_steward_bot"), Some(Command::Status));
        assert_eq!(
            parse("/show@jade_steward_bot ses_1"),
            Some(Command::Show("ses_1".to_string()))
        );
        assert_eq!(parse("/status"), Some(Command::Status));
        assert_eq!(
            parse("/note@jade_steward_bot mail me at a@b.c"),
            Some(Command::Note("mail me at a@b.c".to_string())),
            "arguments keep their @"
        );
        assert!(is_known("/status@jade_steward_bot"));
        assert!(is_known("/status"));
    }

    #[test]
    fn resolves_full_ids_and_unique_prefixes() {
        assert_eq!(
            resolve_session("ses_xyz", &ids()),
            Some("ses_xyz".to_string())
        );
        assert_eq!(resolve_session("xyz", &ids()), Some("ses_xyz".to_string()));
        assert_eq!(
            resolve_session("ses_abc123", &ids()),
            Some("ses_abc123def456".to_string())
        );
        assert_eq!(resolve_session("abc", &ids()), None);
        assert_eq!(resolve_session("nope", &ids()), None);
        assert_eq!(resolve_session("", &ids()), None);
    }
}
