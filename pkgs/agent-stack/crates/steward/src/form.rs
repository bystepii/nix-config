//! The form wizard: one question at a time, answered with buttons.
//!
//! Everything here is pure so it can be tested without a bot. `main` owns the
//! Telegram side: it sends question one, edits that same message for every
//! later question, and posts the collected answers once the wizard is done.
//!
//! A wizard is created only for a form that Telegram can answer. Hidden
//! required fields are pre-filled from their defaults, and `when` conditions
//! are re-evaluated after every answer, so the question list follows the same
//! rules the server applies.

use std::collections::{BTreeSet, VecDeque};

use opencode_api::{FormField, FormInfo};
use serde_json::{Map, Value};
use teloxide::types::MessageId;

use crate::callback::WizardAction;

/// Why a form cannot be asked from Telegram.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Blocked {
    /// Without a session id there is no reply endpoint to call.
    NoSession,
    /// A hidden required field without a default can only be filled in the TUI.
    HiddenRequired(String),
    /// An external step mixed with other questions has no text or button answer.
    MixedExternal,
}

/// How one question is answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Yes / No.
    Bool,
    /// One button per `options` entry.
    Options,
    /// A default plus typed text.
    Default,
    /// Typed text only.
    Text,
    /// Toggle buttons plus Done.
    Multi,
    /// Acknowledge with `true`.
    External,
}

/// One button on a question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepButton {
    pub label: String,
    pub action: WizardAction,
}

/// A rendered question, ready for Telegram.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// Index into `form.fields`.
    pub field_index: usize,
    /// One-based position among the active fields.
    pub question: usize,
    /// Number of active fields right now.
    pub total: usize,
    pub mode: Mode,
    pub buttons: Vec<StepButton>,
}

/// What one button press did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// The answer was recorded and the wizard moved on.
    Answered,
    /// The selection changed; show the same question again.
    Toggled,
    /// The question now waits for typed text.
    Typing,
    /// The user cancelled; the caller must delete the form.
    Cancel,
    /// The press does not belong to the question on screen.
    Stale,
}

/// The one active form, asked one field at a time.
#[derive(Debug, Clone)]
pub struct Wizard {
    pub session_id: String,
    pub form: FormInfo,
    pub answers: Map<String, Value>,
    /// Indices into `form.fields` of the questions that apply right now.
    pub visible: Vec<usize>,
    /// Index into `visible`.
    pub cursor: usize,
    /// Current multiselect selection.
    pub selected: BTreeSet<String>,
    /// Field index waiting for typed text, if any.
    pub awaiting_text: Option<usize>,
    /// The message that shows the current question.
    pub message_id: MessageId,
    /// Keys the user skipped on purpose; they are not asked again.
    skipped: BTreeSet<String>,
}

impl Wizard {
    /// Start a wizard, or explain why the form has to stay in the TUI.
    pub fn new(form: &FormInfo) -> Result<Self, Blocked> {
        if form.session().is_empty() {
            return Err(Blocked::NoSession);
        }
        if let Some(field) = tui_only_field(form) {
            return Err(Blocked::HiddenRequired(field.key.clone()));
        }
        let visible: Vec<&FormField> = form.visible_fields().collect();
        if visible.iter().any(|field| field.is_external()) && visible.len() > 1 {
            return Err(Blocked::MixedExternal);
        }
        let mut wizard = Self {
            session_id: form.session().to_string(),
            form: form.clone(),
            answers: Map::new(),
            visible: Vec::new(),
            cursor: 0,
            selected: BTreeSet::new(),
            awaiting_text: None,
            message_id: MessageId(0),
            skipped: BTreeSet::new(),
        };
        wizard.prefill();
        wizard.refresh();
        Ok(wizard)
    }

    /// Fill hidden required fields from their defaults, in form order so
    /// `when` conditions see the fields before them.
    fn prefill(&mut self) {
        for field in &self.form.fields {
            if !field.hidden || !field.required {
                continue;
            }
            if let Some(default) = default_value(field) {
                if applies(field, &self.answers) {
                    self.answers.insert(field.key.clone(), default.clone());
                }
            }
        }
    }

    /// Recompute the active fields and point the cursor at the next question.
    ///
    /// When every active field is answered or skipped the cursor stays on the
    /// last question, so a rejected submit can show it again with the error.
    /// Visibility is evaluated against the same map that will be sent, so a
    /// `when` clause cannot disagree with the server.
    fn refresh(&mut self) {
        let answers = self.effective_answers();
        self.visible = self
            .form
            .fields
            .iter()
            .enumerate()
            .filter(|(_, field)| !field.hidden)
            .filter(|(_, field)| applies(field, &answers))
            .map(|(index, _)| index)
            .collect();
        let next = self.visible.iter().position(|&index| !self.settled(index));
        self.cursor = next.unwrap_or_else(|| self.visible.len().saturating_sub(1));

        self.awaiting_text = None;
        let Some(&index) = self.visible.get(self.cursor) else {
            self.selected.clear();
            return;
        };
        if accepts_text(&self.form.fields[index]) {
            self.awaiting_text = Some(index);
        }
        self.selected = self.selection_for(index);
    }

    fn settled(&self, index: usize) -> bool {
        let key = &self.form.fields[index].key;
        self.answers.contains_key(key) || self.skipped.contains(key)
    }

