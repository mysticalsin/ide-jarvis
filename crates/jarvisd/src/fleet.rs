//! Factory OS Global Project Fleet, Cross-Repository Architecture & Impact Intelligence,
//! Pending Approval Queue, and Factory Autopilot Mission Control.
//!
//! All data is derived from live daemon truth:
//! - Multi-project boards from `board_route::with_log` and `enterprise::with_directory`
//! - Real Cargo workspace (`crates/*/Cargo.toml`) and web app (`apps/*/package.json`) dependency graph
//! - Real measured host telemetry (`control_mx::measure_host_telemetry`) and LLM Token Meter (`llm::token_meter_summary`)
//! - Append-only Autopilot mission ledger (`{data_dir}/fleet/missions.jsonl`) dispatching real `IdeaCaptured`
//!   cards onto target project boards with auto-selected Task Harnesses

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::{Path as UrlPath, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use jarvis_board::Lane;
use jarvis_events::{Correlation, Envelope, EventKind};
use jarvis_harness::{HarnessCatalog, TaskSelectionRequest};
use jarvis_rbac::DEFAULT_ORG_ID;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{board_route, control_mx, enterprise, events, llm, start, workspace_code};

pub fn router() -> Router {
    Router::new()
        .route("/v1/fleet/overview", get(fleet_overview))
        .route("/v1/studio/workspace", get(studio_workspace))
        .route(
            "/v1/fleet/approvals/{project}/{card_id}",
            post(resolve_approval),
        )
        .route("/v1/fleet/architecture", get(workspace_architecture))
        .route(
            "/v1/fleet/missions",
            get(list_missions).post(create_mission),
        )
        .route("/v1/fleet/missions/{id}/state", post(update_mission_state))
        .route(
            "/v1/fleet/missions/{id}/dispatch",
            post(dispatch_mission_to_board),
        )
}

// ============================================================================
// 1. Global Fleet Overview & Pending Approvals
// ============================================================================

async fn fleet_overview() -> Response {
    let mut project_names: BTreeMap<String, String> = BTreeMap::new();
    if let Ok(registered) = enterprise::with_directory(|dir| dir.list_projects(DEFAULT_ORG_ID)) {
        for rec in registered {
            project_names.insert(rec.id, rec.name);
        }
    }

    let mut project_rows: Vec<Value> = Vec::new();
    let mut pending_approvals: Vec<Value> = Vec::new();
    let mut total_cards = 0usize;
    let mut active_cards = 0usize;
    let mut merged_cards = 0usize;
    let mut overlap_warnings = 0usize;

    let _ = board_route::with_log(|boards, _store| {
        let mut all_ids: BTreeSet<String> = project_names.keys().cloned().collect();
        for pid in boards.keys() {
            all_ids.insert(pid.clone());
        }
        if all_ids.is_empty() {
            all_ids.insert("jarvis".to_owned());
        }

        for pid in all_ids {
            let display_name = project_names
                .get(&pid)
                .cloned()
                .unwrap_or_else(|| pid.clone());
            let mut by_lane: BTreeMap<String, usize> = BTreeMap::new();
            let mut proj_total = 0usize;
            let mut proj_active = 0usize;
            let mut proj_needs_you = 0usize;
            let mut proj_merged = 0usize;
            let mut path_owners: BTreeMap<String, Vec<String>> = BTreeMap::new();

            if let Some(board) = boards.get(&pid) {
                for card in board.cards.values() {
                    proj_total += 1;
                    total_cards += 1;
                    let lane_key = format!("{:?}", card.lane).to_ascii_lowercase();
                    *by_lane.entry(lane_key).or_default() += 1;

                    let is_done = matches!(
                        card.lane,
                        Lane::Merged | Lane::Shipped | Lane::Learned | Lane::Dropped
                    );
                    if !is_done {
                        proj_active += 1;
                        active_cards += 1;
                        for p in &card.touched_paths {
                            path_owners
                                .entry(p.clone())
                                .or_default()
                                .push(card.id.clone());
                        }
                    }
                    if matches!(card.lane, Lane::Merged | Lane::Shipped | Lane::Learned) {
                        proj_merged += 1;
                        merged_cards += 1;
                    }
                    if card.lane == Lane::NeedsYou {
                        proj_needs_you += 1;
                        pending_approvals.push(json!({
                            "project_id": pid,
                            "card_id": card.id,
                            "title": card.title,
                            "agent_id": card.agent_id,
                            "reason": card.needs_input.clone().unwrap_or_else(|| "Awaiting operator input".to_owned()),
                            "branch": card.branch,
                            "touched_paths": card.touched_paths,
                        }));
                    }
                }
            }

            let conflicts: usize = path_owners.values().filter(|cards| cards.len() > 1).count();
            overlap_warnings += conflicts;

            project_rows.push(json!({
                "id": pid,
                "name": display_name,
                "total_cards": proj_total,
                "active_cards": proj_active,
                "needs_you": proj_needs_you,
                "merged_cards": proj_merged,
                "merge_conflicts": conflicts,
                "lanes": by_lane,
            }));
        }
        Ok(())
    });

    let live_ptys: Vec<Value> = start::pty_manager()
        .list()
        .into_iter()
        .filter(|s| s.running && !s.archived)
        .map(|s| {
            json!({
                "id": s.id,
                "project_id": s.project_id,
                "card_id": s.card_id,
                "agent_id": s.agent_id,
                "owner": s.owner.as_str(),
                "needs_input": s.needs_input,
                "pid": s.pid,
            })
        })
        .collect();

    let clis = control_mx::detect_cli_catalog();
    let installed_clis = clis.iter().filter(|c| c.installed).count();
    let providers = llm::providers_snapshot();
    let tokens = llm::token_meter_summary();
    let telemetry = control_mx::measure_host_telemetry();
    let missions = board_route::data_dir()
        .ok()
        .and_then(|d| with_fleet_lock(|| Ok(load_missions(&d))).ok())
        .unwrap_or_default();
    let open_missions = missions
        .iter()
        .filter(|m| m.status == "running" || m.status == "paused" || m.status == "planned")
        .count();

    (
        StatusCode::OK,
        Json(json!({
            "summary": {
                "projects": project_rows.len(),
                "total_cards": total_cards,
                "active_cards": active_cards,
                "merged_cards": merged_cards,
                "pending_approvals": pending_approvals.len(),
                "merge_conflicts": overlap_warnings,
                "live_terminals": live_ptys.len(),
                "connected_llms": providers.len(),
                "installed_clis": installed_clis,
                "open_missions": open_missions,
            },
            "projects": project_rows,
            "pending_approvals": pending_approvals,
            "live_terminals": live_ptys,
            "providers": providers,
            "tokens": tokens,
            "telemetry": telemetry,
        })),
    )
        .into_response()
}

#[derive(Deserialize)]
struct ApprovalDecisionBody {
    #[serde(default = "default_approve")]
    decision: String, // "approve" | "reject"
    #[serde(default)]
    reason: Option<String>,
}

fn default_approve() -> String {
    "approve".to_owned()
}

async fn resolve_approval(
    UrlPath((project_id, card_id)): UrlPath<(String, String)>,
    Json(body): Json<ApprovalDecisionBody>,
) -> Response {
    let existing = match board_route::card_events(&card_id) {
        Ok(list) if !list.is_empty() => list,
        Ok(_) => return err(StatusCode::NOT_FOUND, format!("card not found: {card_id}")),
        Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let last = existing.last().expect("non-empty events");
    let seq = last.seq.saturating_add(1);
    let org_id = last.corr.org_id.clone();

    let kind = if body.decision.eq_ignore_ascii_case("reject") {
        EventKind::Dropped {
            reason: body
                .reason
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Rejected from Global Fleet Mission Control".to_owned()),
        }
    } else {
        EventKind::AgentResumed
    };

    let env = Envelope {
        id: format!("fleet-{card_id}-{seq}"),
        seq,
        ts_ms: now_ms(),
        corr: Correlation {
            org_id,
            project_id: project_id.clone(),
            card_id: card_id.clone(),
            agent_id: last.corr.agent_id.clone(),
            ..Correlation::default()
        },
        kind,
    };
    let frame = serde_json::to_string(&env).ok();
    match board_route::apply_and_append_event(env) {
        Ok(Ok(event_id)) => {
            if let Some(json_line) = frame {
                events::publish(&json_line);
            }
            (
                StatusCode::OK,
                Json(json!({
                    "ok": true,
                    "event_id": event_id,
                    "project_id": project_id,
                    "card_id": card_id,
                    "decision": body.decision,
                })),
            )
                .into_response()
        }
        Ok(Err(rej)) => err(StatusCode::CONFLICT, format!("{rej:?}")),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

// ============================================================================
// 2. Real Workspace Architecture & Transitive Dependency Impact Analysis
// ============================================================================

#[derive(Deserialize)]
struct ArchQuery {
    #[serde(default)]
    focus: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct WorkspacePackage {
    name: String,
    kind: String, // "rust_crate" | "web_app"
    path: String,
    internal_deps: Vec<String>,
    dependents: Vec<String>,
    test_command: String,
}

async fn workspace_architecture(Query(query): Query<ArchQuery>) -> Response {
    let root = workspace_code::primary_workspace_root();
    let packages = scan_workspace_packages(&root);

    let mut impact: Option<Value> = None;
    if let Some(focus) = query
        .focus
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Some(target) = packages.iter().find(|p| p.name == focus) {
            let mut reverse: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
            for p in &packages {
                for dep in &p.internal_deps {
                    reverse
                        .entry(dep.as_str())
                        .or_default()
                        .push(p.name.as_str());
                }
            }
            let mut visited: BTreeSet<String> = BTreeSet::new();
            let mut queue: VecDeque<&str> = VecDeque::new();
            queue.push_back(target.name.as_str());
            while let Some(cur) = queue.pop_front() {
                if let Some(parents) = reverse.get(cur) {
                    for parent in parents {
                        if visited.insert((*parent).to_owned()) {
                            queue.push_back(parent);
                        }
                    }
                }
            }
            let affected: Vec<String> = visited.into_iter().collect();
            let mut regression_commands: Vec<String> = vec![target.test_command.clone()];
            for name in &affected {
                if let Some(pkg) = packages.iter().find(|p| &p.name == name) {
                    if !regression_commands.contains(&pkg.test_command) {
                        regression_commands.push(pkg.test_command.clone());
                    }
                }
            }
            impact = Some(json!({
                "focus": target.name,
                "direct_dependents": target.dependents,
                "transitive_affected": affected,
                "blast_radius_count": affected.len(),
                "recommended_tests": regression_commands,
            }));
        }
    }

    let edge_count: usize = packages.iter().map(|p| p.internal_deps.len()).sum();
    let mut shared_modules: Vec<&WorkspacePackage> = packages
        .iter()
        .filter(|p| p.dependents.len() >= 2)
        .collect();
    shared_modules.sort_by_key(|p| std::cmp::Reverse(p.dependents.len()));
    let top_shared: Vec<Value> = shared_modules
        .into_iter()
        .take(8)
        .map(|p| {
            json!({
                "name": p.name,
                "dependents_count": p.dependents.len(),
                "dependents": p.dependents,
            })
        })
        .collect();

    (
        StatusCode::OK,
        Json(json!({
            "workspace_root": root.display().to_string(),
            "package_count": packages.len(),
            "edge_count": edge_count,
            "shared_modules": top_shared,
            "packages": packages,
            "impact": impact,
        })),
    )
        .into_response()
}

fn scan_workspace_packages(root: &Path) -> Vec<WorkspacePackage> {
    let mut raw_pkgs: Vec<(String, String, String, Vec<String>, String)> = Vec::new();
    let mut known_names: BTreeSet<String> = BTreeSet::new();

    // 1. Scan crates/*/Cargo.toml
    let crates_dir = root.join("crates");
    if let Ok(rd) = fs::read_dir(&crates_dir) {
        for entry in rd.flatten() {
            let toml_path = entry.path().join("Cargo.toml");
            if let Ok(content) = fs::read_to_string(&toml_path) {
                if let Some((name, deps)) = parse_cargo_toml(&content) {
                    let rel = format!("crates/{}", entry.file_name().to_string_lossy());
                    let test_cmd = format!("cargo test -p {name} --locked");
                    known_names.insert(name.clone());
                    raw_pkgs.push((name, "rust_crate".to_owned(), rel, deps, test_cmd));
                }
            }
        }
    }

    // 2. Scan apps/*/package.json (and apps/desktop/src-tauri/Cargo.toml if present)
    let apps_dir = root.join("apps");
    if let Ok(rd) = fs::read_dir(&apps_dir) {
        for entry in rd.flatten() {
            let pkg_json = entry.path().join("package.json");
            if let Ok(content) = fs::read_to_string(&pkg_json) {
                if let Ok(v) = serde_json::from_str::<Value>(&content) {
                    let folder = entry.file_name().to_string_lossy().into_owned();
                    let name = v
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or(&folder)
                        .to_owned();
                    let mut deps = Vec::new();
                    if folder == "web" && known_names.contains("jarvisd") {
                        // Web client talks to jarvisd HTTP/WS contracts
                        deps.push("jarvisd".to_owned());
                    }
                    let test_cmd = format!(
                        "pnpm --dir apps/{folder} typecheck && pnpm --dir apps/{folder} test"
                    );
                    known_names.insert(name.clone());
                    raw_pkgs.push((
                        name,
                        "web_app".to_owned(),
                        format!("apps/{folder}"),
                        deps,
                        test_cmd,
                    ));
                }
            }
        }
    }

    // Filter dependencies strictly to known workspace packages and compute reverse edges.
    let mut dependents_map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut packages: Vec<WorkspacePackage> = raw_pkgs
        .into_iter()
        .map(|(name, kind, path, deps, test_command)| {
            let internal_deps: Vec<String> = deps
                .into_iter()
                .filter(|d| known_names.contains(d) && d != &name)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            for dep in &internal_deps {
                dependents_map
                    .entry(dep.clone())
                    .or_default()
                    .push(name.clone());
            }
            WorkspacePackage {
                name,
                kind,
                path,
                internal_deps,
                dependents: Vec::new(),
                test_command,
            }
        })
        .collect();

    for pkg in &mut packages {
        let mut deps = dependents_map.remove(&pkg.name).unwrap_or_default();
        deps.sort();
        pkg.dependents = deps;
    }
    packages.sort_by(|a, b| a.name.cmp(&b.name));
    packages
}

fn parse_cargo_toml(content: &str) -> Option<(String, Vec<String>)> {
    let mut name: Option<String> = None;
    let mut deps: Vec<String> = Vec::new();
    let mut section = "";
    for raw_line in content.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line.trim_matches(&['[', ']'][..]).trim();
            continue;
        }
        if section == "package" && name.is_none() {
            if let Some(rest) = line.strip_prefix("name") {
                if let Some((_, val)) = rest.split_once('=') {
                    let cleaned = val.trim().trim_matches('"').trim_matches('\'');
                    if !cleaned.is_empty() {
                        name = Some(cleaned.to_owned());
                    }
                }
            }
        } else if section == "dependencies"
            || section == "dev-dependencies"
            || section == "build-dependencies"
        {
            if let Some((key, val)) = line.split_once('=') {
                if val.contains("path =")
                    || val.contains("path=")
                    || val.contains("workspace = true")
                {
                    let dep_name = key.trim().trim_matches('"').to_owned();
                    if !dep_name.is_empty() {
                        deps.push(dep_name);
                    }
                }
            }
        }
    }
    name.map(|n| (n, deps))
}

// ============================================================================
// 3. Factory Autopilot Missions (Manual / Assisted / Supervised / Policy-Autonomous)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MissionTask {
    id: String,
    title: String,
    role: String,
    harness_id: String,
    harness_name: String,
    harness_accent: String,
    #[serde(default)]
    board_card_id: Option<String>,
    status: String, // "planned" | "dispatched" | "done"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AutopilotMission {
    id: String,
    project_id: String,
    goal: String,
    acceptance_criteria: Vec<String>,
    autonomy_level: String, // "manual" | "assisted" | "supervised" | "policy_autonomous"
    status: String,         // "planned" | "running" | "paused" | "completed" | "cancelled"
    decomposition_source: String, // "llm" | "deterministic"
    created_at_ms: i64,
    updated_at_ms: i64,
    tasks: Vec<MissionTask>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum MissionEvent {
    Created {
        mission: Box<AutopilotMission>,
    },
    StateChanged {
        id: String,
        status: Option<String>,
        autonomy_level: Option<String>,
        ts_ms: i64,
    },
    Dispatched {
        id: String,
        card_map: BTreeMap<String, String>,
        ts_ms: i64,
    },
}

#[derive(Deserialize)]
struct CreateMissionBody {
    #[serde(default = "default_project")]
    project_id: String,
    goal: String,
    #[serde(default)]
    acceptance_criteria: Vec<String>,
    #[serde(default = "default_autonomy")]
    autonomy_level: String,
    #[serde(default)]
    use_llm: bool,
    #[serde(default)]
    auto_dispatch: bool,
}

fn default_project() -> String {
    "jarvis".to_owned()
}

fn default_autonomy() -> String {
    "supervised".to_owned()
}

#[derive(Deserialize)]
struct UpdateMissionStateBody {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    autonomy_level: Option<String>,
}

fn missions_log_path(data_dir: &Path) -> Result<PathBuf, String> {
    let dir = data_dir.join("fleet");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("missions.jsonl"))
}

fn append_mission_event(data_dir: &Path, ev: &MissionEvent) -> Result<(), String> {
    let path = missions_log_path(data_dir)?;
    let mut line = serde_json::to_string(ev).map_err(|e| e.to_string())?;
    line.push('\n');
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    f.write_all(line.as_bytes()).map_err(|e| e.to_string())
}

fn load_missions(data_dir: &Path) -> Vec<AutopilotMission> {
    let Ok(path) = missions_log_path(data_dir) else {
        return Vec::new();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut map: BTreeMap<String, AutopilotMission> = BTreeMap::new();
    for line in raw.lines() {
        let Ok(ev) = serde_json::from_str::<MissionEvent>(line) else {
            continue;
        };
        match ev {
            MissionEvent::Created { mission } => {
                map.insert(mission.id.clone(), *mission);
            }
            MissionEvent::StateChanged {
                id,
                status,
                autonomy_level,
                ts_ms,
            } => {
                if let Some(m) = map.get_mut(&id) {
                    if let Some(s) = status {
                        m.status = s;
                    }
                    if let Some(a) = autonomy_level {
                        m.autonomy_level = a;
                    }
                    m.updated_at_ms = ts_ms;
                }
            }
            MissionEvent::Dispatched {
                id,
                card_map,
                ts_ms,
            } => {
                if let Some(m) = map.get_mut(&id) {
                    for t in &mut m.tasks {
                        if let Some(cid) = card_map.get(&t.id) {
                            t.board_card_id = Some(cid.clone());
                            t.status = "dispatched".to_owned();
                        }
                    }
                    if m.status == "planned" {
                        m.status = "running".to_owned();
                    }
                    m.updated_at_ms = ts_ms;
                }
            }
        }
    }
    let mut list: Vec<AutopilotMission> = map.into_values().collect();
    list.sort_by_key(|m| std::cmp::Reverse(m.updated_at_ms));
    list
}

async fn list_missions() -> Response {
    let missions = board_route::data_dir()
        .ok()
        .and_then(|d| with_fleet_lock(|| Ok(load_missions(&d))).ok())
        .unwrap_or_default();
    (StatusCode::OK, Json(json!({ "missions": missions }))).into_response()
}

async fn create_mission(Json(body): Json<CreateMissionBody>) -> Response {
    let goal = body.goal.trim();
    if goal.is_empty() {
        return err(StatusCode::BAD_REQUEST, "mission goal is required");
    }
    let autonomy = normalize_autonomy(&body.autonomy_level);
    let project_id = safe_slug(&body.project_id, "jarvis");
    let Ok(data_dir) = board_route::data_dir() else {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "data dir unavailable");
    };

    let criteria: Vec<String> = body
        .acceptance_criteria
        .into_iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();

    // Try optional LLM decomposition if explicitly requested & a provider is connected.
    let mut decomp_source = "deterministic".to_owned();
    let mut raw_steps: Vec<(String, String)> = Vec::new();
    if body.use_llm && !llm::providers_snapshot().is_empty() {
        let chat = llm::ChatBody {
            provider_id: None,
            model: None,
            system: Some(
                "Decompose this software engineering mission into 4 concise tasks. Reply with 4 lines formatted as: Role | Task title"
                    .to_owned(),
            ),
            prompt: Some(format!(
                "Project: {project_id}\nGoal: {goal}\nAcceptance Criteria: {}",
                criteria.join("; ")
            )),
            messages: Vec::new(),
            temperature: Some(0.2),
            max_tokens: Some(300),
            scrub_secrets: true,
        };
        if let Ok(outcome) = llm::run_completion(chat).await {
            for line in outcome.text.lines() {
                let cleaned = line.trim().trim_start_matches(|c: char| {
                    c.is_ascii_digit() || c == '.' || c == '-' || c == '*' || c == ' '
                });
                if let Some((role, title)) = cleaned.split_once('|') {
                    let r = role.trim();
                    let t = title.trim();
                    if !r.is_empty() && !t.is_empty() {
                        raw_steps.push((r.to_owned(), t.to_owned()));
                    }
                }
            }
            if !raw_steps.is_empty() {
                decomp_source = "llm".to_owned();
            }
        }
    }

    if raw_steps.is_empty() {
        raw_steps = vec![
            (
                "Architect".to_owned(),
                format!("Design spec & contracts for: {goal}"),
            ),
            (
                "Implementer".to_owned(),
                format!("Implement core feature: {goal}"),
            ),
            (
                "QA Engineer".to_owned(),
                format!("Write automated E2E & regression tests for: {goal}"),
            ),
            (
                "Security Reviewer".to_owned(),
                format!("Cross-family security & diff audit for: {goal}"),
            ),
        ];
    }

    let catalog = HarnessCatalog::open(data_dir.join("harness").join(&project_id)).ok();
    let tasks: Vec<MissionTask> = raw_steps
        .into_iter()
        .enumerate()
        .map(|(i, (role, title))| {
            let pick = catalog.as_ref().and_then(|c| {
                c.select_for_task(
                    &TaskSelectionRequest {
                        title: title.clone(),
                        description: format!("Role: {role}. Goal: {goal}"),
                        touched_paths: Vec::new(),
                        lane: Some("ideas".to_owned()),
                        override_harness_id: None,
                        ..Default::default()
                    },
                    None,
                )
                .ok()
            });
            MissionTask {
                id: format!("mt-{}", i + 1),
                title,
                role,
                harness_id: pick
                    .as_ref()
                    .map(|p| p.selected.id.clone())
                    .unwrap_or_else(|| "feature-builder".to_owned()),
                harness_name: pick
                    .as_ref()
                    .map(|p| p.selected.name.clone())
                    .unwrap_or_else(|| "Feature Builder".to_owned()),
                harness_accent: pick
                    .as_ref()
                    .map(|p| p.selected.accent.clone())
                    .unwrap_or_else(|| "blue".to_owned()),
                board_card_id: None,
                status: "planned".to_owned(),
            }
        })
        .collect();

    let now = now_ms();
    let mission = AutopilotMission {
        id: format!("mission-{}", next_mission_id()),
        project_id,
        goal: goal.to_owned(),
        acceptance_criteria: criteria,
        autonomy_level: autonomy,
        status: "planned".to_owned(),
        decomposition_source: decomp_source,
        created_at_ms: now,
        updated_at_ms: now,
        tasks,
    };

    if let Err(e) = with_fleet_lock(|| {
        append_mission_event(
            &data_dir,
            &MissionEvent::Created {
                mission: Box::new(mission.clone()),
            },
        )
    }) {
        return err(StatusCode::INTERNAL_SERVER_ERROR, e);
    }

    if body.auto_dispatch {
        return dispatch_mission_inner(&data_dir, &mission.id);
    }

    (StatusCode::CREATED, Json(json!({ "mission": mission }))).into_response()
}

async fn update_mission_state(
    UrlPath(id): UrlPath<String>,
    Json(body): Json<UpdateMissionStateBody>,
) -> Response {
    let Ok(data_dir) = board_route::data_dir() else {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "data dir unavailable");
    };
    let status = body
        .status
        .as_deref()
        .map(|s| match s.trim().to_ascii_lowercase().as_str() {
            "running" => "running".to_owned(),
            "paused" => "paused".to_owned(),
            "completed" => "completed".to_owned(),
            "cancelled" => "cancelled".to_owned(),
            _ => "planned".to_owned(),
        });
    let autonomy = body.autonomy_level.as_deref().map(normalize_autonomy);

    let updated = with_fleet_lock(|| {
        let missions = load_missions(&data_dir);
        if !missions.iter().any(|m| m.id == id) {
            return Err("mission not found".to_owned());
        }
        append_mission_event(
            &data_dir,
            &MissionEvent::StateChanged {
                id: id.clone(),
                status,
                autonomy_level: autonomy,
                ts_ms: now_ms(),
            },
        )?;
        load_missions(&data_dir)
            .into_iter()
            .find(|m| m.id == id)
            .ok_or_else(|| "mission missing after update".to_owned())
    });

    match updated {
        Ok(mission) => (StatusCode::OK, Json(json!({ "mission": mission }))).into_response(),
        Err(e) => err(StatusCode::NOT_FOUND, e),
    }
}

