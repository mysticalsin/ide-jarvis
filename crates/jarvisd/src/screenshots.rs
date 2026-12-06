//! Attach a local image to a card.
//!
//! `POST /v1/cards/{id}/screenshots` checks the bytes are a PNG, JPEG, GIF, or
//! WebP, stores them under `<data>/screenshots/<card>/<artifact>`, and appends
//! `screenshot_attached`. The event carries the pointer. The board projects
//! that pointer and does not move the lane.
//!
//! `source` `local` is a file the operator attached. `source` `mock` is a
//! stand-in the caller labeled as not captured from a screen. This route does
//! not capture the screen.

use std::io::Read;
use std::path::{Path, PathBuf};

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path as UrlPath, Query};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use jarvis_board::ScreenshotRef;
use serde::Deserialize;
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::board_route::{self, ScreenshotDraft, ScreenshotWrite};

/// Eight mebibytes. Larger bodies are refused and no event is stored.
pub const MAX_SCREENSHOT_BYTES: usize = 8 * 1024 * 1024;

pub fn router() -> Router {
    Router::new()
        .route(
            "/v1/cards/{id}/screenshots",
            get(list_screenshots).post(attach_screenshot),
        )
        .route(
            "/v1/cards/{id}/screenshots/{artifact_id}",
            get(screenshot_bytes),
        )
        .layer(DefaultBodyLimit::max(MAX_SCREENSHOT_BYTES))
}

#[derive(Deserialize)]
struct ShotQuery {
    project_id: String,
    org_id: String,
}

#[derive(Serialize)]
struct ShotList {
    card_id: String,
    lane: String,
    screenshots: Vec<ScreenshotRef>,
}

#[derive(Serialize)]
struct ShotCreated {
    artifact_id: String,
    name: String,
    media_type: &'static str,
    bytes: u64,
    sha256: String,
    source: &'static str,
    lane: String,
}

