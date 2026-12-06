//! Project settings stored as jarvisd config.
//!
//! Each project is a JSON file at `projects/<id>/config.json` under the
//! daemon data directory (`--data-dir`). The file holds the project name,
//! git remotes, and the default model gateway. `GET` returns that file when
//! it is present. A missing file is reported as missing with empty fields;
//! this route does not invent a name, a remote, or a gateway. `POST` replaces
//! the file. Adapters do not write it, and the route does not append events.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use axum::extract::Path as UrlPath;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;

static CONFIG_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

/// `GET` and `POST /v1/projects/{id}/settings`.
pub fn router() -> Router {
    Router::new().route(
        "/v1/projects/{id}/settings",
        get(get_settings).post(save_settings),
    )
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct ProjectConfig {
    name: String,
    remotes: Vec<Remote>,
    default_model_gateway: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Remote {
    name: String,
    url: String,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct SettingsDocument {
    project_id: String,
    exists: bool,
    source: &'static str,
    config_path: String,
    name: String,
    remotes: Vec<Remote>,
    default_model_gateway: String,
}

enum SettingsFailure {
    InvalidProjectId(String),
    InvalidSettings(String),
    InvalidConfig(String),
    Io(String),
}

impl SettingsFailure {
    fn into_response(self) -> axum::response::Response {
        let (status, code, message) = match self {
            Self::InvalidProjectId(message) => {
                (StatusCode::BAD_REQUEST, "invalid_project_id", message)
            }
            Self::InvalidSettings(message) => {
                (StatusCode::BAD_REQUEST, "invalid_settings", message)
            }
            Self::InvalidConfig(message) => (StatusCode::CONFLICT, "invalid_config", message),
            Self::Io(message) => (StatusCode::INTERNAL_SERVER_ERROR, "config_io", message),
        };
        (status, Json(json!({"error": code, "message": message}))).into_response()
    }
}

async fn get_settings(UrlPath(id): UrlPath<String>) -> axum::response::Response {
    let data_dir = match crate::board_route::data_dir() {
        Ok(data_dir) => data_dir,
        Err(message) => {
            return SettingsFailure::Io(message).into_response();
        }
    };
    match with_lock(|| load_settings(&data_dir, &id)) {
        Ok(document) => (StatusCode::OK, Json(document)).into_response(),
        Err(err) => err.into_response(),
    }
}

async fn save_settings(
    UrlPath(id): UrlPath<String>,
    Json(config): Json<ProjectConfig>,
) -> axum::response::Response {
    let data_dir = match crate::board_route::data_dir() {
        Ok(data_dir) => data_dir,
        Err(message) => {
            return SettingsFailure::Io(message).into_response();
        }
    };
    match with_lock(|| store_settings(&data_dir, &id, config)) {
        Ok(document) => (StatusCode::OK, Json(document)).into_response(),
        Err(err) => err.into_response(),
    }
}

fn with_lock<T>(body: impl FnOnce() -> T) -> T {
    let mutex = CONFIG_LOCK.get_or_init(|| Mutex::new(()));
    let _guard = mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    body()
}

fn load_settings(data_dir: &Path, project_id: &str) -> Result<SettingsDocument, SettingsFailure> {
    let id = validate_project_id(project_id)?;
    let path = config_path(data_dir, id);
    let relative = relative_config_path(id);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(missing_document(id, relative));
        }
        Err(err) => {
            return Err(SettingsFailure::Io(format!(
                "cannot read {relative}: {err}"
            )));
        }
    };
    let parsed: ProjectConfig = serde_json::from_str(&text)
        .map_err(|err| SettingsFailure::InvalidConfig(format!("{relative}: {err}")))?;
    let config = normalize(parsed).map_err(|err| match err {
        SettingsFailure::InvalidSettings(message) => {
            SettingsFailure::InvalidConfig(format!("{relative}: {message}"))
        }
        other => other,
    })?;
    Ok(document_from_config(id, relative, config))
}

fn store_settings(
    data_dir: &Path,
    project_id: &str,
    config: ProjectConfig,
) -> Result<SettingsDocument, SettingsFailure> {
    let id = validate_project_id(project_id)?;
    let config = normalize(config)?;
    let path = config_path(data_dir, id);
    let relative = relative_config_path(id);
    let bytes =
        serde_json::to_vec_pretty(&config).map_err(|err| SettingsFailure::Io(err.to_string()))?;
    let mut bytes = bytes;
    bytes.push(b'\n');
    write_atomic(&path, &bytes).map_err(SettingsFailure::Io)?;
    Ok(document_from_config(id, relative, config))
}

fn missing_document(project_id: &str, config_path: String) -> SettingsDocument {
    SettingsDocument {
        project_id: project_id.to_owned(),
        exists: false,
        source: "missing",
        config_path,
        name: String::new(),
        remotes: Vec::new(),
        default_model_gateway: String::new(),
    }
}

fn document_from_config(
    project_id: &str,
    config_path: String,
    config: ProjectConfig,
) -> SettingsDocument {
    SettingsDocument {
        project_id: project_id.to_owned(),
        exists: true,
        source: "file",
        config_path,
        name: config.name,
        remotes: config.remotes,
        default_model_gateway: config.default_model_gateway,
    }
}

fn config_path(data_dir: &Path, project_id: &str) -> PathBuf {
    data_dir
        .join("projects")
        .join(project_id)
        .join("config.json")
}

fn relative_config_path(project_id: &str) -> String {
    format!("projects/{project_id}/config.json")
}

fn validate_project_id(project_id: &str) -> Result<&str, SettingsFailure> {
    if valid_project_id(project_id) {
        Ok(project_id)
    } else {
        Err(SettingsFailure::InvalidProjectId(
            "project id must be 1 to 64 characters of letters, numbers, '.', '_' or '-' and must not contain '..'".to_owned(),
        ))
    }
}

fn valid_project_id(id: &str) -> bool {
    if id.is_empty()
        || id.len() > 64
        || id.contains("..")
        || id.starts_with('.')
        || id.ends_with('.')
    {
        return false;
    }
    let mut chars = id.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphanumeric()
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' || ch == '-')
}

fn normalize(config: ProjectConfig) -> Result<ProjectConfig, SettingsFailure> {
    let name = config.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err(SettingsFailure::InvalidSettings(
            "name must be 1 to 80 characters without control characters".to_owned(),
        ));
    }
    if config.remotes.len() > 32 {
        return Err(SettingsFailure::InvalidSettings(
            "a project can store at most 32 remotes".to_owned(),
        ));
    }
    let mut seen = BTreeSet::new();
    let mut remotes = Vec::with_capacity(config.remotes.len());
    for remote in config.remotes {
        let name = remote.name.trim().to_owned();
        let url = remote.url.trim().to_owned();
        if !valid_remote_name(&name) {
            return Err(SettingsFailure::InvalidSettings(format!(
                "remote name '{name}' must be 1 to 64 letters, numbers, '.', '_' or '-'"
            )));
        }
        if !valid_remote_url(&url) {
            return Err(SettingsFailure::InvalidSettings(format!(
                "remote '{name}' needs a url without spaces"
            )));
        }
        if !seen.insert(name.clone()) {
            return Err(SettingsFailure::InvalidSettings(format!(
                "duplicate remote '{name}'"
            )));
        }
        remotes.push(Remote { name, url });
    }
    let default_model_gateway = config.default_model_gateway.trim().to_owned();
    if !valid_gateway(&default_model_gateway) {
        return Err(SettingsFailure::InvalidSettings(
            "default model gateway must be empty, an http(s) URL, or host:port".to_owned(),
        ));
    }
    Ok(ProjectConfig {
        name,
        remotes,
        default_model_gateway,
    })
}

