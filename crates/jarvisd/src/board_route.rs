//! Board projection routes.
//!
//! `GET /v1/projects/{id}/board` serves lanes in [`jarvis_board::Lane::ALL`]
//! order (the same order as [`jarvis_board::Board::lanes`]) with each card's
//! ETA. `GET /v1/projects/{id}/board/export` returns that same document as a
//! JSON file download. `POST /v1/projects/{id}/import` appends a JSONL body to
//! the event log.
//! The in-memory board is never saved on its own: every startup and every
//! import rebuilds it by calling [`jarvis_store::EventStore::read`] for each
//! card id.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::{Path, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::Json;
use jarvis_board::{Board, Card, Estimator, Lane, LaneVisit, MergeIntel, Rejection};
use jarvis_events::{Correlation, Envelope, EventKind, ModelFamily, TaskSize};
use jarvis_store::{EventStore, StoreError};
use serde::{Deserialize, Serialize};

static APP: OnceLock<Arc<App>> = OnceLock::new();

struct App {
    inner: Mutex<Inner>,
}

struct Inner {
    data_dir: PathBuf,
    store: EventStore,
    boards: BTreeMap<String, Board>,
}

/// Open `data_dir` and rebuild every project board from the event log.
///
/// [`crate::router`] mounts the board routes from this state, so call `init`
/// before serving.
pub fn init(data_dir: PathBuf) -> Result<(), String> {
    let app = App::open(data_dir)?;
    APP.set(app)
        .map_err(|_| "data directory was already initialized".to_owned())
}

pub fn router() -> axum::Router {
    axum::Router::new()
        .route("/v1/projects/{id}/board", get(get_board))
        .route("/v1/projects/{id}/board/export", get(export_board))
        .route("/v1/projects/{id}/factory", get(get_factory))
        .route("/v1/projects/{id}/import", post(import_log))
        .route("/v1/projects/{id}/commands", post(post_command))
        .with_state(app_state())
}

fn app_state() -> Arc<App> {
    APP.get()
        .cloned()
        .expect("jarvisd::init must run before the board routes are mounted")
}

