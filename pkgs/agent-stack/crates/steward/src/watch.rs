//! The watcher state machine and the OpenCode queries it needs.
//!
//! `Watcher::observe` is pure with respect to delivery: it returns the alerts
//! that have not been sent yet and prunes items that disappeared. The caller
//! must call `mark_sent` only for alerts that actually reached Telegram, so a
//! failed send is retried on the next cycle instead of being lost.

use std::collections::BTreeSet;
use std::path::PathBuf;

use anyhow::{Context, Result};
use opencode_api::plans::PlanHeader;
use opencode_api::{Client, FormInfo, Permission};

/// A pending permission request together with the session that owns it.
#[derive(Debug, Clone)]
pub struct PendingPermission {
    pub session_id: String,
    pub session_title: String,
    pub request: Permission,
}

/// One alert the bridge should send.
#[derive(Debug, Clone)]
pub enum Alert {
    Permission(PendingPermission),
    Form(FormInfo),
    Plan(PlanHeader),
}

/// Fetch the pending permission requests of every active session.
pub async fn fetch_pending(client: &Client) -> Result<Vec<PendingPermission>> {
    let ids = client.active_sessions().await?;
    let mut pending = Vec::new();
    for id in ids {
        // A session that vanished between the two calls must not hide the
        // permissions of the sessions that are still there.
        let title = match client.session(&id).await {
            Ok(session) => session.title().to_string(),
            Err(error) => {
                eprintln!("session {id}: {error:#}");
                "(untitled)".to_string()
            }
        };
        let requests = client
            .permissions(&id)
            .await
            .with_context(|| format!("fetching pending permissions for {id}"))?;
        for request in requests {
            pending.push(PendingPermission {
                session_id: id.clone(),
                session_title: title.clone(),
                request,
            });
        }
    }
    pending.sort_by(|left, right| {
        (&left.session_id, &left.request.id).cmp(&(&right.session_id, &right.request.id))
    });
    Ok(pending)
}

/// Fetch pending forms from every source that can report them.
///
/// `GET /api/form` is location-scoped, so with the steward started from `~` it
/// only sees that location and a single form there used to hide every form
/// under `~/dev`. The global list and the per-session lists are therefore
/// always merged and deduped by form id. Either source can fail on its own:
/// the error is logged and the other source still answers.
///
/// Only a failure to list the active sessions aborts the call, because nothing
/// can be attributed to a session without it; the caller reuses its last
/// snapshot then.
pub async fn fetch_forms(client: &Client) -> Result<Vec<FormInfo>> {
    let ids = client.active_sessions().await?;
    let mut forms = Vec::new();

    match client.pending_forms().await {
        Ok(global) => merge_forms(&mut forms, global, None),
        Err(error) => eprintln!("forms (global): {error:#}"),
    }
    for id in ids {
        match client.forms(&id).await {
            Ok(session_forms) => merge_forms(&mut forms, session_forms, Some(&id)),
            Err(error) => eprintln!("forms ({id}): {error:#}"),
        }
    }

    forms.sort_by(|left, right| (left.session(), &left.id).cmp(&(right.session(), &right.id)));
    Ok(forms)
}

/// Add forms that are not already known, keeping the first entry per form id.
///
/// A form without a `sessionID` inherits the session it was fetched from, and
/// a later copy that knows the session fills the gap.
fn merge_forms(forms: &mut Vec<FormInfo>, incoming: Vec<FormInfo>, session: Option<&str>) {
    for mut form in incoming {
        if form.session().is_empty() {
            if let Some(session) = session {
                form.session_id = Some(session.to_string());
            }
        }
        match forms.iter_mut().find(|known| known.id == form.id) {
            Some(known) => {
                if known.session().is_empty() && !form.session().is_empty() {
                    known.session_id = form.session_id;
                }
            }
            None => forms.push(form),
        }
    }
}

#[derive(Debug, Default)]
pub struct Watcher {
    seen_permissions: BTreeSet<(String, String)>,
    seen_forms: BTreeSet<String>,
    seen_plans: BTreeSet<PathBuf>,
}

impl Watcher {
    pub fn new() -> Self {
        Self::default()
    }

