//! Minimal typed client for the local OpenCode V2 HTTP server.
//!
//! Connection details come from `OPENCODE_SERVER` / `OPENCODE_PASSWORD` or from
//! the shared service descriptor under `$XDG_CONFIG_HOME/opencode/` (`service.json`
//! for latest/dev/beta/next channels, `service-<channel>.json` otherwise).
//! Nothing here ever prints the password.

use std::env;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Deserializer};
use serde_json::Value;

pub mod plans;

/// Port used when the service descriptor does not record one (OpenCode 2.3 and
/// earlier never wrote `port`).
pub const DEFAULT_PORT: u16 = 13420;

/// Username used by the server's basic auth.
pub const AUTH_USER: &str = "opencode";

/// Where to reach the server and how to authenticate.
///
/// `Debug` is redacted on purpose so the password cannot leak through a log
/// line or an error message.
#[derive(Clone)]
pub struct Config {
    pub base_url: String,
    pub password: String,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("base_url", &self.base_url)
            .field("password", &"<redacted>")
            .finish()
    }
}

impl Config {
    /// Discover the server address and password from the environment or the
    /// service descriptor written by OpenCode.
    pub fn discover() -> Result<Self> {
        let service = read_service_file();

        let password = match non_empty_var("OPENCODE_PASSWORD") {
            Some(password) => password,
            None => match service.as_ref().and_then(|s| s.password.clone()) {
                Some(password) => password,
                None => bail!(
                    "no OpenCode password: set OPENCODE_PASSWORD or provide {}",
                    service_path()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| "~/.config/opencode/service.json".to_string())
                ),
            },
        };

        let base_url = match non_empty_var("OPENCODE_SERVER") {
            Some(server) => normalize_base_url(&server),
            None => {
                let hostname = service
                    .as_ref()
                    .and_then(|s| s.hostname.as_deref())
                    .unwrap_or("127.0.0.1");
                let hostname = if hostname == "0.0.0.0" {
                    "127.0.0.1"
                } else {
                    hostname
                };
                let port = service
                    .as_ref()
                    .and_then(|s| s.port)
                    .unwrap_or(DEFAULT_PORT);
                format!("http://{hostname}:{port}")
            }
        };

        Ok(Self { base_url, password })
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
struct ServiceFile {
    #[serde(default)]
    hostname: Option<String>,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    port: Option<u16>,
}

fn non_empty_var(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.trim().is_empty())
}

fn config_dir() -> Option<PathBuf> {
    if let Some(dir) = env::var_os("XDG_CONFIG_HOME").filter(|dir| !dir.is_empty()) {
        return Some(PathBuf::from(dir).join("opencode"));
    }
    env::var_os("HOME").map(|home| PathBuf::from(home).join(".config").join("opencode"))
}

fn service_path() -> Option<PathBuf> {
    config_dir().map(|dir| service_file_in(&dir))
}

/// OpenCode names the descriptor after its release channel, so pick the newest
/// `service*.json`: that is the install which last configured the service.
fn service_file_in(dir: &Path) -> PathBuf {
    let newest = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with("service") && name.ends_with(".json"))
        })
        .filter_map(|entry| {
            let modified = entry.metadata().and_then(|meta| meta.modified()).ok()?;
            Some((modified, entry.path()))
        })
        .max_by_key(|(modified, _)| *modified);
    match newest {
        Some((_, path)) => path,
        None => dir.join("service.json"),
    }
}

fn read_service_file() -> Option<ServiceFile> {
    let path = service_path()?;
    let raw = std::fs::read_to_string(path).ok()?;
    let service: ServiceFile = serde_json::from_str(&raw).ok()?;
    service
        .password
        .as_deref()
        .map(str::trim)
        .filter(|password| !password.is_empty())?;
    Some(service)
}

fn normalize_base_url(server: &str) -> String {
    let server = server.trim().trim_end_matches('/');
    if server.starts_with("http://") || server.starts_with("https://") {
        server.to_string()
    } else {
        format!("http://{server}")
    }
}

/// One rule in a session-level permissions overlay.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PermissionRule {
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub resource: String,
    #[serde(default)]
    pub effect: String,
}

/// A session, reduced to the fields the CLI displays.
///
/// Unknown fields are ignored and missing fields fall back to empty values so a
/// schema change on the server does not break the client.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct SessionInfo {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub model: Option<Value>,
    #[serde(default)]
    pub cost: Option<f64>,
    #[serde(default)]
    pub tokens: Option<Value>,
    #[serde(default)]
    pub time: Option<Value>,
    #[serde(default)]
    pub location: Option<Value>,
    #[serde(default)]
    pub permissions: Option<Vec<PermissionRule>>,
}

impl SessionInfo {
    pub fn title(&self) -> &str {
        self.title.as_deref().unwrap_or("(untitled)")
    }

    pub fn agent(&self) -> &str {
        self.agent.as_deref().unwrap_or("-")
    }

    pub fn model(&self) -> String {
        self.model
            .as_ref()
            .map(model_label)
            .unwrap_or_else(|| "-".to_string())
    }

    pub fn cost(&self) -> f64 {
        self.cost.unwrap_or(0.0)
    }

    /// Epoch timestamp of the last update, in the unit the server sent.
    pub fn updated_at(&self) -> Option<i64> {
        self.timestamp(&["updated"])
            .or_else(|| self.timestamp(&["created"]))
    }

