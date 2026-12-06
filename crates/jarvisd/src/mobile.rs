//! Mobile pairing and the phone board / approvals stubs (PRD E10, FR-19.1).
//!
//! The desktop, holding an org token, mints a one-time code. The phone redeems
//! that code for a device token. `GET /v1/mobile/projects/{id}/board` is the
//! desktop board projection plus `"surface":"mobile"`. Approvals are read off
//! that projection. `POST .../approvals/{card_id}` answers `501` with
//! `"status":"stub"` and does not append an event.
//!
//! Pairing rows live in `<data>/mobile.sqlite`, separate from the append-only
//! event log. Voice is not part of this scaffold.

use std::io::Read;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::extract::Path as UrlPath;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rusqlite::{params, Connection};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const ORG_TOKENS_ENV: &str = "JARVIS_ORG_TOKENS";
const DEFAULT_TTL_MS: u64 = 5 * 60 * 1000;
const MAX_TTL_MS: u64 = 15 * 60 * 1000;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS pairing_codes (
    code TEXT PRIMARY KEY NOT NULL,
    org_id TEXT NOT NULL,
    host TEXT NOT NULL,
    expires_at_ms INTEGER NOT NULL,
    redeemed_at_ms INTEGER
);
CREATE TABLE IF NOT EXISTS devices (
    id TEXT PRIMARY KEY NOT NULL,
    org_id TEXT NOT NULL,
    label TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    created_at_ms INTEGER NOT NULL,
    revoked_at_ms INTEGER
);
";

pub fn router() -> Router {
    Router::new()
        .route("/v1/mobile/pairings", post(mint_pairing))
        .route("/v1/mobile/pairings/{code}/redeem", post(redeem_pairing))
        .route("/v1/mobile/devices", get(list_devices))
        .route(
            "/v1/mobile/devices/{id}",
            axum::routing::delete(revoke_device),
        )
        .route("/v1/mobile/projects/{id}/board", get(mobile_board))
        .route("/v1/mobile/projects/{id}/approvals", get(list_approvals))
        .route(
            "/v1/mobile/projects/{id}/approvals/{card_id}",
            post(decide_approval),
        )
}

#[derive(Deserialize)]
struct MintBody {
    org_id: String,
    host: String,
    #[serde(default)]
    ttl_ms: Option<u64>,
}

#[derive(Deserialize)]
struct RedeemBody {
    label: String,
}

#[derive(Deserialize)]
struct DecisionBody {
    decision: String,
    kind: String,
    #[serde(default)]
    reply: Option<String>,
}

struct Store {
    conn: Mutex<Connection>,
}

struct Device {
    org_id: String,
}

enum RedeemFail {
    NotFound,
    Expired,
    Used,
    BadLabel,
    Store(String),
}

fn store() -> Result<Arc<Store>, String> {
    static OPEN: OnceLock<Arc<Store>> = OnceLock::new();
    if let Some(store) = OPEN.get() {
        return Ok(Arc::clone(store));
    }
    let dir = crate::board_route::data_dir()?;
    let opened = Store::open(dir.join("mobile.sqlite"))?;
    let _ = OPEN.set(Arc::clone(&opened));
    Ok(Arc::clone(
        OPEN.get().expect("pairing store was just opened"),
    ))
}