async fn dispatch_mission_to_board(UrlPath(id): UrlPath<String>) -> Response {
    let Ok(data_dir) = board_route::data_dir() else {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "data dir unavailable");
    };
    dispatch_mission_inner(&data_dir, &id)
}

fn dispatch_mission_inner(data_dir: &Path, id: &str) -> Response {
    let mission = match with_fleet_lock(|| {
        load_missions(data_dir)
            .into_iter()
            .find(|m| m.id == id)
            .ok_or_else(|| "mission not found".to_owned())
    }) {
        Ok(m) => m,
        Err(e) => return err(StatusCode::NOT_FOUND, e),
    };

    let mut card_map: BTreeMap<String, String> = BTreeMap::new();
    let mut created_cards: Vec<String> = Vec::new();
    for task in &mission.tasks {
        if task.board_card_id.is_some() {
            continue;
        }
        let card_id = format!("{}-{}", mission.id, task.id);
        let env = Envelope {
            id: format!("autopilot-{card_id}-1"),
            seq: 1,
            ts_ms: now_ms(),
            corr: Correlation {
                org_id: DEFAULT_ORG_ID.to_owned(),
                project_id: mission.project_id.clone(),
                card_id: card_id.clone(),
                ..Correlation::default()
            },
            kind: EventKind::IdeaCaptured {
                title: format!("[{}] {}", task.role, task.title),
            },
        };
        let frame = serde_json::to_string(&env).ok();
        if let Ok(Ok(_)) = board_route::apply_and_append_event(env) {
            if let Some(line) = frame {
                events::publish(&line);
            }
            card_map.insert(task.id.clone(), card_id.clone());
            created_cards.push(card_id);
        }
    }

    let updated = with_fleet_lock(|| {
        append_mission_event(
            data_dir,
            &MissionEvent::Dispatched {
                id: mission.id.clone(),
                card_map,
                ts_ms: now_ms(),
            },
        )?;
        load_missions(data_dir)
            .into_iter()
            .find(|m| m.id == mission.id)
            .ok_or_else(|| "mission missing after dispatch".to_owned())
    });

    match updated {
        Ok(m) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "dispatched_cards": created_cards,
                "mission": m,
            })),
        )
            .into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

