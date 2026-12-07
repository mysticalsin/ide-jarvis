//! Spawn and own PTY sessions.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc as std_mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use jarvis_events::EventKind;
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use tokio::sync::mpsc;

use crate::detect::{Detector, Step};
use crate::persist::{self, PersistError, ScrollStore, SessionRecord, StoredSession};
use crate::scrollback::Scrollback;

/// Who a terminal belongs to.
///
/// Agent-owned sessions emit [`EventKind`] on [`PtyManager::events`].
/// Human-owned sessions only raise [`PtyManager::needs_input`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionOwner {
    Agent,
    Human,
}

impl SessionOwner {
    pub fn as_str(self) -> &'static str {
        match self {
            SessionOwner::Agent => "agent",
            SessionOwner::Human => "human",
        }
    }
}

/// Identifier of one running (or finished) terminal.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SessionId(String);

impl SessionId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for SessionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Visible size of the terminal, in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

/// Project, card, and agent shown on the terminal wall.
///
/// Human shells with no card use [`SessionLabel::blank`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionLabel {
    pub project_id: String,
    pub card_id: String,
    pub agent_id: String,
}

impl SessionLabel {
    pub fn blank() -> Self {
        Self {
            project_id: String::new(),
            card_id: String::new(),
            agent_id: String::new(),
        }
    }
}

/// Process fields the PTY session already owns: the child it spawned,
/// the cwd and program from the spawn request, and the running flag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessSnapshot {
    pub id: String,
    pub project_id: String,
    pub card_id: String,
    pub agent_id: String,
    pub owner: SessionOwner,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub pid: Option<u32>,
    pub running: bool,
    pub needs_input: bool,
    pub cols: u16,
    pub rows: u16,
    pub exit_code: Option<u32>,
    /// `true` when this row was restored from the scrollback file and no
    /// process for it is running in this daemon.
    pub archived: bool,
}

/// One retained scrollback line that contains the query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScrollHit {
    /// 1-based index inside the retained window.
    pub line: usize,
    pub text: String,
}

/// Matches from the in-memory scrollback. At most 200 hits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScrollSearch {
    pub hits: Vec<ScrollHit>,
    pub truncated: bool,
}

/// One line from the seven-day scrollback file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveHit {
    /// 1-based index in the session's complete transcript.
    pub line: usize,
    pub text: String,
    pub ts_ms: i64,
}

/// Matches from the scrollback file. At most 200 hits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveSearch {
    pub hits: Vec<ArchiveHit>,
    pub truncated: bool,
    pub retention_days: u64,
    pub error: Option<String>,
}

/// What to run inside a new PTY.
///
/// `env` is applied on top of the daemon's environment: each pair overrides
/// one variable, and the rest (including `PATH`) is inherited so the program
/// can be found. `cwd` is the child process working directory.
#[derive(Debug, Clone)]
pub struct SpawnRequest {
    pub cwd: PathBuf,
    pub env: Vec<(OsString, OsString)>,
    pub program: OsString,
    pub args: Vec<OsString>,
    pub size: Size,
    /// Agent-owned sessions emit board events when a prompt goes quiet.
    /// Human-owned sessions only set the UI flag.
    pub owner: SessionOwner,
    /// Wall label. Blank when the session has no card.
    pub label: SessionLabel,
}

/// Failure from spawn, resize, write, or lookup.
#[derive(Debug, Clone)]
pub enum PtyError {
    NotFound(SessionId),
    /// The scrollback file has no row for this session inside the retention window.
    NotArchived(SessionId),
    /// [`PtyManager::new`] has no scrollback file.
    NotPersisted,
    Spawn(String),
    Io(String),
}

impl std::fmt::Display for PtyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PtyError::NotFound(id) => write!(f, "no PTY session {id}"),
            PtyError::NotArchived(id) => write!(f, "no archived scrollback {id}"),
            PtyError::NotPersisted => write!(f, "scrollback is not persisted"),
            PtyError::Spawn(message) => write!(f, "spawn PTY: {message}"),
            PtyError::Io(message) => write!(f, "PTY io: {message}"),
        }
    }
}

impl std::error::Error for PtyError {}