impl Store {
    fn open(path: PathBuf) -> Result<Arc<Self>, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("cannot create {}: {err}", parent.display()))?;
        }
        let conn = Connection::open(&path)
            .map_err(|err| format!("cannot open {}: {err}", path.display()))?;
        conn.busy_timeout(Duration::from_secs(5))
            .map_err(|err| err.to_string())?;
        conn.execute_batch(SCHEMA).map_err(|err| err.to_string())?;
        Ok(Arc::new(Store {
            conn: Mutex::new(conn),
        }))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn mint(&self, org_id: &str, host: &str, ttl_ms: u64, now_ms: i64) -> Result<Value, String> {
        let expires_at_ms = now_ms
            .checked_add(i64::try_from(ttl_ms).map_err(|err| err.to_string())?)
            .ok_or_else(|| "ttl_ms overflows the clock".to_owned())?;
        let mut conn = self.lock();
        let tx = conn.transaction().map_err(|err| err.to_string())?;
        let mut code = String::new();
        let mut stored = false;
        for _ in 0..4 {
            code = random_hex(16)?;
            let inserted = tx.execute(
                "INSERT INTO pairing_codes (code, org_id, host, expires_at_ms, redeemed_at_ms)
                 VALUES (?1, ?2, ?3, ?4, NULL)",
                params![code, org_id, host, expires_at_ms],
            );
            match inserted {
                Ok(1) => {
                    stored = true;
                    break;
                }
                Ok(_) => return Err("pairing code was not stored".to_owned()),
                Err(rusqlite::Error::SqliteFailure(err, _))
                    if err.code == rusqlite::ErrorCode::ConstraintViolation =>
                {
                    continue;
                }
                Err(err) => return Err(err.to_string()),
            }
        }
        if !stored {
            return Err("pairing code was not stored".to_owned());
        }
        tx.commit().map_err(|err| err.to_string())?;
        let qr_payload = qr_payload(host, &code);
        Ok(json!({
            "code": code,
            "org_id": org_id,
            "host": host,
            "expires_at_ms": expires_at_ms,
            "qr_payload": qr_payload,
        }))
    }

    fn redeem(&self, code: &str, label: &str, now_ms: i64) -> Result<Value, RedeemFail> {
        let label = parse_label(label).map_err(|_| RedeemFail::BadLabel)?;
        let mut conn = self.lock();
        let tx = conn
            .transaction()
            .map_err(|err| RedeemFail::Store(err.to_string()))?;
        let row = tx.query_row(
            "SELECT org_id, expires_at_ms, redeemed_at_ms FROM pairing_codes WHERE code = ?1",
            [code],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, Option<i64>>(2)?,
                ))
            },
        );
        let (org_id, expires_at_ms, redeemed_at_ms) = match row {
            Ok(row) => row,
            Err(rusqlite::Error::QueryReturnedNoRows) => return Err(RedeemFail::NotFound),
            Err(err) => return Err(RedeemFail::Store(err.to_string())),
        };
        if redeemed_at_ms.is_some() {
            return Err(RedeemFail::Used);
        }
        if now_ms >= expires_at_ms {
            return Err(RedeemFail::Expired);
        }
        let device_id = format!("d-{}", random_hex(8).map_err(RedeemFail::Store)?);
        let token = random_hex(32).map_err(RedeemFail::Store)?;
        let token_hash = hash_token(&token);
        tx.execute(
            "INSERT INTO devices (id, org_id, label, token_hash, created_at_ms, revoked_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, NULL)",
            params![device_id, org_id, label, token_hash, now_ms],
        )
        .map_err(|err| RedeemFail::Store(err.to_string()))?;
        tx.execute(
            "UPDATE pairing_codes SET redeemed_at_ms = ?1 WHERE code = ?2",
            params![now_ms, code],
        )
        .map_err(|err| RedeemFail::Store(err.to_string()))?;
        tx.commit()
            .map_err(|err| RedeemFail::Store(err.to_string()))?;
        Ok(json!({
            "device_id": device_id,
            "token": token,
            "org_id": org_id,
            "label": label,
        }))
    }

    fn devices_for(&self, org_id: &str) -> Result<Vec<Value>, String> {
        let conn = self.lock();
        let mut stmt = conn
            .prepare(
                "SELECT id, org_id, label, created_at_ms, revoked_at_ms
                 FROM devices WHERE org_id = ?1 ORDER BY created_at_ms ASC, id ASC",
            )
            .map_err(|err| err.to_string())?;
        let rows = stmt
            .query_map([org_id], |row| {
                Ok(json!({
                    "id": row.get::<_, String>(0)?,
                    "org_id": row.get::<_, String>(1)?,
                    "label": row.get::<_, String>(2)?,
                    "created_at_ms": row.get::<_, i64>(3)?,
                    "revoked": row.get::<_, Option<i64>>(4)?.is_some(),
                }))
            })
            .map_err(|err| err.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|err| err.to_string())
    }

    fn revoke(&self, id: &str, org_id: &str, now_ms: i64) -> Result<bool, String> {
        let conn = self.lock();
        let changed = conn
            .execute(
                "UPDATE devices SET revoked_at_ms = COALESCE(revoked_at_ms, ?1)
                 WHERE id = ?2 AND org_id = ?3",
                params![now_ms, id, org_id],
            )
            .map_err(|err| err.to_string())?;
        Ok(changed == 1)
    }

    fn device_for_token(&self, token: &str) -> Result<Option<Device>, String> {
        let conn = self.lock();
        let row = conn.query_row(
            "SELECT org_id FROM devices WHERE token_hash = ?1 AND revoked_at_ms IS NULL",
            [hash_token(token)],
            |row| {
                Ok(Device {
                    org_id: row.get(0)?,
                })
            },
        );
        match row {
            Ok(device) => Ok(Some(device)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(err) => Err(err.to_string()),
        }
    }
}