    pub fn created_at(&self) -> Option<i64> {
        self.timestamp(&["created"])
    }

    fn timestamp(&self, keys: &[&str]) -> Option<i64> {
        let time = self.time.as_ref()?;
        let mut current = time;
        for key in keys {
            current = current.get(*key)?;
        }
        epoch_seconds(current)
    }

    pub fn tokens_summary(&self) -> String {
        match self.tokens.as_ref() {
            Some(tokens @ Value::Object(_)) => format!(
                "in {} / out {} / reasoning {} / cache read {} write {}",
                number_at(tokens, &["input"]).unwrap_or(0),
                number_at(tokens, &["output"]).unwrap_or(0),
                number_at(tokens, &["reasoning"]).unwrap_or(0),
                number_at(tokens, &["cache", "read"]).unwrap_or(0),
                number_at(tokens, &["cache", "write"]).unwrap_or(0),
            ),
            _ => "no token data".to_string(),
        }
    }
}

/// Filters for the aggregate stats endpoint.
///
/// Epoch milliseconds: `from` is inclusive, `to` exclusive. Empty fields are
/// left out of the query string so the server applies its own defaults.
#[derive(Debug, Clone, Default)]
pub struct StatsQuery {
    pub from: Option<i64>,
    pub to: Option<i64>,
    pub project: Option<String>,
    pub timezone: Option<String>,
    /// `none`, `summary`, or `detail`.
    pub tools: Option<String>,
}

impl StatsQuery {
    /// Query string in a fixed field order, percent-encoded.
    pub fn query_string(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if let Some(from) = self.from {
            parts.push(format!("from={from}"));
        }
        if let Some(to) = self.to {
            parts.push(format!("to={to}"));
        }
        for (key, value) in [("project", &self.project), ("timezone", &self.timezone)] {
            if let Some(value) = value.as_ref().filter(|value| !value.is_empty()) {
                parts.push(format!("{key}={}", encode_query(value)));
            }
        }
        if let Some(tools) = self.tools.as_ref().filter(|tools| !tools.is_empty()) {
            parts.push(format!("tools={}", encode_query(tools)));
        }
        parts.join("&")
    }
}

/// One instruction entry of a session.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct InstructionEntry {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub value: Value,
}

impl InstructionEntry {
    /// One display line: `key: value`, with JSON for non-string values.
    pub fn line(&self) -> String {
        let value = match &self.value {
            Value::String(text) => text.clone(),
            Value::Null => "-".to_string(),
            other => other.to_string(),
        };
        format!("{}: {value}", self.key)
    }
}

/// A pending permission request.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Permission {
    #[serde(default)]
    pub id: String,
    #[serde(default, rename = "sessionID")]
    pub session_id: Option<String>,
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default)]
    pub resources: Value,
    #[serde(default)]
    pub message: Option<String>,
}

impl Permission {
    pub fn action(&self) -> &str {
        self.action.as_deref().unwrap_or("(unknown action)")
    }

    pub fn resources(&self) -> String {
        resources_label(&self.resources)
    }
}

/// A saved permission approval (`/api/permission/saved`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct SavedPermission {
    #[serde(default)]
    pub id: String,
    #[serde(default, rename = "projectID")]
    pub project_id: Option<String>,
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default)]
    pub resource: Option<String>,
    #[serde(default)]
    pub time: Option<Value>,
}

impl SavedPermission {
    pub fn updated_at(&self) -> Option<i64> {
        self.time.as_ref()?.get("updated").and_then(epoch_seconds)
    }
}

/// How to answer a pending permission request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Once,
    Always,
    Reject,
}

impl Decision {
    pub fn as_str(self) -> &'static str {
        match self {
            Decision::Once => "once",
            Decision::Always => "always",
            Decision::Reject => "reject",
        }
    }
}

/// One selectable option in a form field.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct FormOption {
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
}

impl FormOption {
    /// Text to show for the option, falling back to its raw value.
    pub fn label(&self) -> &str {
        let label = self.label.trim();
        if label.is_empty() {
            &self.value
        } else {
            label
        }
    }
}

/// One input in a pending form. The `type` tag decides how it is answered.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct FormField {
    #[serde(default)]
    pub key: String,
    #[serde(default, rename = "type")]
    pub field_type: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// Omitted fields are accepted by the server; required ones are not.
    #[serde(default)]
    pub required: bool,
    /// Hidden fields are skipped by the interactive prompt and may be omitted.
    #[serde(default)]
    pub hidden: bool,
    /// A string or multiselect field that also accepts values outside `options`.
    #[serde(default)]
    pub custom: bool,
    /// Where an `external` field sends the user.
    #[serde(default)]
    pub url: Option<String>,
    /// Conditions that decide whether the field applies to an answer.
    #[serde(default)]
    pub when: Vec<FormCondition>,
    #[serde(default)]
    pub options: Vec<FormOption>,
    /// Value the server applies when the field is not answered by hand.
    ///
    /// The server schema allows a default on a string, boolean, multiselect,
    /// number, or integer field. `None` means no default at all, so a `false`
    /// or `0` default is still a default.
    #[serde(default)]
    pub default: Option<Value>,
}

impl FormField {
    /// The field type, defaulting to `string` when the server omits it.
    pub fn kind(&self) -> &str {
        if self.field_type.is_empty() {
            "string"
        } else {
            self.field_type.as_str()
        }
    }

