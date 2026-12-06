//! Control Room state for SSH hosts, process inspection, port conflicts, and
//! scrollback.
//!
//! What is real: the host registry, the procfs inspector, port-conflict
//! detection, scrollback retention (seven days by default), and the rule that
//! an agent shell must sit inside the card workspace.
//!
//! What is MOCK: opening an SSH session. [`AttachResult::connection`] is
//! [`CONNECTION_MOCK`] and [`AttachResult::spawned`] is false. This crate does
//! not start a shell and does not dial a host. The terminal wall is a separate
//! surface and is not built here.

mod ports;
mod process;
mod scrollback;
mod shell;
mod ssh;

pub use ports::{ClaimOutcome, PortConflict};
pub use process::{InspectRequest, Inspected, ProcessNode, ProcessSnapshot};
pub use scrollback::{SearchHit, SearchPage, DEFAULT_RETENTION_SECS, SEARCH_CAP};
pub use shell::{ShellOwner, ShellRecord, ShellRequest};
pub use ssh::{
    AttachResult, HostDraft, HostKind, SshHost, CONNECTION_MOCK, SSH_ATTACH_MOCK_REASON,
};

use ports::PortTable;
use scrollback::Scrollback;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Refusal when an agent would get a shell on the host, or outside its card workspace.
pub const AGENT_HOST_SHELL: &str = "agent shells run only inside the card workspace";

#[derive(Debug)]
pub enum ControlError {
    Io(String),
    Invalid(String),
    NotFound(String),
    HostShellForbidden,
}

impl ControlError {
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::NotFound(message.into())
    }

    pub(crate) fn io(path: &Path, err: std::io::Error) -> Self {
        Self::Io(format!("{}: {err}", path.display()))
    }
}

impl std::fmt::Display for ControlError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(message) | Self::Invalid(message) | Self::NotFound(message) => {
                formatter.write_str(message)
            }
            Self::HostShellForbidden => formatter.write_str(AGENT_HOST_SHELL),
        }
    }
}

impl std::error::Error for ControlError {}

/// Registry row plus the attach label. The label is not stored on disk.
#[derive(Debug, Clone, Serialize)]
pub struct HostView {
    #[serde(flatten)]
    pub host: SshHost,
    pub connection: String,
    pub spawned: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoomSummary {
    pub retention_secs: u64,
    pub retention_days: u64,
    pub ssh_attach: &'static str,
    pub hosts: Vec<HostView>,
    pub conflicts: Vec<PortConflict>,
    pub shells: Vec<ShellRecord>,
    pub processes: Vec<ProcessSnapshot>,
}

#[derive(Serialize, Deserialize)]
struct RoomFile {
    retention_secs: u64,
    next_host: u64,
    hosts: Vec<SshHost>,
    shells: Vec<ShellRecord>,
    processes: Vec<ProcessSnapshot>,
    ports: ports::PortState,
}

impl Default for RoomFile {
    fn default() -> Self {
        Self {
            retention_secs: DEFAULT_RETENTION_SECS,
            next_host: 0,
            hosts: Vec::new(),
            shells: Vec::new(),
            processes: Vec::new(),
            ports: ports::PortState::default(),
        }
    }
}

/// Durable Control Room projection for one data directory.
pub struct ControlRoom {
    dir: PathBuf,
    retention: Duration,
    next_host: u64,
    hosts: Vec<SshHost>,
    shells: Vec<ShellRecord>,
    processes: Vec<ProcessSnapshot>,
    ports: PortTable,
    scrollback: Scrollback,
}

impl ControlRoom {
    pub fn open(dir: impl AsRef<Path>) -> Result<Self, ControlError> {
        let dir = dir.as_ref().to_path_buf();
        fs::create_dir_all(&dir).map_err(|err| ControlError::io(&dir, err))?;
        let mut file: RoomFile = load_json(&dir.join("room.json"))?;
        if file.retention_secs == 0 {
            return Err(ControlError::invalid(
                "retention_secs must be greater than 0",
            ));
        }
        let next_host = reconcile_next(file.next_host, &file.hosts);
        shell::normalize_stored(&mut file.shells);
        let scrollback = Scrollback::open(dir.join("scrollback.jsonl"))?;
        Ok(Self {
            dir,
            retention: Duration::from_secs(file.retention_secs),
            next_host,
            hosts: file.hosts,
            shells: file.shells,
            processes: file.processes,
            ports: PortTable::from_state(file.ports),
            scrollback,
        })
    }

