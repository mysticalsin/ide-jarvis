//! Append-only agent registry (FR-4.3–FR-4.6).
//!
//! A hire, a run, output lines, a permission request, and an exit are facts in
//! one JSONL file. Opening the file replays those facts. This module does not
//! open the board event log: it returns [`Envelope`]s and `jarvisd` appends
//! them. Nothing here spawns an agent process. [`MockProcess`] is the label
//! for that stand-in.

use std::collections::{BTreeMap, VecDeque};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

use jarvis_events::{Correlation, Envelope, EventKind, ModelFamily, RequestKind, Workspace};
use serde::{Deserialize, Serialize};

/// Lines kept from a run and copied onto an unexpected `blocked` event.
pub const OUTPUT_TAIL_LINES: usize = 200;

/// Label for the stand-in that does not spawn an agent process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MockProcess;

impl MockProcess {
    /// Text a UI or API must show while no real process is supervised.
    pub const LABEL: &'static str = "MOCK";
}

/// How a hired agent is allowed to act. The registry stores the choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionPolicy {
    Deny,
    Ask,
    Allow,
}

/// Adapter the hire names. Starting that binary is not this registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeKind {
    Acp,
    ClaudeCode,
    Codex,
    OpenCode,
    GeminiCli,
    CursorCli,
    GenericCli,
}

impl RuntimeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            RuntimeKind::Acp => "acp",
            RuntimeKind::ClaudeCode => "claude_code",
            RuntimeKind::Codex => "codex",
            RuntimeKind::OpenCode => "opencode",
            RuntimeKind::GeminiCli => "gemini_cli",
            RuntimeKind::CursorCli => "cursor_cli",
            RuntimeKind::GenericCli => "generic_cli",
        }
    }
}

/// Workspace the hire asks for. The id on a run is the concrete instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceType {
    Worktree,
    Container,
    MicroVm,
    Remote,
}

/// Spend caps recorded on the hire. Amounts are millionths of one US dollar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Budget {
    pub per_task_usd_micros: u64,
    pub per_day_usd_micros: u64,
}

/// The four permission classes from FR-4.4, each with a policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Permissions {
    pub file_write_outside_workspace: PermissionPolicy,
    pub command: PermissionPolicy,
    pub network: PermissionPolicy,
    pub secret: PermissionPolicy,
}

/// Body of a hire. `jarvisd` supplies the clock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HireRequest {
    pub org_id: String,
    pub project_id: String,
    pub name: String,
    pub role: String,
    pub avatar: String,
    pub runtime: RuntimeKind,
    pub model: String,
    pub fallback_model: String,
    pub harness_version: String,
    pub skills: Vec<String>,
    pub mcp_tools: Vec<String>,
    pub workspace_type: WorkspaceType,
    pub permissions: Permissions,
    pub budget: Budget,
}

/// One hired agent, projected from the registry log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HiredAgent {
    pub id: String,
    pub org_id: String,
    pub project_id: String,
    pub name: String,
    pub role: String,
    pub avatar: String,
    pub runtime: RuntimeKind,
    pub model: String,
    pub fallback_model: String,
    pub harness_version: String,
    pub skills: Vec<String>,
    pub mcp_tools: Vec<String>,
    pub workspace_type: WorkspaceType,
    pub permissions: Permissions,
    pub budget: Budget,
    pub hired_at_ms: i64,
}

/// What the caller knows when a hired agent starts a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunSpec {
    pub org_id: String,
    pub project_id: String,
    pub card_id: String,
    pub workspace_id: String,
    pub branch: String,
    pub model_id: String,
    pub adapter_version: String,
    pub workspace_snapshot_id: String,
}