// ============================================================================
// 4. Calm Studio Workspace Projection (Home / Inbox / Tasks / Activity)
// ============================================================================

#[derive(Deserialize, Default)]
struct StudioWorkspaceQuery {
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
}

fn lane_slug(lane: Lane) -> &'static str {
    match lane {
        Lane::Ideas => "ideas",
        Lane::Specced => "specced",
        Lane::Ready => "ready",
        Lane::Working => "working",
        Lane::NeedsYou => "needs_you",
        Lane::Review => "review",
        Lane::Qa => "qa",
        Lane::ReadyToMerge => "ready_to_merge",
        Lane::Merged => "merged",
        Lane::Shipped => "shipped",
        Lane::Learned => "learned",
        Lane::Dropped => "dropped",
    }
}

fn lane_urgency(lane: Lane) -> u8 {
    match lane {
        Lane::NeedsYou => 0,
        Lane::Working => 1,
        Lane::Review => 2,
        Lane::Qa => 3,
        Lane::ReadyToMerge => 4,
        Lane::Ready => 5,
        Lane::Specced => 6,
        Lane::Ideas => 7,
        Lane::Merged => 8,
        Lane::Shipped => 9,
        Lane::Learned => 10,
        Lane::Dropped => 11,
    }
}

fn format_activity_event(kind: &EventKind) -> (&'static str, &'static str, &'static str, String) {
    match kind {
        EventKind::IdeaCaptured { title } => (
            "idea_captured",
            "lifecycle",
            "muted",
            format!("captured idea \"{title}\""),
        ),
        EventKind::SpecApproved { spec_ref, .. } => (
            "spec_approved",
            "lifecycle",
            "accent",
            format!("approved spec ({spec_ref})"),
        ),
        EventKind::TaskReady => (
            "task_ready",
            "lifecycle",
            "accent",
            "marked task ready for agents".to_owned(),
        ),
        EventKind::AgentStarted { branch, .. } => (
            "agent_started",
            "agent",
            "accent",
            format!("started agent on branch {branch}"),
        ),
        EventKind::AgentNeedsInput { reason } => (
            "agent_needs_input",
            "agent",
            "wait",
            format!("requested input: {reason}"),
        ),
        EventKind::AgentResumed => (
            "agent_resumed",
            "agent",
            "pass",
            "approved input and resumed work".to_owned(),
        ),
        EventKind::AgentFinished => (
            "agent_finished",
            "agent",
            "accent",
            "finished implementation run".to_owned(),
        ),
        EventKind::GateResult {
            gate,
            passed,
            advisory,
            ..
        } => {
            let status = if *passed {
                "passed"
            } else if *advisory {
                "warned (advisory)"
            } else {
                "failed"
            };
            (
                "gate_result",
                "gate",
                if *passed {
                    "pass"
                } else if *advisory {
                    "wait"
                } else {
                    "fail"
                },
                format!("gate {gate} {status}"),
            )
        }
        EventKind::FactoryObserved { machine, state } => (
            "factory_observed",
            "lifecycle",
            "accent",
            format!("factory {machine} -> {state}"),
        ),
        EventKind::ReviewVerdict { passed, .. } => (
            "review_verdict",
            "review",
            if *passed { "pass" } else { "fail" },
            if *passed {
                "cross-family review approved".to_owned()
            } else {
                "cross-family review requested changes".to_owned()
            },
        ),
        EventKind::HunkDecision { path, action, .. } => (
            "hunk_decision",
            "review",
            "accent",
            format!("hunk decision ({action:?}) on {path}"),
        ),
        EventKind::QaResult { passed, .. } => (
            "qa_result",
            "review",
            if *passed { "pass" } else { "fail" },
            if *passed {
                "QA verification passed".to_owned()
            } else {
                "QA verification failed".to_owned()
            },
        ),
        EventKind::QaStarted { run_id } => (
            "qa_started",
            "review",
            "accent",
            format!("started QA run {run_id}"),
        ),
        EventKind::QaPassed { run_id, .. } => (
            "qa_passed",
            "review",
            "pass",
            format!("QA run {run_id} passed"),
        ),
        EventKind::QaReturnToBuild { reason, .. } => (
            "qa_return_to_build",
            "review",
            "wait",
            format!("QA returned to build: {reason}"),
        ),
        EventKind::PrOpened { number, .. } => (
            "pr_opened",
            "merge",
            "accent",
            format!("opened pull request #{number}"),
        ),
        EventKind::CiResult { passed } => (
            "ci_result",
            "gate",
            if *passed { "pass" } else { "fail" },
            if *passed {
                "CI checks passed".to_owned()
            } else {
                "CI checks failed".to_owned()
            },
        ),
        EventKind::MergeApproved { by } => (
            "merge_approved",
            "merge",
            "pass",
            format!("merge approved by {by}"),
        ),
        EventKind::Merged { sha } => {
            let short: String = sha.chars().take(7).collect();
            ("merged", "merge", "pass", format!("merged commit {short}"))
        }
        EventKind::Deployed { env } => ("deployed", "merge", "pass", format!("deployed to {env}")),
        EventKind::LessonCaptured { lesson_id } => (
            "lesson_captured",
            "lifecycle",
            "accent",
            format!("captured lesson {lesson_id}"),
        ),
        EventKind::Blocked { reason } => ("blocked", "agent", "fail", format!("blocked: {reason}")),
        EventKind::Unblocked => ("unblocked", "agent", "pass", "unblocked card".to_owned()),
        EventKind::Dropped { reason } => (
            "dropped",
            "lifecycle",
            "muted",
            format!("dropped ({reason})"),
        ),
    }
}