    #[must_use]
    pub fn retention(&self) -> Duration {
        self.retention
    }

    #[must_use]
    pub fn hosts(&self) -> &[SshHost] {
        &self.hosts
    }

    #[must_use]
    pub fn summary(&self) -> RoomSummary {
        RoomSummary {
            retention_secs: self.retention.as_secs(),
            retention_days: self.retention.as_secs() / 86_400,
            ssh_attach: CONNECTION_MOCK,
            hosts: self
                .hosts
                .iter()
                .cloned()
                .map(|host| HostView {
                    host,
                    connection: CONNECTION_MOCK.to_owned(),
                    spawned: false,
                })
                .collect(),
            conflicts: self.ports.conflicts(),
            shells: self.shells.clone(),
            processes: self.processes.clone(),
        }
    }

    pub fn register_host(&mut self, draft: HostDraft) -> Result<SshHost, ControlError> {
        let mut next = self.next_host;
        let host = ssh::prepare(draft, &mut next, &self.hosts)?;
        self.hosts.push(host.clone());
        self.next_host = next;
        self.persist_or_rollback()?;
        Ok(host)
    }

    pub fn remove_host(&mut self, id: &str) -> Result<(), ControlError> {
        if !self.hosts.iter().any(|host| host.id == id) {
            return Err(ControlError::not_found(format!("host {id} not found")));
        }
        self.hosts.retain(|host| host.id != id);
        self.persist_or_rollback()?;
        Ok(())
    }

    pub fn attach(
        &self,
        host_id: &str,
        owner: ShellOwner,
        card_id: &str,
    ) -> Result<AttachResult, ControlError> {
        let host = self
            .hosts
            .iter()
            .find(|host| host.id == host_id)
            .ok_or_else(|| ControlError::not_found(format!("host {host_id} not found")))?;
        ssh::decide_attach(host, owner, card_id)
    }

    pub fn place_shell(&mut self, request: ShellRequest) -> Result<ShellRecord, ControlError> {
        check_id(&request.card_id, "card_id")?;
        let record = shell::authorize(&request)?;
        self.shells.retain(|existing| {
            !(existing.card_id == record.card_id && existing.owner == record.owner)
        });
        self.shells.push(record.clone());
        self.persist_or_rollback()?;
        Ok(record)
    }

    pub fn inspect(&mut self, request: InspectRequest) -> Result<Inspected, ControlError> {
        check_id(&request.session_id, "session_id")?;
        let process = process::read_snapshot(&request)?;
        self.ports
            .set_observed(&request.session_id, &process.listening_ports);
        self.processes
            .retain(|item| item.session_id != process.session_id);
        self.processes.push(process.clone());
        self.processes
            .sort_by(|left, right| left.session_id.cmp(&right.session_id));
        self.persist_or_rollback()?;
        let conflicts = self.ports.conflicts_for(&request.session_id);
        Ok(Inspected { process, conflicts })
    }

    pub fn note_exit(
        &mut self,
        session_id: &str,
        code: Option<i32>,
    ) -> Result<ProcessSnapshot, ControlError> {
        check_id(session_id, "session_id")?;
        let Some(snapshot) = self
            .processes
            .iter_mut()
            .find(|item| item.session_id == session_id)
        else {
            return Err(ControlError::not_found(format!(
                "session {session_id} has no process snapshot"
            )));
        };
        snapshot.exited = true;
        snapshot.exit_code = code;
        let saved = snapshot.clone();
        self.persist_or_rollback()?;
        Ok(saved)
    }

