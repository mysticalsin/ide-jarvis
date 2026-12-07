//! Autonomous multi-step streaming Agent Loop (`POST /v1/code/threads/{id}/agent-run`).
//!
//! Runs a bounded, harness-governed tool-calling loop over Server-Sent Events (SSE):
//! - Read tools: `list_files`, `search_code`, `read_file`, `git_diff`
//! - Write tool: `edit_file` (respects `plan` / `ask` / `auto_edit` permission modes and
//!   records pre-turn checkpoints for 1-click Time-Travel Revert)
//! - Execution tool: `run_command` — executed STRICTLY inside the project's isolated VM /
//!   OS sandbox via `sandbox::exec_in_project_vm` (zero host secrets, isolated `/home`,
//!   enforced egress policy), feeding stdout/stderr/exit_code back into the loop so the
//!   agent can self-heal compiler and test failures automatically!

use std::collections::{BTreeSet, HashMap};
use std::convert::Infallible;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::extract::{Path as AxumPath, Query};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::stream::Stream;
use jarvis_events::RequestKind;
use jarvis_harness::{HarnessCatalog, TaskSelectionRequest, TaskSelectionResult};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot, Notify};

use crate::llm_stream::ToolCallFilter;
use crate::workspace_code::{AgentToolTrace, FileCheckpoint, ProposedEdit, ThreadTurn};
use crate::{board_route, code_intel, llm, sandbox, workspace_code};

const MAX_TOOL_OUTPUT_CHARS: usize = 6_000;
const MAX_AGENT_STEPS_CAP: usize = 8;

#[derive(Debug, Clone)]
enum ApprovalDecision {
    Approve,
    Reject,
    Edit {
        command: Option<String>,
        content: Option<String>,
    },
}

struct ActiveRun {
    thread_id: String,
    cancelled: Arc<AtomicBool>,
    cancel_notify: Arc<Notify>,
    pending: Mutex<HashMap<String, oneshot::Sender<ApprovalDecision>>>,
}

static ACTIVE_RUNS: OnceLock<Mutex<HashMap<String, Arc<ActiveRun>>>> = OnceLock::new();
static RUN_SEQ: AtomicU64 = AtomicU64::new(1);

fn active_runs() -> &'static Mutex<HashMap<String, Arc<ActiveRun>>> {
    ACTIVE_RUNS.get_or_init(|| Mutex::new(HashMap::new()))
}

struct RunGuard(String);

impl Drop for RunGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = active_runs().lock() {
            if let Some(run) = map.remove(&self.0) {
                if let Ok(mut pending) = run.pending.lock() {
                    pending.clear();
                }
            }
        }
    }
}

fn next_run_id() -> String {
    let seq = RUN_SEQ.fetch_add(1, Ordering::Relaxed);
    let ts = workspace_code::now_ms_pub();
    format!("run-{ts}-{seq}")
}

fn approval_timeout() -> Duration {
    let ms = std::env::var("JARVIS_APPROVAL_TIMEOUT_MS")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(300_000)
        .clamp(50, 600_000);
    Duration::from_millis(ms)
}

pub fn router() -> Router {
    Router::new()
        .route("/v1/code/threads/{id}/agent-run", post(run_agent_stream))
        .route(
            "/v1/code/threads/{id}/agent-run/{run_id}/decision",
            post(post_agent_decision),
        )
        .route(
            "/v1/code/threads/{id}/agent-run/{run_id}/cancel",
            post(post_agent_cancel),
        )
        .route(
            "/v1/code/threads/{id}/permissions",
            get(list_thread_permissions),
        )
}

fn default_project() -> String {
    "jarvis".to_string()
}

#[derive(Deserialize)]
struct AgentRunBody {
    #[serde(default = "default_project")]
    project: String,
    #[serde(default)]
    root: Option<String>,
    #[serde(default)]
    prompt: String,
    #[serde(default)]
    attached_files: Vec<String>,
    #[serde(default)]
    include_diff: bool,
    #[serde(default = "default_true")]
    auto_codebase: bool,
    #[serde(default)]
    provider_id: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    harness_id: Option<String>,
    #[serde(default)]
    permission_mode: Option<String>,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    allow_tools: Vec<String>,
    #[serde(default)]
    max_steps: Option<usize>,
    #[serde(default)]
    retry_from_turn_id: Option<String>,
    #[serde(default)]
    retry_from_step: Option<usize>,
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
struct DecisionBody {
    #[serde(default)]
    approval_id: Option<String>,
    decision: String,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    content: Option<String>,
}

#[derive(Deserialize, Default)]
struct PermissionsQuery {
    #[serde(default)]
    project: Option<String>,
}

async fn post_agent_decision(
    AxumPath((thread_id, run_id)): AxumPath<(String, String)>,
    Json(body): Json<DecisionBody>,
) -> Response {
    let raw_dec = body.decision.trim().to_ascii_lowercase();
    let parsed_decision = match raw_dec.as_str() {
        "approve" => ApprovalDecision::Approve,
        "reject" => ApprovalDecision::Reject,
        "edit" => {
            let cmd = body
                .command
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned);
            let content = body.content.clone();
            if cmd.is_none() && content.is_none() {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": "decision=edit requires non-empty command or content" })),
                )
                    .into_response();
            }
            ApprovalDecision::Edit {
                command: cmd,
                content,
            }
        }
        other => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("unknown decision `{other}`; expected approve|reject|edit") })),
            )
                .into_response();
        }
    };

    let run = {
        let Ok(map) = active_runs().lock() else {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "active runs lock poisoned" })),
            )
                .into_response();
        };
        map.get(&run_id)
            .filter(|r| r.thread_id == thread_id)
            .cloned()
    };
    let Some(run) = run else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("active run not found: {run_id}") })),
        )
            .into_response();
    };

    let (chosen_id, sender) = {
        let Ok(mut pending) = run.pending.lock() else {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "pending lock poisoned" })),
            )
                .into_response();
        };
        let key = if let Some(aid) = body
            .approval_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            aid.to_string()
        } else if pending.len() == 1 {
            pending.keys().next().cloned().unwrap_or_default()
        } else if pending.is_empty() {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "no pending approval for run" })),
            )
                .into_response();
        } else {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "multiple approvals pending; specify approval_id" })),
            )
                .into_response();
        };
        let Some(tx) = pending.remove(&key) else {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": format!("pending approval `{key}` not found") })),
            )
                .into_response();
        };
        (key, tx)
    };

    if sender.send(parsed_decision).is_err() {
        return (
            StatusCode::GONE,
            Json(json!({ "error": "approval waiter already closed" })),
        )
            .into_response();
    }

    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "run_id": run_id,
            "approval_id": chosen_id,
            "decision": raw_dec,
        })),
    )
        .into_response()
}

async fn list_thread_permissions(
    AxumPath(thread_id): AxumPath<String>,
    Query(query): Query<PermissionsQuery>,
) -> Response {
    let project = query.project.as_deref().unwrap_or("jarvis");
    match board_route::list_agent_permission_events(project, &thread_id) {
        Ok(events) => (StatusCode::OK, Json(json!({ "events": events }))).into_response(),
        Err(msg) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": msg })),
        )
            .into_response(),
    }
}

async fn post_agent_cancel(AxumPath((thread_id, run_id)): AxumPath<(String, String)>) -> Response {
    let run = {
        let Ok(map) = active_runs().lock() else {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "active runs lock poisoned" })),
            )
                .into_response();
        };
        map.get(&run_id)
            .filter(|r| r.thread_id == thread_id)
            .cloned()
    };
    let Some(run) = run else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("active run not found: {run_id}") })),
        )
            .into_response();
    };

    run.cancelled.store(true, Ordering::SeqCst);
    if let Ok(mut pending) = run.pending.lock() {
        pending.clear();
    }
    run.cancel_notify.notify_waiters();

    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "run_id": run_id,
            "cancelled": true,
        })),
    )
        .into_response()
}

#[derive(Debug, Clone)]
struct ParsedToolCall {
    name: String,
    arguments: Value,
}