/// Board events from the input-wait heuristic for one session.
///
/// This is the channel of [`EventKind`] values. Agent-owned sessions receive
/// [`EventKind::AgentNeedsInput`] (reason = the matching line) after 500 ms
/// without output, then [`EventKind::AgentResumed`] when output continues.
/// Human-owned sessions never send on this channel.
#[must_use = "read the channel to observe agent_needs_input and agent_resumed"]
pub struct SessionEvents {
    rx: std_mpsc::Receiver<EventKind>,
}

impl SessionEvents {
    /// Next event, if one is already queued.
    pub fn try_recv(&self) -> Result<EventKind, std_mpsc::TryRecvError> {
        self.rx.try_recv()
    }

    /// Block until an event arrives or `timeout` elapses.
    pub fn recv_timeout(&self, timeout: Duration) -> Result<EventKind, std_mpsc::RecvTimeoutError> {
        self.rx.recv_timeout(timeout)
    }
}

/// Live bytes from one session.
///
/// Dropping the stream detaches this subscriber. The session keeps running.
#[must_use = "read the output stream to receive PTY bytes"]
pub struct OutputStream {
    session: Arc<SessionInner>,
    sub_id: Option<u64>,
    rx: mpsc::Receiver<Bytes>,
}

impl OutputStream {
    /// Next chunk written by the child. `None` once the child has exited and
    /// every byte it wrote has been published.
    pub async fn recv(&mut self) -> Option<Bytes> {
        self.rx.recv().await
    }
}

impl Drop for OutputStream {
    fn drop(&mut self) {
        if let Some(id) = self.sub_id.take() {
            self.session.unsubscribe(id);
        }
    }
}

/// Registry of PTY sessions. Clone shares the same sessions.
#[derive(Clone)]
pub struct PtyManager {
    inner: Arc<ManagerInner>,
}

struct ManagerInner {
    next_id: AtomicU64,
    sessions: Mutex<HashMap<String, OwnedSession>>,
    store: Option<Arc<ScrollStore>>,
}

struct OwnedSession {
    /// Dropping this tells the reaper to stop the child.
    _stop: std_mpsc::Sender<()>,
    inner: Arc<SessionInner>,
}

impl Drop for OwnedSession {
    fn drop(&mut self) {
        self.inner.stop_watch();
    }
}

pub(crate) struct SessionInner {
    id: String,
    writer: Mutex<Box<dyn Write + Send>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    live: Mutex<Live>,
    next_sub: AtomicU64,
    store: Option<Arc<ScrollStore>>,
    owner: SessionOwner,
    label: SessionLabel,
    program: String,
    args: Vec<String>,
    cwd: String,
    pid: Option<u32>,
    size: Mutex<Size>,
    exit_code: Mutex<Option<u32>>,
    detector: Mutex<Detector>,
    detector_cv: Condvar,
    watch_stop: AtomicBool,
    event_tx: std_mpsc::Sender<EventKind>,
    event_rx: Mutex<Option<std_mpsc::Receiver<EventKind>>>,
}

struct Live {
    scrollback: Scrollback,
    subs: Vec<Sub>,
    running: bool,
}

struct Sub {
    id: u64,
    tx: mpsc::Sender<Bytes>,
}

pub(crate) struct Attached {
    pub(crate) replay: Bytes,
    pub(crate) rx: mpsc::Receiver<Bytes>,
    pub(crate) sub_id: Option<u64>,
    pub(crate) session: Arc<SessionInner>,
}

/// Bounded so a slow client cannot queue the whole stream in the daemon.
const SUBSCRIBER_CHUNKS: usize = 8;
/// Matches returned by one scrollback search.
const SEARCH_HITS: usize = 200;
const READ_SIZE: usize = 64 * 1024;

impl Default for PtyManager {
    fn default() -> Self {
        Self::new()
    }
}