    pub fn claim_port(
        &mut self,
        session_id: &str,
        port: u16,
    ) -> Result<ClaimOutcome, ControlError> {
        check_id(session_id, "session_id")?;
        let outcome = self.ports.claim(session_id, port)?;
        self.persist_or_rollback()?;
        Ok(outcome)
    }

    pub fn release_port(
        &mut self,
        session_id: &str,
        port: u16,
    ) -> Result<ClaimOutcome, ControlError> {
        check_id(session_id, "session_id")?;
        let outcome = self.ports.release(session_id, port);
        self.persist_or_rollback()?;
        Ok(outcome)
    }

    #[must_use]
    pub fn conflicts(&self) -> Vec<PortConflict> {
        self.ports.conflicts()
    }

    #[must_use]
    pub fn conflicts_for(&self, session_id: &str) -> Vec<PortConflict> {
        self.ports.conflicts_for(session_id)
    }

    pub fn retain_line(
        &mut self,
        session_id: &str,
        text: &str,
        ts_ms: i64,
        now_ms: i64,
    ) -> Result<(), ControlError> {
        check_id(session_id, "session_id")?;
        self.scrollback
            .retain(session_id, text, ts_ms, now_ms, self.retention)
    }

    pub fn search(
        &mut self,
        session_id: &str,
        query: &str,
        now_ms: i64,
    ) -> Result<SearchPage, ControlError> {
        check_id(session_id, "session_id")?;
        self.scrollback
            .search(session_id, query, now_ms, self.retention)
    }

    fn persist_or_rollback(&mut self) -> Result<(), ControlError> {
        if let Err(err) = self.persist() {
            self.rollback();
            return Err(err);
        }
        Ok(())
    }

    fn persist(&self) -> Result<(), ControlError> {
        let file = RoomFile {
            retention_secs: self.retention.as_secs(),
            next_host: self.next_host,
            hosts: self.hosts.clone(),
            shells: self.shells.clone(),
            processes: self.processes.clone(),
            ports: self.ports.state(),
        };
        save_json(&self.dir.join("room.json"), &file)
    }

    fn rollback(&mut self) {
        let dir = self.dir.clone();
        if let Ok(reloaded) = Self::open(&dir) {
            *self = reloaded;
        }
    }
}

pub(crate) fn check_id(value: &str, field: &str) -> Result<(), ControlError> {
    let ok = !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'));
    if ok {
        Ok(())
    } else {
        Err(ControlError::invalid(format!(
            "{field} must be 1-128 characters of letters, digits, '.', '_' or '-'"
        )))
    }
}

fn reconcile_next(meta: u64, hosts: &[SshHost]) -> u64 {
    let mut next = meta;
    for host in hosts {
        let Some(rest) = host.id.strip_prefix("ssh-") else {
            continue;
        };
        let Ok(value) = rest.parse::<u64>() else {
            continue;
        };
        if value > next {
            next = value;
        }
    }
    next
}

fn load_json<T: DeserializeOwned + Default>(path: &Path) -> Result<T, ControlError> {
    if !path.exists() {
        return Ok(T::default());
    }
    let text = fs::read_to_string(path).map_err(|err| ControlError::io(path, err))?;
    if text.trim().is_empty() {
        return Ok(T::default());
    }
    serde_json::from_str(&text)
        .map_err(|err| ControlError::invalid(format!("{}: {err}", path.display())))
}

fn save_json(path: &Path, value: &impl Serialize) -> Result<(), ControlError> {
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|err| ControlError::invalid(format!("json: {err}")))?;
    write_atomic(path, &bytes)
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), ControlError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| ControlError::io(parent, err))?;
    }
    let tmp = temp_path(path);
    fs::write(&tmp, bytes).map_err(|err| ControlError::io(&tmp, err))?;
    fs::rename(&tmp, path).map_err(|err| ControlError::io(path, err))?;
    Ok(())
}

fn temp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    path.with_file_name(name)
}