    /// Return alerts that were not delivered yet, and forget items that are no
    /// longer present so they re-arm if they come back.
    pub fn observe(
        &mut self,
        pending: &[PendingPermission],
        forms: &[FormInfo],
        plans: &[PlanHeader],
    ) -> Vec<Alert> {
        let permission_keys: BTreeSet<(String, String)> = pending
            .iter()
            .map(|item| (item.session_id.clone(), item.request.id.clone()))
            .collect();
        self.seen_permissions
            .retain(|key| permission_keys.contains(key));
        let new_permissions: BTreeSet<(String, String)> = permission_keys
            .difference(&self.seen_permissions)
            .cloned()
            .collect();

        let form_keys: BTreeSet<String> = forms.iter().map(|form| form.id.clone()).collect();
        self.seen_forms.retain(|id| form_keys.contains(id));
        let new_forms: BTreeSet<String> = form_keys.difference(&self.seen_forms).cloned().collect();

        let plan_keys: BTreeSet<PathBuf> = plans
            .iter()
            .filter(|plan| plan.needs_decision)
            .map(|plan| plan.path.clone())
            .collect();
        self.seen_plans.retain(|path| plan_keys.contains(path));
        let new_plans: BTreeSet<PathBuf> =
            plan_keys.difference(&self.seen_plans).cloned().collect();

        let mut alerts: Vec<Alert> = pending
            .iter()
            .filter(|item| {
                new_permissions.contains(&(item.session_id.clone(), item.request.id.clone()))
            })
            .cloned()
            .map(Alert::Permission)
            .collect();
        alerts.extend(
            forms
                .iter()
                .filter(|form| new_forms.contains(&form.id))
                .cloned()
                .map(Alert::Form),
        );
        alerts.extend(
            plans
                .iter()
                .filter(|plan| plan.needs_decision && new_plans.contains(&plan.path))
                .cloned()
                .map(Alert::Plan),
        );
        alerts
    }

    /// Record alerts that were successfully delivered.
    pub fn mark_sent(&mut self, alerts: &[Alert]) {
        for alert in alerts {
            match alert {
                Alert::Permission(item) => {
                    self.seen_permissions
                        .insert((item.session_id.clone(), item.request.id.clone()));
                }
                Alert::Form(form) => {
                    self.seen_forms.insert(form.id.clone());
                }
                Alert::Plan(plan) => {
                    self.seen_plans.insert(plan.path.clone());
                }
            }
        }
    }