impl PtyManager {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(ManagerInner {
                next_id: AtomicU64::new(1),
                sessions: Mutex::new(HashMap::new()),
                store: None,
            }),
        }
    }

    /// Own sessions and append completed lines to `path`.
    ///
    /// The same path reopened in a later process restores archived sessions
    /// and continues session ids. Lines older than seven days are removed
    /// on the next search or list.
    pub fn open(path: impl AsRef<std::path::Path>) -> Result<Self, PtyError> {
        let store = ScrollStore::open(path).map_err(persist_io)?;
        Ok(Self {
            inner: Arc::new(ManagerInner {
                next_id: AtomicU64::new(1),
                sessions: Mutex::new(HashMap::new()),
                store: Some(Arc::new(store)),
            }),
        })
    }

    /// Open a PTY and start `program` in `cwd` with `env` applied.
    /// The returned id is the key for resize, write, and the output stream.
    pub fn spawn(&self, req: SpawnRequest) -> Result<SessionId, PtyError> {
        if req.program.is_empty() {
            return Err(PtyError::Spawn("program is empty".into()));
        }
        if req.cwd.as_os_str().is_empty() {
            return Err(PtyError::Spawn("cwd is empty".into()));
        }
        if req.size.cols == 0 || req.size.rows == 0 {
            return Err(PtyError::Spawn("cols and rows must be non-zero".into()));
        }

        let mut cmd = CommandBuilder::new(&req.program);
        for arg in &req.args {
            cmd.arg(arg);
        }
        cmd.cwd(&req.cwd);
        for (key, value) in &req.env {
            cmd.env(key, value);
        }

        let pty = native_pty_system();
        let pair = pty
            .openpty(PtySize {
                rows: req.size.rows,
                cols: req.size.cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(spawn_err)?;
        let reader = pair.master.try_clone_reader().map_err(spawn_err)?;
        let writer = pair.master.take_writer().map_err(spawn_err)?;
        let mut child = pair.slave.spawn_command(cmd).map_err(spawn_err)?;
        // The child has its own slave descriptors. Drop the parent's copy.
        drop(pair.slave);
        let pid = child.process_id();

        let id_num = match &self.inner.store {
            Some(store) => match store.alloc_id() {
                Ok(id) => id,
                Err(err) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(persist_io(err));
                }
            },
            None => self.inner.next_id.fetch_add(1, Ordering::Relaxed),
        };
        let id = SessionId(id_num.to_string());
        let (stop_tx, stop_rx) = std_mpsc::channel();
        let (event_tx, event_rx) = std_mpsc::channel();
        let store = self.inner.store.clone();
        if let Some(store) = &store {
            let began = store.begin_session(&SessionRecord {
                id: id.as_str().to_owned(),
                project_id: req.label.project_id.clone(),
                card_id: req.label.card_id.clone(),
                agent_id: req.label.agent_id.clone(),
                owner: req.owner.as_str().to_owned(),
                program: req.program.to_string_lossy().into_owned(),
                args: req
                    .args
                    .iter()
                    .map(|arg| arg.to_string_lossy().into_owned())
                    .collect(),
                cwd: req.cwd.display().to_string(),
                cols: req.size.cols,
                rows: req.size.rows,
                started_ms: persist::now_ms(),
            });
            if let Err(err) = began {
                let _ = child.kill();
                let _ = child.wait();
                return Err(persist_io(err));
            }
        }
        let inner = Arc::new(SessionInner {
            id: id.as_str().to_owned(),
            writer: Mutex::new(writer),
            store,
            master: Mutex::new(pair.master),
            live: Mutex::new(Live {
                scrollback: Scrollback::new(),
                subs: Vec::new(),
                running: true,
            }),
            next_sub: AtomicU64::new(1),
            owner: req.owner,
            label: req.label,
            program: req.program.to_string_lossy().into_owned(),
            args: req
                .args
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect(),
            cwd: req.cwd.display().to_string(),
            pid,
            size: Mutex::new(req.size),
            exit_code: Mutex::new(None),
            detector: Mutex::new(Detector::new()),
            detector_cv: Condvar::new(),
            watch_stop: AtomicBool::new(false),
            event_tx,
            event_rx: Mutex::new(Some(event_rx)),
        });

        let reader_session = Arc::clone(&inner);
        if let Err(err) = std::thread::Builder::new()
            .name(format!("jarvis-pty-read-{}", id.as_str()))
            .spawn(move || read_loop(reader, reader_session))
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(PtyError::Io(err.to_string()));
        }

        let watch_session = Arc::clone(&inner);
        if let Err(err) = std::thread::Builder::new()
            .name(format!("jarvis-pty-watch-{}", id.as_str()))
            .spawn(move || watch_loop(watch_session))
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(PtyError::Io(err.to_string()));
        }

        let mut killer = child.clone_killer();
        let reap_session = Arc::clone(&inner);
        if let Err(err) = std::thread::Builder::new()
            .name(format!("jarvis-pty-reap-{}", id.as_str()))
            .spawn(move || supervise(child, stop_rx, reap_session))
        {
            let _ = killer.kill();
            inner.stop_watch();
            return Err(PtyError::Io(err.to_string()));
        }

        self.inner.sessions.lock().expect("sessions").insert(
            id.0.clone(),
            OwnedSession {
                _stop: stop_tx,
                inner,
            },
        );
        Ok(id)
    }

    pub fn resize(&self, id: &SessionId, size: Size) -> Result<(), PtyError> {
        if size.cols == 0 || size.rows == 0 {
            return Err(PtyError::Spawn("cols and rows must be non-zero".into()));
        }
        self.session(id)?.resize(size)
    }

    pub fn write(&self, id: &SessionId, data: &[u8]) -> Result<(), PtyError> {
        self.session(id)?.write_all(data)
    }

    /// Live output for `id`. Bytes written before this call stay in scrollback
    /// and are delivered on WebSocket attach, not on this stream.
    pub fn output_stream(&self, id: &SessionId) -> Result<OutputStream, PtyError> {
        let session = self.session(id)?;
        let attached = session.attach(false);
        Ok(OutputStream {
            session,
            sub_id: attached.sub_id,
            rx: attached.rx,
        })
    }

    /// `true` until the reader has seen EOF from the PTY.
    pub fn is_running(&self, id: &SessionId) -> Result<bool, PtyError> {
        Ok(self.session(id)?.is_running())
    }

    /// `true` after a prompt line has been quiet for 500 ms, until new output.
    pub fn needs_input(&self, id: &SessionId) -> Result<bool, PtyError> {
        Ok(self.session(id)?.needs_input())
    }

    /// How long the matching line stayed quiet before [`Self::needs_input`] became true.
    ///
    /// `Ok(None)` before the flag is raised and after later output clears it.
    pub fn needs_input_quiet(&self, id: &SessionId) -> Result<Option<Duration>, PtyError> {
        Ok(self.session(id)?.needs_input_quiet())
    }

    /// Take the board-event channel for `id`.
    ///
    /// Agent-owned sessions push [`EventKind::AgentNeedsInput`] and
    /// [`EventKind::AgentResumed`]. Human-owned sessions push nothing.
    /// A second call fails; the first caller owns the receiver.
    /// Every session the daemon still owns, oldest id first.
    pub fn list(&self) -> Vec<ProcessSnapshot> {
        let mut listed = {
            let sessions = self.inner.sessions.lock().expect("sessions");
            sessions
                .iter()
                .map(|(id, owned)| owned.inner.snapshot(id))
                .collect::<Vec<_>>()
        };
        if let Some(store) = &self.inner.store {
            if let Ok(archived) = store.list_archived(persist::now_ms()) {
                for row in archived {
                    if listed.iter().any(|live| live.id == row.id) {
                        continue;
                    }
                    listed.push(archived_snapshot(row));
                }
            }
        }
        listed.sort_by(|left, right| cmp_id(&left.id, &right.id));
        listed
    }

    /// Process fields for one session. This reads the PTY child and the
    /// spawn request; it does not sample CPU, memory, or sockets.
    pub fn inspect(&self, id: &SessionId) -> Result<ProcessSnapshot, PtyError> {
        if let Ok(session) = self.session(id) {
            return Ok(session.snapshot(id.as_str()));
        }
        self.archived_session(id)
    }

    /// Terminate a running PTY session and remove it from active live sessions.
    pub fn kill(&self, id: &SessionId) -> Result<(), PtyError> {
        let removed = self
            .inner
            .sessions
            .lock()
            .expect("sessions")
            .remove(id.as_str())
            .ok_or_else(|| PtyError::NotFound(id.clone()))?;
        removed.inner.stop_watch();
        // Dropping `removed` closes `_stop`, signaling `supervise()` to kill & reap the child.
        drop(removed);
        Ok(())
    }

    /// Return the most recent `limit` ANSI-stripped plain-text lines from a live PTY's scrollback.
    pub fn recent_lines(&self, id: &SessionId, limit: usize) -> Result<Vec<String>, PtyError> {
        let session = self.session(id)?;
        let snapshot = session.live.lock().expect("live").scrollback.snapshot();
        let raw = String::from_utf8_lossy(&snapshot);
        let cleaned = strip_ansi_sequences(&raw);
        let mut lines: Vec<String> = cleaned
            .split('\n')
            .map(|line| line.trim_end_matches('\r').to_owned())
            .collect();
        if limit > 0 && lines.len() > limit {
            lines = lines.split_off(lines.len() - limit);
        }
        Ok(lines)
    }

    /// Case-insensitive search of the in-memory window for `query`.
    ///
    /// Lines the window has dropped are absent here. They stay on
    /// [`Self::search_archive`] for seven days when the manager was opened
    /// with a scrollback file.
    pub fn search_scrollback(&self, id: &SessionId, query: &str) -> Result<ScrollSearch, PtyError> {
        let session = self.session(id)?;
        Ok(session.search(query))
    }

    /// Case-insensitive search of the seven-day scrollback file.
    pub fn search_archive(&self, id: &SessionId, query: &str) -> Result<ArchiveSearch, PtyError> {
        let Some(store) = &self.inner.store else {
            return Err(PtyError::NotPersisted);
        };
        let now = persist::now_ms();
        let (hits, truncated) = match store.search(id.as_str(), query, now, SEARCH_HITS) {
            Ok(found) => found,
            Err(PersistError::MissingSession(_)) => {
                return Err(PtyError::NotArchived(id.clone()));
            }
            Err(err) => return Err(persist_io(err)),
        };
        Ok(ArchiveSearch {
            hits: hits
                .into_iter()
                .map(|hit| ArchiveHit {
                    line: hit.line,
                    text: hit.text,
                    ts_ms: hit.ts_ms,
                })
                .collect(),
            truncated,
            retention_days: persist::retention_days(),
            error: store.last_error(),
        })
    }

    fn archived_session(&self, id: &SessionId) -> Result<ProcessSnapshot, PtyError> {
        let Some(store) = &self.inner.store else {
            return Err(PtyError::NotFound(id.clone()));
        };
        match store.session(id.as_str(), persist::now_ms()) {
            Ok(Some(row)) => Ok(archived_snapshot(row)),
            Ok(None) => Err(PtyError::NotFound(id.clone())),
            Err(err) => Err(persist_io(err)),
        }
    }

    pub fn events(&self, id: &SessionId) -> Result<SessionEvents, PtyError> {
        let session = self.session(id)?;
        let rx = session
            .event_rx
            .lock()
            .expect("events")
            .take()
            .ok_or_else(|| PtyError::Io("event channel already taken".into()))?;
        Ok(SessionEvents { rx })
    }

    pub(crate) fn attach(&self, id: &str) -> Result<Attached, PtyError> {
        let session = self.session(&SessionId::new(id))?;
        Ok(session.attach(true))
    }

    fn session(&self, id: &SessionId) -> Result<Arc<SessionInner>, PtyError> {
        self.inner
            .sessions
            .lock()
            .expect("sessions")
            .get(id.as_str())
            .map(|owned| Arc::clone(&owned.inner))
            .ok_or_else(|| PtyError::NotFound(id.clone()))
    }
}