impl App {
    fn open(data_dir: PathBuf) -> Result<Arc<Self>, String> {
        std::fs::create_dir_all(&data_dir)
            .map_err(|err| format!("cannot create data dir {}: {err}", data_dir.display()))?;
        // First migration of the enterprise data model. The flag stays off,
        // so this boot is still the single org `local`.
        crate::enterprise::install(&data_dir)?;
        // MOCK vault file only when JARVIS_SECRETS_VAULT=1. The flag stays off
        // for this release, so startup does not create a secrets store.
        crate::secrets::install(&data_dir)?;
        let db_path = data_dir.join("events.sqlite");
        let store = EventStore::open(&db_path)
            .map_err(|err| format!("cannot open event log {}: {err}", db_path.display()))?;
        let boards = load_boards(&store).map_err(|err| format!("cannot rebuild board: {err}"))?;
        let memory_path = data_dir.join(jarvis_memory::STUB_FILE);
        jarvis_memory::StubStore::open(&memory_path)
            .map_err(|err| format!("cannot open memory stub {}: {err}", memory_path.display()))?;
        Ok(Arc::new(App {
            inner: Mutex::new(Inner {
                data_dir,
                store,
                boards,
            }),
        }))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Append one bridged event, assigning the next `seq` for its card.
///
/// The provider process does not choose ids or sequence numbers. A rejection
/// from the board is kept on the projection and the row stays in the log.
/// `Ok(true)` means the board accepted the event.
pub(crate) fn append_assigned(mut event: Envelope) -> Result<bool, String> {
    let app = APP
        .get()
        .ok_or_else(|| "data directory was not initialized".to_owned())?;
    let mut guard = app.lock();
    let existing = guard
        .store
        .read(&event.corr.card_id)
        .map_err(|err| err.to_string())?;
    event.seq = existing
        .last()
        .map(|prior| prior.seq.saturating_add(1))
        .unwrap_or(1);
    event.id = format!("t4-{}-{}", event.corr.card_id, event.seq);
    let project_id = event.corr.project_id.clone();
    guard.store.append(&event).map_err(|err| err.to_string())?;
    if let Ok(frame) = serde_json::to_string(&event) {
        crate::events::publish(&frame);
    }
    let board = guard.boards.entry(project_id).or_default();
    let accepted = match board.apply(&event) {
        Ok(()) => true,
        Err(rejection) => {
            board.rejected.push((event.id, rejection));
            false
        }
    };
    Ok(accepted)
}

/// What happened to one PTY heuristic event.
pub(crate) enum PtyAppend {
    /// The row is in the log.
    Stored,
    /// The card is still Ready. The caller should retry after `agent_started`.
    Hold,
    /// The lane will not accept this kind. The caller should forget it.
    Dropped,
}

/// Append one PTY heuristic event when the card's lane allows that kind.
///
/// The PTY adapter does not write the log. A prompt that arrives before the
/// card is in Working, Review, or QA is not stored and is not recorded as a
/// rejection. `agent_resumed` is stored only from Needs you.
pub(crate) fn append_pty_heuristic(
    org_id: &str,
    project_id: &str,
    card_id: &str,
    agent_id: &str,
    session_id: &str,
    kind: &EventKind,
) -> Result<PtyAppend, String> {
    let app = APP
        .get()
        .ok_or_else(|| "data directory was not initialized".to_owned())?;
    let mut guard = app.lock();
    let lane = guard
        .boards
        .get(project_id)
        .and_then(|board| board.cards.get(card_id))
        .map(|card| card.lane);
    let Some(lane) = lane else {
        return Ok(PtyAppend::Dropped);
    };
    if !pty_heuristic_allowed(lane, kind) {
        return Ok(
            if matches!(kind, EventKind::AgentNeedsInput { .. }) && lane == Lane::Ready {
                PtyAppend::Hold
            } else {
                PtyAppend::Dropped
            },
        );
    }
    let existing = guard.store.read(card_id).map_err(|err| err.to_string())?;
    let seq = existing
        .last()
        .map(|prior| prior.seq.saturating_add(1))
        .unwrap_or(1);
    let event = Envelope {
        id: format!("pty-{card_id}-{seq}"),
        seq,
        ts_ms: now_ms(),
        corr: Correlation {
            org_id: org_id.to_owned(),
            project_id: project_id.to_owned(),
            card_id: card_id.to_owned(),
            agent_id: Some(agent_id.to_owned()),
            session_id: Some(session_id.to_owned()),
            ..Correlation::default()
        },
        kind: kind.clone(),
    };
    guard.store.append(&event).map_err(|err| err.to_string())?;
    if let Ok(frame) = serde_json::to_string(&event) {
        crate::events::publish(&frame);
    }
    let board = guard.boards.entry(project_id.to_owned()).or_default();
    if let Err(rejection) = board.apply(&event) {
        board.rejected.push((event.id, rejection));
    }
    Ok(PtyAppend::Stored)
}

fn pty_heuristic_allowed(lane: Lane, kind: &EventKind) -> bool {
    match kind {
        EventKind::AgentNeedsInput { .. } => {
            matches!(lane, Lane::Working | Lane::Review | Lane::Qa)
        }
        EventKind::AgentResumed => lane == Lane::NeedsYou,
        _ => false,
    }
}

/// Board JSON for `project_id`, the same document `GET /v1/projects/{id}/board` returns.
pub(crate) fn board_document(project_id: &str) -> Result<serde_json::Value, String> {
    let app = APP
        .get()
        .ok_or_else(|| "data directory was not initialized".to_owned())?;
    let guard = app.lock();
    let document = project_board(project_id, guard.boards.get(project_id), &guard.store);
    serde_json::to_value(&document).map_err(|err| err.to_string())
}

/// Organisation ids present on events for `project_id`.
pub(crate) fn project_orgs(project_id: &str) -> Result<BTreeSet<String>, String> {
    let app = APP
        .get()
        .ok_or_else(|| "data directory was not initialized".to_owned())?;
    let guard = app.lock();
    let mut orgs = BTreeSet::new();
    for card_id in guard.store.card_ids().map_err(|err| err.to_string())? {
        let events = guard.store.read(&card_id).map_err(|err| err.to_string())?;
        for event in events {
            if event.corr.project_id == project_id {
                orgs.insert(event.corr.org_id);
            }
        }
    }
    Ok(orgs)
}

/// Append one registry envelope. `seq` and `id` are assigned here.
///
/// The board applies the event before it is stored. A rejection is not stored.
pub(crate) fn append_registry(mut event: Envelope) -> Result<Envelope, String> {
    let app = APP
        .get()
        .ok_or_else(|| "data directory was not initialized".to_owned())?;
    let mut guard = app.lock();
    let existing = guard
        .store
        .read(&event.corr.card_id)
        .map_err(|err| err.to_string())?;
    event.seq = existing
        .last()
        .map(|prior| prior.seq.saturating_add(1))
        .unwrap_or(1);
    event.id = format!("reg-{}-{}", event.corr.card_id, event.seq);
    event.ts_ms = now_ms();
    let project_id = event.corr.project_id.clone();
    let board = guard.boards.entry(project_id).or_default();
    board.apply(&event).map_err(|err| format!("{err:?}"))?;
    guard.store.append(&event).map_err(|err| err.to_string())?;
    if let Ok(frame) = serde_json::to_string(&event) {
        crate::events::publish(&frame);
    }
    Ok(event)
}

/// Directory passed to [`init`]. Worktrees live under it.
pub(crate) fn data_dir() -> Result<PathBuf, String> {
    let app = APP
        .get()
        .ok_or_else(|| "data directory was not initialized".to_owned())?;
    Ok(app.lock().data_dir.clone())
}

/// Worktree path recorded by the latest accepted `agent_started` for this card.
pub(crate) fn card_workspace(project_id: &str, card_id: &str) -> Result<Option<String>, String> {
    let app = APP
        .get()
        .ok_or_else(|| "data directory was not initialized".to_owned())?;
    let guard = app.lock();
    Ok(guard
        .boards
        .get(project_id)
        .and_then(|board| board.cards.get(card_id))
        .and_then(|card| card.workspace_path().map(str::to_owned)))
}

pub(crate) struct CardView {
    pub lane: Lane,
    pub author_family: Option<jarvis_events::ModelFamily>,
    pub workspace: Option<String>,
    pub ci_passed: Option<bool>,
    pub pr: Option<String>,
}

/// Lane, author family, and worktree for one card, if the board has seen it.
pub(crate) fn card_view(project_id: &str, card_id: &str) -> Result<Option<CardView>, String> {
    let app = APP
        .get()
        .ok_or_else(|| "data directory was not initialized".to_owned())?;
    let guard = app.lock();
    Ok(guard
        .boards
        .get(project_id)
        .and_then(|board| board.cards.get(card_id))
        .map(|card| CardView {
            lane: card.lane,
            author_family: card.author_family.clone(),
            workspace: card.workspace_path().map(str::to_owned),
            ci_passed: card.ci_passed,
            pr: card.pr.clone(),
        }))
}

/// Events stored for `card_id`, in `seq` order.
pub(crate) fn card_events(card_id: &str) -> Result<Vec<Envelope>, String> {
    let app = APP
        .get()
        .ok_or_else(|| "data directory was not initialized".to_owned())?;
    let guard = app.lock();
    guard.store.read(card_id).map_err(|err| err.to_string())
}

/// `org_id` from the card's first stored event.
pub(crate) fn card_org(card_id: &str) -> Result<Option<String>, String> {
    let app = APP
        .get()
        .ok_or_else(|| "data directory was not initialized".to_owned())?;
    let guard = app.lock();
    let events = guard.store.read(card_id).map_err(|err| err.to_string())?;
    Ok(events.into_iter().next().map(|event| event.corr.org_id))
}

/// Lane of `card_id` in `project_id`, if that card has been seen.
pub(crate) fn card_lane(project_id: &str, card_id: &str) -> Result<Option<Lane>, String> {
    let app = APP
        .get()
        .ok_or_else(|| "data directory was not initialized".to_owned())?;
    let guard = app.lock();
    Ok(guard
        .boards
        .get(project_id)
        .and_then(|board| board.cards.get(card_id).map(|card| card.lane)))
}

/// Replay the log into one board per project.
///
/// Cards are discovered with [`EventStore::card_ids`] and loaded with
/// [`EventStore::read`], in card-id order, so a new process produces the same
/// board the previous process served.
fn load_boards(store: &EventStore) -> Result<BTreeMap<String, Board>, StoreError> {
    let mut boards: BTreeMap<String, Board> = BTreeMap::new();
    for card_id in store.card_ids()? {
        let events = store.read(&card_id)?;
        let mut by_project: BTreeMap<String, Vec<Envelope>> = BTreeMap::new();
        for event in events {
            by_project
                .entry(event.corr.project_id.clone())
                .or_default()
                .push(event);
        }
        for (project_id, project_events) in by_project {
            boards
                .entry(project_id)
                .or_default()
                .apply_all(&project_events);
        }
    }
    Ok(boards)
}

#[derive(Deserialize)]
struct CommandBody {
    action: String,
    org_id: String,
    #[serde(default)]
    card_id: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    spec_ref: Option<String>,
    #[serde(default)]
    size: Option<String>,
    #[serde(default)]
    repo_path: Option<String>,
    #[serde(default)]
    reason: Option<String>,
    /// Explicit file list. When empty, paths are read from the spec's `touched-paths` section.
    #[serde(default)]
    touched_paths: Vec<String>,
    /// Clipboard text for `action: "paste"`.
    #[serde(default)]
    text: Option<String>,
}

async fn post_command(
    State(app): State<Arc<App>>,
    Path(project_id): Path<String>,
    Json(body): Json<CommandBody>,
) -> axum::response::Response {
    if body.action == "paste" {
        return apply_paste(&app, &project_id, &body);
    }
    if body.action == "spec" {
        let spec_ref = body.spec_ref.as_deref().unwrap_or("");
        let repo = body.repo_path.as_deref().unwrap_or("");
        if spec_on_disk(repo, spec_ref).is_err() {
            return error_response(StatusCode::BAD_REQUEST, "spec file not found");
        }
    }

    let mut guard = app.lock();
    let card_id = match body.action.as_str() {
        "idea" => body
            .card_id
            .clone()
            .filter(|id| !id.is_empty())
            .unwrap_or_else(|| format!("idea-{}", now_ms())),
        _ => match body.card_id.clone().filter(|id| !id.is_empty()) {
            Some(id) => id,
            None => return error_response(StatusCode::BAD_REQUEST, "missing card_id"),
        },
    };
    let seq = match guard.store.read(&card_id) {
        Ok(events) => events
            .last()
            .map(|event| event.seq.saturating_add(1))
            .unwrap_or(1),
        Err(err) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    };
    let kind = match command_kind(&body) {
        Ok(kind) => kind,
        Err(message) => return error_response(StatusCode::BAD_REQUEST, message),
    };
    let event = Envelope {
        id: format!("user-{card_id}-{seq}"),
        seq,
        ts_ms: now_ms(),
        corr: Correlation {
            org_id: body.org_id,
            project_id: project_id.clone(),
            card_id: card_id.clone(),
            ..Correlation::default()
        },
        kind,
    };
    let board = guard.boards.entry(project_id).or_default();
    if let Err(rejection) = board.apply(&event) {
        board.rejected.push((event.id.clone(), rejection.clone()));
        return error_response(StatusCode::CONFLICT, format!("{rejection:?}"));
    }
    if let Err(err) = guard.store.append(&event) {
        return error_response(store_status(&err), err.to_string());
    }
    if let Ok(frame) = serde_json::to_string(&event) {
        crate::events::publish(&frame);
    }
    json_response(
        StatusCode::CREATED,
        &serde_json::json!({"id": event.id, "card_id": card_id}),
    )
}

fn apply_paste(app: &App, project_id: &str, body: &CommandBody) -> axum::response::Response {
    let text = body.text.as_deref().unwrap_or("");
    let mut parsed = match crate::paste::parse_clipboard(text) {
        Ok(parsed) => parsed,
        Err(message) => return error_response(StatusCode::BAD_REQUEST, message),
    };
    let creating = body
        .card_id
        .as_ref()
        .map(|id| id.is_empty())
        .unwrap_or(true);
    let card_id = if creating {
        parsed.slug.clone()
    } else {
        body.card_id.clone().unwrap_or_default()
    };
    if let Some(spec) = parsed.spec.as_mut() {
        if spec.generated {
            spec.spec_ref = format!("specs/{card_id}.md");
        }
    }
    if parsed.spec.is_none() && !creating {
        return error_response(StatusCode::BAD_REQUEST, "clipboard is not a spec");
    }

    let mut guard = app.lock();
    if let Some(message) = paste_lane_block(
        guard.boards.get(project_id),
        &card_id,
        creating,
        parsed.spec.is_some(),
    ) {
        return error_response(StatusCode::CONFLICT, message);
    }

    let prepared = if let Some(spec) = &parsed.spec {
        let repo = body.repo_path.as_deref().unwrap_or("");
        match crate::paste::materialize(std::path::Path::new(repo), spec) {
            Ok(prepared) => Some(prepared),
            Err(message)
                if message == "no repo connected" && creating && spec.write_body.is_some() =>
            {
                return finish_paste(
                    &mut guard,
                    project_id,
                    &body.org_id,
                    PasteFinish {
                        card_id,
                        title: parsed.title,
                        creating: true,
                        prepared: None,
                        spec_error: Some(message),
                    },
                );
            }
            Err(message) => {
                let status = if message == "spec file already exists" {
                    StatusCode::CONFLICT
                } else {
                    StatusCode::BAD_REQUEST
                };
                return error_response(status, message);
            }
        }
    } else {
        None
    };

    finish_paste(
        &mut guard,
        project_id,
        &body.org_id,
        PasteFinish {
            card_id,
            title: parsed.title,
            creating,
            prepared,
            spec_error: None,
        },
    )
}

fn paste_lane_block(
    board: Option<&Board>,
    card_id: &str,
    creating: bool,
    has_spec: bool,
) -> Option<String> {
    let card = board.and_then(|board| board.cards.get(card_id));
    if creating {
        return card.map(|_| format!("{:?}", Rejection::DuplicateIdea));
    }
    match card {
        None => Some(format!("{:?}", Rejection::UnknownCard)),
        Some(card) if has_spec && card.lane != Lane::Ideas => Some(format!(
            "{:?}",
            Rejection::IllegalTransition {
                from: card.lane,
                event: "spec_approved".to_owned(),
            }
        )),
        Some(_) => None,
    }
}

struct PasteFinish {
    card_id: String,
    title: String,
    creating: bool,
    prepared: Option<crate::paste::MaterializedSpec>,
    spec_error: Option<String>,
}

fn finish_paste(
    guard: &mut Inner,
    project_id: &str,
    org_id: &str,
    finish: PasteFinish,
) -> axum::response::Response {
    let mut idea_id = None;
    if finish.creating {
        match append_user_event(
            guard,
            project_id,
            org_id,
            &finish.card_id,
            EventKind::IdeaCaptured {
                title: finish.title,
            },
        ) {
            Ok(event) => idea_id = Some(event.id),
            Err((status, message)) => return error_response(status, message),
        }
    }
    let mut spec_event_id = None;
    let mut spec_ref = None;
    let mut wrote_spec = false;
    if let Some(prepared) = finish.prepared {
        let touched_paths = jarvis_board::normalize_paths(&prepared.touched_paths);
        match append_user_event(
            guard,
            project_id,
            org_id,
            &finish.card_id,
            EventKind::SpecApproved {
                spec_ref: prepared.spec_ref.clone(),
                size: prepared.size,
                touched_paths,
            },
        ) {
            Ok(event) => {
                spec_event_id = Some(event.id);
                spec_ref = Some(prepared.spec_ref.clone());
                wrote_spec = prepared.wrote;
            }
            Err((status, message)) => return error_response(status, message),
        }
    }
    json_response(
        StatusCode::CREATED,
        &PasteResponse {
            card_id: finish.card_id,
            idea_id,
            spec_event_id,
            spec_ref,
            wrote_spec,
            spec_error: finish.spec_error,
        },
    )
}

fn append_user_event(
    guard: &mut Inner,
    project_id: &str,
    org_id: &str,
    card_id: &str,
    kind: EventKind,
) -> Result<Envelope, (StatusCode, String)> {
    let seq = match guard.store.read(card_id) {
        Ok(events) => events
            .last()
            .map(|event| event.seq.saturating_add(1))
            .unwrap_or(1),
        Err(err) => return Err((StatusCode::INTERNAL_SERVER_ERROR, err.to_string())),
    };
    let event = Envelope {
        id: format!("user-{card_id}-{seq}"),
        seq,
        ts_ms: now_ms(),
        corr: Correlation {
            org_id: org_id.to_owned(),
            project_id: project_id.to_owned(),
            card_id: card_id.to_owned(),
            ..Correlation::default()
        },
        kind,
    };
    let board = guard.boards.entry(project_id.to_owned()).or_default();
    if let Err(rejection) = board.apply(&event) {
        board.rejected.push((event.id.clone(), rejection.clone()));
        return Err((StatusCode::CONFLICT, format!("{rejection:?}")));
    }
    if let Err(err) = guard.store.append(&event) {
        return Err((store_status(&err), err.to_string()));
    }
    if let Ok(frame) = serde_json::to_string(&event) {
        crate::events::publish(&frame);
    }
    Ok(event)
}

fn command_kind(body: &CommandBody) -> Result<EventKind, String> {
    match body.action.as_str() {
        "idea" => {
            let title = body.title.clone().filter(|title| !title.trim().is_empty());
            let Some(title) = title else {
                return Err("missing title".to_owned());
            };
            Ok(EventKind::IdeaCaptured { title })
        }
        "drop" => Ok(EventKind::Dropped {
            reason: body.reason.clone().unwrap_or_else(|| "dropped".to_owned()),
        }),
        "ready" => Ok(EventKind::TaskReady),
        "spec" => {
            let spec_ref = body.spec_ref.clone().unwrap_or_default();
            let size = match body.size.as_deref() {
                Some("s" | "S") => TaskSize::S,
                Some("m" | "M") => TaskSize::M,
                Some("l" | "L") => TaskSize::L,
                _ => return Err("size must be S, M, or L".to_owned()),
            };
            let declared = if body.touched_paths.is_empty() {
                paths_from_spec_file(body)
            } else {
                body.touched_paths.clone()
            };
            let touched_paths = jarvis_board::normalize_paths(&declared);
            Ok(EventKind::SpecApproved {
                spec_ref,
                size,
                touched_paths,
            })
        }
        _ => Err("unknown command".to_owned()),
    }
}

fn paths_from_spec_file(body: &CommandBody) -> Vec<String> {
    let repo = body.repo_path.as_deref().unwrap_or("");
    let spec_ref = body.spec_ref.as_deref().unwrap_or("");
    if spec_on_disk(repo, spec_ref).is_err() {
        return Vec::new();
    }
    let path = std::path::Path::new(repo).join(spec_ref);
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    jarvis_board::parse_touched_paths(&text)
}

fn spec_on_disk(repo: &str, spec_ref: &str) -> Result<(), ()> {
    if repo.is_empty()
        || spec_ref.is_empty()
        || spec_ref.contains("..")
        || spec_ref.starts_with('/')
        || !(spec_ref.starts_with("openspec/changes/") || spec_ref.starts_with("specs/"))
    {
        return Err(());
    }
    if std::path::Path::new(repo).join(spec_ref).is_file() {
        Ok(())
    } else {
        Err(())
    }
}

async fn get_board(
    State(app): State<Arc<App>>,
    Path(project_id): Path<String>,
) -> Json<BoardResponse> {
    let guard = app.lock();
    Json(project_board(
        &project_id,
        guard.boards.get(&project_id),
        &guard.store,
    ))
}

/// Download the board projection. The body is the same JSON as
/// `GET /v1/projects/{id}/board`. This route only reads the log.
async fn export_board(
    State(app): State<Arc<App>>,
    Path(project_id): Path<String>,
) -> axum::response::Response {
    let guard = app.lock();
    let document = project_board(&project_id, guard.boards.get(&project_id), &guard.store);
    drop(guard);
    let bytes = serde_json::to_vec(&document).expect("board json");
    let filename = export_filename(&project_id);
    axum::response::Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "application/json")
        .header(
            CONTENT_DISPOSITION,
            format!("attachment; filename=\"{filename}\""),
        )
        .body(axum::body::Body::from(bytes))
        .expect("response")
}

/// ASCII filename safe to place inside a quoted `Content-Disposition` value.
fn export_filename(project_id: &str) -> String {
    let safe: String = project_id
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' {
                ch
            } else {
                '-'
            }
        })
        .collect();
    let safe = safe.trim_matches('-');
    if safe.is_empty() {
        "board.json".to_owned()
    } else {
        format!("board-{safe}.json")
    }
}

