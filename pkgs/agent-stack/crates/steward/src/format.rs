//! Rendering for Telegram.
//!
//! Alerts are sent with the HTML parse mode, so every dynamic value goes
//! through [`escape`]. The read-only listings stay plain text and are sent
//! without a parse mode.

use std::collections::BTreeSet;

use opencode_api::plans::PlanHeader;
use opencode_api::{
    cost_label, human_epoch, message_preview, message_type, resource_items, FormField, FormInfo,
    Permission, SessionInfo,
};
use serde_json::Value;

use crate::form::{Blocked, Mode, Progress, Wizard};
use crate::watch::PendingPermission;

/// Leave headroom below Telegram's 4096-character message limit.
const MESSAGE_LIMIT: usize = 4000;

/// Truncate a message on a character boundary, measured in UTF-16 units
/// because that is what Telegram counts.
pub fn clamp(text: String) -> String {
    if text.encode_utf16().count() <= MESSAGE_LIMIT {
        return text;
    }
    let mut out = String::new();
    let mut units = 0;
    for ch in text.chars() {
        let width = ch.len_utf16();
        if units + width > MESSAGE_LIMIT - 1 {
            break;
        }
        out.push(ch);
        units += width;
    }
    out.push('…');
    out
}

/// Escape the three characters Telegram's HTML parse mode treats as markup.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            other => out.push(other),
        }
    }
    out
}