/// Snapshot recorded on a run. Harness version is copied from the hire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunStarted {
    pub run_id: String,
    pub agent_id: String,
    pub org_id: String,
    pub project_id: String,
    pub card_id: String,
    pub workspace_id: String,
    pub workspace_type: WorkspaceType,
    pub branch: String,
    pub family: ModelFamily,
    pub harness_version: String,
    pub model_id: String,
    pub adapter_version: String,
    pub workspace_snapshot_id: String,
    pub parent_run_id: Option<String>,
    pub started_at_ms: i64,
}

/// A permission request the registry turned into `agent_needs_input`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionNotice {
    pub run_id: String,
    pub text: String,
    pub request_kind: RequestKind,
}

/// Unexpected exit, including the restart offer for the same workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnexpectedExit {
    pub run_id: String,
    pub exit_code: Option<i32>,
    pub output_tail: String,
    pub output_tail_lines: usize,
    pub restart_workspace_id: String,
    pub workspace_snapshot_id: String,
    pub harness_version: String,
    pub model_id: String,
    pub adapter_version: String,
}

/// Result of a process exit. Code 0 is clean and emits no `blocked` event.
#[derive(Debug, Clone, PartialEq)]
pub enum ExitOutcome {
    Clean {
        run_id: String,
    },
    Unexpected {
        exit: UnexpectedExit,
        event: Box<Envelope>,
    },
}

/// Phase of a run after replay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PhaseView {
    Running,
    Clean,
    Blocked {
        exit_code: Option<i32>,
        restart_available: bool,
        restart_workspace_id: String,
    },
}

/// One run as the registry projects it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunView {
    pub run: RunStarted,
    pub phase: PhaseView,
    pub output_tail: String,
    pub output_tail_lines: usize,
    pub last_permission: Option<PermissionNotice>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryError {
    Invalid {
        field: &'static str,
        message: String,
    },
    DuplicateName {
        name: String,
    },
    UnknownAgent {
        id: String,
    },
    UnknownRun {
        id: String,
    },
    ModelNotHired {
        model_id: String,
    },
    NotRunning {
        run_id: String,
    },
    NoRestartOffer {
        run_id: String,
    },
    Budget {
        message: String,
    },
    Corrupt {
        line: usize,
        message: String,
    },
    Io {
        message: String,
    },
}

impl std::fmt::Display for RegistryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RegistryError::Invalid { message, .. } => write!(f, "{message}"),
            RegistryError::DuplicateName { name } => write!(f, "duplicate name: {name}"),
            RegistryError::UnknownAgent { id } => write!(f, "unknown agent: {id}"),
            RegistryError::UnknownRun { id } => write!(f, "unknown run: {id}"),
            RegistryError::ModelNotHired { model_id } => {
                write!(f, "model is not the hired model or fallback: {model_id}")
            }
            RegistryError::NotRunning { run_id } => write!(f, "run is not running: {run_id}"),
            RegistryError::NoRestartOffer { run_id } => write!(f, "no restart offer: {run_id}"),
            RegistryError::Budget { message } | RegistryError::Io { message } => {
                write!(f, "{message}")
            }
            RegistryError::Corrupt { line, message } => {
                write!(f, "registry line {line}: {message}")
            }
        }
    }
}

impl std::error::Error for RegistryError {}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Fact {
    Hired {
        agent: HiredAgent,
    },
    RunStarted {
        run: RunStarted,
    },
    Output {
        run_id: String,
        lines: Vec<String>,
    },
    Permission {
        run_id: String,
        text: String,
        request_kind: RequestKind,
    },
    CleanExit {
        run_id: String,
    },
    UnexpectedExit {
        run_id: String,
        exit_code: Option<i32>,
    },
}