    /// The multiselect selection for a field: its recorded answer first, then
    /// its default.
    fn selection_for(&self, index: usize) -> BTreeSet<String> {
        let field = &self.form.fields[index];
        if field.kind() != "multiselect" {
            return BTreeSet::new();
        }
        let items = match self.answers.get(&field.key) {
            Some(Value::Array(items)) => Some(items),
            Some(_) => None,
            None => match default_value(field) {
                Some(Value::Array(items)) => Some(items),
                _ => None,
            },
        };
        items
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The question on screen, if any.
    pub fn step(&self) -> Option<Step> {
        let field_index = *self.visible.get(self.cursor)?;
        let field = &self.form.fields[field_index];
        let mode = mode(field);
        let mut buttons = Vec::new();
        match mode {
            Mode::Bool => {
                buttons.push(button("Yes", WizardAction::Option(0)));
                buttons.push(button("No", WizardAction::Option(1)));
            }
            Mode::Options => {
                for (index, option) in field.options.iter().enumerate() {
                    buttons.push(button(option.label(), WizardAction::Option(index)));
                }
                // Options win over the default arm, so the default needs its
                // own button or it could never be used.
                if default_value(field).is_some() {
                    buttons.push(button("Use default", WizardAction::Default));
                }
                if field.custom {
                    buttons.push(button("Custom…", WizardAction::Custom));
                }
            }
            Mode::Default => {
                buttons.push(button("Use default", WizardAction::Default));
                buttons.push(button("Custom…", WizardAction::Custom));
            }
            Mode::Text => {}
            Mode::Multi => {
                for (index, option) in field.options.iter().enumerate() {
                    let label = if self.selected.contains(&option.value) {
                        format!("✓ {}", option.label())
                    } else {
                        option.label().to_string()
                    };
                    buttons.push(button(&label, WizardAction::Toggle(index)));
                }
                if field.custom {
                    buttons.push(button("Custom…", WizardAction::Custom));
                }
                buttons.push(button("Done", WizardAction::Done));
            }
            Mode::External => buttons.push(button("Acknowledge", WizardAction::Acknowledge)),
        }
        if !field.required {
            buttons.push(button("Skip", WizardAction::Skip));
        }
        buttons.push(button("Cancel", WizardAction::Cancel));
        Some(Step {
            field_index,
            question: self.cursor + 1,
            total: self.visible.len(),
            mode,
            buttons,
        })
    }

    /// Apply one button press. Only the question on screen can be answered.
    pub fn press(&mut self, field_index: usize, action: WizardAction) -> Press {
        if action == WizardAction::Cancel {
            return Press::Cancel;
        }
        // A form with no visible question has no message to point at, so its
        // only button is Retry. A forged Retry on an open question is stale.
        if action == WizardAction::Retry {
            return if self.complete() {
                Press::Answered
            } else {
                Press::Stale
            };
        }
        if self.visible.get(self.cursor).copied() != Some(field_index) {
            return Press::Stale;
        }
        let field = self.form.fields[field_index].clone();
        let mode = mode(&field);
        match action {
            WizardAction::Cancel => Press::Cancel,
            WizardAction::Retry => Press::Stale,
            WizardAction::Skip if !field.required => {
                self.skipped.insert(field.key.clone());
                self.refresh();
                Press::Answered
            }
            WizardAction::Custom => {
                let allowed = match mode {
                    Mode::Default => true,
                    Mode::Options | Mode::Multi => field.custom,
                    _ => false,
                };
                if !allowed {
                    return Press::Stale;
                }
                self.awaiting_text = Some(field_index);
                Press::Typing
            }
            WizardAction::Default => match default_value(&field).cloned() {
                Some(value) => self.record(field_index, value),
                None => Press::Stale,
            },
            WizardAction::Option(index) => {
                let value = match mode {
                    Mode::Bool => match index {
                        0 => Value::Bool(true),
                        1 => Value::Bool(false),
                        _ => return Press::Stale,
                    },
                    Mode::Options => match field.options.get(index) {
                        Some(option) => Value::String(option.value.clone()),
                        None => return Press::Stale,
                    },
                    _ => return Press::Stale,
                };
                self.record(field_index, value)
            }
            WizardAction::Toggle(index) => {
                if mode != Mode::Multi {
                    return Press::Stale;
                }
                let Some(option) = field.options.get(index) else {
                    return Press::Stale;
                };
                if !self.selected.remove(&option.value) {
                    self.selected.insert(option.value.clone());
                }
                Press::Toggled
            }
            WizardAction::Done => {
                if mode != Mode::Multi {
                    return Press::Stale;
                }
                let values = self.selected.iter().cloned().map(Value::String).collect();
                self.record(field_index, Value::Array(values))
            }
            WizardAction::Acknowledge => {
                if mode != Mode::External {
                    return Press::Stale;
                }
                self.record(field_index, Value::Bool(true))
            }
            WizardAction::Skip => Press::Stale,
        }
    }

    /// Record one field's answer and move to the next question.
    fn record(&mut self, field_index: usize, value: Value) -> Press {
        let key = self.form.fields[field_index].key.clone();
        self.answers.insert(key, value);
        self.refresh();
        Press::Answered
    }

    /// Feed typed text to the field waiting for it.
    ///
    /// The error keeps `awaiting_text` alive so the same question can be shown
    /// again with the reason.
    pub fn text(&mut self, text: &str) -> Result<Press, String> {
        let Some(field_index) = self.awaiting_text else {
            return Err("this question takes a button, not text".to_string());
        };
        if self.visible.get(self.cursor).copied() != Some(field_index) {
            self.awaiting_text = None;
            return Err("that answer is for a question that is no longer open".to_string());
        }
        let field = self.form.fields[field_index].clone();
        let mut value = coerce(&field, text.trim())?;
        if field.kind() == "multiselect" {
            // Typed values are added to the toggles instead of replacing them,
            // so a Custom answer cannot silently drop the selection.
            let mut merged = self.selected.clone();
            if let Value::Array(items) = value {
                merged.extend(
                    items
                        .into_iter()
                        .filter_map(|item| item.as_str().map(str::to_string)),
                );
            }
            value = Value::Array(merged.into_iter().map(Value::String).collect());
        }
        Ok(self.record(field_index, value))
    }

    /// Whether every active field is answered or skipped.
    pub fn complete(&self) -> bool {
        self.visible.iter().all(|&index| self.settled(index))
    }

    /// The `answer` object for `POST .../reply`.
    ///
    /// Fields are walked in form order: hidden required defaults are added
    /// again with the final answers in hand, inactive fields are dropped, and
    /// skipped optional fields stay absent.
    pub fn answer(&self) -> Value {
        Value::Object(self.effective_answers())
    }

    /// The map the wizard would send right now, with only the fields that
    /// apply and the hidden required defaults the server expects.
    fn effective_answers(&self) -> Map<String, Value> {
        let mut answers = Map::new();
        for field in &self.form.fields {
            if field.hidden {
                if field.required {
                    if let Some(default) = default_value(field) {
                        if applies(field, &answers) {
                            answers.insert(field.key.clone(), default.clone());
                        }
                    }
                }
                continue;
            }
            if !applies(field, &answers) {
                continue;
            }
            if let Some(value) = self.answers.get(&field.key) {
                answers.insert(field.key.clone(), value.clone());
            }
        }
        answers
    }

    /// Progress for `/status`.
    pub fn progress(&self) -> Progress {
        let total = self.visible.len();
        let number = if total == 0 {
            0
        } else {
            self.cursor.min(total - 1) + 1
        };
        Progress {
            title: self.form.title().to_string(),
            number,
            total,
        }
    }
}

/// Progress of the active wizard, for `/status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub title: String,
    pub number: usize,
    pub total: usize,
}

