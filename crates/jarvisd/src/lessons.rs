//! Lesson records, the append-only log, and the before/after effect stub.
//!
//! Routes read and write `memory.sqlite` in the daemon data directory. The
//! effect body is the arithmetic of recorded samples. `stub` is true and
//! `label` is `MOCK`: no live fleet is measured here.

use axum::extract::Path;
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use jarvis_memory::{
    EffectMetric, EffectPhase, EffectSample, Lesson, LessonDraft, LessonEffects, LessonLogEntry,
    LessonScope, LessonStatus, MemoryError, PersistenceKind, StubStore,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::board_route;

pub fn router() -> Router {
    Router::new()
        .route(
            "/v1/orgs/{org_id}/projects/{project_id}/lessons",
            get(list_lessons).post(create_lesson),
        )
        .route(
            "/v1/orgs/{org_id}/projects/{project_id}/lessons/{lesson_id}",
            get(get_lesson),
        )
        .route(
            "/v1/orgs/{org_id}/projects/{project_id}/lessons/{lesson_id}/log",
            get(get_log),
        )
        .route(
            "/v1/orgs/{org_id}/projects/{project_id}/lessons/{lesson_id}/effect",
            get(get_effect).post(record_effect),
        )
}

#[derive(Deserialize)]
struct ProjectPath {
    org_id: String,
    project_id: String,
}

#[derive(Deserialize)]
struct LessonPath {
    org_id: String,
    project_id: String,
    lesson_id: String,
}

#[derive(Deserialize)]
struct LessonBody {
    id: String,
    source_run: String,
    scope: LessonScope,
    root_cause: String,
    evidence: String,
    corrective_action: String,
    status: LessonStatus,
    confidence_millis: u32,
    version: u32,
    date: String,
    #[serde(default)]
    observations: u32,
    #[serde(default)]
    failures_in_prompt: u32,
}

#[derive(Deserialize)]
struct EffectBody {
    phase: String,
    failure_happened: bool,
    ts_ms: i64,
}

#[derive(Serialize)]
struct LessonList {
    org_id: String,
    project_id: String,
    source: PersistenceKind,
    lessons: Vec<Lesson>,
}

#[derive(Serialize)]
struct LessonLogBody {
    lesson_id: String,
    entries: Vec<LessonLogEntry>,
}

async fn list_lessons(
    Path(path): Path<ProjectPath>,
) -> Result<Json<LessonList>, (StatusCode, Json<Value>)> {
    run(move || {
        let store = open_store()?;
        let lessons = store.lessons_for_project(&path.org_id, &path.project_id)?;
        Ok(LessonList {
            org_id: path.org_id,
            project_id: path.project_id,
            source: PersistenceKind::LocalStub,
            lessons,
        })
    })
    .await
    .map(Json)
}

async fn create_lesson(
    Path(path): Path<ProjectPath>,
    Json(body): Json<LessonBody>,
) -> Result<(StatusCode, Json<Lesson>), (StatusCode, Json<Value>)> {
    run(move || {
        if body.scope.project.as_deref() != Some(path.project_id.as_str()) {
            return Err(MemoryError::Invalid {
                reason: "lesson project does not match the route",
            });
        }
        let store = open_store()?;
        let lesson = store.capture_lesson(
            &path.org_id,
            LessonDraft {
                id: body.id,
                source_run: body.source_run,
                scope: body.scope,
                root_cause: body.root_cause,
                evidence: body.evidence,
                corrective_action: body.corrective_action,
                status: body.status,
                confidence_millis: body.confidence_millis,
                version: body.version,
                date: body.date,
                observations: body.observations,
                failures_in_prompt: body.failures_in_prompt,
            },
        )?;
        Ok(lesson)
    })
    .await
    .map(|lesson| (StatusCode::CREATED, Json(lesson)))
}

async fn get_lesson(
    Path(path): Path<LessonPath>,
) -> Result<Json<Lesson>, (StatusCode, Json<Value>)> {
    run(move || {
        let store = open_store()?;
        visible(&store, &path.org_id, &path.project_id, &path.lesson_id)
    })
    .await
    .map(Json)
}

async fn get_log(
    Path(path): Path<LessonPath>,
) -> Result<Json<LessonLogBody>, (StatusCode, Json<Value>)> {
    run(move || {
        let store = open_store()?;
        visible(&store, &path.org_id, &path.project_id, &path.lesson_id)?;
        let entries = store.lesson_log(&path.lesson_id)?;
        Ok(LessonLogBody {
            lesson_id: path.lesson_id,
            entries,
        })
    })
    .await
    .map(Json)
}

async fn get_effect(
    Path(path): Path<LessonPath>,
) -> Result<Json<EffectMetric>, (StatusCode, Json<Value>)> {
    run(move || {
        let store = open_store()?;
        visible(&store, &path.org_id, &path.project_id, &path.lesson_id)?;
        store.effect(&path.lesson_id)
    })
    .await
    .map(Json)
}

async fn record_effect(
    Path(path): Path<LessonPath>,
    Json(body): Json<EffectBody>,
) -> Result<Json<EffectMetric>, (StatusCode, Json<Value>)> {
    run(move || {
        let phase = match body.phase.as_str() {
            "before" => EffectPhase::Before,
            "after" => EffectPhase::After,
            _ => {
                return Err(MemoryError::Invalid {
                    reason: "effect phase must be before or after",
                });
            }
        };
        let store = open_store()?;
        visible(&store, &path.org_id, &path.project_id, &path.lesson_id)?;
        store.record_effect(
            &path.lesson_id,
            EffectSample {
                phase,
                failure_happened: body.failure_happened,
                ts_ms: body.ts_ms,
            },
        )
    })
    .await
    .map(Json)
}

fn visible(
    store: &StubStore,
    org_id: &str,
    project_id: &str,
    lesson_id: &str,
) -> Result<Lesson, MemoryError> {
    store
        .lessons_for_project(org_id, project_id)?
        .into_iter()
        .find(|lesson| lesson.id == lesson_id)
        .ok_or_else(|| MemoryError::NotFound {
            kind: "lesson",
            id: lesson_id.to_owned(),
        })
}

fn open_store() -> Result<StubStore, MemoryError> {
    let data_dir = board_route::data_dir().map_err(|_| MemoryError::Corrupt {
        reason: "data directory is unavailable".to_owned(),
    })?;
    StubStore::open(data_dir.join(jarvis_memory::STUB_FILE))
}

async fn run<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, MemoryError> + Send + 'static,
) -> Result<T, (StatusCode, Json<Value>)> {
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result.map_err(map_err),
        Err(_) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "lesson store failed"})),
        )),
    }
}

fn map_err(err: MemoryError) -> (StatusCode, Json<Value>) {
    match err {
        MemoryError::Invalid { reason } => {
            (StatusCode::BAD_REQUEST, Json(json!({"error": reason})))
        }
        MemoryError::NotFound { .. } => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": err.to_string()})),
        ),
        MemoryError::Duplicate { .. } | MemoryError::NotMeasurable { .. } => (
            StatusCode::CONFLICT,
            Json(json!({"error": err.to_string()})),
        ),
        err => {
            eprintln!("lesson store: {err}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "lesson store failed"})),
            )
        }
    }
}