    /// Human label for the field, falling back to its key.
    pub fn label(&self) -> &str {
        match self.title.as_deref().map(str::trim) {
            Some(title) if !title.is_empty() => title,
            _ if !self.key.is_empty() => &self.key,
            _ => "(field)",
        }
    }

    /// External fields are acknowledged with `true`, not answered with text.
    pub fn is_external(&self) -> bool {
        self.kind() == "external"
    }
}

/// One `when` clause on a form field (`Form.When`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct FormCondition {
    /// Key of an earlier field in the same form.
    #[serde(default)]
    pub key: String,
    /// `eq` or `neq`; anything else is treated as `eq`.
    #[serde(default)]
    pub op: String,
    #[serde(default)]
    pub value: Value,
}

impl FormCondition {
    /// Whether the answer for this condition's field satisfies it.
    ///
    /// A missing answer does not satisfy an `eq` clause, matching the server:
    /// it treats an unanswered field as `undefined` and `neq` as true.
    pub fn matches(&self, answer: Option<&Value>) -> bool {
        let equal = match answer {
            None => false,
            Some(Value::Array(items)) => items.iter().any(|item| item == &self.value),
            Some(value) => value == &self.value,
        };
        if self.op == "neq" {
            !equal
        } else {
            equal
        }
    }
}

/// A pending form (`Form.Info`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct FormInfo {
    #[serde(default)]
    pub id: String,
    #[serde(default, rename = "sessionID")]
    pub session_id: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub metadata: Value,
    #[serde(default, deserialize_with = "form_fields")]
    pub fields: Vec<FormField>,
}

impl FormInfo {
    pub fn title(&self) -> &str {
        match self.title.as_deref().map(str::trim) {
            Some(title) if !title.is_empty() => title,
            _ => "question",
        }
    }

    /// Owning session id, or an empty string when the server omitted it.
    pub fn session(&self) -> &str {
        self.session_id.as_deref().unwrap_or("")
    }

    /// Fields the interactive prompt shows; hidden ones are skipped.
    pub fn visible_fields(&self) -> impl Iterator<Item = &FormField> {
        self.fields.iter().filter(|field| !field.hidden)
    }

    /// Whether any field must be acknowledged with `true` instead of answered.
    pub fn has_external(&self) -> bool {
        self.fields.iter().any(FormField::is_external)
    }
}

/// A form's fields arrive either as a list or as a map keyed by field key.
fn form_fields<'de, D>(deserializer: D) -> std::result::Result<Vec<FormField>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    Ok(form_fields_from_value(value))
}