#[derive(Debug, Clone)]
struct LiveRun {
    started: RunStarted,
    lines: VecDeque<String>,
    phase: Phase,
    last_permission: Option<PermissionNotice>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Phase {
    Running,
    Clean,
    Blocked {
        exit_code: Option<i32>,
        restart_open: bool,
    },
}

/// Replay of `path`. Facts are appended, never rewritten.
#[derive(Debug)]
pub struct Registry {
    path: PathBuf,
    agents: BTreeMap<String, HiredAgent>,
    runs: BTreeMap<String, LiveRun>,
}

impl Registry {
    /// Open `path`, creating parent directories when needed, and replay it.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, RegistryError> {
        let path = path.as_ref().to_owned();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(io_err)?;
            }
        }
        let text = if path.is_file() {
            std::fs::read_to_string(&path).map_err(io_err)?
        } else {
            String::new()
        };
        let mut registry = Registry {
            path,
            agents: BTreeMap::new(),
            runs: BTreeMap::new(),
        };
        for (index, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let fact: Fact = serde_json::from_str(line).map_err(|err| RegistryError::Corrupt {
                line: index + 1,
                message: err.to_string(),
            })?;
            registry.apply_fact(fact, index + 1)?;
        }
        Ok(registry)
    }

    /// Hire an agent. The same name in one org and project is rejected.
    pub fn hire(&mut self, request: HireRequest, now_ms: i64) -> Result<HiredAgent, RegistryError> {
        let agent = self.build_agent(request, now_ms)?;
        self.append(&Fact::Hired {
            agent: agent.clone(),
        })?;
        self.agents.insert(agent.id.clone(), agent.clone());
        Ok(agent)
    }

    pub fn agents(&self, org_id: &str, project_id: &str) -> Vec<HiredAgent> {
        self.agents
            .values()
            .filter(|agent| agent.org_id == org_id && agent.project_id == project_id)
            .cloned()
            .collect()
    }

    pub fn agent(&self, id: &str) -> Option<&HiredAgent> {
        self.agents.get(id)
    }

    /// Start a run. The harness version is the hire's, not the caller's.
    pub fn begin_run(
        &mut self,
        agent_id: &str,
        spec: RunSpec,
        now_ms: i64,
    ) -> Result<(RunStarted, Envelope), RegistryError> {
        let run = self.plan_run(agent_id, spec, now_ms, None)?;
        self.commit_run(run)
    }

    /// Record output lines. Only the last [`OUTPUT_TAIL_LINES`] are kept.
    pub fn push_lines(&mut self, run_id: &str, lines: Vec<String>) -> Result<(), RegistryError> {
        self.require_running(run_id)?;
        if lines.is_empty() {
            return Err(invalid("lines", "lines is empty"));
        }
        let mut cleaned = Vec::with_capacity(lines.len());
        for line in lines {
            if line.contains('\n') {
                return Err(invalid("lines", "a line must not contain a newline"));
            }
            cleaned.push(line.trim_end_matches('\r').to_owned());
        }
        self.append(&Fact::Output {
            run_id: run_id.to_owned(),
            lines: cleaned.clone(),
        })?;
        let live = self.runs.get_mut(run_id).expect("running run");
        remember_lines(&mut live.lines, cleaned);
        Ok(())
    }

    /// Map a permission request onto `agent_needs_input` with a typed kind.
    pub fn permission(
        &mut self,
        run_id: &str,
        text: &str,
        request_kind: RequestKind,
    ) -> Result<(PermissionNotice, Envelope), RegistryError> {
        self.require_running(run_id)?;
        let text = text.trim();
        if text.is_empty() {
            return Err(invalid("text", "request text is empty"));
        }
        let notice = PermissionNotice {
            run_id: run_id.to_owned(),
            text: text.to_owned(),
            request_kind,
        };
        self.append(&Fact::Permission {
            run_id: notice.run_id.clone(),
            text: notice.text.clone(),
            request_kind,
        })?;
        let live = self.runs.get_mut(run_id).expect("running run");
        live.last_permission = Some(notice.clone());
        let event = permission_event(&live.started, &notice);
        Ok((notice, event))
    }

    /// Code `Some(0)` finishes cleanly. Any other code, or `None` (signal),
    /// emits `blocked` with the tail and a restart offer for this workspace.
    pub fn finish(
        &mut self,
        run_id: &str,
        exit_code: Option<i32>,
    ) -> Result<ExitOutcome, RegistryError> {
        self.require_running(run_id)?;
        if exit_code == Some(0) {
            self.append(&Fact::CleanExit {
                run_id: run_id.to_owned(),
            })?;
            let live = self.runs.get_mut(run_id).expect("running run");
            live.phase = Phase::Clean;
            return Ok(ExitOutcome::Clean {
                run_id: run_id.to_owned(),
            });
        }
        self.append(&Fact::UnexpectedExit {
            run_id: run_id.to_owned(),
            exit_code,
        })?;
        let live = self.runs.get_mut(run_id).expect("running run");
        live.phase = Phase::Blocked {
            exit_code,
            restart_open: true,
        };
        let exit = unexpected_from(live, exit_code);
        let event = blocked_event(&live.started, exit_code, &exit.output_tail);
        Ok(ExitOutcome::Unexpected {
            exit,
            event: Box::new(event),
        })
    }

    /// Accept the restart offer. The new run reuses the workspace and snapshot.
    pub fn accept_restart(
        &mut self,
        run_id: &str,
        now_ms: i64,
    ) -> Result<(RunStarted, Envelope), RegistryError> {
        let parent = self
            .runs
            .get(run_id)
            .ok_or_else(|| RegistryError::UnknownRun {
                id: run_id.to_owned(),
            })?;
        let restart_open = matches!(
            parent.phase,
            Phase::Blocked {
                restart_open: true,
                ..
            }
        );
        if !restart_open {
            return Err(RegistryError::NoRestartOffer {
                run_id: run_id.to_owned(),
            });
        }
        let spec = RunSpec {
            org_id: parent.started.org_id.clone(),
            project_id: parent.started.project_id.clone(),
            card_id: parent.started.card_id.clone(),
            workspace_id: parent.started.workspace_id.clone(),
            branch: parent.started.branch.clone(),
            model_id: parent.started.model_id.clone(),
            adapter_version: parent.started.adapter_version.clone(),
            workspace_snapshot_id: parent.started.workspace_snapshot_id.clone(),
        };
        let agent_id = parent.started.agent_id.clone();
        let run = self.plan_run(&agent_id, spec, now_ms, Some(run_id.to_owned()))?;
        self.commit_run(run)
    }

    pub fn run(&self, id: &str) -> Option<RunView> {
        self.runs.get(id).map(view_of)
    }

    fn commit_run(&mut self, run: RunStarted) -> Result<(RunStarted, Envelope), RegistryError> {
        self.append(&Fact::RunStarted { run: run.clone() })?;
        self.insert_run(run.clone());
        let event = started_event(&run);
        Ok((run, event))
    }

    fn plan_run(
        &self,
        agent_id: &str,
        spec: RunSpec,
        now_ms: i64,
        parent_run_id: Option<String>,
    ) -> Result<RunStarted, RegistryError> {
        let agent = self
            .agents
            .get(agent_id)
            .ok_or_else(|| RegistryError::UnknownAgent {
                id: agent_id.to_owned(),
            })?;
        if spec.org_id != agent.org_id || spec.project_id != agent.project_id {
            return Err(invalid(
                "org_id",
                "run org and project must match the hired agent",
            ));
        }
        require("card_id", &spec.card_id)?;
        require("workspace_id", &spec.workspace_id)?;
        require("branch", &spec.branch)?;
        require("model_id", &spec.model_id)?;
        require("adapter_version", &spec.adapter_version)?;
        require("workspace_snapshot_id", &spec.workspace_snapshot_id)?;
        if spec.model_id != agent.model && spec.model_id != agent.fallback_model {
            return Err(RegistryError::ModelNotHired {
                model_id: spec.model_id,
            });
        }
        let run_id = self.next_run_id(agent_id);
        Ok(RunStarted {
            run_id,
            agent_id: agent.id.clone(),
            org_id: agent.org_id.clone(),
            project_id: agent.project_id.clone(),
            card_id: spec.card_id,
            workspace_id: spec.workspace_id,
            workspace_type: agent.workspace_type,
            branch: spec.branch,
            family: family_for(agent.runtime),
            harness_version: agent.harness_version.clone(),
            model_id: spec.model_id,
            adapter_version: spec.adapter_version,
            workspace_snapshot_id: spec.workspace_snapshot_id,
            parent_run_id,
            started_at_ms: now_ms,
        })
    }

    fn build_agent(&self, request: HireRequest, now_ms: i64) -> Result<HiredAgent, RegistryError> {
        let name = require("name", &request.name)?;
        let role = require("role", &request.role)?;
        let avatar = require("avatar", &request.avatar)?;
        require("org_id", &request.org_id)?;
        require("project_id", &request.project_id)?;
        let model = require("model", &request.model)?;
        let fallback_model = require("fallback_model", &request.fallback_model)?;
        let harness_version = require("harness_version", &request.harness_version)?;
        let skills = clean_list("skills", request.skills)?;
        let mcp_tools = clean_list("mcp_tools", request.mcp_tools)?;
        if request.budget.per_task_usd_micros > request.budget.per_day_usd_micros {
            return Err(RegistryError::Budget {
                message: "per-task budget exceeds per-day budget".to_owned(),
            });
        }
        let key = name.to_ascii_lowercase();
        if self.agents.values().any(|agent| {
            agent.org_id == request.org_id
                && agent.project_id == request.project_id
                && agent.name.eq_ignore_ascii_case(&key)
        }) {
            return Err(RegistryError::DuplicateName { name });
        }
        let id = self.next_agent_id(&request.org_id, &request.project_id, &name);
        Ok(HiredAgent {
            id,
            org_id: request.org_id,
            project_id: request.project_id,
            name,
            role,
            avatar,
            runtime: request.runtime,
            model,
            fallback_model,
            harness_version,
            skills,
            mcp_tools,
            workspace_type: request.workspace_type,
            permissions: request.permissions,
            budget: request.budget,
            hired_at_ms: now_ms,
        })
    }

    fn next_agent_id(&self, org: &str, project: &str, name: &str) -> String {
        let base = slug(name);
        let taken = |id: &str| {
            self.agents
                .values()
                .any(|agent| agent.org_id == org && agent.project_id == project && agent.id == id)
        };
        if !taken(&base) {
            return base;
        }
        let mut n = 2u32;
        loop {
            let id = format!("{base}-{n}");
            if !taken(&id) {
                return id;
            }
            n += 1;
        }
    }

    fn next_run_id(&self, agent_id: &str) -> String {
        let n = self
            .runs
            .values()
            .filter(|run| run.started.agent_id == agent_id)
            .count()
            + 1;
        format!("{agent_id}-run-{n}")
    }

    fn require_running(&self, run_id: &str) -> Result<(), RegistryError> {
        match self.runs.get(run_id).map(|run| &run.phase) {
            Some(Phase::Running) => Ok(()),
            Some(_) => Err(RegistryError::NotRunning {
                run_id: run_id.to_owned(),
            }),
            None => Err(RegistryError::UnknownRun {
                id: run_id.to_owned(),
            }),
        }
    }

    fn insert_run(&mut self, run: RunStarted) {
        if let Some(parent_id) = run.parent_run_id.clone() {
            if let Some(parent) = self.runs.get_mut(&parent_id) {
                if let Phase::Blocked { restart_open, .. } = &mut parent.phase {
                    *restart_open = false;
                }
            }
        }
        self.runs.insert(
            run.run_id.clone(),
            LiveRun {
                started: run,
                lines: VecDeque::new(),
                phase: Phase::Running,
                last_permission: None,
            },
        );
    }

    fn apply_fact(&mut self, fact: Fact, line: usize) -> Result<(), RegistryError> {
        match fact {
            Fact::Hired { agent } => {
                if self.agents.contains_key(&agent.id) {
                    return Err(RegistryError::Corrupt {
                        line,
                        message: format!("duplicate agent id {}", agent.id),
                    });
                }
                self.agents.insert(agent.id.clone(), agent);
            }
            Fact::RunStarted { run } => {
                if self.runs.contains_key(&run.run_id) {
                    return Err(RegistryError::Corrupt {
                        line,
                        message: format!("duplicate run id {}", run.run_id),
                    });
                }
                self.insert_run(run);
            }
            Fact::Output { run_id, lines } => {
                let live = self.live_mut(&run_id, line)?;
                remember_lines(&mut live.lines, lines);
            }
            Fact::Permission {
                run_id,
                text,
                request_kind,
            } => {
                let live = self.live_mut(&run_id, line)?;
                live.last_permission = Some(PermissionNotice {
                    run_id,
                    text,
                    request_kind,
                });
            }
            Fact::CleanExit { run_id } => {
                let live = self.live_mut(&run_id, line)?;
                live.phase = Phase::Clean;
            }
            Fact::UnexpectedExit { run_id, exit_code } => {
                let live = self.live_mut(&run_id, line)?;
                live.phase = Phase::Blocked {
                    exit_code,
                    restart_open: true,
                };
            }
        }
        Ok(())
    }

    fn live_mut(&mut self, run_id: &str, line: usize) -> Result<&mut LiveRun, RegistryError> {
        self.runs
            .get_mut(run_id)
            .ok_or_else(|| RegistryError::Corrupt {
                line,
                message: format!("unknown run {run_id}"),
            })
    }

    fn append(&self, fact: &Fact) -> Result<(), RegistryError> {
        let mut line = serde_json::to_string(fact).map_err(io_err)?;
        line.push('\n');
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(io_err)?;
        file.write_all(line.as_bytes()).map_err(io_err)?;
        file.sync_all().map_err(io_err)?;
        Ok(())
    }
}