fn button(label: &str, action: WizardAction) -> StepButton {
    StepButton {
        label: label.to_string(),
        action,
    }
}

/// How a field is answered. Pure, so the rendering and the wizard agree.
pub fn mode(field: &FormField) -> Mode {
    match field.kind() {
        "boolean" => Mode::Bool,
        "external" => Mode::External,
        "multiselect" if !field.options.is_empty() => Mode::Multi,
        "string" if !field.options.is_empty() => Mode::Options,
        "string" | "number" | "integer" if default_value(field).is_some() => Mode::Default,
        _ => Mode::Text,
    }
}

/// A field's default, with `null` treated as no default at all.
pub fn default_value(field: &FormField) -> Option<&Value> {
    field.default.as_ref().filter(|value| !value.is_null())
}

/// Whether the field takes typed text as soon as it is shown.
///
/// A field with options only takes text after "Custom…", and a boolean never
/// does.
fn accepts_text(field: &FormField) -> bool {
    matches!(mode(field), Mode::Text | Mode::Default)
}

/// A field only the TUI can fill: hidden, required, and without a default.
///
/// The server rejects such an answer with `400 Missing required form field`
/// when it is omitted, and the bridge has nothing to put in its place. The
/// whole form is TUI-only then, even if a `when` clause might deactivate the
/// field: the bridge cannot know the server's verdict in advance.
pub fn tui_only_field(form: &FormInfo) -> Option<&FormField> {
    form.fields.iter().find(|field| is_tui_only(field))
}

fn is_tui_only(field: &FormField) -> bool {
    field.hidden && field.required && default_value(field).is_none()
}

/// Whether a conditional field applies to the answers collected so far.
fn applies(field: &FormField, answers: &Map<String, Value>) -> bool {
    field
        .when
        .iter()
        .all(|condition| condition.matches(answers.get(&condition.key)))
}

fn coerce(field: &FormField, raw: &str) -> Result<Value, String> {
    if field.is_external() {
        return Err(format!(
            "`{}` is external and must be acknowledged, not answered",
            field.key
        ));
    }
    if raw.is_empty() {
        return Err(format!("`{}` needs a value", field.key));
    }
    match field.kind() {
        "boolean" => parse_bool(raw)
            .map(Value::Bool)
            .ok_or_else(|| format!("`{}` expects yes or no", field.key)),
        "integer" => raw
            .parse::<i64>()
            .map(Value::from)
            .map_err(|_| format!("`{}` expects an integer", field.key)),
        "number" => raw
            .parse::<f64>()
            .ok()
            .and_then(serde_json::Number::from_f64)
            .map(Value::Number)
            .ok_or_else(|| format!("`{}` expects a number", field.key)),
        "multiselect" => {
            let items: Result<Vec<String>, String> = raw
                .split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(|item| option_value(field, item))
                .collect();
            let items = items?;
            if items.is_empty() {
                return Err(format!("`{}` expects a comma-separated list", field.key));
            }
            Ok(Value::Array(items.into_iter().map(Value::String).collect()))
        }
        _ => Ok(Value::String(option_value(field, raw)?)),
    }
}

/// Match an option by value or label, returning the value the server expects.
///
/// A `custom` field accepts anything else as-is.
fn option_value(field: &FormField, raw: &str) -> Result<String, String> {
    if field.options.is_empty() {
        return Ok(raw.to_string());
    }
    if let Some(option) = field.options.iter().find(|option| {
        option.value.eq_ignore_ascii_case(raw) || option.label().eq_ignore_ascii_case(raw)
    }) {
        return Ok(option.value.clone());
    }
    if field.custom {
        return Ok(raw.to_string());
    }
    Err(format!("`{raw}` is not an option for `{}`", field.key))
}

fn parse_bool(raw: &str) -> Option<bool> {
    match raw.to_ascii_lowercase().as_str() {
        "y" | "yes" | "true" | "1" | "on" => Some(true),
        "n" | "no" | "false" | "0" | "off" => Some(false),
        _ => None,
    }
}

/// The one active wizard and the forms waiting behind it.
#[derive(Debug, Default)]
pub struct Wizards {
    active: Option<Wizard>,
    queue: VecDeque<Wizard>,
}

