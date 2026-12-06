//! `POST /v1/cards/{id}/review` and `GET /v1/agents`.
//!
//! Request review starts a registered agent whose model family is not the
//! author's, on a detached read-only checkout of the card's head SHA. The
//! prompt is the factory file `agents/factory-task-reviewer.md` under
//! `JARVIS_FACTORY`, copied byte for byte. The reviewer's stdout is mapped
//! here to `review_verdict`. The child never writes the event log.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use axum::extract::{Json, Path as UrlPath};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use jarvis_board::Lane;
use jarvis_events::{Correlation, Envelope, EventKind, ModelFamily};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::board_route;
use crate::start::{self, Agent};

const PROMPT_REL: &str = "agents/factory-task-reviewer.md";
const NO_REVIEWER: &str = "no reviewer from another model family";

pub fn router() -> Router {
    Router::new()
        .route("/v1/agents", get(list_agents))
        .route("/v1/cards/{id}/review", post(request_review))
}

async fn list_agents() -> Json<Value> {
    let agents: Vec<Value> = start::registered_agents()
        .iter()
        .map(|agent| json!({"id": agent.id, "family": agent.family}))
        .collect();
    Json(json!({"agents": agents}))
}

#[derive(Deserialize)]
struct ReviewBody {
    project_id: String,
}

async fn request_review(
    UrlPath(card_id): UrlPath<String>,
    Json(body): Json<ReviewBody>,
) -> Response {
    let view = match board_route::card_view(&body.project_id, &card_id) {
        Ok(Some(view)) => view,
        Ok(None) => return json_status(StatusCode::NOT_FOUND, json!({"error": "unknown card"})),
        Err(err) => return json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
    };
    if view.lane != Lane::Review {
        return json_status(StatusCode::CONFLICT, json!({"lane": view.lane}));
    }
    let Some(reviewer) = other_family(view.author_family.as_ref()) else {
        return json_status(StatusCode::CONFLICT, json!({"error": NO_REVIEWER}));
    };
    let reviewer_id = reviewer.id.to_owned();
    let family_name = reviewer.family.to_owned();
    let family = model_family(reviewer.family);
    let bin_env = reviewer.bin_env.to_owned();
    let program = reviewer.program.to_owned();

    let binary = match tokio::task::spawn_blocking(move || start::probe(&bin_env, &program)).await {
        Ok(Ok(path)) => path,
        Ok(Err(reason)) => {
            return json_status(
                StatusCode::FAILED_DEPENDENCY,
                json!({"error": format!("{}: {reason}", reviewer.unavailable)}),
            );
        }
        Err(err) => {
            return json_status(
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({"error": err.to_string()}),
            );
        }
    };

    let Some(workspace) = view.workspace else {
        return json_status(StatusCode::CONFLICT, json!({"error": "no workspace yet"}));
    };
    let data_dir = match board_route::data_dir() {
        Ok(dir) => dir,
        Err(err) => return json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
    };
    let org_id = match board_route::card_org(&card_id) {
        Ok(Some(org)) => org,
        Ok(None) => return json_status(StatusCode::NOT_FOUND, json!({"error": "unknown card"})),
        Err(err) => return json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
    };

    let card_for_task = card_id.clone();
    let project_id = body.project_id.clone();
    let ran = tokio::task::spawn_blocking(move || {
        run_review(&workspace, &data_dir, &card_for_task, &binary)
    })
    .await;

    let ran = match ran {
        Ok(Ok(ran)) => ran,
        Ok(Err(err)) => {
            return json_status(StatusCode::UNPROCESSABLE_ENTITY, json!({"error": err}));
        }
        Err(err) => {
            return json_status(
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({"error": err.to_string()}),
            );
        }
    };

    let event = Envelope {
        id: "review".into(),
        seq: 0,
        ts_ms: now_ms(),
        corr: Correlation {
            org_id,
            project_id,
            card_id,
            agent_id: Some(reviewer_id.clone()),
            ..Default::default()
        },
        kind: EventKind::ReviewVerdict {
            family,
            passed: ran.passed,
            head_sha: ran.head_sha.clone(),
        },
    };
    match board_route::append_assigned(event) {
        Ok(true) => json_status(
            StatusCode::CREATED,
            json!({
                "agent_id": reviewer_id,
                "family": family_name,
                "head_sha": ran.head_sha,
                "checkout": ran.checkout,
                "passed": ran.passed,
            }),
        ),
        Ok(false) => json_status(
            StatusCode::CONFLICT,
            json!({"error": "review was rejected"}),
        ),
        Err(err) => json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
    }
}