async fn mint_pairing(headers: HeaderMap, Json(body): Json<MintBody>) -> Response {
    let Some(org) = operator_org(&headers) else {
        return json_status(StatusCode::UNAUTHORIZED, json!({"error": "unauthorized"}));
    };
    let Ok(org_id) = parse_org(&body.org_id) else {
        return json_status(
            StatusCode::BAD_REQUEST,
            json!({"error": "org_id is invalid"}),
        );
    };
    if org_id != org {
        return json_status(StatusCode::NOT_FOUND, json!({"error": "not found"}));
    }
    let Ok(host) = parse_host(&body.host) else {
        return json_status(
            StatusCode::BAD_REQUEST,
            json!({"error": "host must be an http or https URL"}),
        );
    };
    let ttl_ms = match body.ttl_ms {
        None => DEFAULT_TTL_MS,
        Some(ttl) if (1..=MAX_TTL_MS).contains(&ttl) => ttl,
        Some(_) => {
            return json_status(
                StatusCode::BAD_REQUEST,
                json!({"error": "ttl_ms is invalid"}),
            );
        }
    };
    let store = match store() {
        Ok(store) => store,
        Err(err) => return json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
    };
    match store.mint(&org_id, &host, ttl_ms, now_ms()) {
        Ok(body) => json_status(StatusCode::CREATED, body),
        Err(err) => json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
    }
}

async fn redeem_pairing(UrlPath(code): UrlPath<String>, Json(body): Json<RedeemBody>) -> Response {
    let store = match store() {
        Ok(store) => store,
        Err(err) => return json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
    };
    match store.redeem(&code, &body.label, now_ms()) {
        Ok(body) => json_status(StatusCode::CREATED, body),
        Err(RedeemFail::NotFound) => json_status(
            StatusCode::NOT_FOUND,
            json!({"error": "pairing code not found"}),
        ),
        Err(RedeemFail::Expired) => json_status(
            StatusCode::CONFLICT,
            json!({"error": "pairing code expired"}),
        ),
        Err(RedeemFail::Used) => json_status(
            StatusCode::CONFLICT,
            json!({"error": "pairing code already used"}),
        ),
        Err(RedeemFail::BadLabel) => json_status(
            StatusCode::BAD_REQUEST,
            json!({"error": "label is invalid"}),
        ),
        Err(RedeemFail::Store(err)) => {
            json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err}))
        }
    }
}

async fn list_devices(headers: HeaderMap) -> Response {
    let Some(org) = operator_org(&headers) else {
        return json_status(StatusCode::UNAUTHORIZED, json!({"error": "unauthorized"}));
    };
    let store = match store() {
        Ok(store) => store,
        Err(err) => return json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
    };
    match store.devices_for(&org) {
        Ok(devices) => json_status(StatusCode::OK, json!({"devices": devices})),
        Err(err) => json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
    }
}

async fn revoke_device(headers: HeaderMap, UrlPath(id): UrlPath<String>) -> Response {
    let Some(org) = operator_org(&headers) else {
        return json_status(StatusCode::UNAUTHORIZED, json!({"error": "unauthorized"}));
    };
    let store = match store() {
        Ok(store) => store,
        Err(err) => return json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
    };
    match store.revoke(&id, &org, now_ms()) {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => json_status(StatusCode::NOT_FOUND, json!({"error": "not found"})),
        Err(err) => json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
    }
}