async fn list_screenshots(
    UrlPath(card_id): UrlPath<String>,
    Query(query): Query<ShotQuery>,
) -> Response {
    match listed(&query, &card_id) {
        Ok(response) => response,
        Err(err) => json_error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn screenshot_bytes(
    UrlPath((card_id, artifact_id)): UrlPath<(String, String)>,
    Query(query): Query<ShotQuery>,
) -> Response {
    let found = match lookup(&query, &card_id) {
        Ok(found) => found,
        Err(err) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    let shots = match found {
        Lookup::WrongOrg => return json_error(StatusCode::NOT_FOUND, "not found"),
        Lookup::Unknown => return json_error(StatusCode::NOT_FOUND, "unknown card"),
        Lookup::Found { shots, .. } => shots,
    };
    let Some(shot) = shots
        .into_iter()
        .find(|shot| shot.artifact_id == artifact_id)
    else {
        return json_error(StatusCode::NOT_FOUND, "unknown screenshot");
    };
    let data = match board_route::data_dir() {
        Ok(data) => data,
        Err(err) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    let path = match screenshot_path(&data, &card_id, &artifact_id) {
        Ok(path) => path,
        Err(err) => return json_error(StatusCode::BAD_REQUEST, err),
    };
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(_) => return json_error(StatusCode::NOT_FOUND, "screenshot file missing"),
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, shot.media_type)
        .header(header::CACHE_CONTROL, "private, max-age=0")
        .header("x-content-type-options", "nosniff")
        .body(axum::body::Body::from(bytes))
        .unwrap_or_else(|_| json_error(StatusCode::INTERNAL_SERVER_ERROR, "response"))
}

async fn attach_screenshot(
    UrlPath(card_id): UrlPath<String>,
    Query(query): Query<ShotQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if body.len() > MAX_SCREENSHOT_BYTES {
        return json_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "screenshot is larger than 8 MiB",
        );
    }
    if !safe_component(&card_id) {
        return json_error(StatusCode::BAD_REQUEST, "invalid card id");
    }
    let declared = match headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(declared_media_type)
    {
        Some(media) => media,
        None => {
            return json_error(
                StatusCode::BAD_REQUEST,
                "content-type must be image/png, image/jpeg, image/gif, or image/webp",
            );
        }
    };
    let Some(sniffed) = sniff(&body) else {
        return json_error(StatusCode::BAD_REQUEST, "not an image");
    };
    if sniffed != declared {
        return json_error(
            StatusCode::BAD_REQUEST,
            "media type does not match the file",
        );
    }
    let source = match source_of(&headers) {
        Ok(source) => source,
        Err(err) => return json_error(StatusCode::BAD_REQUEST, err),
    };
    let filename = headers
        .get("x-jarvis-filename")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    let name = display_name(filename, declared);
    let sha256 = hex::encode(Sha256::digest(&body));
    let artifact_id = match artifact_id(&sha256) {
        Ok(id) => id,
        Err(err) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    let draft = ScreenshotDraft {
        artifact_id: artifact_id.clone(),
        name: name.clone(),
        media_type: declared.to_owned(),
        bytes: u64::try_from(body.len()).unwrap_or(u64::MAX),
        sha256: sha256.clone(),
        source: source.to_owned(),
    };
    let written =
        match board_route::record_screenshot(&query.org_id, &query.project_id, &card_id, draft) {
            Ok(written) => written,
            Err(err) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, err),
        };
    match written {
        ScreenshotWrite::UnknownCard => json_error(StatusCode::NOT_FOUND, "unknown card"),
        ScreenshotWrite::WrongOrg => json_error(StatusCode::NOT_FOUND, "not found"),
        ScreenshotWrite::Rejected(rejection) => json_status(
            StatusCode::CONFLICT,
            json!({"rejection": rejection_name(&rejection)}),
        ),
        ScreenshotWrite::Stored { lane } => {
            let data = match board_route::data_dir() {
                Ok(data) => data,
                Err(err) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, err),
            };
            if let Err(err) = write_bytes(&data, &card_id, &artifact_id, &body) {
                return json_error(StatusCode::INTERNAL_SERVER_ERROR, err);
            }
            (
                StatusCode::CREATED,
                Json(ShotCreated {
                    artifact_id,
                    name,
                    media_type: declared,
                    bytes: u64::try_from(body.len()).unwrap_or(u64::MAX),
                    sha256,
                    source,
                    lane: lane_label(lane),
                }),
            )
                .into_response()
        }
    }
}

enum Lookup {
    Unknown,
    WrongOrg,
    Found {
        lane: jarvis_board::Lane,
        shots: Vec<ScreenshotRef>,
    },
}

fn listed(query: &ShotQuery, card_id: &str) -> Result<Response, String> {
    match lookup(query, card_id)? {
        Lookup::Unknown => Ok(json_error(StatusCode::NOT_FOUND, "unknown card")),
        Lookup::WrongOrg => Ok(json_error(StatusCode::NOT_FOUND, "not found")),
        Lookup::Found { lane, shots } => Ok((
            StatusCode::OK,
            Json(ShotList {
                card_id: card_id.to_owned(),
                lane: lane_label(lane),
                screenshots: shots,
            }),
        )
            .into_response()),
    }
}

fn lookup(query: &ShotQuery, card_id: &str) -> Result<Lookup, String> {
    match board_route::card_org(card_id)? {
        None => return Ok(Lookup::Unknown),
        Some(org) if org != query.org_id => return Ok(Lookup::WrongOrg),
        Some(_) => {}
    }
    match board_route::card_screenshots(&query.project_id, card_id)? {
        None => Ok(Lookup::Unknown),
        Some((lane, shots)) => Ok(Lookup::Found { lane, shots }),
    }
}

fn lane_label(lane: jarvis_board::Lane) -> String {
    serde_json::to_value(lane)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| "ideas".into())
}