/// Model family implied by the hired runtime.
pub fn family_for(runtime: RuntimeKind) -> ModelFamily {
    match runtime {
        RuntimeKind::ClaudeCode => ModelFamily::Anthropic,
        RuntimeKind::Codex => ModelFamily::OpenAi,
        RuntimeKind::GeminiCli => ModelFamily::Google,
        other => ModelFamily::Other(other.as_str().to_owned()),
    }
}

fn view_of(live: &LiveRun) -> RunView {
    let phase = match &live.phase {
        Phase::Running => PhaseView::Running,
        Phase::Clean => PhaseView::Clean,
        Phase::Blocked {
            exit_code,
            restart_open,
        } => PhaseView::Blocked {
            exit_code: *exit_code,
            restart_available: *restart_open,
            restart_workspace_id: live.started.workspace_id.clone(),
        },
    };
    RunView {
        output_tail: tail_text(&live.lines),
        output_tail_lines: live.lines.len(),
        last_permission: live.last_permission.clone(),
        run: live.started.clone(),
        phase,
    }
}

fn unexpected_from(live: &LiveRun, exit_code: Option<i32>) -> UnexpectedExit {
    UnexpectedExit {
        run_id: live.started.run_id.clone(),
        exit_code,
        output_tail: tail_text(&live.lines),
        output_tail_lines: live.lines.len(),
        restart_workspace_id: live.started.workspace_id.clone(),
        workspace_snapshot_id: live.started.workspace_snapshot_id.clone(),
        harness_version: live.started.harness_version.clone(),
        model_id: live.started.model_id.clone(),
        adapter_version: live.started.adapter_version.clone(),
    }
}