async fn mobile_board(headers: HeaderMap, UrlPath(project_id): UrlPath<String>) -> Response {
    let device = match require_device(&headers) {
        Ok(device) => device,
        Err(response) => return response,
    };
    if let Err(response) = project_visible(&project_id, &device.org_id) {
        return response;
    }
    match crate::board_route::board_document(&project_id) {
        Ok(mut document) => {
            if let Some(object) = document.as_object_mut() {
                object.insert("surface".to_owned(), json!("mobile"));
            }
            json_status(StatusCode::OK, document)
        }
        Err(err) => json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
    }
}

async fn list_approvals(headers: HeaderMap, UrlPath(project_id): UrlPath<String>) -> Response {
    let device = match require_device(&headers) {
        Ok(device) => device,
        Err(response) => return response,
    };
    if let Err(response) = project_visible(&project_id, &device.org_id) {
        return response;
    }
    match approvals_for(&project_id) {
        Ok(approvals) => json_status(StatusCode::OK, json!({"approvals": approvals})),
        Err(err) => json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
    }
}

async fn decide_approval(
    headers: HeaderMap,
    UrlPath((project_id, card_id)): UrlPath<(String, String)>,
    Json(body): Json<DecisionBody>,
) -> Response {
    let device = match require_device(&headers) {
        Ok(device) => device,
        Err(response) => return response,
    };
    let decision = body.decision.as_str();
    if !matches!(decision, "approve" | "deny" | "reply") {
        return json_status(
            StatusCode::BAD_REQUEST,
            json!({"error": "decision is invalid"}),
        );
    }
    if !matches!(body.kind.as_str(), "needs_input" | "merge") {
        return json_status(StatusCode::BAD_REQUEST, json!({"error": "kind is invalid"}));
    }
    if decision == "reply" && body.reply.as_deref().unwrap_or("").trim().is_empty() {
        return json_status(StatusCode::BAD_REQUEST, json!({"error": "reply is empty"}));
    }
    if let Err(response) = project_visible(&project_id, &device.org_id) {
        return response;
    }
    let approvals = match approvals_for(&project_id) {
        Ok(approvals) => approvals,
        Err(err) => return json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
    };
    let listed = approvals.iter().any(|approval| {
        approval.get("card_id").and_then(Value::as_str) == Some(card_id.as_str())
            && approval.get("kind").and_then(Value::as_str) == Some(body.kind.as_str())
    });
    if !listed {
        return json_status(
            StatusCode::NOT_FOUND,
            json!({"error": "approval not found"}),
        );
    }
    // Intentional stub: no event is appended and the agent is not contacted.
    json_status(
        StatusCode::NOT_IMPLEMENTED,
        json!({
            "status": "stub",
            "implemented": false,
            "effect": "not_applied",
            "project_id": project_id,
            "card_id": card_id,
            "decision": body.decision,
            "kind": body.kind,
        }),
    )
}

fn approvals_for(project_id: &str) -> Result<Vec<Value>, String> {
    let board = crate::board_route::board_document(project_id)?;
    let mut approvals = Vec::new();
    let lanes = board
        .get("lanes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for lane in lanes {
        let name = lane.get("lane").and_then(Value::as_str).unwrap_or("");
        let cards = lane
            .get("cards")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for card in cards {
            if name == "needs_you" {
                approvals.push(json!({
                    "project_id": project_id,
                    "card_id": card.get("id").cloned().unwrap_or(Value::Null),
                    "kind": "needs_input",
                    "title": card.get("title").cloned().unwrap_or(Value::Null),
                    "lane": name,
                    "reason": card.get("needs_input").cloned().unwrap_or(Value::Null),
                }));
            } else if name == "ready_to_merge" && card.get("ci_passed") == Some(&Value::Bool(true))
            {
                approvals.push(json!({
                    "project_id": project_id,
                    "card_id": card.get("id").cloned().unwrap_or(Value::Null),
                    "kind": "merge",
                    "title": card.get("title").cloned().unwrap_or(Value::Null),
                    "lane": name,
                    "reason": "CI is green",
                    "ci_passed": true,
                }));
            }
        }
    }
    Ok(approvals)
}