async fn run_agent_stream(
    AxumPath(thread_id): AxumPath<String>,
    Json(body): Json<AgentRunBody>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let (tx, rx) = mpsc::channel::<Result<Event, Infallible>>(64);

    tokio::spawn(async move {
        if let Err(err) = execute_agent_loop(thread_id, body, &tx).await {
            let _ = send_sse(&tx, "error", json!({ "error": err })).await;
        }
    });

    let stream = futures_util::stream::unfold(rx, |mut rx| async {
        rx.recv().await.map(|item| (item, rx))
    });

    Sse::new(stream).keep_alive(KeepAlive::default())
}

async fn send_sse(
    tx: &mpsc::Sender<Result<Event, Infallible>>,
    event_name: &str,
    payload: Value,
) -> Result<(), ()> {
    let ev = Event::default().event(event_name).data(payload.to_string());
    tx.send(Ok(ev)).await.map_err(|_| ())
}

/// Runs one LLM call with real upstream streaming and forwards every visible text
/// delta to the SSE client the moment it arrives. `<tool_call>` blocks are hidden
/// from the live text (they are parsed from the full reply afterwards).
///
/// The first delta also emits `status {phase: "streaming", ttft_ms}` with the time to
/// first token measured inside jarvisd (request dispatch → first upstream delta), and
/// a finished call emits `status {phase: "llm_done", hud}`.
async fn stream_llm_step(
    chat_req: llm::ChatBody,
    tx: &mpsc::Sender<Result<Event, Infallible>>,
    cancel: Option<Arc<AtomicBool>>,
    step: usize,
) -> Result<llm::CompletionOutcome, (StatusCode, String)> {
    let (dtx, mut drx) = mpsc::unbounded_channel::<(String, Option<u64>)>();
    let fut = llm::run_completion_stream(
        chat_req,
        move |text, ttft| {
            let _ = dtx.send((text.to_owned(), ttft));
        },
        cancel,
    );
    tokio::pin!(fut);
    let mut filter = ToolCallFilter::default();
    let result = loop {
        tokio::select! {
            biased;
            Some((text, ttft)) = drx.recv() => {
                if let Some(ms) = ttft {
                    let _ = send_sse(
                        tx,
                        "status",
                        json!({ "phase": "streaming", "step": step, "ttft_ms": ms }),
                    )
                    .await;
                }
                let visible = filter.push(&text);
                if !visible.is_empty() {
                    let _ = send_sse(tx, "delta", json!({ "text": visible })).await;
                }
            }
            res = &mut fut => break res,
        }
    };
    while let Ok((text, _ttft)) = drx.try_recv() {
        let visible = filter.push(&text);
        if !visible.is_empty() {
            let _ = send_sse(tx, "delta", json!({ "text": visible })).await;
        }
    }
    let tail = filter.finish();
    if !tail.is_empty() {
        let _ = send_sse(tx, "delta", json!({ "text": tail })).await;
    }
    if let Ok(outcome) = &result {
        let _ = send_sse(
            tx,
            "status",
            json!({ "phase": "llm_done", "step": step, "hud": outcome.hud_json() }),
        )
        .await;
    }
    result
}

/// Run-level HUD: latest measured TTFT / tokens-per-second plus provider-reported
/// totals. A total is `null` as soon as one call did not report it (no partial sums).
#[derive(Default)]
struct HudTotals {
    calls: u32,
    ttft_ms: Option<u64>,
    tps: Option<f64>,
    streamed: bool,
    tokens_in: Option<u64>,
    tokens_out: Option<u64>,
    cost_usd: Option<f64>,
    incomplete_in: bool,
    incomplete_out: bool,
    incomplete_cost: bool,
}

impl HudTotals {
    fn add(&mut self, o: &llm::CompletionOutcome) {
        self.calls += 1;
        if o.ttft_ms.is_some() {
            self.ttft_ms = o.ttft_ms;
        }
        if let Some(tps) = o.tokens_per_second() {
            self.tps = Some(tps);
        }
        self.streamed |= o.streamed;
        match o.tokens_in {
            Some(n) if !self.incomplete_in => {
                self.tokens_in = Some(self.tokens_in.unwrap_or(0) + n)
            }
            _ => {
                self.incomplete_in = true;
                self.tokens_in = None;
            }
        }
        match o.tokens_out {
            Some(n) if !self.incomplete_out => {
                self.tokens_out = Some(self.tokens_out.unwrap_or(0) + n)
            }
            _ => {
                self.incomplete_out = true;
                self.tokens_out = None;
            }
        }
        match o.cost_usd {
            Some(c) if !self.incomplete_cost => {
                self.cost_usd = Some(self.cost_usd.unwrap_or(0.0) + c)
            }
            _ => {
                self.incomplete_cost = true;
                self.cost_usd = None;
            }
        }
    }

    fn json(&self, total_ms: u64) -> Value {
        json!({
            "llm_calls": self.calls,
            "ttft_ms": self.ttft_ms,
            "tps": self.tps,
            "total_ms": total_ms,
            "tokens_in": self.tokens_in,
            "tokens_out": self.tokens_out,
            "cost_usd": self.cost_usd,
            "streamed": self.streamed,
        })
    }
}