/// Undo the markup [`escape`] and the alert formatters add, for a plain edit.
pub fn strip_html(text: &str) -> String {
    text.replace("<b>", "")
        .replace("</b>", "")
        .replace("<code>", "")
        .replace("</code>", "")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// Clamp HTML text without leaving a broken tag behind.
///
/// Dynamic text is escaped, so the only raw `<` comes from our own markup.
/// A cut inside a tag drops the partial tag, and a cut inside a body closes
/// the tags that are still open.
pub fn clamp_html(text: String) -> String {
    let mut out = clamp(text);
    if let Some(index) = out.rfind('<') {
        if !out[index..].contains('>') {
            out.truncate(index);
        }
    }
    for (open, close) in [("<b>", "</b>"), ("<code>", "</code>")] {
        if out.matches(open).count() > out.matches(close).count() {
            out.push_str(close);
        }
    }
    out
}

pub fn permission_alert(pending: &PendingPermission) -> String {
    let request = &pending.request;
    let mut text = String::from("<b>Permission needed</b>\n");
    text.push_str(&format!("session  {}\n", escape(&pending.session_title)));
    text.push_str(&format!("action   {}\n", escape(request.action())));

    let label = if request.action().eq_ignore_ascii_case("shell") {
        "command"
    } else {
        "target"
    };
    let items = resource_items(&request.resources);
    if items.is_empty() {
        text.push_str(&format!("{label:<9}-\n"));
    } else {
        for item in items {
            text.push_str(&format!("{label:<9}<code>{}</code>\n", escape(&item)));
        }
    }

    if let Some(message) = request
        .message
        .as_deref()
        .map(str::trim)
        .filter(|message| !message.is_empty())
    {
        text.push_str(&format!("\n{}\n", escape(message)));
    }
    // No hint with ids: `<id>` is not a Telegram tag and would make the send
    // fail, and the buttons are the only path on purpose.
    clamp(text)
}

pub fn plan_alert(plan: &PlanHeader) -> String {
    clamp(format!(
        "<b>Decision needed</b>\nproject  {}\nstatus   {}\nupdated  {}\npath     <code>{}</code>",
        escape(&plan.project),
        escape(&plan.status),
        escape(&plan.updated),
        escape(&plan.path.display().to_string())
    ))
}

/// The question on screen, with one line of hint per mode.
pub fn question(wizard: &Wizard, session_title: &str) -> String {
    question_with_error(wizard, session_title, "")
}

/// The same question plus a reason, used after a refused answer.
pub fn question_with_error(wizard: &Wizard, session_title: &str, error: &str) -> String {
    let mut text = String::new();
    match wizard.step() {
        Some(step) => {
            text.push_str(&format!(
                "<b>Question {}/{}</b>\n",
                step.question, step.total
            ));
            if !session_title.is_empty() {
                text.push_str(&format!("session  {}\n", escape(session_title)));
            }
            if let Some(title) = form_title(wizard) {
                text.push_str(&format!("form     {}\n", escape(title)));
            }

            let field = &wizard.form.fields[step.field_index];
            text.push_str(&format!("\n<b>{}</b>\n", escape(field.label())));
            if let Some(description) = description(field) {
                text.push_str(&format!("{}\n", escape(description)));
            }

            let waiting = wizard.awaiting_text == Some(step.field_index);
            match step.mode {
                Mode::Bool => {}
                Mode::Options => {
                    if let Some(default) = crate::form::default_value(field) {
                        text.push_str(&format!(
                            "\nDefault: <code>{}</code>\n",
                            escape(&render_value(default))
                        ));
                    }
                    if waiting {
                        text.push_str("\nReply with the value.\n");
                    } else if field.custom {
                        text.push_str("\nChoose one, or tap Custom… to type a value.\n");
                    } else {
                        text.push_str("\nChoose one.\n");
                    }
                }
                Mode::Default => {
                    if let Some(default) = crate::form::default_value(field) {
                        text.push_str(&format!(
                            "\nDefault: <code>{}</code>\n",
                            escape(&render_value(default))
                        ));
                    }
                    text.push_str("Use the button, or reply with another value.\n");
                }
                Mode::Text => {
                    if field.kind() == "multiselect" {
                        text.push_str("\nReply with comma-separated values.\n");
                    } else {
                        text.push_str("\nReply with the value.\n");
                    }
                }
                Mode::Multi => {
                    let selected = selected_labels(field, &wizard.selected);
                    if selected.is_empty() {
                        text.push_str("\nSelected: none\n");
                    } else {
                        text.push_str(&format!(
                            "\nSelected: <code>{}</code>\n",
                            escape(&selected.join(", "))
                        ));
                    }
                    if waiting {
                        text.push_str("Reply with comma-separated values; they are added.\n");
                    } else {
                        text.push_str("Tap to toggle, then Done.\n");
                    }
                }
                Mode::External => {
                    let url = field
                        .url
                        .as_deref()
                        .map(str::trim)
                        .filter(|url| !url.is_empty());
                    match url {
                        Some(url) => text.push_str(&format!(
                            "\nOpen <code>{}</code>, then acknowledge.\n",
                            escape(url)
                        )),
                        None => text.push_str("\nAcknowledge when done.\n"),
                    }
                }
            }
        }
        None => {
            text.push_str("<b>Question</b>\n");
            if !session_title.is_empty() {
                text.push_str(&format!("session  {}\n", escape(session_title)));
            }
            if let Some(title) = form_title(wizard) {
                text.push_str(&format!("form     {}\n", escape(title)));
            }
            text.push_str("\nNo questions left; submitting the answers.\n");
        }
    }

    if !error.is_empty() {
        text.push_str(&format!("\n{}\n", escape(error)));
    }
    clamp(text)
}

fn form_title(wizard: &Wizard) -> Option<&str> {
    wizard
        .form
        .title
        .as_deref()
        .map(str::trim)
        .filter(|title| !title.is_empty())
}

fn description(field: &FormField) -> Option<&str> {
    field
        .description
        .as_deref()
        .map(str::trim)
        .filter(|description| !description.is_empty())
}

/// The labels behind a multiselect selection.
///
/// The wizard stores option values, but the user picks labels. A custom entry
/// that is not an option keeps its own text.
fn selected_labels(field: &FormField, selected: &BTreeSet<String>) -> Vec<String> {
    selected
        .iter()
        .map(|value| {
            field
                .options
                .iter()
                .find(|option| option.value == *value)
                .map(|option| option.label().to_string())
                .unwrap_or_else(|| value.clone())
        })
        .collect()
}

/// Why a form stays in the TUI, without dumping its fields.
pub fn blocked_alert(form: &FormInfo, session_title: &str, blocked: &Blocked) -> String {
    let mut text = String::from("<b>Question</b>\n");
    if !session_title.is_empty() {
        text.push_str(&format!("session  {}\n", escape(session_title)));
    }
    text.push_str(&format!("form     {}\n", escape(form.title())));
    text.push_str("\nThis form cannot be answered from Telegram.\n");
    match blocked {
        Blocked::HiddenRequired(key) => text.push_str(&format!(
            "The hidden field <code>{}</code> is required and has no default; answer it in the TUI.\n",
            escape(key)
        )),
        Blocked::MixedExternal => {
            text.push_str("It has an external step and other questions; answer it in the TUI.\n")
        }
        Blocked::NoSession => {
            text.push_str("It is not attached to an active session.\n");
        }
    }
    clamp(text)
}

/// A short notice for a form that waits behind the active wizard.
pub fn queued_notice(form: &FormInfo, session_title: &str) -> String {
    clamp(format!(
        "Another question is queued: {} ({}). It starts when the current one is answered.",
        form.title(),
        session_title
    ))
}

pub fn status(
    plans: &[PlanHeader],
    sessions: &[SessionInfo],
    pending: usize,
    questions: usize,
    active: Option<&Progress>,
) -> String {
    let mut text = format!("Steward status\nplans               {}\n", plans.len());
    for plan in plans {
        text.push_str(&format!(
            "  {}  {}{}\n",
            plan.project,
            plan.status,
            if plan.needs_decision {
                "  NEEDS DECISION"
            } else {
                ""
            }
        ));
    }
    text.push_str(&format!("active sessions     {}\n", sessions.len()));
    for session in sessions {
        text.push_str(&format!("  {}  {}\n", session.id, session.title()));
    }
    text.push_str(&format!("pending permissions {pending}\n"));
    text.push_str(&format!("pending questions   {questions}"));
    if let Some(active) = active {
        text.push_str(&format!(
            "\nactive question     {}  {}/{}",
            active.title, active.number, active.total
        ));
    }
    clamp(text)
}

/// A scheduled, read-only state summary: plans, sessions, and pending work.
///
/// The `/status` reply is on demand; the digest is the same facts pushed once
/// a day, so the numbers must come from the same snapshot the watcher sees.
pub fn digest(
    plans: &[PlanHeader],
    sessions: &[SessionInfo],
    pending: usize,
    questions: usize,
) -> String {
    let mut text = format!("Steward digest\nplans               {}\n", plans.len());
    for plan in plans.iter().filter(|plan| plan.needs_decision) {
        text.push_str(&format!(
            "  {}  {}  NEEDS DECISION\n",
            plan.project, plan.status
        ));
    }
    text.push_str(&format!("active sessions     {}\n", sessions.len()));
    for session in sessions {
        text.push_str(&format!(
            "  {:<12} {}  {}  {}\n",
            session.agent(),
            session.id,
            session.title(),
            cost_label(session.cost())
        ));
    }
    text.push_str(&format!("pending permissions {pending}\n"));
    text.push_str(&format!("pending questions   {questions}"));
    clamp(text)
}

pub fn sessions(sessions: &[SessionInfo]) -> String {
    if sessions.is_empty() {
        return "no active sessions".to_string();
    }

    let mut text = String::new();
    for (index, session) in sessions.iter().enumerate() {
        if index > 0 {
            text.push('\n');
        }
        text.push_str(&format!("{}\n", session.id));
        text.push_str(&format!("  {}\n", session.title()));
        text.push_str(&format!(
            "  agent {}  model {}\n",
            session.agent(),
            session.model()
        ));
        text.push_str(&format!(
            "  updated {}  cost {}",
            session
                .updated_at()
                .map(human_epoch)
                .unwrap_or_else(|| "-".to_string()),
            cost_label(session.cost())
        ));
    }
    clamp(text)
}

pub fn show(info: &SessionInfo, messages: &[Value], permissions: &[Permission]) -> String {
    let mut text = String::new();
    text.push_str(&format!("{}\n", info.id));
    text.push_str(&format!("title    {}\n", info.title()));
    text.push_str(&format!("agent    {}\n", info.agent()));
    text.push_str(&format!("model    {}\n", info.model()));
    text.push_str(&format!(
        "updated  {}\n",
        info.updated_at()
            .map(human_epoch)
            .unwrap_or_else(|| "-".to_string())
    ));
    text.push_str(&format!("cost     {}\n", cost_label(info.cost())));

    text.push_str("\nmessages\n");
    if messages.is_empty() {
        text.push_str("  none\n");
    } else {
        for message in messages.iter().rev() {
            text.push_str(&format!(
                "  {:<9} {}\n",
                message_type(message),
                message_preview(message, 100)
            ));
        }
    }

    text.push_str("\npermissions\n");
    if permissions.is_empty() {
        text.push_str("  none pending");
    } else {
        for permission in permissions {
            text.push_str(&format!(
                "  {}  {}  {}\n",
                permission.id,
                permission.action(),
                permission.resources()
            ));
        }
        text.push_str(&format!(
            "\n/approve {} <request-id> [once|always]\n/deny {} <request-id>",
            info.id, info.id
        ));
    }
    clamp(text)
}

fn render_value(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(items) => items
            .iter()
            .map(render_value)
            .collect::<Vec<_>>()
            .join(", "),
        Value::Null => "null".to_string(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::callback::WizardAction;
    use crate::form::{Press, Wizard};
    use opencode_api::{FormField, FormInfo, FormOption, Permission, SessionInfo};

    /// Telegram's HTML mode accepts only these tags; anything else is a 400.
    fn assert_known_html(text: &str) {
        const TAGS: [&str; 4] = ["<b>", "</b>", "<code>", "</code>"];
        let mut rest = text;
        while let Some(index) = rest.find('<') {
            rest = &rest[index..];
            let Some(tag) = TAGS.iter().find(|tag| rest.starts_with(**tag)) else {
                panic!("unsupported tag in {rest:?}");
            };
            rest = &rest[tag.len()..];
        }
    }

    fn pending() -> PendingPermission {
        PendingPermission {
            session_id: "ses_abc".to_string(),
            session_title: "deploy work".to_string(),
            request: Permission {
                id: "per_123".to_string(),
                action: Some("shell".to_string()),
                resources: serde_json::json!(["cargo test"]),
                message: Some("run the test suite".to_string()),
                ..Permission::default()
            },
        }
    }

    fn plan() -> PlanHeader {
        PlanHeader {
            project: "nix-config".to_string(),
            status: "active".to_string(),
            needs_decision: true,
            updated: "2026-11-14".to_string(),
            path: "nix-config/.agent/PLAN.md".into(),
        }
    }

    fn form() -> FormInfo {
        FormInfo {
            id: "frm_1".to_string(),
            session_id: Some("ses_abc".to_string()),
            title: Some("Deploy?".to_string()),
            fields: vec![
                FormField {
                    key: "target".to_string(),
                    field_type: "string".to_string(),
                    title: Some("Target".to_string()),
                    description: Some("Where to deploy".to_string()),
                    options: vec![
                        FormOption {
                            value: "staging".to_string(),
                            label: "Staging".to_string(),
                            ..FormOption::default()
                        },
                        FormOption {
                            value: "prod".to_string(),
                            label: "Production".to_string(),
                            ..FormOption::default()
                        },
                    ],
                    ..FormField::default()
                },
                FormField {
                    key: "confirm".to_string(),
                    field_type: "boolean".to_string(),
                    ..FormField::default()
                },
            ],
            ..FormInfo::default()
        }
    }

    fn wizard() -> Wizard {
        Wizard::new(&form()).expect("wizard")
    }

    #[test]
    fn clamps_long_messages_by_utf16_units() {
        assert_eq!(clamp("short".to_string()), "short");
        let long = "é".repeat(MESSAGE_LIMIT + 10);
        let clamped = clamp(long);
        assert!(clamped.encode_utf16().count() <= MESSAGE_LIMIT);
        assert!(clamped.ends_with('…'));

        let emoji = "😀".repeat(MESSAGE_LIMIT + 10);
        let clamped = clamp(emoji);
        assert!(clamped.encode_utf16().count() <= MESSAGE_LIMIT);
        assert!(clamped.ends_with('…'));
    }

    #[test]
    fn escape_covers_the_html_metacharacters() {
        assert_eq!(escape("a&b"), "a&amp;b");
        assert_eq!(escape("<b>"), "&lt;b&gt;");
        assert_eq!(
            escape("cargo test && echo 1"),
            "cargo test &amp;&amp; echo 1"
        );
        assert_eq!(escape("plain text"), "plain text");
        assert_eq!(escape("1 < 2 > 0 & 3"), "1 &lt; 2 &gt; 0 &amp; 3");
    }

    #[test]
    fn strip_html_undoes_escaping_and_markup() {
        let raw = "a & b < c > d";
        let rendered = format!("<b>head</b> <code>{}</code>", escape(raw));
        assert_eq!(strip_html(&rendered), format!("head {}", raw));
        assert_eq!(strip_html("&amp;lt;"), "&lt;");
    }

    #[test]
    fn clamp_html_closes_open_tags_and_drops_partial_ones() {
        let long = format!("<b>head</b>\n<code>{}</code>", "x".repeat(MESSAGE_LIMIT));
        let clamped = clamp_html(long);
        assert!(clamped.encode_utf16().count() <= MESSAGE_LIMIT + 8);
        assert_eq!(
            clamped.matches("<code>").count(),
            clamped.matches("</code>").count()
        );
        assert!(clamped.ends_with("</code>"));

        let mut cut = "<b>head</b>\n".to_string();
        cut.push_str(&"x".repeat(MESSAGE_LIMIT - 40));
        cut.push_str("\n<code>command that is too long");
        let clamped = clamp_html(cut);
        assert!(clamped.ends_with("</code>"), "{clamped}");
        assert!(clamped.contains("<code>"));
    }

    #[test]
    fn permission_alert_uses_the_session_title_and_drops_the_request_id() {
        let text = permission_alert(&pending());
        assert!(text.contains("<b>Permission needed</b>"));
        assert!(text.contains("session  deploy work"));
        assert!(!text.contains("ses_abc"), "session id is not shown");
        assert!(!text.contains("per_123"), "request id is not shown");
        assert!(text.contains("action   shell"));
        assert!(text.contains("command  <code>cargo test</code>"));
        assert!(text.contains("run the test suite"));
    }

    #[test]
    fn permission_alert_only_uses_tags_telegram_accepts() {
        let mut item = pending();
        item.request.message = Some("run <cargo test> & reload".to_string());
        let text = permission_alert(&item);
        assert_known_html(&text);
        assert!(!text.contains("<id>"));
        assert!(!text.contains("<request-id>"));
        assert!(
            !text.contains("/approve"),
            "the hint is gone; the buttons are the only path"
        );
    }

    #[test]
    fn permission_alert_lists_each_shell_command_on_its_own_line() {
        let mut item = pending();
        item.request.resources = serde_json::json!(["cargo test", "cargo build"]);
        let text = permission_alert(&item);
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines.contains(&"command  <code>cargo test</code>"));
        assert!(lines.contains(&"command  <code>cargo build</code>"));
    }

    #[test]
    fn permission_alert_marks_paths_and_escapes_user_text() {
        let mut item = pending();
        item.session_title = "a < b & c".to_string();
        item.request.action = Some("edit".to_string());
        item.request.resources = serde_json::json!(["src/<main>.rs"]);
        item.request.message = Some("write <file> & reload".to_string());
        let text = permission_alert(&item);
        assert!(text.contains("session  a &lt; b &amp; c"));
        assert!(text.contains("target   <code>src/&lt;main&gt;.rs</code>"));
        assert!(text.contains("write &lt;file&gt; &amp; reload"));
        assert_known_html(&text);
    }

    #[test]
    fn plan_alert_names_the_project_and_path() {
        let text = plan_alert(&plan());
        assert!(text.contains("<b>Decision needed</b>"));
        assert!(text.contains("nix-config"));
        assert!(text.contains("path     <code>nix-config/.agent/PLAN.md</code>"));
    }

    #[test]
    fn plan_alert_escapes_dynamic_text() {
        let mut item = plan();
        item.project = "a & b".to_string();
        item.status = "<active>".to_string();
        item.path = "repo/<plan>.md".into();
        let text = plan_alert(&item);
        assert!(text.contains("project  a &amp; b"));
        assert!(text.contains("status   &lt;active&gt;"));
        assert!(text.contains("path     <code>repo/&lt;plan&gt;.md</code>"));
        assert_known_html(&text);
    }

    #[test]
    fn a_question_shows_progress_the_title_and_the_field() {
        let wizard = wizard();
        let text = question(&wizard, "deploy work");
        assert!(text.contains("<b>Question 1/2</b>"));
        assert!(text.contains("session  deploy work"));
        assert!(text.contains("form     Deploy?"));
        assert!(text.contains("<b>Target</b>"));
        assert!(text.contains("Where to deploy"));
        assert!(
            !text.contains("Staging"),
            "labels live on the buttons: {text}"
        );
        assert!(!text.contains("frm_1"), "the form id is not shown");
        assert!(!text.contains("ses_abc"), "the session id is not shown");
        assert_known_html(&text);
    }

    #[test]
    fn the_button_labels_are_the_option_labels() {
        let wizard = wizard();
        let step = wizard.step().expect("step");
        let labels: Vec<&str> = step
            .buttons
            .iter()
            .map(|button| button.label.as_str())
            .collect();
        assert_eq!(labels, vec!["Staging", "Production", "Skip", "Cancel"]);
        assert_eq!(step.field_index, 0);
        assert_eq!(step.question, 1);
        assert_eq!(step.total, 2);
    }

    #[test]
    fn a_question_escapes_dynamic_text() {
        let mut info = form();
        info.title = Some("a < b & c".to_string());
        info.fields[0].title = Some("T & T".to_string());
        info.fields[0].description = Some("<desc>".to_string());
        let wizard = Wizard::new(&info).expect("wizard");
        let text = question(&wizard, "s & <t>");
        assert!(text.contains("session  s &amp; &lt;t&gt;"));
        assert!(text.contains("form     a &lt; b &amp; c"));
        assert!(text.contains("<b>T &amp; T</b>"));
        assert!(text.contains("&lt;desc&gt;"));
        assert_known_html(&text);
    }

    #[test]
    fn a_default_hint_shows_the_default_value() {
        let wizard = Wizard::new(&FormInfo {
            session_id: Some("ses_abc".to_string()),
            title: Some("Deploy?".to_string()),
            fields: vec![FormField {
                key: "target".to_string(),
                field_type: "string".to_string(),
                title: Some("Target".to_string()),
                default: Some(serde_json::json!("staging")),
                ..FormField::default()
            }],
            ..FormInfo::default()
        })
        .expect("wizard");
        let text = question(&wizard, "work");
        assert!(text.contains("Default: <code>staging</code>"), "{text}");
        assert!(text.contains("reply with another value"), "{text}");
        assert_known_html(&text);
    }

    #[test]
    fn a_multiselect_hint_shows_the_selection() {
        let mut info = form();
        info.fields = vec![FormField {
            key: "tags".to_string(),
            field_type: "multiselect".to_string(),
            title: Some("Tags".to_string()),
            options: vec![
                FormOption {
                    value: "a".to_string(),
                    label: "Alpha".to_string(),
                    ..FormOption::default()
                },
                FormOption {
                    value: "b".to_string(),
                    label: "Beta".to_string(),
                    ..FormOption::default()
                },
            ],
            ..FormField::default()
        }];
        let mut wizard = Wizard::new(&info).expect("wizard");
        let text = question(&wizard, "work");
        assert!(text.contains("Selected: none"), "{text}");
        assert_eq!(wizard.press(0, WizardAction::Toggle(1)), Press::Toggled);
        let text = question(&wizard, "work");
        assert!(
            text.contains("Selected: <code>Beta</code>"),
            "the label, not the value: {text}"
        );
        assert!(text.contains("Tap to toggle, then Done."), "{text}");
        assert_known_html(&text);
    }

    #[test]
    fn a_multiselect_custom_entry_keeps_its_own_text() {
        let mut info = form();
        info.fields = vec![FormField {
            key: "tags".to_string(),
            field_type: "multiselect".to_string(),
            title: Some("Tags".to_string()),
            custom: true,
            options: vec![
                FormOption {
                    value: "a".to_string(),
                    label: "Alpha".to_string(),
                    ..FormOption::default()
                },
                FormOption {
                    value: "b".to_string(),
                    label: "Beta".to_string(),
                    ..FormOption::default()
                },
            ],
            ..FormField::default()
        }];
        let mut wizard = Wizard::new(&info).expect("wizard");
        assert_eq!(wizard.press(0, WizardAction::Toggle(0)), Press::Toggled);
        assert_eq!(wizard.press(0, WizardAction::Custom), Press::Typing);
        wizard.text("other").expect("custom entry");
        let text = question(&wizard, "work");
        assert!(
            text.contains("Selected: <code>Alpha, other</code>"),
            "an option shows its label and a custom entry its text: {text}"
        );
        assert_known_html(&text);
    }

    #[test]
    fn an_options_field_with_a_default_shows_the_default() {
        let wizard = Wizard::new(&FormInfo {
            session_id: Some("ses_abc".to_string()),
            title: Some("Deploy?".to_string()),
            fields: vec![FormField {
                key: "target".to_string(),
                field_type: "string".to_string(),
                title: Some("Target".to_string()),
                default: Some(serde_json::json!("staging")),
                options: vec![
                    FormOption {
                        value: "staging".to_string(),
                        label: "Staging".to_string(),
                        ..FormOption::default()
                    },
                    FormOption {
                        value: "prod".to_string(),
                        label: "Production".to_string(),
                        ..FormOption::default()
                    },
                ],
                ..FormField::default()
            }],
            ..FormInfo::default()
        })
        .expect("wizard");
        let text = question(&wizard, "work");
        assert!(text.contains("Default: <code>staging</code>"), "{text}");
        assert_known_html(&text);
    }

    #[test]
    fn an_external_question_shows_its_url() {
        let wizard = Wizard::new(&FormInfo {
            session_id: Some("ses_abc".to_string()),
            title: Some("Connect".to_string()),
            fields: vec![FormField {
                key: "ack".to_string(),
                field_type: "external".to_string(),
                title: Some("Connect".to_string()),
                url: Some("https://example.test/a?b=1&c=2".to_string()),
                ..FormField::default()
            }],
            ..FormInfo::default()
        })
        .expect("wizard");
        let text = question(&wizard, "work");
        assert!(
            text.contains("<code>https://example.test/a?b=1&amp;c=2</code>"),
            "{text}"
        );
        assert!(text.contains("then acknowledge"), "{text}");
        assert_known_html(&text);
    }

    #[test]
    fn an_error_rides_along_with_the_question() {
        let wizard = wizard();
        let text = question_with_error(&wizard, "work", "`count` expects an integer");
        assert!(text.contains("<b>Question 1/2</b>"), "{text}");
        assert!(text.contains("`count` expects an integer"), "{text}");
        assert_known_html(&text);
    }

    #[test]
    fn an_empty_wizard_says_it_is_submitting() {
        let wizard = Wizard::new(&FormInfo {
            session_id: Some("ses_abc".to_string()),
            title: Some("Empty".to_string()),
            fields: vec![FormField {
                hidden: true,
                required: true,
                default: Some(serde_json::json!(true)),
                ..FormField::default()
            }],
            ..FormInfo::default()
        })
        .expect("wizard");
        let text = question(&wizard, "work");
        assert!(text.contains("submitting the answers"), "{text}");
        assert!(!text.contains("Question 1/1"), "{text}");
        assert_known_html(&text);
    }

    #[test]
    fn a_blocked_alert_names_the_reason_without_the_form_id() {
        let text = blocked_alert(
            &form(),
            "work",
            &Blocked::HiddenRequired("internal".to_string()),
        );
        assert!(text.contains("form     Deploy?"));
        assert!(text.contains("<code>internal</code>"));
        assert!(text.contains("TUI"));
        assert!(!text.contains("frm_1"));
        assert_known_html(&text);

        let mixed = blocked_alert(&form(), "work", &Blocked::MixedExternal);
        assert!(mixed.contains("external step"), "{mixed}");
        assert_known_html(&mixed);

        let orphan = blocked_alert(&form(), "work", &Blocked::NoSession);
        assert!(
            orphan.contains("not attached to an active session"),
            "{orphan}"
        );
        assert_known_html(&orphan);
    }

    #[test]
    fn a_queued_notice_names_the_form_and_stays_plain() {
        let text = queued_notice(&form(), "deploy work");
        assert!(text.contains("Deploy?"));
        assert!(text.contains("deploy work"));
        assert!(!text.contains("frm_1"));
    }

    #[test]
    fn status_counts_plans_sessions_permissions_and_questions() {
        let session = SessionInfo {
            id: "ses_abc".to_string(),
            title: Some("work".to_string()),
            ..SessionInfo::default()
        };
        let text = status(&[plan()], &[session], 2, 3, None);
        assert!(text.contains("plans               1"));
        assert!(text.contains("NEEDS DECISION"));
        assert!(text.contains("active sessions     1"));
        assert!(text.contains("ses_abc"));
        assert!(text.contains("pending permissions 2"));
        assert!(text.contains("pending questions   3"));
        assert!(!text.contains("active question"), "{text}");
    }

    #[test]
    fn status_shows_the_active_question() {
        let progress = Progress {
            title: "Deploy?".to_string(),
            number: 2,
            total: 4,
        };
        let text = status(&[], &[], 0, 1, Some(&progress));
        assert!(text.contains("pending questions   1"), "{text}");
        assert!(text.contains("active question     Deploy?  2/4"), "{text}");
    }

    #[test]
    fn digest_lists_only_plans_that_need_a_decision() {
        let quiet = PlanHeader {
            project: "quiet".to_string(),
            status: "active".to_string(),
            needs_decision: false,
            updated: "2026-11-14".to_string(),
            path: "quiet/.agent/PLAN.md".into(),
        };
        let session = SessionInfo {
            id: "ses_abc".to_string(),
            title: Some("work".to_string()),
            agent: Some("build".to_string()),
            cost: Some(0.5),
            ..SessionInfo::default()
        };
        let text = digest(&[plan(), quiet], &[session], 2, 3);
        assert!(text.contains("plans               2"), "{text}");
        assert!(
            text.contains("nix-config  active  NEEDS DECISION"),
            "{text}"
        );
        assert!(!text.contains("quiet"), "{text}");
        assert!(text.contains("active sessions     1"), "{text}");
        assert!(text.contains("ses_abc  work  $0.5000"), "{text}");
        assert!(text.contains("pending permissions 2"), "{text}");
        assert!(text.contains("pending questions   3"), "{text}");
    }
}