fn rejection_name(rejection: &jarvis_board::Rejection) -> &'static str {
    match rejection {
        jarvis_board::Rejection::OutOfOrder { .. } => "OutOfOrder",
        jarvis_board::Rejection::UnknownCard => "UnknownCard",
        jarvis_board::Rejection::DuplicateIdea => "DuplicateIdea",
        jarvis_board::Rejection::IllegalTransition { .. } => "IllegalTransition",
        jarvis_board::Rejection::SameFamilyReview => "SameFamilyReview",
        jarvis_board::Rejection::CiNotGreen => "CiNotGreen",
        jarvis_board::Rejection::MergeWithoutApproval => "MergeWithoutApproval",
        jarvis_board::Rejection::QaWithoutEvidence => "QaWithoutEvidence",
    }
}

fn declared_media_type(raw: &str) -> Option<&'static str> {
    let base = raw.split(';').next()?.trim().to_ascii_lowercase();
    match base.as_str() {
        "image/png" => Some("image/png"),
        "image/jpeg" | "image/jpg" => Some("image/jpeg"),
        "image/gif" => Some("image/gif"),
        "image/webp" => Some("image/webp"),
        _ => None,
    }
}

fn sniff(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("image/png");
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    None
}

fn source_of(headers: &HeaderMap) -> Result<&'static str, String> {
    match headers
        .get("x-jarvis-source")
        .and_then(|value| value.to_str().ok())
    {
        None => Ok("local"),
        Some(value) => match value.trim().to_ascii_lowercase().as_str() {
            "" | "local" => Ok("local"),
            "mock" => Ok("mock"),
            _ => Err("source must be local or mock".into()),
        },
    }
}

fn display_name(raw: &str, media_type: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let mut out = String::new();
    for ch in base.chars().take(80) {
        if ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' || ch == '-' {
            out.push(ch);
        } else if ch == ' ' {
            out.push('_');
        }
    }
    let out = out.trim_matches('.').to_owned();
    if out.is_empty() {
        default_name(media_type)
    } else {
        out
    }
}

fn default_name(media_type: &str) -> String {
    match media_type {
        "image/jpeg" => "screenshot.jpg".into(),
        "image/gif" => "screenshot.gif".into(),
        "image/webp" => "screenshot.webp".into(),
        _ => "screenshot.png".into(),
    }
}

fn artifact_id(sha256: &str) -> Result<String, String> {
    let mut buf = [0_u8; 4];
    let mut file = std::fs::File::open("/dev/urandom").map_err(|err| err.to_string())?;
    file.read_exact(&mut buf).map_err(|err| err.to_string())?;
    Ok(format!("{sha256}-{}", hex::encode(buf)))
}

fn safe_component(value: &str) -> bool {
    !value.is_empty()
        && value != "."
        && value != ".."
        && value.len() <= 200
        && !value.contains('/')
        && !value.contains('\\')
        && !value.contains('\0')
}

fn screenshot_path(data: &Path, card_id: &str, artifact_id: &str) -> Result<PathBuf, String> {
    if !safe_component(card_id) || !safe_component(artifact_id) {
        return Err("invalid card or artifact id".into());
    }
    Ok(data.join("screenshots").join(card_id).join(artifact_id))
}

fn write_bytes(data: &Path, card_id: &str, artifact_id: &str, bytes: &[u8]) -> Result<(), String> {
    let path = screenshot_path(data, card_id, artifact_id)?;
    let dir = path
        .parent()
        .ok_or_else(|| "screenshot path has no parent".to_owned())?;
    std::fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    let tmp = dir.join(format!(".{artifact_id}.partial"));
    std::fs::write(&tmp, bytes).map_err(|err| err.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|err| err.to_string())?;
    Ok(())
}

fn json_status(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}

fn json_error(status: StatusCode, message: impl Into<String>) -> Response {
    json_status(status, json!({"error": message.into()}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniff_recognizes_png_jpeg_gif_and_webp_and_rejects_text() {
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\nrest"), Some("image/png"));
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0x00]), Some("image/jpeg"));
        assert_eq!(sniff(b"GIF89a"), Some("image/gif"));
        assert_eq!(sniff(b"RIFF0123WEBP"), Some("image/webp"));
        assert_eq!(sniff(b"not an image"), None);
        assert_eq!(
            declared_media_type("image/jpg; charset=binary"),
            Some("image/jpeg")
        );
        assert_eq!(declared_media_type("text/plain"), None);
    }
}