async fn execute_agent_loop(
    thread_id: String,
    body: AgentRunBody,
    tx: &mpsc::Sender<Result<Event, Infallible>>,
) -> Result<(), String> {
    let data_dir = board_route::data_dir()?;
    let project = body.project.trim().to_string();
    let existing = workspace_code::load_thread_for_agent(&data_dir, &project, &thread_id)?;
    let root_str = body.root.as_deref().or(existing.workspace_root.as_deref());
    let ws_root = resolve_agent_root(&project, root_str);

    let (prompt, retry_cutoff_idx, restored_files, retry_step_used) =
        if let Some(ref retry_turn_id) = body.retry_from_turn_id {
            let turn_idx = existing
                .messages
                .iter()
                .position(|m| &m.id == retry_turn_id)
                .ok_or_else(|| format!("turn not found: {retry_turn_id}"))?;
            let from_step = body.retry_from_step.unwrap_or(1).max(1);
            let target_idx = if existing.messages[turn_idx].role == "assistant" {
                turn_idx
            } else if existing
                .messages
                .get(turn_idx + 1)
                .is_some_and(|m| m.role == "assistant")
            {
                turn_idx + 1
            } else {
                turn_idx
            };
            let pair_start = existing.messages[..=target_idx]
                .iter()
                .rposition(|m| m.role == "user")
                .unwrap_or(turn_idx);
            let chosen_prompt = if body.prompt.trim().is_empty() {
                existing.messages[pair_start].content.trim().to_string()
            } else {
                body.prompt.trim().to_string()
            };
            if chosen_prompt.is_empty() {
                return Err("prompt cannot be empty".to_string());
            }
            let restored = restore_checkpoints_for_retry(
                &ws_root,
                &existing.messages[target_idx..],
                from_step,
            )?;
            (chosen_prompt, pair_start, restored, Some(from_step))
        } else {
            let trimmed = body.prompt.trim().to_string();
            if trimmed.is_empty() {
                return Err("prompt cannot be empty".to_string());
            }
            (trimmed, existing.messages.len(), Vec::new(), None)
        };

    let permission_mode = workspace_code::normalize_permission_mode_pub(
        body.permission_mode
            .as_deref()
            .or(Some(existing.permission_mode.as_str())),
    );
    let approval_mode = if permission_mode == "plan" {
        "plan"
    } else if body.mode.as_deref() == Some("ask")
        || (body.mode.is_none() && permission_mode == "ask")
    {
        "ask"
    } else {
        "auto"
    };

    let run_id = next_run_id();
    let active_run = Arc::new(ActiveRun {
        thread_id: thread_id.clone(),
        cancelled: Arc::new(AtomicBool::new(false)),
        cancel_notify: Arc::new(Notify::new()),
        pending: Mutex::new(HashMap::new()),
    });
    if let Ok(mut map) = active_runs().lock() {
        map.insert(run_id.clone(), Arc::clone(&active_run));
    }
    let _run_guard = RunGuard(run_id.clone());

    // 1. Auto-select harness + determine bounded loop budget.
    let harness_pick = select_harness(
        &data_dir,
        &project,
        &prompt,
        &body.attached_files,
        body.harness_id.as_deref(),
    );
    let harness_budget = harness_pick.as_ref().map_or(6usize, |h| {
        h.selected.file.loop_budgets.max_iterations as usize
    });
    let max_steps = body
        .max_steps
        .unwrap_or(harness_budget)
        .clamp(1, MAX_AGENT_STEPS_CAP);

    let vm_backend = sandbox::active_vm_backend_label(&project);

    let _ = send_sse(
        tx,
        "status",
        json!({
            "phase": "started",
            "run_id": run_id,
            "thread_id": thread_id,
            "permission_mode": permission_mode,
            "approval_mode": approval_mode,
            "max_steps": max_steps,
            "vm_backend": vm_backend,
            "harness": harness_pick.as_ref().map(|h| json!({
                "id": h.selected.id,
                "name": h.selected.name,
                "accent": h.selected.accent,
                "mode": h.selection_mode,
            })),
        }),
    )
    .await;

    if let Some(from_step) = retry_step_used {
        let _ = send_sse(
            tx,
            "status",
            json!({
                "phase": "restored_checkpoint",
                "run_id": run_id,
                "restored_files": restored_files,
                "retry_from_step": from_step,
            }),
        )
        .await;
    }

    // 2. Gather explicitly attached files + automatic @codebase relevant files.
    let mut attached_clean: Vec<String> = Vec::new();
    let mut seen_paths = BTreeSet::new();
    for raw in &body.attached_files {
        let p = raw.trim().trim_start_matches('/').to_string();
        if !p.is_empty() && seen_paths.insert(p.clone()) {
            attached_clean.push(p);
        }
    }
    let mut auto_retrieved: Vec<String> = Vec::new();
    if body.auto_codebase {
        let ws_clone = ws_root.clone();
        let q_clone = prompt.clone();
        if let Ok(found) = tokio::task::spawn_blocking(move || {
            code_intel::relevant_files_for_query(&ws_clone, &q_clone, 4)
        })
        .await
        {
            for p in found {
                if seen_paths.insert(p.clone()) {
                    auto_retrieved.push(p);
                }
            }
        }
    }

    if !auto_retrieved.is_empty() {
        let _ = send_sse(
            tx,
            "status",
            json!({
                "phase": "codebase_context",
                "retrieved_files": auto_retrieved,
            }),
        )
        .await;
    }

    // Build initial workspace context block.
    let mut context_block = String::new();
    for rel in attached_clean.iter().chain(auto_retrieved.iter()).take(8) {
        if let Some(full) = safe_join(&ws_root, rel) {
            if let Ok(text) = fs::read_to_string(&full) {
                let snippet: String = text.chars().take(4_000).collect();
                context_block.push_str(&format!("\n--- FILE: {rel} ---\n{snippet}\n"));
            }
        }
    }
    if body.include_diff {
        let diff = git_diff_text(&ws_root);
        if !diff.is_empty() {
            let trimmed: String = diff.chars().take(4_000).collect();
            context_block.push_str(&format!("\n--- GIT DIFF ---\n{trimmed}\n"));
        }
    }

    let harness_inst = harness_pick
        .as_ref()
        .map(|h| h.selected.file.instructions.clone())
        .unwrap_or_default();

    let system_prompt = format!(
        "You are Jarvis Autonomous Coding Agent operating inside project `{project}` (permission mode: `{permission_mode}`, isolated VM backend: `{vm_backend}`).\n\
         {harness_inst}\n\
         You may call real tools by emitting one or more `<tool_call>{{\"name\":\"...\",\"arguments\":{{...}}}}</tool_call>` blocks:\n\
         - `list_files`: {{\"query\": \"optional filter\"}}\n\
         - `search_code`: {{\"query\": \"text to search\", \"glob\": \"optional glob\"}}\n\
         - `read_file`: {{\"path\": \"relative/path\", \"start_line\": 1, \"end_line\": 120}}\n\
         - `edit_file`: {{\"path\": \"relative/path\", \"content\": \"full new file content\", \"summary\": \"short reason\"}} (or `{{\"path\":\"...\",\"search\":\"old\",\"replace\":\"new\"}}`)\n\
         - `run_command`: {{\"command\": \"shell command executed inside isolated project VM\"}}\n\
         - `git_diff`: {{}}\n\
         When you emit `<tool_call>` blocks, wait for the tool results before concluding. \
         When finished, reply cleanly in Markdown without `<tool_call>` blocks (you may also include ```edit:path blocks if proposing edits for review)."
    );

    // Seed message history from previous turns (last 6 messages prior to any retried turn).
    let mut messages: Vec<llm::ChatMessage> = existing.messages[..retry_cutoff_idx]
        .iter()
        .rev()
        .take(6)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|m| llm::ChatMessage {
            role: m.role.clone(),
            content: m.content.clone(),
        })
        .collect();

    let first_user_msg = if context_block.is_empty() {
        prompt.clone()
    } else {
        format!("{prompt}\n\n[Workspace Context]{context_block}")
    };
    messages.push(llm::ChatMessage {
        role: "user".to_string(),
        content: first_user_msg,
    });

    let handoff_from_model = existing.messages[..retry_cutoff_idx]
        .iter()
        .rev()
        .find(|m| m.role == "assistant")
        .and_then(|m| m.model.clone());

    let started = Instant::now();
    let mut tool_traces: Vec<AgentToolTrace> = Vec::new();
    let mut collected_edits: Vec<ProposedEdit> = Vec::new();
    let mut checkpoints: Vec<FileCheckpoint> = Vec::new();
    let mut checkpointed_step_paths: BTreeSet<(usize, String)> = BTreeSet::new();
    let mut modified_paths: Vec<String> = Vec::new();
    let mut auto_applied = false;
    let mut final_text = String::new();
    let mut final_model = body.model.clone().unwrap_or_default();
    let mut final_provider = String::new();
    let mut total_scrubbed = 0usize;
    let mut hud = HudTotals::default();

    'outer: for step in 1..=max_steps {
        if active_run.cancelled.load(Ordering::SeqCst) || tx.is_closed() {
            break 'outer;
        }
        let _ = send_sse(
            tx,
            "status",
            json!({ "phase": "thinking", "run_id": run_id, "step": step, "max_steps": max_steps }),
        )
        .await;

        let chat_req = llm::ChatBody {
            provider_id: body.provider_id.clone(),
            model: body.model.clone(),
            system: Some(system_prompt.clone()),
            prompt: None,
            messages: messages.clone(),
            temperature: Some(0.2),
            max_tokens: Some(2_048),
            scrub_secrets: true,
        };

        let outcome = match stream_llm_step(
            chat_req,
            tx,
            Some(Arc::clone(&active_run.cancelled)),
            step,
        )
        .await
        {
            Ok(out) => out,
            Err((_, msg)) => {
                if active_run.cancelled.load(Ordering::SeqCst) || tx.is_closed() {
                    break 'outer;
                }
                return Err(msg);
            }
        };
        hud.add(&outcome);
        final_model = outcome.model.clone();
        final_provider = outcome.provider_name.clone();
        total_scrubbed += outcome.scrubbed_secrets;

        if active_run.cancelled.load(Ordering::SeqCst) || tx.is_closed() {
            final_text = strip_tool_call_tags(&outcome.text);
            break 'outer;
        }

        let calls = parse_tool_calls(&outcome.text);
        let prose = strip_tool_call_tags(&outcome.text);

        if calls.is_empty() {
            // Real upstream deltas were already forwarded as they arrived. Only when the
            // provider could not stream (fallback) is the full reply sent here in chunks.
            if !outcome.streamed {
                for chunk in chunk_text(&prose, 96) {
                    let _ = send_sse(tx, "delta", json!({ "text": chunk })).await;
                }
            }
            // Extract any ```edit:path blocks from the final prose too.
            let fenced_edits = workspace_code::extract_proposed_edits_pub(&prose);
            for edit in fenced_edits {
                let preview = diff_preview_for_edit(&ws_root, &edit);
                apply_or_record_edit(
                    &ws_root,
                    &permission_mode,
                    false,
                    step,
                    edit,
                    preview,
                    &mut collected_edits,
                    &mut checkpoints,
                    &mut checkpointed_step_paths,
                    &mut modified_paths,
                    &mut auto_applied,
                    tx,
                )
                .await;
            }
            final_text = prose;
            break;
        }

        // Reasoning emitted alongside tool calls was streamed live (with the
        // `<tool_call>` blocks hidden); on fallback it is replayed in one delta.
        if !outcome.streamed && !prose.is_empty() {
            let _ = send_sse(tx, "delta", json!({ "text": format!("{prose}\n") })).await;
        } else if outcome.streamed && !prose.is_empty() {
            let _ = send_sse(tx, "delta", json!({ "text": "\n" })).await;
        }
        messages.push(llm::ChatMessage {
            role: "assistant".to_string(),
            content: outcome.text.clone(),
        });

        let mut tool_results_block = String::new();
        for (call_idx, call) in calls.into_iter().enumerate() {
            if active_run.cancelled.load(Ordering::SeqCst) || tx.is_closed() {
                break 'outer;
            }
            let call_name = call.name.clone();
            let mut args_summary = summarize_args(&call.arguments);
            let _ = send_sse(
                tx,
                "tool_start",
                json!({
                    "step": step,
                    "tool": call_name,
                    "args_summary": args_summary,
                }),
            )
            .await;

            let t0 = Instant::now();
            let needs_approval = approval_mode == "ask"
                && !body.allow_tools.iter().any(|allowed| allowed == &call_name)
                && matches!(call_name.as_str(), "run_command" | "edit_file");

            let (ok, summary, output, vm_iso, vm_be, maybe_edit, diff_preview, force_apply) =
                if needs_approval {
                    match await_ask_approval(
                        &active_run,
                        &run_id,
                        &project,
                        existing.card_id.as_deref(),
                        &thread_id,
                        &ws_root,
                        &permission_mode,
                        step,
                        call_idx,
                        call,
                        tx,
                    )
                    .await
                    {
                        AskOutcome::Run(approved_call, pre_edit, forced_apply) => {
                            args_summary = summarize_args(&approved_call.arguments);
                            if let Some(prep) = pre_edit {
                                (
                                    true,
                                    prep.summary,
                                    prep.output,
                                    false,
                                    None,
                                    Some(prep.edit),
                                    prep.diff_preview,
                                    forced_apply,
                                )
                            } else {
                                let (ok, sum, out, iso, be, ed, dp) = execute_single_tool(
                                    &project,
                                    &ws_root,
                                    &permission_mode,
                                    step,
                                    &approved_call,
                                    tx,
                                    Arc::clone(&active_run.cancelled),
                                )
                                .await;
                                (ok, sum, out, iso, be, ed, dp, forced_apply)
                            }
                        }
                        AskOutcome::Denied(reason) => {
                            let cancelled_now = active_run.cancelled.load(Ordering::SeqCst);
                            let dur_ms = u64::try_from(t0.elapsed().as_millis()).unwrap_or(0);
                            let trace = AgentToolTrace {
                                step,
                                tool: reason.tool.clone(),
                                args_summary: args_summary.clone(),
                                ok: false,
                                summary: reason.message.clone(),
                                output_preview: reason.message.clone(),
                                duration_ms: dur_ms,
                                vm_isolated: false,
                                vm_backend: None,
                                diff_preview: None,
                            };
                            let _ = send_sse(
                                tx,
                                "tool_result",
                                serde_json::to_value(&trace).unwrap_or(json!({})),
                            )
                            .await;
                            tool_traces.push(trace);
                            tool_results_block.push_str(&format!(
                                "<tool_result name=\"{}\" ok=\"false\">\n{}\n</tool_result>\n",
                                reason.tool, reason.message
                            ));
                            if cancelled_now || tx.is_closed() {
                                break 'outer;
                            }
                            continue;
                        }
                    }
                } else {
                    let (ok, sum, out, iso, be, ed, dp) = execute_single_tool(
                        &project,
                        &ws_root,
                        &permission_mode,
                        step,
                        &call,
                        tx,
                        Arc::clone(&active_run.cancelled),
                    )
                    .await;
                    (ok, sum, out, iso, be, ed, dp, false)
                };

            let dur_ms = u64::try_from(t0.elapsed().as_millis()).unwrap_or(0);

            if let Some(edit) = maybe_edit {
                apply_or_record_edit(
                    &ws_root,
                    &permission_mode,
                    force_apply,
                    step,
                    edit,
                    diff_preview.clone(),
                    &mut collected_edits,
                    &mut checkpoints,
                    &mut checkpointed_step_paths,
                    &mut modified_paths,
                    &mut auto_applied,
                    tx,
                )
                .await;
            }

            let preview: String = output.chars().take(1_200).collect();
            let trace = AgentToolTrace {
                step,
                tool: call_name.clone(),
                args_summary: args_summary.clone(),
                ok,
                summary: summary.clone(),
                output_preview: preview.clone(),
                duration_ms: dur_ms,
                vm_isolated: vm_iso,
                vm_backend: vm_be.clone(),
                diff_preview,
            };
            let _ = send_sse(
                tx,
                "tool_result",
                serde_json::to_value(&trace).unwrap_or(json!({})),
            )
            .await;
            tool_traces.push(trace);

            if active_run.cancelled.load(Ordering::SeqCst) || tx.is_closed() {
                break 'outer;
            }

            let bounded: String = output.chars().take(MAX_TOOL_OUTPUT_CHARS).collect();
            tool_results_block.push_str(&format!(
                "<tool_result name=\"{}\" ok=\"{}\">\n{}\n</tool_result>\n",
                call_name, ok, bounded
            ));
        }

        messages.push(llm::ChatMessage {
            role: "user".to_string(),
            content: format!(
                "Tool execution results (step {step}/{max_steps}):\n{tool_results_block}\n\
                 Continue fixing/verifying if needed, or provide your final concise answer."
            ),
        });

        if step == max_steps {
            final_text = format!(
                "Completed {step} autonomous tool step(s) (reached harness step budget of {max_steps}). Review tool outputs and diffs above."
            );
            let _ = send_sse(tx, "delta", json!({ "text": final_text })).await;
        }
    }

    let stopped = active_run.cancelled.load(Ordering::SeqCst);
    if stopped && final_text.trim().is_empty() {
        final_text = "Stopped by user.".to_string();
    }

    let turn_diff = if !modified_paths.is_empty() {
        compute_turn_diff(&ws_root, &modified_paths)
    } else {
        None
    };

    let handoff = handoff_from_model.filter(|prev| !prev.is_empty() && prev != &final_model);
    let now = workspace_code::now_ms_pub();
    let seq_u = workspace_code::next_seq_pub();
    let seq_a = workspace_code::next_seq_pub();
    let latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(0);

    let user_turn = ThreadTurn {
        id: format!("u-{now}-{seq_u}"),
        role: "user".to_string(),
        content: prompt.clone(),
        ts_ms: now,
        attached_files: attached_clean,
        include_diff: body.include_diff,
        harness_id: harness_pick.as_ref().map(|h| h.selected.id.clone()),
        harness_name: harness_pick.as_ref().map(|h| h.selected.name.clone()),
        harness_accent: harness_pick.as_ref().map(|h| h.selected.accent.clone()),
        harness_mode: harness_pick.as_ref().map(|h| h.selection_mode.clone()),
        provider_name: None,
        model: None,
        handoff_from_model: None,
        permission_mode: Some(permission_mode.clone()),
        auto_applied: false,
        turn_diff: None,
        checkpoint_files: Vec::new(),
        latency_ms: None,
        scrubbed_secrets: 0,
        edits: Vec::new(),
        tool_calls: Vec::new(),
    };

    let assistant_turn = ThreadTurn {
        id: format!("a-{}-{seq_a}", now + 1),
        role: "assistant".to_string(),
        content: final_text,
        ts_ms: now + 1,
        attached_files: auto_retrieved,
        include_diff: false,
        harness_id: harness_pick.as_ref().map(|h| h.selected.id.clone()),
        harness_name: harness_pick.as_ref().map(|h| h.selected.name.clone()),
        harness_accent: harness_pick.as_ref().map(|h| h.selected.accent.clone()),
        harness_mode: harness_pick.as_ref().map(|h| h.selection_mode.clone()),
        provider_name: Some(final_provider),
        model: Some(final_model),
        handoff_from_model: handoff,
        permission_mode: Some(permission_mode.clone()),
        auto_applied,
        turn_diff,
        checkpoint_files: checkpoints,
        latency_ms: Some(latency_ms),
        scrubbed_secrets: total_scrubbed,
        edits: collected_edits,
        tool_calls: tool_traces,
    };

    let updated_thread = workspace_code::append_agent_turns(
        &data_dir,
        &project,
        &thread_id,
        &prompt,
        &permission_mode,
        user_turn,
        assistant_turn,
    )?;

    let _ = send_sse(
        tx,
        "done",
        json!({
            "thread": updated_thread,
            "vm_backend": vm_backend,
            "hud": hud.json(latency_ms),
            "stopped": stopped,
        }),
    )
    .await;

    Ok(())
}