impl SessionInner {
    pub(crate) fn resize(&self, size: Size) -> Result<(), PtyError> {
        self.master
            .lock()
            .expect("master")
            .resize(PtySize {
                rows: size.rows,
                cols: size.cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(spawn_err)?;
        *self.size.lock().expect("size") = size;
        Ok(())
    }

    pub(crate) fn write_all(&self, data: &[u8]) -> Result<(), PtyError> {
        let mut writer = self.writer.lock().expect("writer");
        writer.write_all(data).map_err(io_err)?;
        writer.flush().map_err(io_err)?;
        Ok(())
    }

    fn is_running(&self) -> bool {
        self.live.lock().expect("live").running
    }

    fn needs_input(&self) -> bool {
        self.detector.lock().expect("detector").needs_input()
    }

    fn needs_input_quiet(&self) -> Option<Duration> {
        self.detector.lock().expect("detector").quiet_elapsed()
    }

    fn snapshot(&self, id: &str) -> ProcessSnapshot {
        let size = *self.size.lock().expect("size");
        let exit_code = *self.exit_code.lock().expect("exit");
        ProcessSnapshot {
            id: id.to_owned(),
            project_id: self.label.project_id.clone(),
            card_id: self.label.card_id.clone(),
            agent_id: self.label.agent_id.clone(),
            owner: self.owner,
            program: self.program.clone(),
            args: self.args.clone(),
            cwd: self.cwd.clone(),
            pid: self.pid,
            running: self.is_running(),
            needs_input: self.needs_input(),
            cols: size.cols,
            rows: size.rows,
            exit_code,
            archived: false,
        }
    }

    fn search(&self, query: &str) -> ScrollSearch {
        let live = self.live.lock().expect("live");
        let (pairs, truncated) = live.scrollback.search(query, SEARCH_HITS);
        ScrollSearch {
            hits: pairs
                .into_iter()
                .map(|(line, text)| ScrollHit { line, text })
                .collect(),
            truncated,
        }
    }

    fn set_exit(&self, code: u32) {
        *self.exit_code.lock().expect("exit") = Some(code);
        self.persist_finish(Some(code));
    }

    fn note_output(&self, chunk: &[u8]) {
        if chunk.is_empty() {
            return;
        }
        let wake = {
            let mut detector = self.detector.lock().expect("detector");
            if let Some(step) = detector.push(chunk, Instant::now()) {
                self.emit(step);
            }
            detector.has_deadline()
        };
        if wake {
            self.detector_cv.notify_one();
        }
    }

    fn emit(&self, step: Step) {
        let Some(event) = agent_event(self.owner, step) else {
            return;
        };
        let _ = self.event_tx.send(event);
    }

    fn stop_watch(&self) {
        let _guard = self.detector.lock().expect("detector");
        self.watch_stop.store(true, Ordering::Release);
        self.detector_cv.notify_all();
    }

    fn attach(self: &Arc<Self>, with_replay: bool) -> Attached {
        let mut live = self.live.lock().expect("live");
        let replay = if with_replay {
            live.scrollback.snapshot()
        } else {
            Bytes::new()
        };
        let (tx, rx) = mpsc::channel(SUBSCRIBER_CHUNKS);
        let sub_id = if live.running {
            let id = self.next_sub.fetch_add(1, Ordering::Relaxed);
            live.subs.push(Sub { id, tx });
            Some(id)
        } else {
            drop(tx);
            None
        };
        drop(live);
        Attached {
            replay,
            rx,
            sub_id,
            session: Arc::clone(self),
        }
    }

    pub(crate) fn unsubscribe(&self, id: u64) {
        self.live
            .lock()
            .expect("live")
            .subs
            .retain(|sub| sub.id != id);
    }

    fn publish(&self, chunk: Bytes) {
        self.note_output(&chunk);
        let (lines, senders) = {
            let mut live = self.live.lock().expect("live");
            let lines = live.scrollback.push(Bytes::clone(&chunk));
            let senders = live
                .subs
                .iter()
                .map(|sub| sub.tx.clone())
                .collect::<Vec<_>>();
            (lines, senders)
        };
        self.persist_lines(&lines);
        let Some((last, rest)) = senders.split_last() else {
            return;
        };
        let mut failed = false;
        for tx in rest {
            if tx.blocking_send(Bytes::clone(&chunk)).is_err() {
                failed = true;
            }
        }
        if last.blocking_send(chunk).is_err() {
            failed = true;
        }
        if failed {
            self.drop_closed();
        }
    }

    fn drop_closed(&self) {
        self.live
            .lock()
            .expect("live")
            .subs
            .retain(|sub| !sub.tx.is_closed());
    }

    fn mark_eof(&self) {
        let partial = {
            let mut live = self.live.lock().expect("live");
            live.running = false;
            live.subs.clear();
            live.scrollback.partial_line()
        };
        if let Some(line) = partial {
            self.persist_lines(std::slice::from_ref(&line));
        }
        self.persist_finish(None);
        self.stop_watch();
    }

    fn persist_lines(&self, lines: &[String]) {
        let Some(store) = &self.store else {
            return;
        };
        if lines.is_empty() {
            return;
        }
        let _ = store.append(&self.id, lines, persist::now_ms());
    }

    fn persist_finish(&self, exit_code: Option<u32>) {
        let Some(store) = &self.store else {
            return;
        };
        let _ = store.finish(&self.id, exit_code, persist::now_ms());
    }
}

fn agent_event(owner: SessionOwner, step: Step) -> Option<EventKind> {
    if owner != SessionOwner::Agent {
        return None;
    }
    Some(match step {
        Step::NeedsInput { reason } => EventKind::AgentNeedsInput { reason },
        Step::Resumed => EventKind::AgentResumed,
    })
}

fn watch_loop(session: Arc<SessionInner>) {
    loop {
        let mut detector = session.detector.lock().expect("detector");
        if session.watch_stop.load(Ordering::Acquire) {
            break;
        }
        let now = Instant::now();
        if let Some(step) = detector.poll(now) {
            session.emit(step);
        }
        if session.watch_stop.load(Ordering::Acquire) {
            break;
        }
        let wait = detector.time_until_due(now);
        let (_guard, _) = session
            .detector_cv
            .wait_timeout(detector, wait)
            .expect("detector");
    }
}

fn read_loop(mut reader: Box<dyn Read + Send>, session: Arc<SessionInner>) {
    let mut buf = vec![0u8; READ_SIZE];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => session.publish(Bytes::copy_from_slice(&buf[..n])),
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    session.mark_eof();
}

fn supervise(
    mut child: Box<dyn Child + Send + Sync>,
    stop: std_mpsc::Receiver<()>,
    session: Arc<SessionInner>,
) {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                session.set_exit(status.exit_code());
                return;
            }
            Ok(None) => {}
            Err(_) => return,
        }
        match stop.recv_timeout(Duration::from_millis(50)) {
            Ok(()) | Err(std_mpsc::RecvTimeoutError::Disconnected) => {
                let _ = child.kill();
                if let Ok(status) = child.wait() {
                    session.set_exit(status.exit_code());
                }
                return;
            }
            Err(std_mpsc::RecvTimeoutError::Timeout) => continue,
        }
    }
}

