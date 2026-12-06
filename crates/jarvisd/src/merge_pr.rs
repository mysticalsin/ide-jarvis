//! `POST /v1/cards/{id}/merge`
//!
//! Ready-to-merge cards with green CI can be approved. Jarvis posts
//! `merge_approved`, squash-merges the card's pull request through the GitHub
//! API, then posts `merged`. A rejected merge is shown on the card and the
//! card stays in Ready to merge.

use std::process::Command;

use axum::extract::{Json, Path as UrlPath};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::Router;
use jarvis_board::Lane;
use jarvis_events::{Correlation, Envelope, EventKind};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::board_route;

pub fn router() -> Router {
    Router::new().route("/v1/cards/{id}/merge", post(approve_merge))
}

#[derive(Deserialize)]
struct MergeBody {
    project_id: String,
    by: String,
}

async fn approve_merge(UrlPath(card_id): UrlPath<String>, Json(body): Json<MergeBody>) -> Response {
    let view = match board_route::card_view(&body.project_id, &card_id) {
        Ok(Some(view)) => view,
        Ok(None) => return json_status(StatusCode::NOT_FOUND, json!({"error": "unknown card"})),
        Err(err) => return json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
    };
    if view.lane != Lane::ReadyToMerge {
        return json_status(StatusCode::CONFLICT, lane_conflict(view.lane));
    }
    if view.ci_passed != Some(true) {
        return json_status(StatusCode::CONFLICT, json!({"error": "CiNotGreen"}));
    }
    let Some(pr) = view.pr else {
        return json_status(StatusCode::CONFLICT, json!({"error": "no pull request"}));
    };
    let (owner, repo, number) = match parse_pr(&pr) {
        Ok(parsed) => parsed,
        Err(err) => return json_status(StatusCode::BAD_REQUEST, json!({"error": err})),
    };
    if std::env::var("JARVIS_GITHUB_TOKEN").is_err() {
        return json_status(
            StatusCode::FAILED_DEPENDENCY,
            json!({"error": "JARVIS_GITHUB_TOKEN is not set"}),
        );
    }
    let org_id = match board_route::card_org(&card_id) {
        Ok(Some(org)) => org,
        Ok(None) => return json_status(StatusCode::NOT_FOUND, json!({"error": "unknown card"})),
        Err(err) => return json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
    };
    let by = body.by.clone();
    let approved = Envelope {
        id: "merge".into(),
        seq: 0,
        ts_ms: now_ms(),
        corr: corr(&org_id, &body.project_id, &card_id),
        kind: EventKind::MergeApproved { by: by.clone() },
    };
    match board_route::append_assigned(approved) {
        Ok(true) => {}
        Ok(false) => {
            return json_status(
                StatusCode::CONFLICT,
                json!({"error": "merge approval was rejected"}),
            );
        }
        Err(err) => return json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
    }

    let merged = tokio::task::spawn_blocking(move || squash_merge(&owner, &repo, number)).await;
    match merged {
        Ok(Ok(sha)) => {
            let event = Envelope {
                id: "merged".into(),
                seq: 0,
                ts_ms: now_ms(),
                corr: corr(&org_id, &body.project_id, &card_id),
                kind: EventKind::Merged { sha: sha.clone() },
            };
            match board_route::append_assigned(event) {
                Ok(true) => json_status(StatusCode::CREATED, json!({"by": by, "sha": sha})),
                Ok(false) => json_status(
                    StatusCode::CONFLICT,
                    json!({"error": "merged event was rejected"}),
                ),
                Err(err) => json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
            }
        }
        Ok(Err(message)) => {
            let event = Envelope {
                id: "merge-error".into(),
                seq: 0,
                ts_ms: now_ms(),
                corr: corr(&org_id, &body.project_id, &card_id),
                kind: EventKind::Blocked {
                    reason: message.clone(),
                },
            };
            if let Err(err) = board_route::append_assigned(event) {
                return json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err}));
            }
            json_status(StatusCode::CONFLICT, json!({"error": message}))
        }
        Err(err) => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({"error": err.to_string()}),
        ),
    }
}

/// A merge click that arrives before the card is in Ready to merge.
///
/// Working is the case the board must explain in words: the card has not
/// finished, so approval is refused and nothing is appended.
fn lane_conflict(lane: Lane) -> Value {
    let error = if lane == Lane::Working {
        "Merge refused. This card is still Working.".to_owned()
    } else {
        format!("Merge refused. This card is in {}.", lane.label())
    };
    json!({"lane": lane, "error": error})
}

fn corr(org_id: &str, project_id: &str, card_id: &str) -> Correlation {
    Correlation {
        org_id: org_id.to_owned(),
        project_id: project_id.to_owned(),
        card_id: card_id.to_owned(),
        ..Default::default()
    }
}

fn parse_pr(url: &str) -> Result<(String, String, u64), String> {
    let without_scheme = url.split("://").nth(1).unwrap_or(url);
    let path = without_scheme
        .split_once('/')
        .map(|(_, path)| path)
        .unwrap_or(without_scheme);
    let parts: Vec<&str> = path
        .trim_end_matches('/')
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() < 4 || parts[2] != "pull" {
        return Err(format!(
            "pull request url is not a GitHub pull request: {url}"
        ));
    }
    let number: u64 = parts[3]
        .parse()
        .map_err(|_| format!("pull request url is not a GitHub pull request: {url}"))?;
    Ok((parts[0].to_owned(), parts[1].to_owned(), number))
}

/// Squash-merge through `PUT /repos/{owner}/{repo}/pulls/{n}/merge`.
///
/// `JARVIS_GITHUB_API` overrides the API origin. The token is sent only as a
/// request header and is not included in the error text.
fn squash_merge(owner: &str, repo: &str, number: u64) -> Result<String, String> {
    let token = std::env::var("JARVIS_GITHUB_TOKEN")
        .map_err(|_| "JARVIS_GITHUB_TOKEN is not set".to_owned())?;
    let api =
        std::env::var("JARVIS_GITHUB_API").unwrap_or_else(|_| "https://api.github.com".to_owned());
    let url = format!("{api}/repos/{owner}/{repo}/pulls/{number}/merge");
    let output = Command::new("curl")
        .args([
            "-sS",
            "-X",
            "PUT",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "Content-Type: application/json",
            "-H",
            "User-Agent: jarvisd",
            "-H",
            &format!("Authorization: Bearer {token}"),
            "-d",
            r#"{"merge_method":"squash"}"#,
            "-w",
            "\n%{http_code}",
            &url,
        ])
        .output()
        .map_err(|err| format!("github merge request failed: {err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("github merge request failed: {}", stderr.trim()));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let (body, code) = text
        .rsplit_once('\n')
        .ok_or_else(|| "github merge response was empty".to_owned())?;
    let code: u16 = code.trim().parse().unwrap_or(0);
    let parsed: Value = serde_json::from_str(body).unwrap_or_else(|_| json!({"message": body}));
    if code == 200 {
        if parsed.get("merged").and_then(Value::as_bool) == Some(false) {
            let message = parsed
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("github merge was rejected");
            return Err(message.to_owned());
        }
        return parsed
            .get("sha")
            .and_then(Value::as_str)
            .filter(|sha| !sha.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| "github merge response did not include a sha".to_owned());
    }
    Err(parsed
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("github merge was rejected")
        .to_owned())
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn json_status(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}