fn restore_checkpoints_for_retry(
    ws_root: &Path,
    turns_tail: &[ThreadTurn],
    from_step: usize,
) -> Result<Vec<String>, String> {
    let mut restored_files = Vec::new();
    let mut seen = BTreeSet::new();
    for (idx, turn) in turns_tail.iter().enumerate().rev() {
        for cp in turn.checkpoint_files.iter().rev() {
            if idx == 0 && cp.step != 0 && cp.step < from_step {
                continue;
            }
            let Some(full) = safe_join(ws_root, &cp.path) else {
                continue;
            };
            if cp.existed {
                if let Some(ref prev) = cp.previous_content {
                    if let Some(parent) = full.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    fs::write(&full, prev.as_bytes())
                        .map_err(|e| format!("failed to restore `{}`: {e}", cp.path))?;
                    if seen.insert(cp.path.clone()) {
                        restored_files.push(cp.path.clone());
                    }
                }
            } else {
                if full.exists() {
                    fs::remove_file(&full)
                        .map_err(|e| format!("failed to remove `{}`: {e}", cp.path))?;
                }
                if seen.insert(cp.path.clone()) {
                    restored_files.push(cp.path.clone());
                }
            }
        }
    }
    Ok(restored_files)
}

struct PreparedEditProposal {
    edit: ProposedEdit,
    diff_preview: Option<String>,
    summary: String,
    output: String,
    before_content: String,
}