fn valid_remote_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 64 || name.contains("..") {
        return false;
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphanumeric()
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' || ch == '-')
}

fn valid_remote_url(url: &str) -> bool {
    !url.is_empty()
        && url.len() <= 2048
        && url
            .chars()
            .all(|ch| !ch.is_whitespace() && !ch.is_control())
        && (url.contains(':') || url.contains('/'))
}

fn valid_gateway(value: &str) -> bool {
    if value.is_empty() {
        return true;
    }
    if value.len() > 2048
        || value
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return false;
    }
    if let Some(rest) = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))
    {
        let host = rest.split(['/', '?', '#']).next().unwrap_or("");
        return !host.is_empty();
    }
    let Some((host, port)) = value.rsplit_once(':') else {
        return false;
    };
    let bracketed = host.starts_with('[') && host.ends_with(']');
    if host.is_empty() || (host.contains(':') && !bracketed) {
        return false;
    }
    match port.parse::<u16>() {
        Ok(port) => port != 0,
        Err(_) => false,
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let Some(parent) = path.parent() else {
        return Err("config path has no parent".to_owned());
    };
    std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    let tmp = path.with_extension("json.tmp");
    let write_result = (|| {
        let mut file = std::fs::File::create(&tmp).map_err(|err| err.to_string())?;
        file.write_all(bytes).map_err(|err| err.to_string())?;
        file.sync_all().map_err(|err| err.to_string())?;
        Ok(())
    })();
    if let Err(err) = write_result {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    std::fs::rename(&tmp, path).map_err(|err| {
        let _ = std::fs::remove_file(&tmp);
        err.to_string()
    })
}