/// What happened to a form that arrived while another one was active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// It became the active wizard and must be sent.
    Active,
    /// It waits behind the active wizard; only a notice is due.
    Queued,
    /// It is already active or queued.
    Duplicate,
}

impl Wizards {
    pub fn active(&self) -> Option<&Wizard> {
        self.active.as_ref()
    }

    pub fn active_mut(&mut self) -> Option<&mut Wizard> {
        self.active.as_mut()
    }

    /// How many forms wait behind the active one. Used by the queue tests;
    /// `/status` reports the pending count from the server instead.
    #[cfg(test)]
    pub fn queued(&self) -> usize {
        self.queue.len()
    }

    /// Whether this form is already active or queued.
    pub fn contains(&self, session_id: &str, form_id: &str) -> bool {
        self.active
            .as_ref()
            .is_some_and(|wizard| wizard.session_id == session_id && wizard.form.id == form_id)
            || self
                .queue
                .iter()
                .any(|wizard| wizard.session_id == session_id && wizard.form.id == form_id)
    }

    /// Add a form: start it, queue it, or report a duplicate.
    pub fn push(&mut self, wizard: Wizard) -> Admission {
        if self.contains(&wizard.session_id, &wizard.form.id) {
            return Admission::Duplicate;
        }
        if self.active.is_none() {
            self.active = Some(wizard);
            Admission::Active
        } else {
            self.queue.push_back(wizard);
            Admission::Queued
        }
    }

    /// Clear the active wizard and promote the next one.
    ///
    /// Returns `true` when there is a new active wizard to send.
    pub fn finish(&mut self) -> bool {
        self.active = self.queue.pop_front();
        self.active.is_some()
    }