struct DeniedReason {
    tool: String,
    message: String,
}

enum AskOutcome {
    Run(ParsedToolCall, Option<Box<PreparedEditProposal>>, bool),
    Denied(DeniedReason),
}

#[allow(clippy::too_many_arguments)]
async fn await_ask_approval(
    active_run: &ActiveRun,
    run_id: &str,
    project: &str,
    card_id: Option<&str>,
    thread_id: &str,
    ws_root: &Path,
    permission_mode: &str,
    step: usize,
    call_idx: usize,
    mut call: ParsedToolCall,
    tx: &mpsc::Sender<Result<Event, Infallible>>,
) -> AskOutcome {
    let tool_name = call.name.clone();
    let args_summary = summarize_args(&call.arguments);

    // Pre-validate before nagging the user: invalid path, missing search text, or empty command
    // fails immediately with the real validation error.
    let (prepared_edit, command_opt, req_kind, reason_str, mut req_payload) =
        if tool_name == "edit_file" {
            match prepare_edit_proposal(ws_root, permission_mode, true, &call) {
                Ok(prep) => {
                    let reason = format!("edit {}", prep.edit.path);
                    let payload = json!({
                        "run_id": run_id,
                        "step": step,
                        "tool": tool_name,
                        "args_summary": args_summary,
                        "path": prep.edit.path,
                        "summary": prep.edit.summary,
                        "diff_preview": prep.diff_preview,
                    });
                    (
                        Some(prep),
                        None,
                        RequestKind::FileWriteOutsideWorkspace,
                        reason,
                        payload,
                    )
                }
                Err((_sum, msg)) => {
                    return AskOutcome::Denied(DeniedReason {
                        tool: tool_name,
                        message: msg,
                    });
                }
            }
        } else {
            let cmd = call
                .arguments
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if cmd.is_empty() {
                return AskOutcome::Denied(DeniedReason {
                    tool: tool_name,
                    message: "run_command requires a non-empty `command`".to_string(),
                });
            }
            let reason = format!("run `{cmd}`");
            let payload = json!({
                "run_id": run_id,
                "step": step,
                "tool": tool_name,
                "args_summary": args_summary,
                "command": cmd,
            });
            (None, Some(cmd), RequestKind::Command, reason, payload)
        };

    let cancel_fut = active_run.cancel_notify.notified();
    tokio::pin!(cancel_fut);
    cancel_fut.as_mut().enable();

    if active_run.cancelled.load(Ordering::SeqCst) {
        return AskOutcome::Denied(DeniedReason {
            tool: tool_name,
            message: "cancelled".to_string(),
        });
    }

    let timeout = approval_timeout();
    let timeout_ms = u64::try_from(timeout.as_millis()).unwrap_or(300_000);
    let approval_id = format!("apr-{step}-{}", call_idx + 1);
    let (atx, arx) = oneshot::channel::<ApprovalDecision>();
    if let Ok(mut pending) = active_run.pending.lock() {
        pending.insert(approval_id.clone(), atx);
    }

    board_route::record_agent_permission_event(
        project,
        card_id,
        run_id,
        &approval_id,
        thread_id,
        &tool_name,
        req_kind,
        None,
        &reason_str,
    );

    if let Some(obj) = req_payload.as_object_mut() {
        obj.insert("approval_id".to_string(), json!(approval_id));
        obj.insert("timeout_ms".to_string(), json!(timeout_ms));
    }
    let _ = send_sse(tx, "approval_required", req_payload).await;
    let _ = send_sse(
        tx,
        "status",
        json!({
            "phase": "awaiting_approval",
            "run_id": run_id,
            "step": step,
            "approval_id": approval_id,
            "tool": tool_name,
        }),
    )
    .await;

    let decision_result = tokio::select! {
        biased;
        _ = &mut cancel_fut => None,
        res = arx => match res {
            Ok(dec) => Some(Ok(dec)),
            Err(_) => None,
        },
        _ = tokio::time::sleep(timeout) => Some(Err("approval timed out")),
    };

    if let Ok(mut pending) = active_run.pending.lock() {
        pending.remove(&approval_id);
    }

    let mut edited_cmd_out: Option<String> = None;
    let mut final_edit = prepared_edit;
    let (decision_label, reject_msg): (&str, Option<String>) = match decision_result {
        Some(Ok(ApprovalDecision::Approve)) => ("approve", None),
        Some(Ok(ApprovalDecision::Edit { command, content })) => {
            if tool_name == "run_command" {
                if let Some(new_cmd) = command {
                    if let Some(obj) = call.arguments.as_object_mut() {
                        obj.insert("command".to_string(), Value::String(new_cmd.clone()));
                    } else {
                        call.arguments = json!({ "command": new_cmd });
                    }
                    edited_cmd_out = Some(new_cmd);
                }
            } else if let (Some(new_content), Some(ref mut prep)) = (content, &mut final_edit) {
                let d = build_unified_diff_preview(
                    &prep.edit.path,
                    &prep.before_content,
                    &new_content,
                    80,
                );
                prep.diff_preview = (!d.is_empty()).then_some(d);
                let line_count = new_content.lines().count();
                prep.edit.content = new_content;
                prep.summary = format!("{} applied ({line_count} lines)", prep.edit.path);
                prep.output = format!("Edit for {} applied ({line_count} lines).", prep.edit.path);
            }
            ("edit", None)
        }
        Some(Ok(ApprovalDecision::Reject)) => ("reject", Some("rejected by user".to_string())),
        Some(Err(timeout_msg)) => ("timeout", Some(timeout_msg.to_string())),
        None => {
            let msg = if active_run.cancelled.load(Ordering::SeqCst) {
                "cancelled".to_string()
            } else {
                "approval channel closed".to_string()
            };
            ("cancel", Some(msg))
        }
    };

    let _ = command_opt;
    board_route::record_agent_permission_event(
        project,
        card_id,
        run_id,
        &approval_id,
        thread_id,
        &tool_name,
        req_kind,
        Some(decision_label),
        &reason_str,
    );

    let _ = send_sse(
        tx,
        "approval_resolved",
        json!({
            "run_id": run_id,
            "approval_id": approval_id,
            "step": step,
            "tool": tool_name,
            "decision": decision_label,
            "edited_command": edited_cmd_out,
        }),
    )
    .await;

    if let Some(msg) = reject_msg {
        return AskOutcome::Denied(DeniedReason {
            tool: tool_name,
            message: msg,
        });
    }

    AskOutcome::Run(call, final_edit.map(Box::new), true)
}

