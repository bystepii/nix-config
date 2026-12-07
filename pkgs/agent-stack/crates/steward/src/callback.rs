//! Callback data for the inline approval and wizard buttons.
//!
//! Telegram caps `callback_data` at 64 bytes, so the ids behind a button are
//! reduced to a stable 64-bit token. The token is resolved through the
//! in-memory registry that the bot fills when it sends an alert. Permission
//! data uses a `p:` prefix and wizard data a `w:`, so the two parsers and the
//! two registry maps can never collide.

use std::collections::HashMap;

use opencode_api::Decision;

/// Longest field or option index a wizard callback carries.
///
/// Real forms are far smaller. The cap keeps every encoding well under
/// Telegram's 64-byte limit, even with a 16-hex token.
pub const MAX_INDEX: usize = 4095;

/// A permission request the bot can answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionRef {
    pub session_id: String,
    pub request_id: String,
}

/// The form behind a wizard callback token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WizardRef {
    pub session_id: String,
    pub form_id: String,
}

/// Both kinds of target, keyed by their token.
#[derive(Debug, Default)]
pub struct Registry {
    permissions: HashMap<String, PermissionRef>,
    wizards: HashMap<String, WizardRef>,
}

impl Registry {
    pub fn insert_permission(&mut self, token: String, target: PermissionRef) {
        self.permissions.insert(token, target);
    }

    pub fn permission(&self, token: &str) -> Option<&PermissionRef> {
        self.permissions.get(token)
    }

    pub fn insert_wizard(&mut self, token: String, target: WizardRef) {
        self.wizards.insert(token, target);
    }

    pub fn wizard(&self, token: &str) -> Option<&WizardRef> {
        self.wizards.get(token)
    }

    /// Forget a settled wizard, so an old keyboard says "expired" instead of
    /// reaching a form that no longer exists.
    pub fn forget_wizard(&mut self, token: &str) {
        self.wizards.remove(token);
    }
}

/// Stable short handle for a `(session, request)` pair.
pub fn token(session_id: &str, request_id: &str) -> String {
    format!("{:016x}", fnv1a(session_id, request_id))
}

fn fnv1a(session_id: &str, request_id: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in session_id
        .bytes()
        .chain(std::iter::once(0))
        .chain(request_id.bytes())
    {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallbackAction {
    pub token: String,
    pub decision: Decision,
}

/// Encode a decision for a permission token.
pub fn encode(decision: Decision, token: &str) -> String {
    format!("p:{token}:{}", decision.as_str())
}

/// Parse and validate callback data produced by [`encode`].
pub fn parse(data: &str) -> Option<CallbackAction> {
    let mut parts = data.split(':');
    if parts.next()? != "p" {
        return None;
    }
    let token = parts.next()?;
    let decision = decision_from_str(parts.next()?)?;
    if parts.next().is_some() || !valid_token(token) {
        return None;
    }
    Some(CallbackAction {
        token: token.to_string(),
        decision,
    })
}

/// One click inside a wizard question.
///
/// The field index in [`WizardCallback`] decides which question the click
/// belongs to, and [`WizardAction`] what the click means for that question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WizardAction {
    /// Pick a choice: a boolean (`0`=yes, `1`=no) or a string option.
    Option(usize),
    /// Flip one multiselect option.
    Toggle(usize),
    /// Accept the field's default.
    Default,
    /// Switch the question to typed text.
    Custom,
    /// Leave an optional field unanswered.
    Skip,
    /// Delete the form.
    Cancel,
    /// Submit the multiselect selection.
    Done,
    /// Acknowledge an external step with `true`.
    Acknowledge,
    /// Submit again after a failed submit that left no question on screen.
    Retry,
}

/// One decoded wizard button press.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WizardCallback {
    pub token: String,
    pub field: usize,
    pub action: WizardAction,
}

/// Encode one button of a wizard question.
///
/// `w:<16-hex-token>:<field-index>:<action><option-index>`. Every caller builds
/// this from a real field index, so the result stays inside the 64-byte cap.
pub fn encode_wizard(token: &str, field: usize, action: WizardAction) -> String {
    format!("w:{token}:{field}:{}", action_code(action))
}

