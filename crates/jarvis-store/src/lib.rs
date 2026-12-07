//! Append-only SQLite log of Jarvis [`Envelope`]s.
//!
//! Rows live in `events`. Callers insert with [`EventStore::append`] or
//! [`EventStore::append_all`] and read with [`EventStore::read`].
//! [`EventStore::card_ids`] lists every card so a caller can rebuild state by
//! reading each one. `(card_id, seq)` is unique: a second insert of the same
//! pair fails and the stored row stays as it was. A committed transaction is
//! durable across process death.

#![forbid(unsafe_code)]

use std::path::Path;
use std::time::Duration;

use jarvis_events::{Envelope, EventKind};
use rusqlite::{params, Connection, OpenFlags};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS events (
    id TEXT PRIMARY KEY NOT NULL,
    org_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    card_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    ts_ms INTEGER NOT NULL,
    kind TEXT NOT NULL,
    body JSON NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS events_card_id_seq ON events (card_id, seq);
CREATE INDEX IF NOT EXISTS events_org_project ON events (org_id, project_id, ts_ms);
";

const INSERT_EVENT: &str = "
INSERT INTO events (id, org_id, project_id, card_id, seq, ts_ms, kind, body)
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
";

const SELECT_CARD: &str = "
SELECT body FROM events WHERE card_id = ?1 ORDER BY seq ASC
";

const SELECT_CARD_IDS: &str = "
SELECT DISTINCT card_id FROM events ORDER BY card_id ASC
";

const SELECT_ORG_PROJECT: &str = "
SELECT body FROM events
WHERE org_id = ?1 AND project_id = ?2
ORDER BY ts_ms ASC, card_id ASC, seq ASC
";

const SELECT_PROJECT_EVENTS: &str = "
SELECT body FROM events WHERE project_id = ?1 ORDER BY card_id ASC, seq ASC
";

const SELECT_ALL: &str = "
SELECT body FROM events ORDER BY project_id ASC, card_id ASC, seq ASC
";

/// Failure while opening the log, inserting an event, or reading it back.
#[derive(Debug)]
pub enum StoreError {
    /// An event with this `(card_id, seq)` is already stored.
    Duplicate { card_id: String, seq: u64 },
    /// `seq` does not fit in the SQLite INTEGER column.
    SeqOutOfRange { seq: u64 },
    /// `EventKind` did not serialize with its `type` tag.
    UntaggedKind,
    /// SQLite reported a failure.
    Sqlite(rusqlite::Error),
    /// An envelope could not be serialized or deserialized.
    Json(serde_json::Error),
    /// The file is not a Jarvis `events` log.
    NotAnEventLog,
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Duplicate { card_id, seq } => {
                write!(f, "duplicate event for card_id {card_id} seq {seq}")
            }
            StoreError::SeqOutOfRange { seq } => {
                write!(f, "event seq {seq} does not fit in an INTEGER column")
            }
            StoreError::UntaggedKind => write!(f, "event kind is missing its type tag"),
            StoreError::Sqlite(err) => write!(f, "sqlite error: {err}"),
            StoreError::Json(err) => write!(f, "event json error: {err}"),
            StoreError::NotAnEventLog => write!(f, "not a jarvis event log"),
        }
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            StoreError::Sqlite(err) => Some(err),
            StoreError::Json(err) => Some(err),
            StoreError::Duplicate { .. }
            | StoreError::SeqOutOfRange { .. }
            | StoreError::UntaggedKind
            | StoreError::NotAnEventLog => None,
        }
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(err: rusqlite::Error) -> Self {
        StoreError::Sqlite(err)
    }
}

impl From<serde_json::Error> for StoreError {
    fn from(err: serde_json::Error) -> Self {
        StoreError::Json(err)
    }
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// Open SQLite file of Jarvis events. The same path reopens the same log.
pub struct EventStore {
    conn: Connection,
}

impl EventStore {
    /// Open `path`, creating the file and the `events` table when missing.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        apply_pragmas(&conn)?;
        conn.execute_batch(SCHEMA)?;
        Ok(EventStore { conn })
    }