fn remember_lines(buf: &mut VecDeque<String>, lines: impl IntoIterator<Item = String>) {
    for line in lines {
        if buf.len() == OUTPUT_TAIL_LINES {
            buf.pop_front();
        }
        buf.push_back(line);
    }
}

fn tail_text(lines: &VecDeque<String>) -> String {
    lines.iter().cloned().collect::<Vec<_>>().join("\n")
}

fn started_event(run: &RunStarted) -> Envelope {
    Envelope {
        id: String::new(),
        seq: 0,
        ts_ms: run.started_at_ms,
        corr: run_correlation(run),
        kind: EventKind::AgentStarted {
            family: run.family.clone(),
            workspace: workspace_value(run.workspace_type, &run.workspace_id),
            branch: run.branch.clone(),
        },
    }
}

fn permission_event(run: &RunStarted, notice: &PermissionNotice) -> Envelope {
    let mut corr = run_correlation(run);
    corr.request_kind = Some(notice.request_kind);
    Envelope {
        id: String::new(),
        seq: 0,
        ts_ms: 0,
        corr,
        kind: EventKind::AgentNeedsInput {
            reason: notice.text.clone(),
        },
    }
}

fn blocked_event(run: &RunStarted, exit_code: Option<i32>, output_tail: &str) -> Envelope {
    let reason = match exit_code {
        Some(code) => format!("process exit {code}"),
        None => "process exit signal".to_owned(),
    };
    let mut corr = run_correlation(run);
    corr.exit_code = exit_code;
    corr.output_tail = Some(output_tail.to_owned());
    corr.restart_workspace_id = Some(run.workspace_id.clone());
    Envelope {
        id: String::new(),
        seq: 0,
        ts_ms: 0,
        corr,
        kind: EventKind::Blocked { reason },
    }
}

