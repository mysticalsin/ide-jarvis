//! PTY sessions that live in the daemon.
//!
//! Closing the UI drops the WebSocket, not the session. A later attach
//! replays the last [`SCROLLBACK_LINES`] lines and then streams live output.
//! Output is not retained beyond that window, so a large burst cannot sit
//! in the process heap.
//!
//! Agent-owned sessions watch the ending line for a waiting prompt
//! (`(\[y/n\]|\(y/n\)|password:|continue\?|press enter)`, case-insensitive).
//! When that line stays quiet for 500 ms, the session sets the needs-input
//! flag and pushes [`EventKind::AgentNeedsInput`] onto [`PtyManager::events`].
//! Later output clears the flag and pushes [`EventKind::AgentResumed`].
//! Human-owned sessions set and clear the same flag and leave that channel empty.

mod detect;
mod router;
mod scrollback;
mod session;

pub use jarvis_events::EventKind;
pub use router::router;
pub use session::{
    OutputStream, ProcessSnapshot, PtyError, PtyManager, ScrollHit, ScrollSearch, SessionEvents,
    SessionId, SessionLabel, SessionOwner, Size, SpawnRequest,
};

/// Complete lines kept per session and replayed on attach.
pub const SCROLLBACK_LINES: usize = 10_000;