async fn studio_workspace(Query(query): Query<StudioWorkspaceQuery>) -> Response {
    let filter_project = query
        .project
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let activity_limit = query.limit.unwrap_or(60).clamp(1, 200);

    let mut project_names: BTreeMap<String, String> = BTreeMap::new();
    if let Ok(registered) = enterprise::with_directory(|dir| dir.list_projects(DEFAULT_ORG_ID)) {
        for rec in registered {
            project_names.insert(rec.id, rec.name);
        }
    }

    let mut project_rows: Vec<Value> = Vec::new();
    let mut task_rows: Vec<(u8, i64, Value)> = Vec::new();
    let mut inbox_rows: Vec<(u8, i64, Value)> = Vec::new();
    let mut activity_rows: Vec<Value> = Vec::new();
    let mut card_titles: BTreeMap<(String, String), String> = BTreeMap::new();

    let mut projects_needing_attention = 0usize;
    let mut open_tasks = 0usize;
    let mut working_tasks = 0usize;
    let mut completed_tasks = 0usize;
    let mut needs_you_total = 0usize;
    let mut ready_to_merge_total = 0usize;
    let mut blocked_or_failed = 0usize;

    let _ = board_route::with_log(|boards, store| {
        let mut all_ids: BTreeSet<String> = project_names.keys().cloned().collect();
        for pid in boards.keys() {
            all_ids.insert(pid.clone());
        }
        if all_ids.is_empty() {
            all_ids.insert("jarvis".to_owned());
        }

        for pid in &all_ids {
            let display_name = project_names
                .get(pid)
                .cloned()
                .unwrap_or_else(|| pid.clone());

            let mut by_lane: BTreeMap<String, usize> = BTreeMap::new();
            let mut proj_total = 0usize;
            let mut proj_active = 0usize;
            let mut proj_needs_you = 0usize;
            let mut proj_working = 0usize;
            let mut proj_review = 0usize;
            let mut proj_qa = 0usize;
            let mut proj_ready_to_merge = 0usize;
            let mut proj_completed = 0usize;
            let mut proj_dropped = 0usize;
            let mut proj_agents: BTreeSet<String> = BTreeSet::new();
            let mut proj_last_ms: Option<i64> = None;
            let mut path_owners: BTreeMap<String, Vec<String>> = BTreeMap::new();

            if let Some(board) = boards.get(pid) {
                for card in board.cards.values() {
                    card_titles.insert((pid.clone(), card.id.clone()), card.title.clone());
                    proj_total += 1;
                    let slug = lane_slug(card.lane);
                    *by_lane.entry(slug.to_owned()).or_default() += 1;

                    let entered_ms = card.history.last().map(|h| h.entered_ms).unwrap_or(0);
                    let updated_ms = card
                        .history
                        .last()
                        .map(|h| h.left_ms.unwrap_or(h.entered_ms))
                        .unwrap_or(0);
                    if updated_ms > 0 {
                        proj_last_ms = Some(proj_last_ms.map_or(updated_ms, |p| p.max(updated_ms)));
                    }

                    if let Some(agent) = &card.agent_id {
                        if !agent.trim().is_empty() {
                            proj_agents.insert(agent.clone());
                        }
                    }

                    let is_completed =
                        matches!(card.lane, Lane::Merged | Lane::Shipped | Lane::Learned);
                    let is_dropped = card.lane == Lane::Dropped;
                    let is_open = !is_completed && !is_dropped;

                    if is_completed {
                        proj_completed += 1;
                        completed_tasks += 1;
                    } else if is_dropped {
                        proj_dropped += 1;
                    } else {
                        proj_active += 1;
                        open_tasks += 1;
                        for p in &card.touched_paths {
                            path_owners
                                .entry(p.clone())
                                .or_default()
                                .push(card.id.clone());
                        }
                    }

                    match card.lane {
                        Lane::NeedsYou => {
                            proj_needs_you += 1;
                            needs_you_total += 1;
                        }
                        Lane::Working => {
                            proj_working += 1;
                            working_tasks += 1;
                        }
                        Lane::Review => proj_review += 1,
                        Lane::Qa => proj_qa += 1,
                        Lane::ReadyToMerge => {
                            proj_ready_to_merge += 1;
                            ready_to_merge_total += 1;
                        }
                        _ => {}
                    }

                    let has_attention_issue =
                        is_open && (card.blocked.is_some() || card.gate_failures > 0);
                    if has_attention_issue {
                        blocked_or_failed += 1;
                    }

                    if filter_project.as_deref().is_none_or(|f| f == pid) {
                        let task_obj = json!({
                            "project_id": pid,
                            "project_name": display_name,
                            "card_id": card.id,
                            "title": card.title,
                            "lane": slug,
                            "lane_label": card.lane.label(),
                            "agent_id": card.agent_id,
                            "author_family": card.author_family,
                            "branch": card.branch,
                            "needs_input": card.needs_input,
                            "blocked": card.blocked,
                            "ci_passed": card.ci_passed,
                            "pr": card.pr,
                            "gate_failures": card.gate_failures,
                            "size": card.size,
                            "entered_ms": entered_ms,
                            "updated_ms": updated_ms,
                            "touched_paths": card.touched_paths,
                            "completed": is_completed,
                        });
                        task_rows.push((lane_urgency(card.lane), -updated_ms, task_obj));

                        if card.lane == Lane::NeedsYou {
                            inbox_rows.push((
                                0,
                                -entered_ms,
                                json!({
                                    "kind": "needs_you",
                                    "project_id": pid,
                                    "project_name": display_name,
                                    "card_id": card.id,
                                    "title": card.title,
                                    "lane": slug,
                                    "agent_id": card.agent_id,
                                    "branch": card.branch,
                                    "reason": card.needs_input.clone().unwrap_or_else(|| "Awaiting operator input".to_owned()),
                                    "ci_passed": card.ci_passed,
                                    "pr": card.pr,
                                    "entered_ms": entered_ms,
                                }),
                            ));
                        } else if has_attention_issue {
                            let reason = card.blocked.clone().unwrap_or_else(|| {
                                format!("{} gate failure(s)", card.gate_failures)
                            });
                            inbox_rows.push((
                                1,
                                -updated_ms,
                                json!({
                                    "kind": "attention",
                                    "project_id": pid,
                                    "project_name": display_name,
                                    "card_id": card.id,
                                    "title": card.title,
                                    "lane": slug,
                                    "agent_id": card.agent_id,
                                    "branch": card.branch,
                                    "reason": reason,
                                    "ci_passed": card.ci_passed,
                                    "pr": card.pr,
                                    "entered_ms": entered_ms,
                                }),
                            ));
                        } else if card.lane == Lane::ReadyToMerge {
                            inbox_rows.push((
                                2,
                                -entered_ms,
                                json!({
                                    "kind": "ready_to_merge",
                                    "project_id": pid,
                                    "project_name": display_name,
                                    "card_id": card.id,
                                    "title": card.title,
                                    "lane": slug,
                                    "agent_id": card.agent_id,
                                    "branch": card.branch,
                                    "reason": if card.ci_passed == Some(true) {
                                        "CI green — awaiting owner merge approval"
                                    } else {
                                        "Ready to merge — awaiting CI result"
                                    },
                                    "ci_passed": card.ci_passed,
                                    "pr": card.pr,
                                    "entered_ms": entered_ms,
                                }),
                            ));
                        } else if matches!(card.lane, Lane::Review | Lane::Qa) {
                            inbox_rows.push((
                                3,
                                -entered_ms,
                                json!({
                                    "kind": "review_qa",
                                    "project_id": pid,
                                    "project_name": display_name,
                                    "card_id": card.id,
                                    "title": card.title,
                                    "lane": slug,
                                    "agent_id": card.agent_id,
                                    "branch": card.branch,
                                    "reason": if card.lane == Lane::Review {
                                        "In cross-family review"
                                    } else {
                                        "In QA verification"
                                    },
                                    "ci_passed": card.ci_passed,
                                    "pr": card.pr,
                                    "entered_ms": entered_ms,
                                }),
                            ));
                        }
                    }
                }
            }

            let conflicts: usize = path_owners.values().filter(|cards| cards.len() > 1).count();
            if proj_needs_you > 0 || conflicts > 0 {
                projects_needing_attention += 1;
            }
            let effective_total = proj_total.saturating_sub(proj_dropped);
            let progress_pct = ((proj_completed * 100) + (effective_total / 2))
                .checked_div(effective_total)
                .unwrap_or(0);
            let status = if proj_needs_you > 0 || conflicts > 0 {
                "needs_attention"
            } else if proj_ready_to_merge > 0 {
                "ready_to_ship"
            } else if proj_working > 0 || proj_review > 0 || proj_qa > 0 {
                "in_progress"
            } else if proj_active > 0 {
                "planning"
            } else {
                "idle"
            };

            project_rows.push(json!({
                "id": pid,
                "name": display_name,
                "status": status,
                "progress_pct": progress_pct,
                "total_cards": proj_total,
                "active_cards": proj_active,
                "needs_you": proj_needs_you,
                "working": proj_working,
                "review": proj_review,
                "qa": proj_qa,
                "ready_to_merge": proj_ready_to_merge,
                "completed_cards": proj_completed,
                "merge_conflicts": conflicts,
                "agents": proj_agents.into_iter().collect::<Vec<_>>(),
                "last_activity_ms": proj_last_ms,
                "lanes": by_lane,
            }));
        }

        let mut raw_events = store.read_all().unwrap_or_default();
        if let Some(ref only_project) = filter_project {
            raw_events.retain(|ev| ev.corr.project_id == *only_project);
        }
        raw_events.sort_by(|a, b| b.ts_ms.cmp(&a.ts_ms).then_with(|| b.seq.cmp(&a.seq)));

        for ev in raw_events.into_iter().take(activity_limit) {
            let (event_type, category, tone, summary) = format_activity_event(&ev.kind);
            let title = card_titles
                .get(&(ev.corr.project_id.clone(), ev.corr.card_id.clone()))
                .cloned()
                .unwrap_or_else(|| ev.corr.card_id.clone());
            let proj_name = project_names
                .get(&ev.corr.project_id)
                .cloned()
                .unwrap_or_else(|| ev.corr.project_id.clone());
            activity_rows.push(json!({
                "id": ev.id,
                "seq": ev.seq,
                "ts_ms": ev.ts_ms,
                "project_id": ev.corr.project_id,
                "project_name": proj_name,
                "card_id": ev.corr.card_id,
                "card_title": title,
                "agent_id": ev.corr.agent_id,
                "event_type": event_type,
                "category": category,
                "tone": tone,
                "summary": summary,
            }));
        }
        Ok(())
    });

    task_rows.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    inbox_rows.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    let live_ptys = start::pty_manager()
        .list()
        .into_iter()
        .filter(|s| s.running && !s.archived)
        .count();
    let connected_llms = llm::providers_snapshot().len();

    (
        StatusCode::OK,
        Json(json!({
            "generated_at_ms": now_ms(),
            "summary": {
                "active_projects": project_rows.len(),
                "projects_needing_attention": projects_needing_attention,
                "open_tasks": open_tasks,
                "running_agents": working_tasks.max(live_ptys),
                "working_tasks": working_tasks,
                "live_terminals": live_ptys,
                "completed_tasks": completed_tasks,
                "needs_you": needs_you_total,
                "ready_to_merge": ready_to_merge_total,
                "blocked_or_failed": blocked_or_failed,
                "inbox_count": inbox_rows.len(),
                "connected_llms": connected_llms,
            },
            "projects": project_rows,
            "tasks": task_rows.into_iter().map(|(_, _, v)| v).collect::<Vec<_>>(),
            "inbox": inbox_rows.into_iter().map(|(_, _, v)| v).collect::<Vec<_>>(),
            "activity": activity_rows,
        })),
    )
        .into_response()
}

// ============================================================================
// Helpers
// ============================================================================

fn normalize_autonomy(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "manual" => "manual".to_owned(),
        "assisted" => "assisted".to_owned(),
        "policy_autonomous" | "policy-autonomous" | "autonomous" => "policy_autonomous".to_owned(),
        _ => "supervised".to_owned(),
    }
}

fn safe_slug(raw: &str, fallback: &str) -> String {
    let clean: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(48)
        .collect();
    if clean.is_empty() {
        fallback.to_owned()
    } else {
        clean
    }
}

fn with_fleet_lock<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|p| p.into_inner());
    f()
}

fn next_mission_id() -> u64 {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    SEQ.fetch_add(1, Ordering::Relaxed)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn err(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "error": msg.into() }))).into_response()
}