    /// Forget a delivered form so the next cycle offers it again.
    ///
    /// A queued form is marked sent when its notice goes out. If its first
    /// question then cannot be sent, the form would stay invisible until a
    /// restart; clearing it here makes the next cycle re-alert and re-queue it.
    pub fn rearm_form(&mut self, form_id: &str) {
        self.seen_forms.remove(form_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opencode_api::{FormInfo, Permission};

    fn permission(session: &str, id: &str) -> PendingPermission {
        PendingPermission {
            session_id: session.to_string(),
            session_title: "work".to_string(),
            request: Permission {
                id: id.to_string(),
                ..Permission::default()
            },
        }
    }

    fn form(session: &str, id: &str) -> FormInfo {
        FormInfo {
            id: id.to_string(),
            session_id: Some(session.to_string()),
            title: Some("question".to_string()),
            ..FormInfo::default()
        }
    }

    fn plan(path: &str, needs_decision: bool) -> PlanHeader {
        PlanHeader {
            project: "p".to_string(),
            status: "active".to_string(),
            needs_decision,
            updated: "2026-11-14".to_string(),
            path: PathBuf::from(path),
        }
    }

    fn permission_alerts(alerts: &[Alert]) -> Vec<String> {
        alerts
            .iter()
            .filter_map(|alert| match alert {
                Alert::Permission(item) => Some(item.request.id.clone()),
                Alert::Form(_) | Alert::Plan(_) => None,
            })
            .collect()
    }

    fn form_alerts(alerts: &[Alert]) -> Vec<String> {
        alerts
            .iter()
            .filter_map(|alert| match alert {
                Alert::Form(form) => Some(form.id.clone()),
                Alert::Permission(_) | Alert::Plan(_) => None,
            })
            .collect()
    }

    fn plan_alerts(alerts: &[Alert]) -> Vec<String> {
        alerts
            .iter()
            .filter_map(|alert| match alert {
                Alert::Plan(item) => Some(item.path.display().to_string()),
                Alert::Permission(_) | Alert::Form(_) => None,
            })
            .collect()
    }

    #[test]
    fn retries_until_marked_sent_and_rearms_after_disappearing() {
        let mut watcher = Watcher::new();
        let first = [permission("ses_1", "per_1")];
        let alerts = watcher.observe(&first, &[], &[]);
        assert_eq!(permission_alerts(&alerts), vec!["per_1".to_string()]);

        assert_eq!(
            permission_alerts(&watcher.observe(&first, &[], &[])),
            vec!["per_1".to_string()],
            "an unmarked alert is retried"
        );
        watcher.mark_sent(&alerts);
        assert!(
            watcher.observe(&first, &[], &[]).is_empty(),
            "no repeat after send"
        );

        assert!(watcher.observe(&[], &[], &[]).is_empty());
        assert_eq!(
            permission_alerts(&watcher.observe(&first, &[], &[])),
            vec!["per_1".to_string()],
            "re-alerts after it disappears and reappears"
        );
    }

    #[test]
    fn alerts_once_per_form_and_rearms_when_it_disappears() {
        let mut watcher = Watcher::new();
        let pending = [form("ses_1", "frm_1")];
        let alerts = watcher.observe(&[], &pending, &[]);
        assert_eq!(form_alerts(&alerts), vec!["frm_1".to_string()]);

        assert_eq!(
            form_alerts(&watcher.observe(&[], &pending, &[])),
            vec!["frm_1".to_string()],
            "an unmarked form alert is retried"
        );
        watcher.mark_sent(&alerts);
        assert!(
            watcher.observe(&[], &pending, &[]).is_empty(),
            "no repeat after send"
        );

        assert!(watcher.observe(&[], &[], &[]).is_empty());
        assert_eq!(
            form_alerts(&watcher.observe(&[], &pending, &[])),
            vec!["frm_1".to_string()],
            "re-alerts after the form disappears and reappears"
        );
    }

    #[test]
    fn a_rearmed_form_is_offered_again_on_the_next_cycle() {
        let mut watcher = Watcher::new();
        let pending = [form("ses_1", "frm_1")];
        let alerts = watcher.observe(&[], &pending, &[]);
        watcher.mark_sent(&alerts);
        assert!(
            watcher.observe(&[], &pending, &[]).is_empty(),
            "a delivered form is not repeated"
        );

        watcher.rearm_form("frm_1");
        assert_eq!(
            form_alerts(&watcher.observe(&[], &pending, &[])),
            vec!["frm_1".to_string()],
            "the re-armed form is alerted again"
        );
        watcher.rearm_form("frm_unknown");
        assert_eq!(
            form_alerts(&watcher.observe(&[], &pending, &[])),
            vec!["frm_1"]
        );
    }

    #[test]
    fn forms_and_permissions_are_marked_independently() {
        let mut watcher = Watcher::new();
        let permissions = [permission("ses_1", "per_1")];
        let forms = [form("ses_1", "frm_1")];
        let alerts = watcher.observe(&permissions, &forms, &[]);
        let sent = [alerts[0].clone()];
        watcher.mark_sent(&sent);

        let again = watcher.observe(&permissions, &forms, &[]);
        assert_eq!(form_alerts(&again), vec!["frm_1".to_string()]);
        assert!(permission_alerts(&again).is_empty(), "permission was sent");
    }

    #[test]
    fn alerts_once_per_plan_and_rearms_when_decision_flips() {
        let mut watcher = Watcher::new();
        let pending = [plan("repo/.agent/PLAN.md", true)];
        let alerts = watcher.observe(&[], &[], &pending);
        assert_eq!(
            plan_alerts(&alerts),
            vec!["repo/.agent/PLAN.md".to_string()]
        );
        watcher.mark_sent(&alerts);
        assert!(watcher.observe(&[], &[], &pending).is_empty(), "no repeat");

        let resolved = [plan("repo/.agent/PLAN.md", false)];
        assert!(watcher.observe(&[], &[], &resolved).is_empty());
        assert_eq!(
            plan_alerts(&watcher.observe(&[], &[], &pending)),
            vec!["repo/.agent/PLAN.md".to_string()],
            "re-alerts after the flag flips false then true"
        );
    }

    #[test]
    fn merged_forms_keep_the_global_list_and_the_session_lists() {
        let mut forms = Vec::new();
        merge_forms(&mut forms, vec![form("ses_a", "frm_1")], None);
        merge_forms(&mut forms, vec![form("ses_b", "frm_2")], Some("ses_b"));
        let ids: Vec<&str> = forms.iter().map(|entry| entry.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["frm_1", "frm_2"],
            "a form from one source cannot hide the other"
        );
    }

    #[test]
    fn merged_forms_dedupe_by_id_and_fill_the_session() {
        let mut forms = Vec::new();
        let mut global = form("", "frm_1");
        global.session_id = None;
        merge_forms(&mut forms, vec![global], None);
        merge_forms(&mut forms, vec![form("ses_b", "frm_1")], Some("ses_b"));

        assert_eq!(forms.len(), 1, "the same id is one form");
        assert_eq!(
            forms[0].session(),
            "ses_b",
            "the session copy fills the gap"
        );

        merge_forms(
            &mut forms,
            vec![form("ses_c", "frm_1"), form("ses_c", "frm_2")],
            Some("ses_c"),
        );
        assert_eq!(forms.len(), 2);
        assert_eq!(forms[0].session(), "ses_b", "the first entry wins");
        assert_eq!(forms.iter().filter(|entry| entry.id == "frm_1").count(), 1);
    }

    #[test]
    fn a_session_form_without_a_session_id_inherits_it() {
        let mut forms = Vec::new();
        let mut entry = form("", "frm_1");
        entry.session_id = None;
        merge_forms(&mut forms, vec![entry], Some("ses_b"));
        assert_eq!(forms[0].session(), "ses_b");
    }
}