fn cmp_id(left: &str, right: &str) -> std::cmp::Ordering {
    match (left.parse::<u64>(), right.parse::<u64>()) {
        (Ok(a), Ok(b)) => a.cmp(&b),
        _ => left.cmp(right),
    }
}

fn archived_snapshot(row: StoredSession) -> ProcessSnapshot {
    let owner = if row.owner == SessionOwner::Human.as_str() {
        SessionOwner::Human
    } else {
        SessionOwner::Agent
    };
    ProcessSnapshot {
        id: row.id,
        project_id: row.project_id,
        card_id: row.card_id,
        agent_id: row.agent_id,
        owner,
        program: row.program,
        args: row.args,
        cwd: row.cwd,
        pid: None,
        running: false,
        needs_input: false,
        cols: row.cols,
        rows: row.rows,
        exit_code: row.exit_code,
        archived: true,
    }
}

fn persist_io(err: PersistError) -> PtyError {
    match err {
        PersistError::MissingSession(id) => PtyError::NotArchived(SessionId::new(id)),
        PersistError::Other(message) => PtyError::Io(message),
    }
}

fn spawn_err(err: impl ToString) -> PtyError {
    PtyError::Spawn(err.to_string())
}

fn io_err(err: impl ToString) -> PtyError {
    PtyError::Io(err.to_string())
}

fn strip_ansi_sequences(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    while let Some(c) = chars.next() {
                        if c == '\x07' {
                            break;
                        }
                        if c == '\x1b' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                Some(_) => {
                    chars.next();
                }
                None => {}
            }
        } else if ch == '\r' || ch == '\n' || ch == '\t' || !ch.is_control() {
            out.push(ch);
        }
    }
    out
}