fn run_correlation(run: &RunStarted) -> Correlation {
    Correlation {
        org_id: run.org_id.clone(),
        project_id: run.project_id.clone(),
        card_id: run.card_id.clone(),
        agent_id: Some(run.agent_id.clone()),
        run_id: Some(run.run_id.clone()),
        parent_run_id: run.parent_run_id.clone(),
        harness_version: Some(run.harness_version.clone()),
        model_id: Some(run.model_id.clone()),
        adapter_version: Some(run.adapter_version.clone()),
        workspace_snapshot_id: Some(run.workspace_snapshot_id.clone()),
        ..Correlation::default()
    }
}

pub(crate) fn workspace_value(kind: WorkspaceType, workspace_id: &str) -> Workspace {
    match kind {
        WorkspaceType::Worktree => Workspace::Worktree {
            path: workspace_id.to_owned(),
        },
        WorkspaceType::Container => Workspace::Container {
            id: workspace_id.to_owned(),
        },
        WorkspaceType::MicroVm => Workspace::MicroVm {
            id: workspace_id.to_owned(),
        },
        WorkspaceType::Remote => Workspace::Remote {
            host: workspace_id.to_owned(),
        },
    }
}

fn require(field: &'static str, value: &str) -> Result<String, RegistryError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(invalid(field, format!("{field} is empty")));
    }
    Ok(trimmed.to_owned())
}

fn clean_list(field: &'static str, values: Vec<String>) -> Result<Vec<String>, RegistryError> {
    let mut out = Vec::with_capacity(values.len());
    for value in values {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return Err(invalid(field, format!("{field} contains an empty item")));
        }
        if out.iter().any(|kept: &String| kept == trimmed) {
            return Err(invalid(field, format!("duplicate {field} item: {trimmed}")));
        }
        out.push(trimmed.to_owned());
    }
    Ok(out)
}

fn invalid(field: &'static str, message: impl Into<String>) -> RegistryError {
    RegistryError::Invalid {
        field,
        message: message.into(),
    }
}

fn slug(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "agent".to_owned()
    } else {
        out
    }
}

fn io_err(err: impl ToString) -> RegistryError {
    RegistryError::Io {
        message: err.to_string(),
    }
}