/// The factory canvas is the same board the event log already projected.
/// This route does not append events.
async fn get_factory(
    State(app): State<Arc<App>>,
    Path(project_id): Path<String>,
) -> Json<FactoryResponse> {
    let guard = app.lock();
    let empty = Board::default();
    let board = guard.boards.get(&project_id).unwrap_or(&empty);
    Json(FactoryResponse {
        project_id,
        canvas: jarvis_board::canvas::project(board, now_ms()),
    })
}

async fn import_log(
    State(app): State<Arc<App>>,
    Path(project_id): Path<String>,
    body: String,
) -> axum::response::Response {
    let events = match jarvis_events::parse_jsonl(&body) {
        Ok(events) => events,
        Err(err) => return error_response(StatusCode::BAD_REQUEST, err),
    };
    if let Some(event) = events
        .iter()
        .find(|event| event.corr.project_id != project_id)
    {
        return error_response(
            StatusCode::BAD_REQUEST,
            format!(
                "event {} has project_id {}, expected {project_id}",
                event.id, event.corr.project_id
            ),
        );
    }

    let outcome = {
        let mut guard = app.lock();
        if let Err(err) = guard.store.append_all(&events) {
            return error_response(store_status(&err), err.to_string());
        }
        match load_boards(&guard.store) {
            Ok(boards) => {
                let rejections = rejection_count(&boards, &project_id, &events);
                guard.boards = boards;
                for event in &events {
                    if let Ok(frame) = serde_json::to_string(event) {
                        crate::events::publish(&frame);
                    }
                }
                ImportOutcome {
                    stored: events.len(),
                    rejections,
                }
            }
            Err(err) => {
                return error_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string());
            }
        }
    };
    json_response(StatusCode::OK, &outcome)
}