struct Ran {
    head_sha: String,
    checkout: PathBuf,
    passed: bool,
}

fn other_family(author: Option<&ModelFamily>) -> Option<&'static Agent> {
    let author = author.map(family_wire);
    start::registered_agents()
        .into_iter()
        .find(|agent| Some(agent.family) != author.as_deref())
}

fn run_review(
    workspace: &str,
    data_dir: &Path,
    card_id: &str,
    binary: &Path,
) -> Result<Ran, String> {
    let prompt_src = factory_prompt()?;
    let prompt_bytes = fs::read(&prompt_src).map_err(|err| err.to_string())?;
    let reviews = data_dir.join("reviews");
    fs::create_dir_all(&reviews).map_err(|err| err.to_string())?;
    let prompt_path = reviews.join(format!("{card_id}.prompt.md"));
    fs::write(&prompt_path, &prompt_bytes).map_err(|err| err.to_string())?;
    let head_sha = git_stdout(Path::new(workspace), &["rev-parse", "HEAD"])?;
    let head_sha = head_sha.trim().to_owned();
    if head_sha.is_empty() {
        return Err("worktree has no HEAD".into());
    }
    let checkout = reviews.join(card_id);
    if checkout.exists() {
        let _ = Command::new("git")
            .args(["-C", workspace, "worktree", "remove", "--force"])
            .arg(&checkout)
            .output();
        let _ = fs::remove_dir_all(&checkout);
    }
    let added = Command::new("git")
        .args(["-C", workspace, "worktree", "add", "--detach"])
        .arg(&checkout)
        .arg(&head_sha)
        .output()
        .map_err(|err| err.to_string())?;
    if !added.status.success() {
        return Err(format!(
            "read-only checkout failed: {}",
            String::from_utf8_lossy(&added.stderr).trim()
        ));
    }
    make_readonly(&checkout)?;
    let output = Command::new(binary)
        .current_dir(&checkout)
        .arg(&prompt_path)
        .arg(&head_sha)
        .output()
        .map_err(|err| err.to_string())?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let Some(passed) = verdict_passed(&stdout) else {
        return Err(format!(
            "reviewer did not emit VERDICT: PASS or VERDICT: CHANGES: {}",
            stdout.trim()
        ));
    };
    Ok(Ran {
        head_sha,
        checkout,
        passed,
    })
}

fn factory_prompt() -> Result<PathBuf, String> {
    let root = std::env::var("JARVIS_FACTORY").map_err(|_| {
        "factory review prompt not found: set JARVIS_FACTORY to the software-factory checkout"
            .to_owned()
    })?;
    let path = PathBuf::from(root).join(PROMPT_REL);
    if path.is_file() {
        Ok(path)
    } else {
        Err(format!(
            "factory review prompt not found: {}",
            path.display()
        ))
    }
}

fn git_stdout(repo: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .current_dir(repo)
        .args(args)
        .output()
        .map_err(|err| err.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn make_readonly(path: &Path) -> Result<(), String> {
    if path.is_dir() {
        for entry in fs::read_dir(path).map_err(|err| err.to_string())? {
            let entry = entry.map_err(|err| err.to_string())?;
            make_readonly(&entry.path())?;
        }
        set_mode(path, 0o555)
    } else {
        set_mode(path, 0o444)
    }
}

fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    let mut perms = fs::metadata(path)
        .map_err(|err| err.to_string())?
        .permissions();
    perms.set_mode(mode);
    fs::set_permissions(path, perms).map_err(|err| err.to_string())
}

fn verdict_passed(stdout: &str) -> Option<bool> {
    let mut found = None;
    for line in stdout.lines() {
        let line = line.trim();
        if line == "VERDICT: PASS" {
            found = Some(true);
        } else if line.starts_with("VERDICT: CHANGES") {
            found = Some(false);
        }
    }
    found
}

fn family_wire(family: &ModelFamily) -> String {
    match family {
        ModelFamily::Anthropic => "anthropic".to_owned(),
        ModelFamily::OpenAi => "open_ai".to_owned(),
        ModelFamily::Google => "google".to_owned(),
        ModelFamily::OpenWeights => "open_weights".to_owned(),
        ModelFamily::Other(name) => name.clone(),
    }
}

fn model_family(name: &str) -> ModelFamily {
    match name {
        "anthropic" => ModelFamily::Anthropic,
        "open_ai" => ModelFamily::OpenAi,
        "google" => ModelFamily::Google,
        "open_weights" => ModelFamily::OpenWeights,
        other => ModelFamily::Other(other.to_owned()),
    }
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
