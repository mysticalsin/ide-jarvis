//! PTY sessions that live in the daemon.
//!
//! Closing the UI drops the WebSocket, not the session. A later attach
//! replays the last [`SCROLLBACK_LINES`] lines and then streams live output.
//! That window is the only copy kept in the process heap.
//!
//! [`PtyManager::open`] also appends each completed line to a SQLite file.
//! The file keeps those lines for [`SCROLLBACK_RETENTION_SECS`] (seven days),
//! including lines the memory window has dropped and lines whose process is
//! gone. [`PtyManager::new`] keeps the memory window only. The file is not an
//! event-log envelope: terminal bytes are not board events.
//!
//! Agent-owned sessions watch the ending line for a waiting prompt
//! (`(\[y/n\]|\(y/n\)|password:|continue\?|press enter)`, case-insensitive).
//! When that line stays quiet for 500 ms, the session sets the needs-input
//! flag and pushes [`EventKind::AgentNeedsInput`] onto [`PtyManager::events`].
//! Later output clears the flag and pushes [`EventKind::AgentResumed`].
//! Human-owned sessions set and clear the same flag and leave that channel empty.

mod detect;
mod persist;
mod router;
mod scrollback;
mod session;

pub use jarvis_events::EventKind;
pub use router::router;
pub use session::{
    ArchiveHit, ArchiveSearch, OutputStream, ProcessSnapshot, PtyError, PtyManager, ScrollHit,
    ScrollSearch, SessionEvents, SessionId, SessionLabel, SessionOwner, Size, SpawnRequest,
};

/// Complete lines kept per session and replayed on attach.
pub const SCROLLBACK_LINES: usize = 10_000;

/// How long completed lines stay in the scrollback file. Seven days.
pub const SCROLLBACK_RETENTION_SECS: u64 = 7 * 24 * 60 * 60;

/// Scrollback file name under the daemon data directory.
pub const SCROLLBACK_FILE: &str = "scrollback.sqlite";