fn project_visible(project_id: &str, org_id: &str) -> Result<(), Response> {
    let orgs = crate::board_route::project_orgs(project_id)
        .map_err(|err| json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})))?;
    if orgs.iter().any(|seen| seen != org_id) {
        Err(json_status(
            StatusCode::NOT_FOUND,
            json!({"error": "not found"}),
        ))
    } else {
        Ok(())
    }
}

fn require_device(headers: &HeaderMap) -> Result<Device, Response> {
    let Some(token) = bearer(headers) else {
        return Err(json_status(
            StatusCode::UNAUTHORIZED,
            json!({"error": "unauthorized"}),
        ));
    };
    let store = store()
        .map_err(|err| json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})))?;
    match store.device_for_token(&token) {
        Ok(Some(device)) => Ok(device),
        Ok(None) => Err(json_status(
            StatusCode::UNAUTHORIZED,
            json!({"error": "unauthorized"}),
        )),
        Err(err) => Err(json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({"error": err}),
        )),
    }
}

fn operator_org(headers: &HeaderMap) -> Option<String> {
    let token = bearer(headers)?;
    org_tokens().get(&token).cloned()
}

fn org_tokens() -> std::collections::HashMap<String, String> {
    let Ok(raw) = std::env::var(ORG_TOKENS_ENV) else {
        return std::collections::HashMap::new();
    };
    let mut tokens = std::collections::HashMap::new();
    for pair in raw.split(',') {
        let Some((token, org)) = pair.split_once('=') else {
            continue;
        };
        let token = token.trim();
        let org = org.trim();
        if token.is_empty() || org.is_empty() {
            continue;
        }
        tokens.insert(token.to_owned(), org.to_owned());
    }
    tokens
}

fn bearer(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let mut parts = value.split_whitespace();
    let scheme = parts.next()?;
    let token = parts.next()?;
    if parts.next().is_some() || !scheme.eq_ignore_ascii_case("bearer") || token.is_empty() {
        return None;
    }
    Some(token.to_owned())
}

fn parse_org(raw: &str) -> Result<String, ()> {
    let raw = raw.trim();
    if raw.is_empty()
        || raw.len() > 128
        || !raw
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err(());
    }
    Ok(raw.to_owned())
}

fn parse_host(raw: &str) -> Result<String, ()> {
    let raw = raw.trim();
    let rest = if let Some(rest) = raw.strip_prefix("https://") {
        rest
    } else if let Some(rest) = raw.strip_prefix("http://") {
        rest
    } else {
        return Err(());
    };
    if rest.is_empty() || rest.starts_with('/') || rest.contains(char::is_whitespace) {
        return Err(());
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err(());
    }
    Ok(raw.to_owned())
}

fn parse_label(raw: &str) -> Result<String, ()> {
    let raw = raw.trim();
    if raw.is_empty() || raw.chars().count() > 80 {
        return Err(());
    }
    Ok(raw.to_owned())
}

fn qr_payload(host: &str, code: &str) -> String {
    format!(
        "jarvis://pair?host={}&code={}",
        percent_encode(host),
        percent_encode(code)
    )
}

fn percent_encode(raw: &str) -> String {
    let mut out = String::new();
    for byte in raw.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(byte));
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn hash_token(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

fn random_hex(nbytes: usize) -> Result<String, String> {
    let mut buf = vec![0_u8; nbytes];
    let mut file = std::fs::File::open("/dev/urandom").map_err(|err| err.to_string())?;
    file.read_exact(&mut buf).map_err(|err| err.to_string())?;
    Ok(hex::encode(buf))
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn json_status(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr_payload_is_a_jarvis_pair_url_with_the_host_and_code() {
        let payload = qr_payload("http://127.0.0.1:7341", "abc");
        assert_eq!(
            payload,
            "jarvis://pair?host=http%3A%2F%2F127.0.0.1%3A7341&code=abc"
        );
        assert!(payload.starts_with("jarvis://pair?"));
    }

    #[test]
    fn host_must_be_http_or_https() {
        assert!(parse_host("http://127.0.0.1:7341").is_ok());
        assert!(parse_host("https://phone.example/jarvis").is_ok());
        assert!(parse_host("ftp://127.0.0.1").is_err());
        assert!(parse_host("jarvis://pair").is_err());
        assert!(parse_host("http://").is_err());
    }
}