    /// Open an existing log for replay. This does not create a file or insert rows.
    ///
    /// A read-only open is used when SQLite allows it. WAL logs fall back to a
    /// connection with `query_only`, which still refuses inserts. A SQLite file
    /// with no `events` table is [`StoreError::NotAnEventLog`] and is not migrated.
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if !path.is_file() {
            return Err(StoreError::NotAnEventLog);
        }
        if let Ok(conn) = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY) {
            let _ = conn.busy_timeout(Duration::from_secs(5));
            match events_table(&conn) {
                Ok(true) => return Ok(EventStore { conn }),
                Ok(false) => return Err(StoreError::NotAnEventLog),
                Err(_) => {}
            }
        }
        let conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        drain(&conn, "PRAGMA query_only = ON")?;
        if !events_table(&conn)? {
            return Err(StoreError::NotAnEventLog);
        }
        Ok(EventStore { conn })
    }

    /// Insert one event and commit it before returning.
    pub fn append(&self, event: &Envelope) -> Result<()> {
        self.append_all(std::slice::from_ref(event))
    }

    /// Insert `events` in one SQLite transaction.
    ///
    /// The transaction is committed before this method returns. If any insert
    /// fails, the transaction is rolled back and none of the batch is stored.
    pub fn append_all(&self, events: &[Envelope]) -> Result<()> {
        if events.is_empty() {
            return Ok(());
        }
        let tx = self.conn.unchecked_transaction()?;
        for event in events {
            insert(&tx, event)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Events for `card_id`, in ascending `seq` order.
    pub fn read(&self, card_id: &str) -> Result<Vec<Envelope>> {
        let mut stmt = self.conn.prepare(SELECT_CARD)?;
        let rows = stmt.query_map(params![card_id], |row| row.get::<_, String>(0))?;
        let mut events = Vec::new();
        for body in rows {
            let body = body?;
            events.push(serde_json::from_str(&body)?);
        }
        Ok(events)
    }

    /// Events for one org and project, in `(ts_ms, card_id, seq)` order.
    ///
    /// Callers that build a projection, including the crash-report bundle,
    /// use this instead of scanning every card. Rows for any other org or
    /// project are not returned.
    pub fn read_project(&self, org_id: &str, project_id: &str) -> Result<Vec<Envelope>> {
        self.bodies(SELECT_ORG_PROJECT, params![org_id, project_id])
    }

    /// Distinct card ids, in ascending order.
    ///
    /// A process that restarts can call [`EventStore::read`] once per id and
    /// replay those events in `seq` order.
    pub fn card_ids(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(SELECT_CARD_IDS)?;
        let rows = stmt.query_map(params![], |row| row.get::<_, String>(0))?;
        let mut ids = Vec::new();
        for id in rows {
            ids.push(id?);
        }
        Ok(ids)
    }

    /// Events for one project across orgs, in card id then `seq` order.
    pub fn read_project_events(&self, project_id: &str) -> Result<Vec<Envelope>> {
        self.bodies(SELECT_PROJECT_EVENTS, params![project_id])
    }

    /// Every stored event, in project id, card id, then `seq` order.
    pub fn read_all(&self) -> Result<Vec<Envelope>> {
        self.bodies(SELECT_ALL, params![])
    }

    fn bodies(&self, sql: &str, args: impl rusqlite::Params) -> Result<Vec<Envelope>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(args, |row| row.get::<_, String>(0))?;
        let mut events = Vec::new();
        for body in rows {
            events.push(serde_json::from_str(&body?)?);
        }
        Ok(events)
    }
}

fn events_table(conn: &Connection) -> Result<bool> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'events'",
        [],
        |row| row.get(0),
    )?;
    Ok(count == 1)
}

fn apply_pragmas(conn: &Connection) -> Result<()> {
    // FULL makes COMMIT durable before it returns, including across SIGKILL.
    for sql in ["PRAGMA journal_mode = WAL", "PRAGMA synchronous = FULL"] {
        drain(conn, sql)?;
    }
    Ok(())
}

fn drain(conn: &Connection, sql: &str) -> Result<()> {
    let mut stmt = conn.prepare(sql)?;
    let mut rows = stmt.query(params![])?;
    while rows.next()?.is_some() {}
    Ok(())
}

fn insert(conn: &Connection, event: &Envelope) -> Result<()> {
    let seq = i64::try_from(event.seq).map_err(|_| StoreError::SeqOutOfRange { seq: event.seq })?;
    let kind = kind_name(&event.kind)?;
    let body = serde_json::to_string(event)?;
    conn.execute(
        INSERT_EVENT,
        params![
            event.id.as_str(),
            event.corr.org_id.as_str(),
            event.corr.project_id.as_str(),
            event.corr.card_id.as_str(),
            seq,
            event.ts_ms,
            kind.as_str(),
            body.as_str(),
        ],
    )
    .map_err(|err| map_insert_err(err, event))?;
    Ok(())
}

fn kind_name(kind: &EventKind) -> Result<String> {
    let value = serde_json::to_value(kind)?;
    match value.get("type").and_then(serde_json::Value::as_str) {
        Some(name) => Ok(name.to_owned()),
        None => Err(StoreError::UntaggedKind),
    }
}

fn map_insert_err(err: rusqlite::Error, event: &Envelope) -> StoreError {
    if is_card_seq_duplicate(&err) {
        StoreError::Duplicate {
            card_id: event.corr.card_id.clone(),
            seq: event.seq,
        }
    } else {
        StoreError::Sqlite(err)
    }
}

fn is_card_seq_duplicate(err: &rusqlite::Error) -> bool {
    if err.sqlite_extended_error_code() != Some(rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE) {
        return false;
    }
    match err {
        rusqlite::Error::SqliteFailure(_, Some(message)) => {
            message.contains("card_id") && message.contains("seq")
        }
        rusqlite::Error::SqliteFailure(_, None) => true,
        _ => false,
    }
}