fn diff_preview_for_edit(ws_root: &Path, edit: &ProposedEdit) -> Option<String> {
    let full = safe_join(ws_root, &edit.path)?;
    let before = fs::read_to_string(&full).unwrap_or_default();
    let preview = build_unified_diff_preview(&edit.path, &before, &edit.content, 80);
    (!preview.is_empty()).then_some(preview)
}

#[allow(clippy::too_many_arguments)]
async fn apply_or_record_edit(
    ws_root: &Path,
    permission_mode: &str,
    force_apply: bool,
    step: usize,
    edit: ProposedEdit,
    diff_preview: Option<String>,
    collected_edits: &mut Vec<ProposedEdit>,
    checkpoints: &mut Vec<FileCheckpoint>,
    checkpointed_step_paths: &mut BTreeSet<(usize, String)>,
    modified_paths: &mut Vec<String>,
    auto_applied: &mut bool,
    tx: &mpsc::Sender<Result<Event, Infallible>>,
) {
    let can_write = force_apply || matches!(permission_mode, "auto_edit" | "full_auto");
    let mut applied_now = false;
    if can_write {
        if let Some(full) = safe_join(ws_root, &edit.path) {
            if checkpointed_step_paths.insert((step, edit.path.clone())) {
                let existed = full.exists();
                let previous_content = existed.then(|| fs::read_to_string(&full).ok()).flatten();
                checkpoints.push(FileCheckpoint {
                    path: edit.path.clone(),
                    existed,
                    previous_content,
                    step,
                });
            }
            if let Some(parent) = full.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if fs::write(&full, &edit.content).is_ok() {
                applied_now = true;
                *auto_applied = true;
                if !modified_paths.contains(&edit.path) {
                    modified_paths.push(edit.path.clone());
                }
            }
        }
    }
    let _ = send_sse(
        tx,
        "edit",
        json!({
            "path": edit.path,
            "summary": edit.summary,
            "applied": applied_now,
            "diff_preview": diff_preview,
        }),
    )
    .await;
    collected_edits.push(edit);
}

const MAX_LIVE_TOOL_OUTPUT_LINES: usize = 200;

async fn execute_single_tool(
    project: &str,
    ws_root: &Path,
    permission_mode: &str,
    step: usize,
    call: &ParsedToolCall,
    tx: &mpsc::Sender<Result<Event, Infallible>>,
    cancel: Arc<AtomicBool>,
) -> (
    bool,
    String,
    String,
    bool,
    Option<String>,
    Option<ProposedEdit>,
    Option<String>,
) {
    match call.name.as_str() {
        "list_files" => {
            let filter = call
                .arguments
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase();
            let root = ws_root.to_path_buf();
            let list =
                tokio::task::spawn_blocking(move || list_workspace_files(&root, &filter, 120))
                    .await
                    .unwrap_or_default();
            let summary = format!("{} files", list.len());
            (true, summary, list.join("\n"), false, None, None, None)
        }
        "search_code" => {
            let query = call
                .arguments
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let glob = call
                .arguments
                .get("glob")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            if query.is_empty() {
                return (
                    false,
                    "missing query".to_string(),
                    "search_code requires a non-empty `query`".to_string(),
                    false,
                    None,
                    None,
                    None,
                );
            }
            let root = ws_root.to_path_buf();
            let (hits, engine, _) = tokio::task::spawn_blocking(move || {
                code_intel::search_files_in_root(&root, &query, false, false, glob.as_deref(), 40)
            })
            .await
            .unwrap_or_else(|_| (Vec::new(), "error", false));
            let formatted: Vec<String> = hits
                .iter()
                .map(|h| format!("{}:{}: {}", h.path, h.line, h.text.trim()))
                .collect();
            let summary = format!("{} matches ({engine})", hits.len());
            (true, summary, formatted.join("\n"), false, None, None, None)
        }
        "read_file" => {
            let rel = call
                .arguments
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let start_line = call
                .arguments
                .get("start_line")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .max(1) as usize;
            let end_line = call
                .arguments
                .get("end_line")
                .and_then(Value::as_u64)
                .unwrap_or((start_line + 140) as u64) as usize;
            let Some(full) = safe_join(ws_root, rel) else {
                return (
                    false,
                    "invalid path".to_string(),
                    format!("refused path outside workspace: {rel}"),
                    false,
                    None,
                    None,
                    None,
                );
            };
            match fs::read_to_string(&full) {
                Ok(content) => {
                    let lines: Vec<String> = content
                        .lines()
                        .enumerate()
                        .skip(start_line - 1)
                        .take(end_line.saturating_sub(start_line) + 1)
                        .map(|(i, l)| format!("{:>4} | {l}", i + 1))
                        .collect();
                    let summary = format!("{rel} ({} lines)", lines.len());
                    (true, summary, lines.join("\n"), false, None, None, None)
                }
                Err(e) => (
                    false,
                    format!("read error: {rel}"),
                    e.to_string(),
                    false,
                    None,
                    None,
                    None,
                ),
            }
        }
        "edit_file" => match prepare_edit_proposal(ws_root, permission_mode, false, call) {
            Ok(prep) => (
                true,
                prep.summary,
                prep.output,
                false,
                None,
                Some(prep.edit),
                prep.diff_preview,
            ),
            Err((sum, msg)) => (false, sum, msg, false, None, None, None),
        },
        "run_command" => {
            let cmd = call
                .arguments
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if cmd.is_empty() {
                return (
                    false,
                    "empty command".to_string(),
                    "run_command requires a non-empty `command`".to_string(),
                    false,
                    None,
                    None,
                    None,
                );
            }
            if permission_mode == "plan" {
                return (
                    false,
                    "blocked in Plan mode".to_string(),
                    "Shell execution is disabled in Plan mode.".to_string(),
                    false,
                    None,
                    None,
                    None,
                );
            }
            run_vm_command_streaming(project, ws_root, step, &cmd, tx, cancel).await
        }
        "git_diff" => {
            let root = ws_root.to_path_buf();
            let diff = tokio::task::spawn_blocking(move || git_diff_text(&root))
                .await
                .unwrap_or_default();
            let summary = if diff.is_empty() {
                "clean working tree".to_string()
            } else {
                format!("{} diff lines", diff.lines().count())
            };
            (true, summary, diff, false, None, None, None)
        }
        other => (
            false,
            format!("unknown tool `{other}`"),
            "Supported tools: list_files, search_code, read_file, edit_file, run_command, git_diff"
                .to_string(),
            false,
            None,
            None,
            None,
        ),
    }
}

fn prepare_edit_proposal(
    ws_root: &Path,
    permission_mode: &str,
    force_apply: bool,
    call: &ParsedToolCall,
) -> Result<PreparedEditProposal, (String, String)> {
    let rel = call
        .arguments
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .trim_start_matches('/')
        .to_string();
    let Some(full_path) = (!rel.is_empty())
        .then(|| safe_join(ws_root, &rel))
        .flatten()
    else {
        return Err((
            "invalid edit path".to_string(),
            format!("invalid workspace path `{rel}`"),
        ));
    };
    if permission_mode == "plan" {
        return Err((
            "blocked in Plan mode".to_string(),
            "File writes are disabled in Plan mode; switch to Ask or Auto-Edit.".to_string(),
        ));
    }
    let summary_arg = call
        .arguments
        .get("summary")
        .and_then(Value::as_str)
        .unwrap_or("Agent edit")
        .to_string();
    let before = fs::read_to_string(&full_path).unwrap_or_default();
    let new_content = if let Some(full_text) = call.arguments.get("content").and_then(Value::as_str)
    {
        full_text.to_string()
    } else if let (Some(search), Some(replace)) = (
        call.arguments.get("search").and_then(Value::as_str),
        call.arguments.get("replace").and_then(Value::as_str),
    ) {
        if !before.contains(search) {
            return Err((
                format!("search block not found in {rel}"),
                "Provided `search` snippet was not found verbatim in target file.".to_string(),
            ));
        }
        before.replacen(search, replace, 1)
    } else {
        return Err((
            "missing content or search/replace".to_string(),
            "edit_file requires `content` or `search`+`replace`".to_string(),
        ));
    };
    let diff_preview = {
        let d = build_unified_diff_preview(&rel, &before, &new_content, 80);
        (!d.is_empty()).then_some(d)
    };
    let line_count = new_content.lines().count();
    let verb = if force_apply || matches!(permission_mode, "auto_edit" | "full_auto") {
        "applied"
    } else {
        "proposed (awaiting approval)"
    };
    let edit = ProposedEdit {
        path: rel.clone(),
        summary: format!("{summary_arg} ({line_count} lines)"),
        content: new_content,
    };
    Ok(PreparedEditProposal {
        edit,
        diff_preview,
        summary: format!("{rel} {verb}"),
        output: format!("Edit for {rel} {verb} ({line_count} lines)."),
        before_content: before,
    })
}