fn form_fields_from_value(value: Value) -> Vec<FormField> {
    match value {
        Value::Array(items) => items
            .into_iter()
            .filter_map(|item| serde_json::from_value(item).ok())
            .collect(),
        Value::Object(map) => map
            .into_iter()
            .filter_map(|(key, item)| {
                let mut field: FormField = serde_json::from_value(item).ok()?;
                if field.key.is_empty() {
                    field.key = key;
                }
                Some(field)
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Client for the local OpenCode server. Cheap to clone.
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base_url: String,
    password: String,
}

impl Client {
    pub fn new(config: &Config) -> Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .context("building the HTTP client")?;
        Ok(Self {
            http,
            base_url: config.base_url.clone(),
            password: config.password.clone(),
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Ids of sessions that are currently active.
    pub async fn active_sessions(&self) -> Result<Vec<String>> {
        let data = self.get_data("/api/session/active").await?;
        let map = data
            .as_object()
            .context("expected an object of active sessions")?;
        let mut ids: Vec<String> = map.keys().cloned().collect();
        ids.sort();
        Ok(ids)
    }

    pub async fn session(&self, id: &str) -> Result<SessionInfo> {
        let data = self.get_data(&format!("/api/session/{id}")).await?;
        serde_json::from_value(data).with_context(|| format!("parsing session {id}"))
    }

    /// Recent sessions, newest first.
    pub async fn sessions(&self, limit: usize) -> Result<Vec<SessionInfo>> {
        let path = format!("/api/session?limit={limit}&order=desc");
        let body = self.get_json(&path).await?;
        match body.get("data") {
            Some(Value::Array(items)) => items
                .iter()
                .cloned()
                .map(|item| serde_json::from_value(item).context("parsing a session"))
                .collect(),
            Some(other) => bail!(
                "unexpected session list from {path}: {}",
                snippet(&other.to_string(), 120)
            ),
            None => bail!("response from {path} has no `data` field"),
        }
    }

    /// Aggregate stats over a time range.
    ///
    /// Returned as opaque JSON: the CLI prints the whole document, and a typed
    /// projection would drop fields whenever the server adds one.
    pub async fn stats(&self, query: &StatsQuery) -> Result<Value> {
        self.get_data(&stats_path(query)).await
    }

    /// A session transcript with its info, as opaque JSON for the same reason.
    pub async fn export(&self, id: &str, sanitize: bool) -> Result<Value> {
        self.get_data(&export_path(id, sanitize)).await
    }

    /// Instruction entries a session loaded.
    pub async fn instructions(&self, id: &str) -> Result<Vec<InstructionEntry>> {
        let path = instructions_path(id);
        let data = self.get_data(&path).await?;
        let items = data
            .as_array()
            .with_context(|| format!("expected an array of instruction entries from {path}"))?;
        items
            .iter()
            .cloned()
            .map(|item| serde_json::from_value(item).context("parsing an instruction entry"))
            .collect()
    }

    /// Saved permission approvals.
    pub async fn saved_permissions(&self) -> Result<Vec<SavedPermission>> {
        let data = self.get_data("/api/permission/saved").await?;
        let items = data
            .as_array()
            .context("expected an array of saved permissions")?;
        items
            .iter()
            .cloned()
            .map(|item| serde_json::from_value(item).context("parsing a saved permission"))
            .collect()
    }

    /// Remove one saved permission approval.
    pub async fn delete_saved(&self, id: &str) -> Result<()> {
        self.delete_empty(&format!("/api/permission/saved/{id}"))
            .await
    }

    /// Messages, newest page first as returned by the server.
    pub async fn messages(&self, id: &str, limit: usize) -> Result<Vec<Value>> {
        let path = format!("/api/session/{id}/message?limit={limit}&order=desc");
        let body = self.get_json(&path).await?;
        match body.get("data") {
            Some(Value::Array(items)) => Ok(items.clone()),
            Some(other) => bail!(
                "unexpected message list from {path}: {}",
                snippet(&other.to_string(), 120)
            ),
            None => bail!("response from {path} has no `data` field"),
        }
    }

    pub async fn prompt(&self, id: &str, text: &str) -> Result<String> {
        let body = self
            .post_json(
                &format!("/api/session/{id}/prompt"),
                Some(serde_json::json!({ "text": text })),
            )
            .await?;
        result_id(&body, "prompt")
    }

    pub async fn interrupt(&self, id: &str) -> Result<bool> {
        let body = self
            .post_json(&format!("/api/session/{id}/interrupt"), None)
            .await?;
        body.get("interrupted")
            .and_then(Value::as_bool)
            .context("interrupt response missing `interrupted`")
    }

    pub async fn compact(&self, id: &str) -> Result<String> {
        let body = self
            .post_json(
                &format!("/api/session/{id}/compact"),
                Some(serde_json::json!({})),
            )
            .await?;
        result_id(&body, "compact")
    }

    pub async fn permissions(&self, id: &str) -> Result<Vec<Permission>> {
        let data = self
            .get_data(&format!("/api/session/{id}/permission"))
            .await?;
        let items = data
            .as_array()
            .context("expected an array of permission requests")?;
        items
            .iter()
            .cloned()
            .map(|item| serde_json::from_value(item).context("parsing a permission request"))
            .collect()
    }

    pub async fn reply_permission(
        &self,
        id: &str,
        request_id: &str,
        decision: Decision,
    ) -> Result<()> {
        let path = format!("/api/session/{id}/permission/{request_id}/reply");
        self.post_json(
            &path,
            Some(serde_json::json!({ "decision": decision.as_str() })),
        )
        .await?;
        Ok(())
    }

    /// Pending forms reported for the current location.
    ///
    /// The endpoint is location-scoped, so it can be empty even when a session
    /// has a pending form; callers fall back to [`Client::forms`].
    pub async fn pending_forms(&self) -> Result<Vec<FormInfo>> {
        let data = self.get_data("/api/form").await?;
        parse_form_list(&data, "/api/form")
    }

    /// Pending forms of one session.
    pub async fn forms(&self, id: &str) -> Result<Vec<FormInfo>> {
        let path = format!("/api/session/{id}/form");
        let data = self.get_data(&path).await?;
        parse_form_list(&data, &path)
    }

    /// Answer a pending form. `answer` maps field keys to values.
    pub async fn reply_form(&self, id: &str, form_id: &str, answer: Value) -> Result<()> {
        let path = format!("/api/session/{id}/form/{form_id}/reply");
        self.post_json(&path, Some(serde_json::json!({ "answer": answer })))
            .await?;
        Ok(())
    }

    /// Cancel a pending form, optionally telling the agent why.
    pub async fn cancel_form(&self, id: &str, form_id: &str, message: Option<&str>) -> Result<()> {
        let mut path = format!("/api/session/{id}/form/{form_id}");
        if let Some(message) = message {
            path.push_str("?message=");
            path.push_str(&encode_query(message));
        }
        self.delete_empty(&path).await
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url.trim_end_matches('/'), path)
    }

    async fn get_json(&self, path: &str) -> Result<Value> {
        let url = self.url(path);
        let response = self
            .http
            .get(&url)
            .basic_auth(AUTH_USER, Some(&self.password))
            .send()
            .await
            .with_context(|| format!("GET {url}"))?;
        decode("GET", &url, response).await
    }

    async fn get_data(&self, path: &str) -> Result<Value> {
        let body = self.get_json(path).await?;
        match body.get("data") {
            Some(data) => Ok(data.clone()),
            None => bail!("response from {path} has no `data` field"),
        }
    }

    async fn delete_empty(&self, path: &str) -> Result<()> {
        let url = self.url(path);
        let response = self
            .http
            .delete(&url)
            .basic_auth(AUTH_USER, Some(&self.password))
            .send()
            .await
            .with_context(|| format!("DELETE {url}"))?;
        let status = response.status();
        if status.is_success() {
            return Ok(());
        }
        let text = response.text().await.unwrap_or_default();
        bail!(
            "DELETE {url} failed: HTTP {status}: {}",
            snippet(&text, 300)
        )
    }

    async fn post_json(&self, path: &str, body: Option<Value>) -> Result<Value> {
        let url = self.url(path);
        let mut request = self
            .http
            .post(&url)
            .basic_auth(AUTH_USER, Some(&self.password));
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request
            .send()
            .await
            .with_context(|| format!("POST {url}"))?;
        decode("POST", &url, response).await
    }
}

async fn decode(method: &str, url: &str, response: reqwest::Response) -> Result<Value> {
    let status = response.status();
    let text = response
        .text()
        .await
        .with_context(|| format!("reading the {method} {url} response"))?;
    if !status.is_success() {
        bail!(
            "{method} {url} failed: HTTP {status}: {}",
            snippet(&text, 300)
        );
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).with_context(|| format!("parsing the {method} {url} response"))
}

fn result_id(body: &Value, operation: &str) -> Result<String> {
    body.get("data")
        .and_then(|data| data.get("id"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .with_context(|| format!("the {operation} response did not contain a message id"))
}

fn parse_form_list(data: &Value, path: &str) -> Result<Vec<FormInfo>> {
    let items = data
        .as_array()
        .with_context(|| format!("expected an array of forms from {path}"))?;
    items
        .iter()
        .cloned()
        .map(|item| serde_json::from_value(item).context("parsing a form"))
        .collect()
}

fn stats_path(query: &StatsQuery) -> String {
    let query = query.query_string();
    if query.is_empty() {
        "/api/experimental/session/stats".to_string()
    } else {
        format!("/api/experimental/session/stats?{query}")
    }
}

fn export_path(id: &str, sanitize: bool) -> String {
    let path = format!("/api/experimental/session/{id}/export");
    if sanitize {
        format!("{path}?sanitize=true")
    } else {
        path
    }
}

fn instructions_path(id: &str) -> String {
    format!("/api/experimental/session/{id}/instructions/entries")
}

/// Percent-encode a query-string value, keeping only RFC 3986 unreserved
/// characters. Avoids a URL crate for the one optional `message` parameter.
fn encode_query(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Short, display-only form of a session id.
pub fn short_id(id: &str) -> String {
    let bare = id.strip_prefix("ses_").unwrap_or(id);
    if bare.chars().count() <= 8 {
        return bare.to_string();
    }
    bare.chars().take(8).collect()
}

/// Human-readable label for a model reference.
pub fn model_label(model: &Value) -> String {
    match model {
        Value::String(name) => name.clone(),
        Value::Object(map) => {
            let id = map
                .get("id")
                .or_else(|| map.get("modelID"))
                .and_then(Value::as_str);
            let provider = map
                .get("providerID")
                .or_else(|| map.get("provider"))
                .and_then(Value::as_str);
            match (provider, id) {
                (Some(provider), Some(id)) => format!("{provider}/{id}"),
                (None, Some(id)) => id.to_string(),
                _ => snippet(&model.to_string(), 40),
            }
        }
        _ => "-".to_string(),
    }
}

/// Short label for a `resources` field, which may be a string or a list.
pub fn resources_label(resources: &Value) -> String {
    match resources {
        Value::String(value) => snippet(value, 200),
        Value::Array(items) => {
            let parts: Vec<String> = items
                .iter()
                .map(|item| match item {
                    Value::String(value) => value.clone(),
                    other => snippet(&other.to_string(), 60),
                })
                .collect();
            if parts.is_empty() {
                "-".to_string()
            } else {
                snippet(&parts.join(", "), 200)
            }
        }
        Value::Null => "-".to_string(),
        other => snippet(&other.to_string(), 200),
    }
}

/// Resources as individual one-line display strings.
pub fn resource_items(resources: &Value) -> Vec<String> {
    match resources {
        Value::String(value) => vec![snippet(value, 200)],
        Value::Array(items) => items
            .iter()
            .map(|item| match item {
                Value::String(value) => snippet(value, 200),
                other => snippet(&other.to_string(), 60),
            })
            .collect(),
        Value::Null => Vec::new(),
        other => vec![snippet(&other.to_string(), 200)],
    }
}

/// The message kind, tolerant of the V2 message union.
pub fn message_type(message: &Value) -> String {
    for key in ["type", "role"] {
        if let Some(value) = message.get(key).and_then(Value::as_str) {
            return value.to_string();
        }
    }
    if let Some(info) = message.get("info") {
        for key in ["role", "type"] {
            if let Some(value) = info.get(key).and_then(Value::as_str) {
                return value.to_string();
            }
        }
    }
    "unknown".to_string()
}

/// First piece of text in a message, collapsed to one line and truncated.
pub fn message_preview(message: &Value, max: usize) -> String {
    match first_text(message) {
        Some(text) => snippet(&text, max),
        None => "-".to_string(),
    }
}

fn first_text(value: &Value) -> Option<String> {
    match value {
        Value::Array(items) => items.iter().find_map(first_text),
        Value::Object(map) => {
            if let Some(Value::String(text)) = map.get("text") {
                if !text.trim().is_empty() {
                    return Some(text.clone());
                }
            }
            map.values().find_map(first_text)
        }
        _ => None,
    }
}

/// Render epoch seconds in local time.
pub fn human_epoch(seconds: i64) -> String {
    match chrono::DateTime::from_timestamp(seconds, 0) {
        Some(timestamp) => timestamp
            .with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M")
            .to_string(),
        None => "-".to_string(),
    }
}

/// Render an epoch timestamp in local time.
pub fn human_time(value: &Value) -> String {
    epoch_seconds(value)
        .map(human_epoch)
        .unwrap_or_else(|| "-".to_string())
}

/// Format a cost accumulated by a session.
pub fn cost_label(cost: f64) -> String {
    format!("${cost:.4}")
}

fn epoch_seconds(value: &Value) -> Option<i64> {
    let raw = match value {
        Value::Number(number) => {
            if let Some(int) = number.as_i64() {
                int
            } else {
                number.as_f64()? as i64
            }
        }
        Value::String(text) => text.trim().parse().ok()?,
        _ => return None,
    };
    // Timestamps arrive as milliseconds; tolerate seconds too.
    Some(if raw > 100_000_000_000 {
        raw / 1000
    } else {
        raw
    })
}

fn number_at(value: &Value, keys: &[&str]) -> Option<i64> {
    let mut current = value;
    for key in keys {
        current = current.get(*key)?;
    }
    match current {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|f| f as i64)),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

fn snippet(text: &str, max: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max {
        return collapsed;
    }
    let mut out: String = collapsed.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn service_file_follows_newest_channel_descriptor() {
        let dir = std::env::temp_dir().join(format!(
            "opencode-api-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let legacy = dir.join("service.json");
        let channel = dir.join("service-prod.json");
        for (path, secs) in [(&legacy, 1), (&channel, 2)] {
            let file = std::fs::File::create(path).expect("create descriptor");
            file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs))
                .expect("set mtime");
        }
        assert_eq!(service_file_in(&dir), channel);
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn service_descriptor_port_overrides_default() {
        let service: ServiceFile =
            serde_json::from_str(r#"{"hostname":"0.0.0.0","password":"p","port":13420}"#)
                .expect("parse");
        assert_eq!(service.port, Some(13420));
        let legacy: ServiceFile =
            serde_json::from_str(r#"{"hostname":"0.0.0.0","password":"p"}"#).expect("parse");
        assert_eq!(legacy.port.unwrap_or(DEFAULT_PORT), DEFAULT_PORT);
    }

    #[test]
    fn short_id_strips_prefix_and_truncates() {
        assert_eq!(short_id("ses_abc123def456"), "abc123de");
        assert_eq!(short_id("plain"), "plain");
    }

    #[test]
    fn model_label_handles_strings_objects_and_nulls() {
        assert_eq!(model_label(&json!("openai/gpt")), "openai/gpt");
        assert_eq!(
            model_label(&json!({"providerID": "opencode-go", "id": "x"})),
            "opencode-go/x"
        );
        assert_eq!(model_label(&json!({"id": "x"})), "x");
        assert_eq!(model_label(&json!(null)), "-");
    }

    #[test]
    fn message_preview_finds_nested_text() {
        let message = json!({
            "info": {"role": "user"},
            "parts": [{"type": "text", "text": "hello\n\nworld"}]
        });
        assert_eq!(message_type(&message), "user");
        assert_eq!(message_preview(&message, 40), "hello world");
        assert_eq!(message_preview(&json!({"type": "x"}), 40), "-");
    }

    #[test]
    fn message_preview_truncates_on_char_boundaries() {
        let message = json!({"text": "éééééé"});
        assert_eq!(message_preview(&message, 4), "ééé…");
    }

    #[test]
    fn timestamps_accept_millis_and_seconds() {
        assert_eq!(
            epoch_seconds(&json!(1_700_000_000_000i64)),
            Some(1_700_000_000)
        );
        assert_eq!(epoch_seconds(&json!(1_700_000_000i64)), Some(1_700_000_000));
        assert_eq!(epoch_seconds(&json!("1700000000")), Some(1_700_000_000));
        assert_eq!(epoch_seconds(&json!(null)), None);
    }

    #[test]
    fn session_info_tolerates_missing_fields() {
        let info: SessionInfo = serde_json::from_value(json!({
            "id": "ses_1",
            "title": "t",
            "unknown": {"deeply": [1, 2, 3]}
        }))
        .expect("deserialize");
        assert_eq!(info.id, "ses_1");
        assert_eq!(info.agent(), "-");
        assert_eq!(info.model(), "-");
        assert_eq!(info.tokens_summary(), "no token data");
        assert_eq!(info.updated_at(), None);
    }

    #[test]
    fn session_info_uses_updated_time() {
        let info: SessionInfo = serde_json::from_value(json!({
            "id": "ses_1",
            "time": {"created": 1_600_000_000_000i64, "updated": 1_700_000_000_000i64},
            "tokens": {"input": 10, "output": 20, "cache": {"read": 3, "write": 4}}
        }))
        .expect("deserialize");
        assert_eq!(info.updated_at(), Some(1_700_000_000));
        assert_eq!(info.created_at(), Some(1_600_000_000));
        assert_eq!(
            info.tokens_summary(),
            "in 10 / out 20 / reasoning 0 / cache read 3 write 4"
        );
    }

    #[test]
    fn base_url_normalization_adds_scheme() {
        assert_eq!(
            normalize_base_url("127.0.0.1:1234/"),
            "http://127.0.0.1:1234"
        );
        assert_eq!(
            normalize_base_url("https://example.test/"),
            "https://example.test"
        );
    }

    #[test]
    fn resources_label_joins_arrays() {
        assert_eq!(resources_label(&json!(["a", "b"])), "a, b");
        assert_eq!(resources_label(&json!([])), "-");
    }

    #[test]
    fn session_info_parses_permission_rules() {
        let info: SessionInfo = serde_json::from_value(json!({
            "id": "ses_1",
            "permissions": [
                {"action": "shell", "resource": "cat *", "effect": "allow"}
            ]
        }))
        .expect("deserialize");
        let rules = info.permissions.expect("permissions");
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].action, "shell");
        assert_eq!(rules[0].resource, "cat *");
        assert_eq!(rules[0].effect, "allow");
    }

    #[test]
    fn saved_permission_parses_and_uses_updated_time() {
        let saved: SavedPermission = serde_json::from_value(json!({
            "id": "per_1",
            "projectID": "prj_1",
            "action": "shell",
            "resource": "cat *",
            "time": {"created": 1_600_000_000_000i64, "updated": 1_700_000_000_000i64}
        }))
        .expect("deserialize");
        assert_eq!(saved.id, "per_1");
        assert_eq!(saved.action.as_deref(), Some("shell"));
        assert_eq!(saved.updated_at(), Some(1_700_000_000));
    }

    #[test]
    fn session_info_tolerates_absent_or_null_permissions() {
        for value in [
            json!({"id": "ses_1"}),
            json!({"id": "ses_1", "permissions": null}),
        ] {
            let info: SessionInfo = serde_json::from_value(value).expect("deserialize");
            assert!(info.permissions.is_none());
        }
    }

    #[test]
    fn saved_permission_tolerates_missing_fields() {
        let saved: SavedPermission =
            serde_json::from_value(json!({"id": "per_1"})).expect("deserialize");
        assert_eq!(saved.id, "per_1");
        assert_eq!(saved.project_id, None);
        assert_eq!(saved.updated_at(), None);
    }

    #[test]
    fn form_info_parses_options_and_booleans() {
        let form: FormInfo = serde_json::from_value(json!({
            "id": "frm_1",
            "sessionID": "ses_1",
            "title": "Deploy?",
            "metadata": {"source": "agent"},
            "fields": [
                {
                    "key": "target",
                    "type": "string",
                    "title": "Target",
                    "description": "Where to deploy",
                    "options": [
                        {"value": "staging", "label": "Staging"},
                        {"value": "prod", "label": "Production", "description": "careful"}
                    ]
                },
                {"key": "confirm", "type": "boolean", "title": "Confirm"}
            ]
        }))
        .expect("deserialize");

        assert_eq!(form.id, "frm_1");
        assert_eq!(form.session(), "ses_1");
        assert_eq!(form.title(), "Deploy?");
        assert_eq!(form.fields.len(), 2);
        let target = &form.fields[0];
        assert_eq!(target.kind(), "string");
        assert_eq!(target.label(), "Target");
        assert_eq!(target.options.len(), 2);
        assert_eq!(target.options[1].value, "prod");
        assert_eq!(target.options[1].label(), "Production");
        assert_eq!(target.options[1].description.as_deref(), Some("careful"));
        let confirm = &form.fields[1];
        assert_eq!(confirm.kind(), "boolean");
        assert!(confirm.options.is_empty());
    }

    #[test]
    fn form_option_label_falls_back_to_value() {
        let option: FormOption =
            serde_json::from_value(json!({"value": "staging"})).expect("deserialize");
        assert_eq!(option.label(), "staging");
    }

    #[test]
    fn form_info_tolerates_unknown_and_missing_fields() {
        let form: FormInfo = serde_json::from_value(json!({
            "id": "frm_1",
            "extra": {"deeply": [1, 2, 3]},
            "fields": [{"key": "note", "type": "string", "unknown": true}]
        }))
        .expect("deserialize");
        assert_eq!(form.session(), "");
        assert_eq!(form.title(), "question");
        assert_eq!(form.metadata, Value::Null);
        assert_eq!(form.fields.len(), 1);
        assert_eq!(form.fields[0].kind(), "string");
        assert_eq!(form.fields[0].label(), "note");
        assert!(form.fields[0].description.is_none());
        assert!(!form.fields[0].required);
        assert!(!form.fields[0].hidden);
        assert!(!form.fields[0].custom);
        assert!(form.fields[0].url.is_none());
        assert!(form.fields[0].when.is_empty());
        assert!(!form.has_external());
        assert_eq!(form.visible_fields().count(), 1);
    }

    #[test]
    fn form_field_parses_required_hidden_custom_url_and_when() {
        let form: FormInfo = serde_json::from_value(json!({
            "id": "frm_1",
            "fields": [
                {"key": "ack", "type": "external", "url": "https://example.test/oauth"},
                {
                    "key": "note",
                    "type": "string",
                    "required": true,
                    "hidden": true,
                    "custom": true
                },
                {
                    "key": "other",
                    "type": "string",
                    "when": [{"key": "note", "op": "neq", "value": "x"}]
                }
            ]
        }))
        .expect("deserialize");

        let external = &form.fields[0];
        assert!(external.is_external());
        assert_eq!(external.url.as_deref(), Some("https://example.test/oauth"));
        assert!(!external.required);

        let note = &form.fields[1];
        assert!(note.required);
        assert!(note.hidden);
        assert!(note.custom);
        assert!(!note.is_external());

        let when = &form.fields[2].when;
        assert_eq!(when.len(), 1);
        assert_eq!(when[0].key, "note");
        assert_eq!(when[0].op, "neq");
        assert_eq!(when[0].value, json!("x"));

        assert!(form.has_external());
        assert_eq!(
            form.visible_fields().count(),
            2,
            "the hidden field is skipped"
        );
    }

    #[test]
    fn form_field_parses_defaults_of_every_scalar_shape() {
        let form: FormInfo = serde_json::from_value(json!({
            "id": "frm_1",
            "fields": [
                {"key": "note", "type": "string", "default": "hello"},
                {"key": "confirm", "type": "boolean", "default": false},
                {"key": "tags", "type": "multiselect", "default": ["a", "b"]},
                {"key": "ratio", "type": "number", "default": 0.5},
                {"key": "count", "type": "integer", "default": 0},
                {"key": "plain", "type": "string"},
                {"key": "nul", "type": "string", "default": null}
            ]
        }))
        .expect("deserialize");

        assert_eq!(form.fields[0].default, Some(json!("hello")));
        assert_eq!(
            form.fields[1].default,
            Some(json!(false)),
            "a false default is a default"
        );
        assert_eq!(form.fields[2].default, Some(json!(["a", "b"])));
        assert_eq!(form.fields[3].default, Some(json!(0.5)));
        assert_eq!(
            form.fields[4].default,
            Some(json!(0)),
            "a zero default is a default"
        );
        assert_eq!(form.fields[5].default, None);
        assert_eq!(form.fields[6].default, None, "null is no default");
    }

    #[test]
    fn form_condition_matches_scalars_arrays_and_missing_answers() {
        let eq = FormCondition {
            key: "k".to_string(),
            op: "eq".to_string(),
            value: json!("a"),
        };
        assert!(eq.matches(Some(&json!("a"))));
        assert!(!eq.matches(Some(&json!("b"))));
        assert!(
            !eq.matches(None),
            "an unanswered field does not equal a value"
        );
        assert!(
            eq.matches(Some(&json!(["a", "b"]))),
            "arrays match by member"
        );

        let neq = FormCondition {
            op: "neq".to_string(),
            ..eq.clone()
        };
        assert!(neq.matches(None));
        assert!(!neq.matches(Some(&json!("a"))));
        assert!(neq.matches(Some(&json!("b"))));
    }

    #[test]
    fn form_fields_accept_a_map_keyed_by_field_key() {
        let form: FormInfo = serde_json::from_value(json!({
            "id": "frm_1",
            "fields": {
                "note": {"type": "string", "title": "Note"},
                "count": {"key": "count", "type": "integer"}
            }
        }))
        .expect("deserialize");
        assert_eq!(form.fields.len(), 2);
        let mut keys: Vec<&str> = form.fields.iter().map(|field| field.key.as_str()).collect();
        keys.sort();
        assert_eq!(keys, vec!["count", "note"]);
    }

    #[test]
    fn form_info_defaults_missing_fields() {
        let form: FormInfo = serde_json::from_value(json!({"id": "frm_1"})).expect("deserialize");
        assert!(form.fields.is_empty());
        assert_eq!(form.title(), "question");
    }

    #[test]
    fn resource_items_lists_each_entry() {
        assert_eq!(resource_items(&json!(["a", "b"])), vec!["a", "b"]);
        assert_eq!(resource_items(&json!("one")), vec!["one"]);
        assert!(resource_items(&json!(null)).is_empty());
    }

    #[test]
    fn query_values_are_percent_encoded() {
        assert_eq!(encode_query("plain-1.0_x~"), "plain-1.0_x~");
        assert_eq!(encode_query("a b&c/d"), "a%20b%26c%2Fd");
    }

    #[test]
    fn stats_path_without_filters_has_no_query() {
        assert_eq!(
            stats_path(&StatsQuery::default()),
            "/api/experimental/session/stats"
        );
    }

    #[test]
    fn stats_path_encodes_filters_in_stable_order() {
        let query = StatsQuery {
            from: Some(1_700_000_000_000),
            to: Some(1_700_100_000_000),
            project: Some("prj a".to_string()),
            timezone: Some("Europe/Berlin".to_string()),
            tools: Some("summary".to_string()),
        };
        assert_eq!(
            query.query_string(),
            "from=1700000000000&to=1700100000000&project=prj%20a&timezone=Europe%2FBerlin&tools=summary"
        );
        assert_eq!(
            stats_path(&query),
            "/api/experimental/session/stats?from=1700000000000&to=1700100000000&project=prj%20a&timezone=Europe%2FBerlin&tools=summary"
        );
    }

    #[test]
    fn stats_path_skips_empty_values() {
        let query = StatsQuery {
            from: Some(5),
            project: Some(String::new()),
            ..StatsQuery::default()
        };
        assert_eq!(query.query_string(), "from=5");
    }

    #[test]
    fn export_path_adds_sanitize_flag_only_when_asked() {
        assert_eq!(
            export_path("ses_1", false),
            "/api/experimental/session/ses_1/export"
        );
        assert_eq!(
            export_path("ses_1", true),
            "/api/experimental/session/ses_1/export?sanitize=true"
        );
    }

    #[test]
    fn instructions_path_targets_entries() {
        assert_eq!(
            instructions_path("ses_1"),
            "/api/experimental/session/ses_1/instructions/entries"
        );
    }

    #[test]
    fn instruction_entries_decode_and_render_lines() {
        let entries: Vec<InstructionEntry> = serde_json::from_value(json!([
            {"key": "AGENTS.md", "value": "be brief"},
            {"key": "extra", "value": {"a": 1}},
            {"key": "missing"}
        ]))
        .expect("deserialize");
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].key, "AGENTS.md");
        assert_eq!(entries[0].line(), "AGENTS.md: be brief");
        assert_eq!(entries[1].line(), r#"extra: {"a":1}"#);
        assert_eq!(entries[2].line(), "missing: -");
    }
}
