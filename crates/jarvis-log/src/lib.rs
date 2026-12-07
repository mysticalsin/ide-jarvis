//! Operational logs for the daemon: one JSON object per line.
//!
//! This is not the event log. Adapters still do not write events. A line is
//! redacted before it is handed to the sink, so a token that arrived inside an
//! error string is not what gets written.
//!
//! Each line has `ts_ms`, `level`, `target`, `message`, and `fields`.

#![forbid(unsafe_code)]

mod redact;

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::{Map, Value};

pub use redact::{redact_text, redact_value, REDACTED};

/// Severity stored in the `level` field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Error,
    Warn,
    Info,
    Debug,
}

impl Level {
    /// Lowercase level name written into the JSON line.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
        }
    }
}

#[derive(Serialize)]
struct Line<'a> {
    ts_ms: i64,
    level: &'a str,
    target: &'a str,
    message: String,
    fields: Map<String, Value>,
}

/// Build one JSON object. The returned string contains no raw newline.
/// Secret text and secret-named fields are already replaced.
#[must_use]
pub fn render_line(
    level: Level,
    ts_ms: i64,
    target: &str,
    message: &str,
    fields: &BTreeMap<String, Value>,
) -> String {
    let mut redacted_fields = Map::new();
    for (key, value) in fields {
        redacted_fields.insert(key.clone(), redact_value(Some(key), value));
    }
    let line = Line {
        ts_ms,
        level: level.as_str(),
        target,
        message: redact_text(message),
        fields: redacted_fields,
    };
    serde_json::to_string(&line).unwrap_or_else(|_| {
        format!(
            r#"{{"ts_ms":{ts_ms},"level":"{}","target":"jarvis.log","message":"log line failed to encode","fields":{{}}}}"#,
            level.as_str()
        )
    })
}

/// Writes redacted JSON lines into `W`.
pub struct Logger<W> {
    sink: Mutex<W>,
    now_ms: fn() -> i64,
}

impl<W: Write> Logger<W> {
    #[must_use]
    pub fn new(sink: W, now_ms: fn() -> i64) -> Self {
        Self {
            sink: Mutex::new(sink),
            now_ms,
        }
    }

    /// Redact, then write one line and a newline.
    pub fn log(
        &self,
        level: Level,
        target: &str,
        message: &str,
        fields: &BTreeMap<String, Value>,
    ) -> io::Result<()> {
        let rendered = render_line(level, (self.now_ms)(), target, message, fields);
        let mut sink = self.sink.lock().unwrap_or_else(|err| err.into_inner());
        sink.write_all(rendered.as_bytes())?;
        sink.write_all(b"\n")?;
        sink.flush()
    }

    /// Borrow the sink after writes. Tests use this to read what was stored.
    pub fn with_sink<R>(&self, f: impl FnOnce(&W) -> R) -> R {
        let sink = self.sink.lock().unwrap_or_else(|err| err.into_inner());
        f(&sink)
    }
}

/// Error line on stderr. The line is redacted before `eprintln`.
pub fn error(target: &str, message: &str) {
    write_stderr(Level::Error, target, message);
}

/// Warning line on stderr. The line is redacted before `eprintln`.
pub fn warn(target: &str, message: &str) {
    write_stderr(Level::Warn, target, message);
}

/// Info line on stderr. The line is redacted before `eprintln`.
pub fn info(target: &str, message: &str) {
    write_stderr(Level::Info, target, message);
}

fn write_stderr(level: Level, target: &str, message: &str) {
    let line = render_line(level, wall_now_ms(), target, message, &BTreeMap::new());
    eprintln!("{line}");
}

fn wall_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