async fn run_vm_command_streaming(
    project: &str,
    ws_root: &Path,
    step: usize,
    cmd: &str,
    tx: &mpsc::Sender<Result<Event, Infallible>>,
    cancel: Arc<AtomicBool>,
) -> (
    bool,
    String,
    String,
    bool,
    Option<String>,
    Option<ProposedEdit>,
    Option<String>,
) {
    let proj = project.to_string();
    let root = ws_root.to_path_buf();
    let cmd_owned = cmd.to_string();
    let (ltx, mut lrx) = mpsc::unbounded_channel::<(String, String)>();
    let mut handle = tokio::task::spawn_blocking(move || {
        let mut emit = |stream: jarvis_workspace::VmStream, line: &str| {
            let _ = ltx.send((stream.as_str().to_string(), line.to_string()));
        };
        let cancel_ref = cancel;
        sandbox::exec_in_project_vm_streaming(&proj, &root, &cmd_owned, &mut emit, &move || {
            cancel_ref.load(std::sync::atomic::Ordering::SeqCst)
        })
    });

    let mut streamed_lines = 0usize;
    let mut truncated_sent = false;
    let mut emit_line = |stream_name: String, raw_line: String| {
        let mut list = Vec::new();
        if streamed_lines < MAX_LIVE_TOOL_OUTPUT_LINES {
            streamed_lines += 1;
            let safe = crate::crash_bundle::redact_text(&raw_line);
            list.push((
                "tool_output",
                json!({
                    "step": step,
                    "tool": "run_command",
                    "stream": stream_name,
                    "line": safe,
                }),
            ));
        } else if !truncated_sent {
            truncated_sent = true;
            list.push((
                "tool_output",
                json!({
                    "step": step,
                    "tool": "run_command",
                    "truncated": true,
                }),
            ));
        }
        list
    };

    let res = loop {
        tokio::select! {
            biased;
            Some((stream_name, line)) = lrx.recv() => {
                for (ev, payload) in emit_line(stream_name, line) {
                    let _ = send_sse(tx, ev, payload).await;
                }
            }
            out = &mut handle => break out,
        }
    };
    while let Ok((stream_name, line)) = lrx.try_recv() {
        for (ev, payload) in emit_line(stream_name, line) {
            let _ = send_sse(tx, ev, payload).await;
        }
    }

    match res {
        Ok(Ok(out)) => {
            let ok = out.exit_code == 0;
            let combined_raw = if out.stderr.trim().is_empty() {
                out.stdout.clone()
            } else if out.stdout.trim().is_empty() {
                out.stderr.clone()
            } else {
                format!("{}\n[stderr]\n{}", out.stdout, out.stderr)
            };
            let combined = crate::crash_bundle::redact_text(&combined_raw);
            let summary = format!(
                "exit {} · VM {} ({}ms)",
                out.exit_code,
                out.backend.as_str(),
                out.duration_ms
            );
            (
                ok,
                summary,
                combined,
                out.isolated,
                Some(out.backend.as_str().to_string()),
                None,
                None,
            )
        }
        Ok(Err(e)) => (
            false,
            "VM exec error".to_string(),
            crate::crash_bundle::redact_text(&e),
            false,
            None,
            None,
            None,
        ),
        Err(e) => (
            false,
            "VM task join error".to_string(),
            e.to_string(),
            false,
            None,
            None,
            None,
        ),
    }
}

fn parse_tool_calls(text: &str) -> Vec<ParsedToolCall> {
    let mut out = Vec::new();
    let mut cursor = text;
    while let Some(start) = cursor.find("<tool_call>") {
        let rest = &cursor[start + "<tool_call>".len()..];
        let Some(end) = rest.find("</tool_call>") else {
            break;
        };
        let raw_json = rest[..end].trim();
        if let Ok(val) = serde_json::from_str::<Value>(raw_json) {
            if let Some(name) = val.get("name").and_then(Value::as_str) {
                let arguments = val.get("arguments").cloned().unwrap_or_else(|| json!({}));
                out.push(ParsedToolCall {
                    name: name.trim().to_string(),
                    arguments,
                });
            }
        }
        cursor = &rest[end + "</tool_call>".len()..];
    }
    out
}

fn strip_tool_call_tags(text: &str) -> String {
    let mut result = String::new();
    let mut cursor = text;
    while let Some(start) = cursor.find("<tool_call>") {
        result.push_str(&cursor[..start]);
        let rest = &cursor[start + "<tool_call>".len()..];
        if let Some(end) = rest.find("</tool_call>") {
            cursor = &rest[end + "</tool_call>".len()..];
        } else {
            cursor = "";
            break;
        }
    }
    result.push_str(cursor);
    result.trim().to_string()
}

fn summarize_args(args: &Value) -> String {
    if let Some(cmd) = args.get("command").and_then(Value::as_str) {
        return cmd.chars().take(80).collect();
    }
    if let Some(p) = args.get("path").and_then(Value::as_str) {
        return p.to_string();
    }
    if let Some(q) = args.get("query").and_then(Value::as_str) {
        return format!("`{q}`");
    }
    args.to_string().chars().take(72).collect()
}

fn chunk_text(text: &str, max_chars: usize) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut chunks = Vec::new();
    let mut buf = String::new();
    for ch in text.chars() {
        buf.push(ch);
        if buf.len() >= max_chars && (ch.is_whitespace() || buf.len() >= max_chars + 24) {
            chunks.push(std::mem::take(&mut buf));
        }
    }
    if !buf.is_empty() {
        chunks.push(buf);
    }
    chunks
}

fn resolve_agent_root(project: &str, root: Option<&str>) -> PathBuf {
    if let Some(r) = root {
        let trimmed = r.trim();
        if !trimmed.is_empty() {
            let pb = PathBuf::from(trimmed);
            if pb.is_dir() {
                return fs::canonicalize(&pb).unwrap_or(pb);
            }
        }
    }
    workspace_code::resolve_project_root_for_sandbox(project)
}

fn select_harness(
    data_dir: &Path,
    project: &str,
    prompt: &str,
    attached_files: &[String],
    requested_id: Option<&str>,
) -> Option<TaskSelectionResult> {
    let root = data_dir.join("projects").join(project);
    let catalog = HarnessCatalog::open(&root).ok()?;
    let req = TaskSelectionRequest {
        title: prompt.to_string(),
        lane: Some("working".to_string()),
        touched_paths: attached_files.to_vec(),
        override_harness_id: requested_id
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "auto")
            .map(ToOwned::to_owned),
        ..Default::default()
    };
    catalog.select_for_task(&req, None).ok()
}

fn safe_join(root: &Path, rel: &str) -> Option<PathBuf> {
    let clean = rel.trim().trim_start_matches('/');
    if clean.is_empty() || clean.contains("..") {
        return None;
    }
    let joined = root.join(clean);
    if joined.starts_with(root) {
        Some(joined)
    } else {
        None
    }
}

fn list_workspace_files(root: &Path, filter_lower: &str, limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    walk_files(root, root, filter_lower, &mut out, limit);
    out.sort();
    out
}