/// Parse and validate callback data produced by [`encode_wizard`].
pub fn parse_wizard(data: &str) -> Option<WizardCallback> {
    let mut parts = data.split(':');
    if parts.next()? != "w" {
        return None;
    }
    let token = parts.next()?;
    if !valid_token(token) {
        return None;
    }
    let field = parse_index(parts.next()?)?;
    let action = action_from_code(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    Some(WizardCallback {
        token: token.to_string(),
        field,
        action,
    })
}

fn action_code(action: WizardAction) -> String {
    match action {
        WizardAction::Option(index) => format!("o{index}"),
        WizardAction::Toggle(index) => format!("t{index}"),
        WizardAction::Default => "d".to_string(),
        WizardAction::Custom => "c".to_string(),
        WizardAction::Skip => "s".to_string(),
        WizardAction::Cancel => "x".to_string(),
        WizardAction::Done => "k".to_string(),
        WizardAction::Acknowledge => "a".to_string(),
        WizardAction::Retry => "r".to_string(),
    }
}

fn action_from_code(code: &str) -> Option<WizardAction> {
    match code {
        "d" => Some(WizardAction::Default),
        "c" => Some(WizardAction::Custom),
        "s" => Some(WizardAction::Skip),
        "x" => Some(WizardAction::Cancel),
        "k" => Some(WizardAction::Done),
        "a" => Some(WizardAction::Acknowledge),
        "r" => Some(WizardAction::Retry),
        _ => {
            if let Some(index) = code.strip_prefix('o') {
                return parse_index(index).map(WizardAction::Option);
            }
            code.strip_prefix('t')
                .and_then(parse_index)
                .map(WizardAction::Toggle)
        }
    }
}

fn parse_index(raw: &str) -> Option<usize> {
    if raw.is_empty() || raw.len() > 4 || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let index = raw.parse::<usize>().ok()?;
    (index <= MAX_INDEX).then_some(index)
}

fn valid_token(token: &str) -> bool {
    token.len() == 16 && token.chars().all(|c| c.is_ascii_hexdigit())
}

fn decision_from_str(value: &str) -> Option<Decision> {
    match value {
        "once" => Some(Decision::Once),
        "always" => Some(Decision::Always),
        "reject" => Some(Decision::Reject),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_stable_and_distinct() {
        let first = token("ses_abc", "per_123");
        assert_eq!(first, token("ses_abc", "per_123"));
        assert_ne!(first, token("ses_abd", "per_123"));
        assert_ne!(first, token("ses_abc", "per_124"));
        assert_eq!(first.len(), 16);
    }

    #[test]
    fn round_trips_every_decision() {
        let token = token("ses_abc", "per_123");
        for decision in [Decision::Once, Decision::Always, Decision::Reject] {
            let data = encode(decision, &token);
            assert!(data.len() <= 64, "callback data must fit Telegram's limit");
            let parsed = parse(&data).expect("parse");
            assert_eq!(
                parsed,
                CallbackAction {
                    token: token.clone(),
                    decision,
                }
            );
        }
    }

    #[test]
    fn rejects_foreign_or_malformed_data() {
        let token = token("s", "r");
        assert!(parse("garbage").is_none());
        assert!(parse("").is_none());
        assert!(parse(&format!("p:{token}:maybe")).is_none());
        assert!(parse(&format!("p:{token}:once:extra")).is_none());
        assert!(parse("p:short:once").is_none());
        assert!(parse("p:zzzzzzzzzzzzzzzz:once").is_none());
        assert!(
            parse(&format!("w:{token}:0:d")).is_none(),
            "a wizard button is not a permission"
        );
    }

    #[test]
    fn round_trips_every_wizard_action() {
        let token = token("ses_abc", "frm_123");
        let actions = [
            WizardAction::Option(0),
            WizardAction::Option(7),
            WizardAction::Toggle(0),
            WizardAction::Toggle(3),
            WizardAction::Default,
            WizardAction::Custom,
            WizardAction::Skip,
            WizardAction::Cancel,
            WizardAction::Done,
            WizardAction::Acknowledge,
            WizardAction::Retry,
        ];
        for action in actions {
            let data = encode_wizard(&token, 2, action);
            assert!(data.len() <= 64, "callback data must fit Telegram's limit");
            assert_eq!(
                parse_wizard(&data),
                Some(WizardCallback {
                    token: token.clone(),
                    field: 2,
                    action,
                })
            );
        }
    }

    #[test]
    fn wizard_callback_data_stays_under_the_limit_at_the_bounds() {
        let token = token("ses_abc", "frm_123");
        let data = encode_wizard(&token, MAX_INDEX, WizardAction::Option(MAX_INDEX));
        assert!(data.len() <= 64, "{data} is {} bytes", data.len());
        assert_eq!(
            parse_wizard(&data),
            Some(WizardCallback {
                token,
                field: MAX_INDEX,
                action: WizardAction::Option(MAX_INDEX),
            })
        );
    }

    #[test]
    fn rejects_foreign_or_malformed_wizard_data() {
        let token = token("s", "f");
        assert!(parse_wizard("garbage").is_none());
        assert!(parse_wizard("").is_none());
        assert!(parse_wizard(&format!("w:{token}:0")).is_none());
        assert!(parse_wizard(&format!("w:{token}:0:z")).is_none());
        assert!(parse_wizard(&format!("w:{token}::d")).is_none());
        assert!(parse_wizard(&format!("w:{token}:0:o")).is_none());
        assert!(parse_wizard(&format!("w:{token}:0:o-1")).is_none());
        assert!(parse_wizard(&format!("w:{token}:0:d:extra")).is_none());
        assert!(parse_wizard(&format!("w:{token}:{}:d", MAX_INDEX + 1)).is_none());
        assert!(parse_wizard(&format!("w:{token}:0:o{}", MAX_INDEX + 1)).is_none());
        assert!(parse_wizard(&format!("w:{token}:12345:d")).is_none());
        assert!(parse_wizard("w:short:0:d").is_none());
        assert!(parse_wizard("w:zzzzzzzzzzzzzzzz:0:d").is_none());
        assert!(
            parse_wizard(&format!("p:{token}:once")).is_none(),
            "a permission button is not a wizard"
        );
    }

    #[test]
    fn the_registry_keeps_permissions_and_wizards_apart() {
        let mut registry = Registry::default();
        registry.insert_permission(
            token("ses_1", "per_1"),
            PermissionRef {
                session_id: "ses_1".to_string(),
                request_id: "per_1".to_string(),
            },
        );
        registry.insert_wizard(
            token("ses_1", "frm_1"),
            WizardRef {
                session_id: "ses_1".to_string(),
                form_id: "frm_1".to_string(),
            },
        );

        assert!(registry.permission(&token("ses_1", "per_1")).is_some());
        assert!(registry.wizard(&token("ses_1", "frm_1")).is_some());
        assert!(registry.permission(&token("ses_1", "frm_1")).is_none());
        assert!(registry.wizard(&token("ses_1", "per_1")).is_none());

        registry.forget_wizard(&token("ses_1", "frm_1"));
        assert!(registry.wizard(&token("ses_1", "frm_1")).is_none());
        assert!(
            registry.permission(&token("ses_1", "per_1")).is_some(),
            "forgetting a wizard keeps permissions"
        );
    }
}