    /// Remove the active wizard without promoting the next one.
    ///
    /// Used when its first question cannot be sent: the form is re-armed in the
    /// watcher and re-admitted on a later cycle. The abandoned wizard was
    /// already popped from the queue, so nothing can be promoted twice.
    pub fn abandon(&mut self) -> Option<Wizard> {
        self.active.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opencode_api::{FormCondition, FormOption};

    fn field(key: &str, kind: &str) -> FormField {
        FormField {
            key: key.to_string(),
            field_type: kind.to_string(),
            title: Some(key.to_string()),
            ..FormField::default()
        }
    }

    fn field_with_options(key: &str, kind: &str, values: &[&str]) -> FormField {
        FormField {
            options: values
                .iter()
                .map(|value| FormOption {
                    value: (*value).to_string(),
                    label: (*value).to_string(),
                    ..FormOption::default()
                })
                .collect(),
            ..field(key, kind)
        }
    }

    fn external_entry(key: &str) -> FormField {
        FormField {
            url: Some("https://example.test/connect".to_string()),
            ..field(key, "external")
        }
    }

    fn requires(_key: &str, field: FormField) -> FormField {
        FormField {
            required: true,
            ..field
        }
    }

    fn form(fields: Vec<FormField>) -> FormInfo {
        FormInfo {
            id: "frm_1".to_string(),
            session_id: Some("ses_1".to_string()),
            title: Some("Question".to_string()),
            fields,
            ..FormInfo::default()
        }
    }

    fn wizard(fields: Vec<FormField>) -> Wizard {
        Wizard::new(&form(fields)).expect("wizard")
    }

    fn labels(step: &Step) -> Vec<&str> {
        step.buttons
            .iter()
            .map(|button| button.label.as_str())
            .collect()
    }

    #[test]
    fn a_boolean_question_offers_yes_and_no() {
        let mut wizard = wizard(vec![requires("confirm", field("confirm", "boolean"))]);
        let step = wizard.step().expect("step");
        assert_eq!(step.question, 1);
        assert_eq!(step.total, 1);
        assert_eq!(labels(&step), vec!["Yes", "No", "Cancel"]);
        assert_eq!(step.mode, Mode::Bool);
        assert!(wizard.awaiting_text.is_none());

        assert_eq!(
            wizard.press(step.field_index, WizardAction::Option(0)),
            Press::Answered
        );
        assert!(wizard.complete());
        assert_eq!(wizard.answer(), serde_json::json!({"confirm": true}));
    }

    #[test]
    fn a_string_field_with_options_offers_one_button_per_option() {
        let mut wizard = wizard(vec![requires(
            "target",
            field_with_options("target", "string", &["staging", "prod"]),
        )]);
        let step = wizard.step().expect("step");
        assert_eq!(step.mode, Mode::Options);
        assert_eq!(labels(&step), vec!["staging", "prod", "Cancel"]);

        assert_eq!(
            wizard.press(step.field_index, WizardAction::Option(1)),
            Press::Answered
        );
        assert_eq!(wizard.answer(), serde_json::json!({"target": "prod"}));
    }

    #[test]
    fn a_custom_string_field_adds_a_custom_button() {
        let mut wizard = wizard(vec![FormField {
            custom: true,
            ..field_with_options("target", "string", &["staging", "prod"])
        }]);
        let step = wizard.step().expect("step");
        assert_eq!(
            labels(&step),
            vec!["staging", "prod", "Custom…", "Skip", "Cancel"]
        );
        assert!(wizard.awaiting_text.is_none(), "options come first");

        assert_eq!(
            wizard.press(step.field_index, WizardAction::Custom),
            Press::Typing
        );
        assert_eq!(wizard.awaiting_text, Some(step.field_index));
        wizard.text("canary").expect("custom value");
        assert_eq!(wizard.answer(), serde_json::json!({"target": "canary"}));
    }

    #[test]
    fn a_string_default_offers_the_default_and_custom_text() {
        let mut wizard = wizard(vec![FormField {
            default: Some(serde_json::json!("staging")),
            ..field("target", "string")
        }]);
        let step = wizard.step().expect("step");
        assert_eq!(step.mode, Mode::Default);
        assert_eq!(
            labels(&step),
            vec!["Use default", "Custom…", "Skip", "Cancel"]
        );
        assert_eq!(
            wizard.awaiting_text,
            Some(step.field_index),
            "a default step also takes typed text"
        );

        assert_eq!(
            wizard.press(step.field_index, WizardAction::Default),
            Press::Answered
        );
        assert_eq!(wizard.answer(), serde_json::json!({"target": "staging"}));
    }

    #[test]
    fn a_default_can_be_replaced_with_typed_text() {
        let mut wizard = wizard(vec![requires(
            "count",
            FormField {
                default: Some(serde_json::json!(3)),
                ..field("count", "integer")
            },
        )]);
        let step = wizard.step().expect("step");
        assert_eq!(step.mode, Mode::Default);
        assert_eq!(labels(&step), vec!["Use default", "Custom…", "Cancel"]);
        assert_eq!(wizard.awaiting_text, Some(step.field_index));

        wizard.text("42").expect("integer");
        assert_eq!(wizard.answer(), serde_json::json!({"count": 42}));
    }

    #[test]
    fn free_text_asks_for_the_value_and_awaits_it() {
        let mut wizard = wizard(vec![requires("note", field("note", "string"))]);
        let step = wizard.step().expect("step");
        assert_eq!(step.mode, Mode::Text);
        assert_eq!(labels(&step), vec!["Cancel"]);
        assert_eq!(wizard.awaiting_text, Some(step.field_index));
        assert_eq!(
            wizard.text("  hello world  ").expect("text"),
            Press::Answered
        );
        assert_eq!(wizard.answer(), serde_json::json!({"note": "hello world"}));
    }

    #[test]
    fn a_multiselect_toggles_selected_options_and_submits_on_done() {
        let mut wizard = wizard(vec![requires(
            "tags",
            field_with_options("tags", "multiselect", &["a", "b"]),
        )]);
        let step = wizard.step().expect("step");
        assert_eq!(step.mode, Mode::Multi);
        assert_eq!(labels(&step), vec!["a", "b", "Done", "Cancel"]);
        assert!(wizard.awaiting_text.is_none());

        assert_eq!(
            wizard.press(step.field_index, WizardAction::Toggle(0)),
            Press::Toggled
        );
        assert_eq!(
            labels(&wizard.step().expect("step")),
            vec!["✓ a", "b", "Done", "Cancel"]
        );
        assert_eq!(
            wizard.press(step.field_index, WizardAction::Toggle(1)),
            Press::Toggled
        );
        assert_eq!(
            wizard.press(step.field_index, WizardAction::Done),
            Press::Answered
        );
        assert_eq!(wizard.answer(), serde_json::json!({"tags": ["a", "b"]}));
    }

    #[test]
    fn a_multiselect_default_is_preselected() {
        let mut wizard = wizard(vec![FormField {
            default: Some(serde_json::json!(["b"])),
            ..field_with_options("tags", "multiselect", &["a", "b"])
        }]);
        let step = wizard.step().expect("step");
        assert_eq!(labels(&step), vec!["a", "✓ b", "Done", "Skip", "Cancel"]);
        assert_eq!(
            wizard.press(step.field_index, WizardAction::Done),
            Press::Answered
        );
        assert_eq!(wizard.answer(), serde_json::json!({"tags": ["b"]}));
    }

    #[test]
    fn done_with_nothing_selected_sends_an_empty_list() {
        let mut wizard = wizard(vec![requires(
            "tags",
            field_with_options("tags", "multiselect", &["a"]),
        )]);
        let step = wizard.step().expect("step");
        assert_eq!(
            wizard.press(step.field_index, WizardAction::Done),
            Press::Answered
        );
        assert_eq!(wizard.answer(), serde_json::json!({"tags": []}));
    }

    #[test]
    fn an_external_step_is_acknowledged_with_true() {
        let mut wizard = wizard(vec![requires("ack", external_entry("ack"))]);
        let step = wizard.step().expect("step");
        assert_eq!(step.mode, Mode::External);
        assert_eq!(labels(&step), vec!["Acknowledge", "Cancel"]);
        assert_eq!(
            wizard.press(step.field_index, WizardAction::Acknowledge),
            Press::Answered
        );
        assert_eq!(wizard.answer(), serde_json::json!({"ack": true}));
    }

    #[test]
    fn a_form_that_mixes_an_external_step_with_others_stays_in_the_tui() {
        let blocked = Wizard::new(&form(vec![external_entry("ack"), field("note", "string")]))
            .expect_err("mixed external");
        assert_eq!(blocked, Blocked::MixedExternal);
    }

    #[test]
    fn every_optional_step_offers_skip_and_every_step_offers_cancel() {
        for fields in [
            vec![field("note", "string")],
            vec![field_with_options("target", "string", &["a"])],
            vec![field("confirm", "boolean")],
            vec![external_entry("ack")],
        ] {
            let mut wizard = Wizard::new(&form(fields)).expect("wizard");
            let step = wizard.step().expect("step");
            assert!(labels(&step).contains(&"Skip"), "{:?}", labels(&step));
            assert_eq!(labels(&step).last(), Some(&"Cancel"));
            assert_eq!(
                wizard.press(step.field_index, WizardAction::Cancel),
                Press::Cancel
            );
        }

        let required = wizard(vec![requires("note", field("note", "string"))]);
        let step = required.step().expect("step");
        assert!(!labels(&step).contains(&"Skip"));
    }

    #[test]
    fn custom_is_only_offered_where_the_field_allows_it() {
        let cases = [
            (field("confirm", "boolean"), false),
            (field_with_options("target", "string", &["a"]), false),
            (field("note", "string"), false),
            (external_entry("ack"), false),
            (
                FormField {
                    custom: true,
                    ..field_with_options("target", "string", &["a"])
                },
                true,
            ),
            (
                FormField {
                    custom: true,
                    ..field_with_options("tags", "multiselect", &["a"])
                },
                true,
            ),
            (
                FormField {
                    default: Some(serde_json::json!("x")),
                    ..field("target", "string")
                },
                true,
            ),
        ];
        for (field, allowed) in cases {
            let mut wizard = wizard(vec![field]);
            let step = wizard.step().expect("step");
            let offers = labels(&step).contains(&"Custom…");
            assert_eq!(offers, allowed, "labels: {:?}", labels(&step));
            let press = wizard.press(step.field_index, WizardAction::Custom);
            assert_eq!(
                press == Press::Typing,
                allowed,
                "a forged custom press must be stale: {:?}",
                labels(&step)
            );
        }
    }

    #[test]
    fn cancel_works_even_when_there_is_no_question() {
        let mut wizard = wizard(vec![FormField {
            hidden: true,
            required: true,
            default: Some(serde_json::json!(true)),
            ..field("internal", "boolean")
        }]);
        assert!(wizard.step().is_none());
        assert_eq!(
            wizard.press(0, WizardAction::Cancel),
            Press::Cancel,
            "the cancel button must still work"
        );
    }

    #[test]
    fn skipping_an_optional_field_does_not_ask_it_again() {
        let mut wizard = wizard(vec![field("note", "string"), field("count", "integer")]);
        let step = wizard.step().expect("step");
        assert_eq!(
            wizard.press(step.field_index, WizardAction::Skip),
            Press::Answered
        );
        let step = wizard.step().expect("step");
        assert_eq!(wizard.visible.len(), 2);
        assert_eq!(step.field_index, 1, "the skipped field is not repeated");
        assert_eq!(step.question, 2);
        assert_eq!(
            wizard.press(step.field_index, WizardAction::Skip),
            Press::Answered
        );
        assert!(wizard.complete());
        assert_eq!(wizard.answer(), serde_json::json!({}));
    }

    #[test]
    fn stale_presses_do_not_change_the_answer() {
        let mut wizard = wizard(vec![field("confirm", "boolean"), field("note", "string")]);
        let step = wizard.step().expect("step");
        assert_eq!(wizard.press(1, WizardAction::Option(0)), Press::Stale);
        assert_eq!(
            wizard.press(step.field_index, WizardAction::Done),
            Press::Stale
        );
        assert_eq!(
            wizard.press(step.field_index, WizardAction::Toggle(0)),
            Press::Stale
        );
        assert_eq!(
            wizard.press(step.field_index, WizardAction::Acknowledge),
            Press::Stale
        );
        assert_eq!(
            wizard.press(step.field_index, WizardAction::Default),
            Press::Stale
        );
        assert_eq!(
            wizard.press(step.field_index, WizardAction::Option(2)),
            Press::Stale
        );
        assert!(wizard.answers.is_empty());
    }

    #[test]
    fn hidden_required_defaults_are_prefilled_and_sent() {
        let mut wizard = wizard(vec![
            FormField {
                hidden: true,
                required: true,
                default: Some(serde_json::json!(false)),
                ..field("internal", "boolean")
            },
            requires("note", field("note", "string")),
        ]);
        assert!(
            wizard.answers.contains_key("internal"),
            "the default is pre-filled, `false` included"
        );
        let step = wizard.step().expect("step");
        assert_eq!(step.total, 1, "the hidden field is not a question");
        wizard.text("hello").expect("answer");
        assert_eq!(
            wizard.answer(),
            serde_json::json!({"internal": false, "note": "hello"})
        );
    }

    #[test]
    fn a_hidden_required_field_without_a_default_is_tui_only() {
        let blocked = Wizard::new(&form(vec![
            FormField {
                hidden: true,
                required: true,
                ..field("internal", "string")
            },
            requires("note", field("note", "string")),
        ]))
        .expect_err("tui only");
        assert_eq!(blocked, Blocked::HiddenRequired("internal".to_string()));
    }

    #[test]
    fn a_form_without_a_session_is_not_started() {
        let mut info = form(vec![field("note", "string")]);
        info.session_id = None;
        assert_eq!(
            Wizard::new(&info).expect_err("no session"),
            Blocked::NoSession
        );
    }

    #[test]
    fn a_hidden_optional_field_is_skipped_and_not_sent() {
        let mut wizard = wizard(vec![
            FormField {
                hidden: true,
                default: Some(serde_json::json!("ignored")),
                ..field("internal", "string")
            },
            requires("note", field("note", "string")),
        ]);
        assert_eq!(wizard.step().expect("step").total, 1);
        wizard.text("hello").expect("answer");
        assert_eq!(wizard.answer(), serde_json::json!({"note": "hello"}));
    }

    #[test]
    fn a_form_with_only_hidden_defaults_submits_itself() {
        let wizard = wizard(vec![FormField {
            hidden: true,
            required: true,
            default: Some(serde_json::json!("fixed")),
            ..field("internal", "string")
        }]);
        assert!(wizard.visible.is_empty());
        assert!(wizard.step().is_none());
        assert!(wizard.complete());
        assert_eq!(wizard.answer(), serde_json::json!({"internal": "fixed"}));
    }

    #[test]
    fn an_empty_form_is_complete_with_an_empty_answer() {
        let wizard = wizard(Vec::new());
        assert!(wizard.complete());
        assert_eq!(wizard.answer(), serde_json::json!({}));
    }

    #[test]
    fn visible_fields_follow_when_conditions_and_keep_form_order() {
        let mut wizard = wizard(vec![
            requires(
                "mode",
                field_with_options("mode", "string", &["safe", "custom"]),
            ),
            FormField {
                when: vec![FormCondition {
                    key: "mode".to_string(),
                    op: "eq".to_string(),
                    value: serde_json::json!("custom"),
                }],
                ..field("detail", "string")
            },
            FormField {
                hidden: true,
                ..field("internal", "string")
            },
            field("note", "string"),
        ]);
        assert_eq!(wizard.visible, vec![0, 3], "detail waits for its condition");
        let step = wizard.step().expect("step");
        assert_eq!(step.total, 2);
        assert_eq!(
            wizard.press(step.field_index, WizardAction::Option(1)),
            Press::Answered
        );
        assert_eq!(wizard.visible, vec![0, 1, 3]);
        let step = wizard.step().expect("step");
        assert_eq!(step.question, 2);
        assert_eq!(step.total, 3);
        assert_eq!(step.field_index, 1);
        assert_eq!(step.mode, Mode::Text);
    }

    #[test]
    fn answers_for_inactive_fields_are_dropped_at_submit() {
        let mut wizard = wizard(vec![
            requires(
                "mode",
                field_with_options("mode", "string", &["safe", "custom"]),
            ),
            FormField {
                when: vec![FormCondition {
                    key: "mode".to_string(),
                    op: "eq".to_string(),
                    value: serde_json::json!("custom"),
                }],
                ..field("detail", "string")
            },
        ]);
        assert_eq!(wizard.press(0, WizardAction::Option(0)), Press::Answered);
        assert!(wizard.complete());
        assert_eq!(wizard.answer(), serde_json::json!({"mode": "safe"}));
    }

    #[test]
    fn a_conditional_field_appears_and_then_requires_an_answer() {
        let mut wizard = wizard(vec![
            requires(
                "mode",
                field_with_options("mode", "string", &["safe", "custom"]),
            ),
            requires(
                "detail",
                FormField {
                    when: vec![FormCondition {
                        key: "mode".to_string(),
                        op: "eq".to_string(),
                        value: serde_json::json!("custom"),
                    }],
                    ..field("detail", "string")
                },
            ),
        ]);
        assert_eq!(wizard.step().expect("step").total, 1);
        assert_eq!(wizard.press(0, WizardAction::Option(1)), Press::Answered);
        assert!(!wizard.complete());
        let step = wizard.step().expect("step");
        assert_eq!(step.field_index, 1);
        assert_eq!(step.total, 2);
        wizard.text("why").expect("detail");
        assert_eq!(
            wizard.answer(),
            serde_json::json!({"mode": "custom", "detail": "why"})
        );
    }

    #[test]
    fn text_is_coerced_to_the_field_type() {
        assert_eq!(
            coerce(&field("s", "string"), "x").expect("string"),
            serde_json::json!("x")
        );
        assert_eq!(
            coerce(&field("i", "integer"), "42").expect("integer"),
            serde_json::json!(42)
        );
        assert_eq!(
            coerce(&field("n", "number"), "0.5").expect("number"),
            serde_json::json!(0.5)
        );
        assert_eq!(
            coerce(&field("b", "boolean"), "yes").expect("bool"),
            serde_json::json!(true)
        );
        assert_eq!(
            coerce(&field("b", "boolean"), "No").expect("bool"),
            serde_json::json!(false)
        );
        let tags = field_with_options("tags", "multiselect", &["a", "b"]);
        assert_eq!(
            coerce(&tags, "a, b").expect("multiselect"),
            serde_json::json!(["a", "b"])
        );
        assert!(coerce(&tags, "a, z").is_err());
    }

    #[test]
    fn typed_values_match_options_by_value_or_label() {
        let mut target = field_with_options("target", "string", &["staging"]);
        target.options[0].label = "Staging".to_string();
        assert_eq!(
            coerce(&target, "STAGING").expect("label"),
            serde_json::json!("staging")
        );
        assert!(coerce(&target, "prod").is_err());

        let custom = FormField {
            custom: true,
            ..target
        };
        assert_eq!(
            coerce(&custom, "canary").expect("custom"),
            serde_json::json!("canary")
        );
    }

    #[test]
    fn text_errors_keep_the_question_open() {
        let mut wizard = wizard(vec![requires("count", field("count", "integer"))]);
        let step = wizard.step().expect("step");
        assert_eq!(wizard.awaiting_text, Some(step.field_index));
        let error = wizard.text("many").expect_err("integer");
        assert!(error.contains("integer"), "{error}");
        assert_eq!(wizard.awaiting_text, Some(step.field_index));
        assert!(wizard.answers.is_empty());
        wizard.text("7").expect("integer");
        assert_eq!(wizard.answer(), serde_json::json!({"count": 7}));
    }

    #[test]
    fn text_is_refused_before_a_field_asks_for_it() {
        let mut boolean_wizard = wizard(vec![requires("confirm", field("confirm", "boolean"))]);
        let error = boolean_wizard.text("yes").expect_err("no text slot");
        assert!(error.contains("button"), "{error}");
        assert!(boolean_wizard.answers.is_empty());

        let mut text_wizard = wizard(vec![requires("note", field("note", "string"))]);
        let step = text_wizard.step().expect("step");
        text_wizard.awaiting_text = None;
        let error = text_wizard.text("hello").expect_err("no text slot");
        assert!(error.contains("button"), "{error}");
        assert!(text_wizard.answers.is_empty());
        text_wizard.awaiting_text = Some(step.field_index);
        text_wizard.text("hello").expect("text");
    }

    #[test]
    fn a_custom_multiselect_takes_typed_values() {
        let mut wizard = wizard(vec![FormField {
            custom: true,
            ..field_with_options("tags", "multiselect", &["a", "b"])
        }]);
        let step = wizard.step().expect("step");
        assert_eq!(
            wizard.press(step.field_index, WizardAction::Custom),
            Press::Typing
        );
        wizard.text("a, z").expect("custom values");
        assert_eq!(wizard.answer(), serde_json::json!({"tags": ["a", "z"]}));
    }

    #[test]
    fn a_string_with_options_and_a_default_offers_the_default() {
        let mut wizard = wizard(vec![requires(
            "target",
            FormField {
                default: Some(serde_json::json!("staging")),
                ..field_with_options("target", "string", &["staging", "prod"])
            },
        )]);
        let step = wizard.step().expect("step");
        assert_eq!(step.mode, Mode::Options);
        assert_eq!(
            labels(&step),
            vec!["staging", "prod", "Use default", "Cancel"]
        );
        assert!(wizard.awaiting_text.is_none(), "options still come first");
        assert_eq!(
            wizard.press(step.field_index, WizardAction::Default),
            Press::Answered
        );
        assert_eq!(wizard.answer(), serde_json::json!({"target": "staging"}));
    }

    #[test]
    fn a_custom_multiselect_merges_typed_values_with_the_toggles() {
        let mut wizard = wizard(vec![FormField {
            custom: true,
            ..field_with_options("tags", "multiselect", &["a", "b", "c"])
        }]);
        let step = wizard.step().expect("step");
        assert_eq!(
            wizard.press(step.field_index, WizardAction::Toggle(1)),
            Press::Toggled,
            "b is toggled on"
        );
        assert_eq!(
            wizard.press(step.field_index, WizardAction::Custom),
            Press::Typing
        );
        wizard.text("a, custom").expect("typed values");
        assert_eq!(
            wizard.answer(),
            serde_json::json!({"tags": ["a", "b", "custom"]}),
            "the typed values are added, not substituted"
        );
    }

    #[test]
    fn a_completed_form_can_be_submitted_again_with_retry() {
        let mut hidden = wizard(vec![FormField {
            hidden: true,
            required: true,
            default: Some(serde_json::json!(true)),
            ..field("internal", "boolean")
        }]);
        assert!(hidden.step().is_none());
        assert!(hidden.complete());
        assert_eq!(hidden.press(0, WizardAction::Retry), Press::Answered);

        let mut open = wizard(vec![requires("note", field("note", "string"))]);
        assert!(!open.complete());
        assert_eq!(
            open.press(0, WizardAction::Retry),
            Press::Stale,
            "an open question has no retry button"
        );
    }

    #[test]
    fn progress_tracks_the_current_question() {
        let mut wizard = wizard(vec![field("confirm", "boolean"), field("note", "string")]);
        assert_eq!(
            wizard.progress(),
            Progress {
                title: "Question".to_string(),
                number: 1,
                total: 2,
            }
        );
        wizard.press(0, WizardAction::Option(0));
        assert_eq!(wizard.progress().number, 2);
        assert_eq!(wizard.progress().total, 2);

        let empty = Wizard::new(&form(vec![FormField {
            hidden: true,
            ..field("internal", "string")
        }]))
        .expect("wizard");
        assert_eq!(empty.progress().total, 0);
        assert_eq!(empty.progress().number, 0);
    }

    #[test]
    fn one_wizard_is_active_and_the_rest_wait() {
        let mut wizards = Wizards::default();
        assert_eq!(
            wizards.push(Wizard::new(&form(vec![field("note", "string")])).expect("wizard")),
            Admission::Active
        );
        assert!(wizards.active().is_some());

        let mut second = form(vec![field("confirm", "boolean")]);
        second.id = "frm_2".to_string();
        assert_eq!(
            wizards.push(Wizard::new(&second).expect("wizard")),
            Admission::Queued
        );
        assert_eq!(wizards.queued(), 1);
        assert!(wizards.contains("ses_1", "frm_2"));
        assert_eq!(
            wizards.push(Wizard::new(&second).expect("wizard")),
            Admission::Duplicate
        );
        assert_eq!(wizards.queued(), 1, "a duplicate is not queued twice");
    }

    #[test]
    fn finishing_advances_to_the_queued_form_and_then_empties() {
        let mut wizards = Wizards::default();
        wizards.push(Wizard::new(&form(vec![field("note", "string")])).expect("wizard"));
        let mut second = form(vec![field("confirm", "boolean")]);
        second.id = "frm_2".to_string();
        wizards.push(Wizard::new(&second).expect("wizard"));

        assert!(wizards.finish(), "the queued form becomes active");
        assert_eq!(wizards.active().expect("active").form.id, "frm_2");
        assert_eq!(wizards.queued(), 0);
        assert!(!wizards.finish(), "nothing left to start");
        assert!(wizards.active().is_none());
    }

    #[test]
    fn abandoning_the_active_wizard_keeps_the_queue_for_later() {
        let mut wizards = Wizards::default();
        wizards.push(Wizard::new(&form(vec![field("note", "string")])).expect("wizard"));
        let mut second = form(vec![field("confirm", "boolean")]);
        second.id = "frm_2".to_string();
        wizards.push(Wizard::new(&second).expect("wizard"));

        let dropped = wizards.abandon().expect("active");
        assert_eq!(dropped.form.id, "frm_1");
        assert!(wizards.active().is_none());
        assert_eq!(wizards.queued(), 1, "the queued form is not dropped");
        assert!(wizards.finish(), "it is still there to start");
        assert_eq!(wizards.active().expect("active").form.id, "frm_2");
    }

    #[test]
    fn a_skipped_field_stays_settled_after_later_answers() {
        let mut wizards = Wizards::default();
        let mut wizard = wizard(vec![field("note", "string"), field("confirm", "boolean")]);
        assert_eq!(wizard.press(0, WizardAction::Skip), Press::Answered);
        assert_eq!(wizard.step().expect("step").field_index, 1);
        assert_eq!(wizard.press(1, WizardAction::Option(0)), Press::Answered);
        assert!(wizard.complete());
        assert_eq!(wizard.answer(), serde_json::json!({"confirm": true}));
        wizards.push(wizard);
        assert_eq!(wizards.queued(), 0);
    }
}