fn walk_files(
    root: &Path,
    current: &Path,
    filter_lower: &str,
    out: &mut Vec<String>,
    limit: usize,
) {
    if out.len() >= limit {
        return;
    }
    let Ok(entries) = fs::read_dir(current) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= limit {
            return;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            if matches!(
                name_str.as_ref(),
                ".git"
                    | "node_modules"
                    | "target"
                    | "dist"
                    | "build"
                    | ".next"
                    | ".venv"
                    | "__pycache__"
            ) {
                continue;
            }
            walk_files(root, &path, filter_lower, out, limit);
        } else if meta.is_file() {
            if let Ok(rel) = path.strip_prefix(root) {
                let rel_s = rel.to_string_lossy().replace('\\', "/");
                if filter_lower.is_empty() || rel_s.to_lowercase().contains(filter_lower) {
                    out.push(rel_s);
                }
            }
        }
    }
}

fn git_diff_text(root: &Path) -> String {
    Command::new("git")
        .current_dir(root)
        .args(["diff", "--no-color"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default()
}

fn compute_turn_diff(root: &Path, paths: &[String]) -> Option<String> {
    if paths.is_empty() {
        return None;
    }
    let mut cmd = Command::new("git");
    cmd.current_dir(root).args(["diff", "--no-color", "--"]);
    for p in paths {
        cmd.arg(p);
    }
    let out = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!text.is_empty()).then_some(text)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DiffOp<'a> {
    Ctx(&'a str, usize, usize),
    Del(&'a str, usize),
    Add(&'a str, usize),
}

/// Pure-Rust unified diff builder for in-memory or pre-write edit proposals (capped by
/// `max_lines` and 4,000 chars). Returns empty string when `before == after`.
pub(crate) fn build_unified_diff_preview(
    path: &str,
    before: &str,
    after: &str,
    max_lines: usize,
) -> String {
    if before == after {
        return String::new();
    }
    let old: Vec<&str> = if before.is_empty() {
        Vec::new()
    } else {
        before.lines().collect()
    };
    let new: Vec<&str> = if after.is_empty() {
        Vec::new()
    } else {
        after.lines().collect()
    };

    let ops = diff_line_ops(&old, &new);
    if !ops.iter().any(|op| !matches!(op, DiffOp::Ctx(..))) {
        return String::new();
    }

    let mut out: Vec<String> = Vec::new();
    if old.is_empty() {
        out.push("--- /dev/null".to_string());
    } else {
        out.push(format!("--- a/{path}"));
    }
    if new.is_empty() {
        out.push("+++ /dev/null".to_string());
    } else {
        out.push(format!("+++ b/{path}"));
    }

    let context = 2usize;
    let changed_indices: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter_map(|(i, op)| (!matches!(op, DiffOp::Ctx(..))).then_some(i))
        .collect();

    let mut groups: Vec<(usize, usize)> = Vec::new();
    for idx in changed_indices {
        let start = idx.saturating_sub(context);
        let end = (idx + context + 1).min(ops.len());
        if let Some(last) = groups.last_mut() {
            if start <= last.1 {
                last.1 = last.1.max(end);
                continue;
            }
        }
        groups.push((start, end));
    }

    let cap = max_lines.max(8);
    'outer: for (g_start, g_end) in groups {
        let slice = &ops[g_start..g_end];
        let mut old_start = 1usize;
        let mut new_start = 1usize;
        let mut old_count = 0usize;
        let mut new_count = 0usize;
        let mut set_old = false;
        let mut set_new = false;
        for op in slice {
            match *op {
                DiffOp::Ctx(_, oi, ni) => {
                    if !set_old {
                        old_start = oi + 1;
                        set_old = true;
                    }
                    if !set_new {
                        new_start = ni + 1;
                        set_new = true;
                    }
                    old_count += 1;
                    new_count += 1;
                }
                DiffOp::Del(_, oi) => {
                    if !set_old {
                        old_start = oi + 1;
                        set_old = true;
                    }
                    old_count += 1;
                }
                DiffOp::Add(_, ni) => {
                    if !set_new {
                        new_start = ni + 1;
                        set_new = true;
                    }
                    new_count += 1;
                }
            }
        }
        if !set_old {
            old_start = if old.is_empty() { 0 } else { 1 };
        }
        if !set_new {
            new_start = if new.is_empty() { 0 } else { 1 };
        }
        out.push(format!(
            "@@ -{old_start},{old_count} +{new_start},{new_count} @@"
        ));
        for op in slice {
            if out.len() >= cap {
                out.push("... [diff preview truncated]".to_string());
                break 'outer;
            }
            match *op {
                DiffOp::Ctx(l, _, _) => out.push(format!(" {l}")),
                DiffOp::Del(l, _) => out.push(format!("-{l}")),
                DiffOp::Add(l, _) => out.push(format!("+{l}")),
            }
        }
    }

    let joined = out.join("\n");
    if joined.len() > 4_000 {
        let mut clipped: String = joined.chars().take(3_960).collect();
        clipped.push_str("\n... [diff preview truncated]");
        clipped
    } else {
        joined
    }
}

fn diff_line_ops<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<DiffOp<'a>> {
    // Trim common prefix and suffix first to shrink any LCS table.
    let mut prefix = 0usize;
    while prefix < old.len() && prefix < new.len() && old[prefix] == new[prefix] {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while suffix + prefix < old.len()
        && suffix + prefix < new.len()
        && old[old.len() - 1 - suffix] == new[new.len() - 1 - suffix]
    {
        suffix += 1;
    }

    let mut ops = Vec::with_capacity(old.len().max(new.len()) + 8);
    for (idx, line) in old.iter().enumerate().take(prefix) {
        ops.push(DiffOp::Ctx(line, idx, idx));
    }

    let mid_old = &old[prefix..old.len() - suffix];
    let mid_new = &new[prefix..new.len() - suffix];
    let n = mid_old.len();
    let m = mid_new.len();

    if n.saturating_mul(m) <= 200_000 {
        let cols = m + 1;
        let mut dp = vec![0u32; (n + 1) * cols];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                dp[i * cols + j] = if mid_old[i] == mid_new[j] {
                    dp[(i + 1) * cols + (j + 1)] + 1
                } else {
                    dp[(i + 1) * cols + j].max(dp[i * cols + (j + 1)])
                };
            }
        }
        let (mut i, mut j) = (0usize, 0usize);
        while i < n && j < m {
            if mid_old[i] == mid_new[j] {
                ops.push(DiffOp::Ctx(mid_old[i], prefix + i, prefix + j));
                i += 1;
                j += 1;
            } else if dp[(i + 1) * cols + j] >= dp[i * cols + (j + 1)] {
                ops.push(DiffOp::Del(mid_old[i], prefix + i));
                i += 1;
            } else {
                ops.push(DiffOp::Add(mid_new[j], prefix + j));
                j += 1;
            }
        }
        while i < n {
            ops.push(DiffOp::Del(mid_old[i], prefix + i));
            i += 1;
        }
        while j < m {
            ops.push(DiffOp::Add(mid_new[j], prefix + j));
            j += 1;
        }
    } else {
        for (i, line) in mid_old.iter().enumerate() {
            ops.push(DiffOp::Del(line, prefix + i));
        }
        for (j, line) in mid_new.iter().enumerate() {
            ops.push(DiffOp::Add(line, prefix + j));
        }
    }

    for k in 0..suffix {
        let oi = old.len() - suffix + k;
        let ni = new.len() - suffix + k;
        ops.push(DiffOp::Ctx(old[oi], oi, ni));
    }
    ops
}

#[cfg(test)]
mod tests {
    use super::build_unified_diff_preview;

    #[test]
    fn diff_preview_handles_empty_identical_and_multi_hunk_edits() {
        assert_eq!(
            build_unified_diff_preview("a.rs", "x\ny\n", "x\ny\n", 80),
            ""
        );

        let created = build_unified_diff_preview("new.txt", "", "hello\nworld\n", 80);
        assert!(created.contains("--- /dev/null"), "{created}");
        assert!(created.contains("+++ b/new.txt"), "{created}");
        assert!(created.contains("+hello\n+world"), "{created}");

        let before = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n";
        let after = "1\nTWO\n3\n4\n5\n6\n7\n8\nNINE\n10\n";
        let multi = build_unified_diff_preview("num.txt", before, after, 80);
        assert_eq!(
            multi.lines().filter(|l| l.starts_with("@@ ")).count(),
            2,
            "{multi}"
        );
        assert!(multi.contains("-2\n+TWO"), "{multi}");
        assert!(multi.contains("-9\n+NINE"), "{multi}");
    }
}