fn rejection_count(
    boards: &BTreeMap<String, Board>,
    project_id: &str,
    events: &[Envelope],
) -> usize {
    let Some(board) = boards.get(project_id) else {
        return 0;
    };
    let ids: BTreeSet<&str> = events.iter().map(|event| event.id.as_str()).collect();
    board
        .rejected
        .iter()
        .filter(|(event_id, _)| ids.contains(event_id.as_str()))
        .count()
}

fn store_status(err: &StoreError) -> StatusCode {
    match err {
        StoreError::Duplicate { .. } => StatusCode::CONFLICT,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

fn project_board(project_id: &str, board: Option<&Board>, store: &EventStore) -> BoardResponse {
    let empty = Board::default();
    let board = board.unwrap_or(&empty);
    let now_ms = now_ms();
    let estimator = Estimator::from_board(board);
    let intel = board.intel();
    let grouped = board.lanes(now_ms);
    let mut lanes = Vec::with_capacity(Lane::ALL.len());
    for lane in Lane::ALL {
        let mut cards = grouped.get(&lane).cloned().unwrap_or_default();
        if lane == Lane::NeedsYou {
            // `Board::lanes` already orders Needs you by longest wait. Repeat
            // that comparison and break equal waits by card id so two processes
            // do not depend on `HashMap` iteration.
            cards.sort_by(|left, right| {
                right
                    .in_lane_ms(now_ms)
                    .cmp(&left.in_lane_ms(now_ms))
                    .then_with(|| left.id.cmp(&right.id))
            });
        }
        let cards = cards
            .into_iter()
            .map(|card| card_json(card, &estimator, intel.get(&card.id)))
            .collect();
        lanes.push(LaneResponse { lane, cards });
    }
    let events = event_index(store);
    let rejected = board
        .rejected
        .iter()
        .map(|(event_id, reason)| {
            let source = events.get(event_id);
            RejectedEvent {
                event_id: event_id.clone(),
                ts_ms: source.map(|event| event.ts_ms).unwrap_or(0),
                card_id: source
                    .map(|event| event.corr.card_id.clone())
                    .unwrap_or_default(),
                event_type: source
                    .map(event_type_name)
                    .unwrap_or_else(|| "unknown".to_owned()),
                reason: reason.clone(),
            }
        })
        .collect();
    BoardResponse {
        project_id: project_id.to_owned(),
        lanes,
        rejected,
        factory_status: crate::factory::status_label(),
        factory_tickets: crate::factory::tickets(),
    }
}

fn event_index(store: &EventStore) -> BTreeMap<String, Envelope> {
    let mut index = BTreeMap::new();
    let Ok(ids) = store.card_ids() else {
        return index;
    };
    for id in ids {
        let Ok(events) = store.read(&id) else {
            continue;
        };
        for event in events {
            index.insert(event.id.clone(), event);
        }
    }
    index
}

fn event_type_name(event: &Envelope) -> String {
    serde_json::to_value(&event.kind)
        .ok()
        .and_then(|value| {
            value
                .get("type")
                .and_then(|kind| kind.as_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "unknown".to_owned())
}

fn card_json(card: &Card, estimator: &Estimator, intel: Option<&MergeIntel>) -> CardResponse {
    let eta = estimator.eta(card).map(|eta| EtaResponse {
        p50_ms: eta.p50_ms,
        p80_ms: eta.p80_ms,
        samples: eta.samples,
    });
    let factory_lane = card
        .factory_machine
        .as_deref()
        .zip(card.factory_state.as_deref())
        .and_then(|(machine, state)| jarvis_board::factory::lane_for(machine, state));
    CardResponse {
        id: card.id.clone(),
        title: card.title.clone(),
        lane: card.lane,
        size: card.size,
        agent_id: card.agent_id.clone(),
        branch: card.branch.clone(),
        author_family: card.author_family.clone(),
        needs_input: card.needs_input.clone(),
        blocked: card.blocked.clone(),
        ci_passed: card.ci_passed,
        pr: card.pr.clone(),
        merge_approved_by: card.merge_approved_by.clone(),
        gate_failures: card.gate_failures,
        lessons: card.lessons.clone(),
        history: card.history.clone(),
        gates_note: card.gates_note.clone(),
        factory_machine: card.factory_machine.clone(),
        factory_state: card.factory_state.clone(),
        factory_lane,
        gates: jarvis_board::bridge::map_gates(gates_file(card), &card.gate_results),
        spec_ref: card.spec_ref.clone(),
        eta,
        merge_intel: intel.cloned().unwrap_or_else(MergeIntel::not_recorded),
    }
}

fn gates_file(card: &Card) -> Option<Result<jarvis_board::bridge::GatesFile, String>> {
    let workspace = card.workspace_path()?;
    let root = std::path::Path::new(workspace);
    if !root.is_dir() || !root.join(".git").exists() {
        return None;
    }
    let path = root.join("gates.json");
    if !path.is_file() {
        return None;
    }
    match std::fs::read_to_string(&path) {
        Ok(text) => Some(jarvis_board::bridge::read_gates(&text)),
        Err(err) => Some(Err(err.to_string())),
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn json_response(status: StatusCode, body: &impl Serialize) -> axum::response::Response {
    let bytes = serde_json::to_vec(body).expect("response json");
    axum::response::Response::builder()
        .status(status)
        .header(axum::http::header::CONTENT_TYPE, "application/json")
        .body(axum::body::Body::from(bytes))
        .expect("response")
}

fn error_response(status: StatusCode, message: impl Into<String>) -> axum::response::Response {
    json_response(
        status,
        &ErrorBody {
            error: message.into(),
        },
    )
}

#[derive(Serialize)]
struct PasteResponse {
    card_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    idea_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    spec_event_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    spec_ref: Option<String>,
    wrote_spec: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    spec_error: Option<String>,
}

#[derive(Serialize)]
struct FactoryResponse {
    project_id: String,
    #[serde(flatten)]
    canvas: jarvis_board::canvas::FactoryCanvas,
}

#[derive(Serialize)]
struct BoardResponse {
    project_id: String,
    lanes: Vec<LaneResponse>,
    rejected: Vec<RejectedEvent>,
    factory_status: String,
    factory_tickets: Vec<serde_json::Value>,
}

/// Append one user or factory event, assigning the next `seq` for its card.
pub(crate) fn append_assigned_kind(
    org_id: &str,
    project_id: &str,
    card_id: &str,
    kind: jarvis_events::EventKind,
) -> Result<Envelope, String> {
    append_kind("factory", org_id, project_id, card_id, kind)
}

/// Append one event with `id_prefix` in its id. The board must accept it.
pub(crate) fn append_kind(
    id_prefix: &str,
    org_id: &str,
    project_id: &str,
    card_id: &str,
    kind: jarvis_events::EventKind,
) -> Result<Envelope, String> {
    let app = APP
        .get()
        .ok_or_else(|| "data directory was not initialized".to_owned())?;
    let mut guard = app.lock();
    let existing = guard.store.read(card_id).map_err(|err| err.to_string())?;
    let seq = existing
        .last()
        .map(|event| event.seq.saturating_add(1))
        .unwrap_or(1);
    let event = Envelope {
        id: format!("{id_prefix}-{card_id}-{seq}"),
        seq,
        ts_ms: now_ms(),
        corr: jarvis_events::Correlation {
            org_id: org_id.to_owned(),
            project_id: project_id.to_owned(),
            card_id: card_id.to_owned(),
            ..jarvis_events::Correlation::default()
        },
        kind,
    };
    let board = guard.boards.entry(project_id.to_owned()).or_default();
    board.apply(&event).map_err(|err| format!("{err:?}"))?;
    guard.store.append(&event).map_err(|err| err.to_string())?;
    if let Ok(frame) = serde_json::to_string(&event) {
        crate::events::publish(&frame);
    }
    Ok(event)
}

#[derive(Serialize)]
struct LaneResponse {
    lane: Lane,
    cards: Vec<CardResponse>,
}

#[derive(Serialize)]
struct CardResponse {
    id: String,
    title: String,
    lane: Lane,
    size: Option<TaskSize>,
    agent_id: Option<String>,
    branch: Option<String>,
    author_family: Option<ModelFamily>,
    needs_input: Option<String>,
    blocked: Option<String>,
    ci_passed: Option<bool>,
    pr: Option<String>,
    merge_approved_by: Option<String>,
    gate_failures: u32,
    lessons: Vec<String>,
    history: Vec<LaneVisit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gates_note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    factory_machine: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    factory_state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    factory_lane: Option<Lane>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    gates: Vec<jarvis_board::bridge::ProjectedGate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    spec_ref: Option<String>,
    eta: Option<EtaResponse>,
    merge_intel: MergeIntel,
}

#[derive(Serialize)]
struct EtaResponse {
    p50_ms: i64,
    p80_ms: i64,
    samples: usize,
}

#[derive(Serialize)]
struct RejectedEvent {
    event_id: String,
    ts_ms: i64,
    card_id: String,
    event_type: String,
    reason: Rejection,
}

#[derive(Serialize)]
struct ImportOutcome {
    stored: usize,
    rejections: usize,
}

#[derive(Serialize)]
struct ErrorBody {
    error: String,
}
