//! Durable PTY scrollback.
//!
//! The Control Room search reads the in-memory window. This file keeps every
//! completed line for [`crate::SCROLLBACK_RETENTION_SECS`] (seven days),
//! including lines that window has already dropped. Reopening the same file
//! restores them after the daemon restarts. The table is append-only aside
//! from the retention delete.

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension};

use crate::SCROLLBACK_RETENTION_SECS;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS sessions (
    id TEXT PRIMARY KEY NOT NULL,
    project_id TEXT NOT NULL,
    card_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    owner TEXT NOT NULL,
    program TEXT NOT NULL,
    args_json TEXT NOT NULL,
    cwd TEXT NOT NULL,
    cols INTEGER NOT NULL,
    rows INTEGER NOT NULL,
    started_ms INTEGER NOT NULL,
    next_line INTEGER NOT NULL,
    exit_code INTEGER,
    ended_ms INTEGER
);
CREATE TABLE IF NOT EXISTS lines (
    session_id TEXT NOT NULL,
    line_no INTEGER NOT NULL,
    ts_ms INTEGER NOT NULL,
    text TEXT NOT NULL,
    PRIMARY KEY (session_id, line_no)
);
CREATE INDEX IF NOT EXISTS lines_session_ts ON lines (session_id, ts_ms);
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY NOT NULL,
    value INTEGER NOT NULL
);
INSERT OR IGNORE INTO meta (key, value) VALUES ('next_id', 0);
";

const SEARCH_EXTRA: usize = 1;

#[derive(Debug)]
pub(crate) enum PersistError {
    MissingSession(String),
    Other(String),
}

impl std::fmt::Display for PersistError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PersistError::MissingSession(id) => write!(f, "no archived scrollback {id}"),
            PersistError::Other(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for PersistError {}

impl PersistError {
    fn sqlite(err: rusqlite::Error) -> Self {
        Self::Other(format!("sqlite: {err}"))
    }

    fn message(text: impl Into<String>) -> Self {
        Self::Other(text.into())
    }

    fn missing(session_id: &str) -> Self {
        Self::MissingSession(session_id.to_owned())
    }
}

struct Db {
    conn: Connection,
    last_error: Option<String>,
}

pub(crate) struct ScrollStore {
    db: Mutex<Db>,
}

#[derive(Debug, Clone)]
pub(crate) struct SessionRecord {
    pub id: String,
    pub project_id: String,
    pub card_id: String,
    pub agent_id: String,
    pub owner: String,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub cols: u16,
    pub rows: u16,
    pub started_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoredHit {
    pub line: usize,
    pub text: String,
    pub ts_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoredSession {
    pub id: String,
    pub project_id: String,
    pub card_id: String,
    pub agent_id: String,
    pub owner: String,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub cols: u16,
    pub rows: u16,
    pub exit_code: Option<u32>,
}

impl ScrollStore {
    pub(crate) fn open(path: impl AsRef<Path>) -> Result<Self, PersistError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|err| {
                    PersistError::message(format!("cannot create {}: {err}", parent.display()))
                })?;
            }
        }
        let conn = Connection::open(path).map_err(|err| {
            PersistError::message(format!("cannot open {}: {err}", path.display()))
        })?;
        apply_pragmas(&conn)?;
        conn.execute_batch(SCHEMA).map_err(PersistError::sqlite)?;
        Ok(Self {
            db: Mutex::new(Db {
                conn,
                last_error: None,
            }),
        })
    }

    /// Next session id. The counter lives in the file, so a restarted daemon
    /// does not reuse an archived id.
    pub(crate) fn alloc_id(&self) -> Result<u64, PersistError> {
        let db = self.db.lock().expect("scrollback");
        let tx = db
            .conn
            .unchecked_transaction()
            .map_err(PersistError::sqlite)?;
        tx.execute(
            "UPDATE meta SET value = value + 1 WHERE key = 'next_id'",
            [],
        )
        .map_err(PersistError::sqlite)?;
        let id: i64 = tx
            .query_row("SELECT value FROM meta WHERE key = 'next_id'", [], |row| {
                row.get(0)
            })
            .map_err(PersistError::sqlite)?;
        tx.commit().map_err(PersistError::sqlite)?;
        u64::try_from(id)
            .map_err(|_| PersistError::message(format!("session id {id} is out of range")))
    }

    pub(crate) fn begin_session(&self, record: &SessionRecord) -> Result<(), PersistError> {
        let args = serde_json::to_string(&record.args)
            .map_err(|err| PersistError::message(format!("session args: {err}")))?;
        let db = self.db.lock().expect("scrollback");
        db.conn
            .execute(
                "INSERT INTO sessions (
                    id, project_id, card_id, agent_id, owner, program, args_json,
                    cwd, cols, rows, started_ms, next_line
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 1)",
                params![
                    record.id,
                    record.project_id,
                    record.card_id,
                    record.agent_id,
                    record.owner,
                    record.program,
                    args,
                    record.cwd,
                    i64::from(record.cols),
                    i64::from(record.rows),
                    record.started_ms,
                ],
            )
            .map_err(PersistError::sqlite)?;
        Ok(())
    }

    pub(crate) fn append(
        &self,
        session_id: &str,
        texts: &[String],
        ts_ms: i64,
    ) -> Result<(), PersistError> {
        if texts.is_empty() {
            return Ok(());
        }
        let mut db = self.db.lock().expect("scrollback");
        let result = append_lines(&db.conn, session_id, texts, ts_ms);
        db.last_error = result.as_ref().err().map(ToString::to_string);
        result
    }

    pub(crate) fn finish(
        &self,
        session_id: &str,
        exit_code: Option<u32>,
        ts_ms: i64,
    ) -> Result<(), PersistError> {
        let code = exit_code.map(i64::from);
        let db = self.db.lock().expect("scrollback");
        db.conn
            .execute(
                "UPDATE sessions
                 SET ended_ms = COALESCE(ended_ms, ?1),
                     exit_code = COALESCE(?2, exit_code)
                 WHERE id = ?3",
                params![ts_ms, code, session_id],
            )
            .map_err(PersistError::sqlite)?;
        Ok(())
    }

    pub(crate) fn search(
        &self,
        session_id: &str,
        query: &str,
        now_ms: i64,
        limit: usize,
    ) -> Result<(Vec<StoredHit>, bool), PersistError> {
        let db = self.db.lock().expect("scrollback");
        purge(&db.conn, now_ms)?;
        let needle = query.trim();
        if needle.is_empty() || limit == 0 {
            return Ok((Vec::new(), false));
        }
        if !session_exists(&db.conn, session_id)? {
            return Err(PersistError::missing(session_id));
        }
        let pattern = like_pattern(needle);
        let fetch = i64::try_from(limit.saturating_add(SEARCH_EXTRA)).unwrap_or(i64::MAX);
        let mut stmt = db
            .conn
            .prepare(
                "SELECT line_no, text, ts_ms FROM lines
                 WHERE session_id = ?1 AND ts_ms >= ?2 AND text LIKE ?3 ESCAPE '\\'
                 ORDER BY line_no ASC
                 LIMIT ?4",
            )
            .map_err(PersistError::sqlite)?;
        let rows = stmt
            .query_map(params![session_id, cutoff(now_ms), pattern, fetch], |row| {
                Ok(StoredHit {
                    line: usize::try_from(row.get::<_, i64>(0)?).unwrap_or(0),
                    text: row.get(1)?,
                    ts_ms: row.get(2)?,
                })
            })
            .map_err(PersistError::sqlite)?;
        let mut hits = Vec::new();
        for row in rows {
            hits.push(row.map_err(PersistError::sqlite)?);
        }
        let truncated = hits.len() > limit;
        hits.truncate(limit);
        Ok((hits, truncated))
    }

    pub(crate) fn last_error(&self) -> Option<String> {
        self.db.lock().expect("scrollback").last_error.clone()
    }

    pub(crate) fn session(
        &self,
        session_id: &str,
        now_ms: i64,
    ) -> Result<Option<StoredSession>, PersistError> {
        let db = self.db.lock().expect("scrollback");
        purge(&db.conn, now_ms)?;
        load_session(&db.conn, session_id, cutoff(now_ms))
    }

    pub(crate) fn list_archived(&self, now_ms: i64) -> Result<Vec<StoredSession>, PersistError> {
        let db = self.db.lock().expect("scrollback");
        purge(&db.conn, now_ms)?;
        let cutoff_ms = cutoff(now_ms);
        let mut stmt = db
            .conn
            .prepare(
                "SELECT id, project_id, card_id, agent_id, owner, program, args_json,
                        cwd, cols, rows, exit_code
                 FROM sessions
                 WHERE (ended_ms IS NOT NULL AND ended_ms >= ?1)
                    OR EXISTS (
                        SELECT 1 FROM lines
                        WHERE lines.session_id = sessions.id AND lines.ts_ms >= ?1
                    )
                 ORDER BY started_ms ASC, id ASC",
            )
            .map_err(PersistError::sqlite)?;
        let rows = stmt
            .query_map(params![cutoff_ms], stored_session)
            .map_err(PersistError::sqlite)?;
        let mut listed = Vec::new();
        for row in rows {
            listed.push(row.map_err(PersistError::sqlite)?);
        }
        Ok(listed)
    }
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

pub(crate) fn retention_days() -> u64 {
    SCROLLBACK_RETENTION_SECS / 86_400
}

fn cutoff(now_ms: i64) -> i64 {
    let window = i64::try_from(SCROLLBACK_RETENTION_SECS.saturating_mul(1000)).unwrap_or(i64::MAX);
    now_ms.saturating_sub(window)
}

fn append_lines(
    conn: &Connection,
    session_id: &str,
    texts: &[String],
    ts_ms: i64,
) -> Result<(), PersistError> {
    let tx = conn.unchecked_transaction().map_err(PersistError::sqlite)?;
    let mut next: i64 = tx
        .query_row(
            "SELECT next_line FROM sessions WHERE id = ?1",
            params![session_id],
            |row| row.get(0),
        )
        .map_err(|err| PersistError::message(format!("session {session_id}: {err}")))?;
    for text in texts {
        tx.execute(
            "INSERT INTO lines (session_id, line_no, ts_ms, text) VALUES (?1, ?2, ?3, ?4)",
            params![session_id, next, ts_ms, text],
        )
        .map_err(PersistError::sqlite)?;
        next += 1;
    }
    tx.execute(
        "UPDATE sessions SET next_line = ?1 WHERE id = ?2",
        params![next, session_id],
    )
    .map_err(PersistError::sqlite)?;
    tx.commit().map_err(PersistError::sqlite)?;
    Ok(())
}

fn session_exists(conn: &Connection, session_id: &str) -> Result<bool, PersistError> {
    let found: Option<String> = conn
        .query_row(
            "SELECT id FROM sessions WHERE id = ?1",
            params![session_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(PersistError::sqlite)?;
    Ok(found.is_some())
}

fn load_session(
    conn: &Connection,
    session_id: &str,
    cutoff_ms: i64,
) -> Result<Option<StoredSession>, PersistError> {
    conn.query_row(
        "SELECT id, project_id, card_id, agent_id, owner, program, args_json,
                cwd, cols, rows, exit_code
         FROM sessions
         WHERE id = ?1
           AND (
                (ended_ms IS NOT NULL AND ended_ms >= ?2)
                OR EXISTS (
                    SELECT 1 FROM lines
                    WHERE lines.session_id = sessions.id AND lines.ts_ms >= ?2
                )
           )",
        params![session_id, cutoff_ms],
        stored_session,
    )
    .optional()
    .map_err(PersistError::sqlite)
}

fn stored_session(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredSession> {
    let args_json: String = row.get(6)?;
    let args = serde_json::from_str(&args_json).unwrap_or_default();
    let cols = u16::try_from(row.get::<_, i64>(8)?).unwrap_or(0);
    let rows = u16::try_from(row.get::<_, i64>(9)?).unwrap_or(0);
    let exit_code = row
        .get::<_, Option<i64>>(10)?
        .and_then(|code| u32::try_from(code).ok());
    Ok(StoredSession {
        id: row.get(0)?,
        project_id: row.get(1)?,
        card_id: row.get(2)?,
        agent_id: row.get(3)?,
        owner: row.get(4)?,
        program: row.get(5)?,
        args,
        cwd: row.get(7)?,
        cols,
        rows,
        exit_code,
    })
}

fn like_pattern(query: &str) -> String {
    let mut pattern = String::from("%");
    for ch in query.chars() {
        if matches!(ch, '%' | '_' | '\\') {
            pattern.push('\\');
        }
        pattern.push(ch);
    }
    pattern.push('%');
    pattern
}

fn purge(conn: &Connection, now_ms: i64) -> Result<(), PersistError> {
    let cutoff_ms = cutoff(now_ms);
    let tx = conn.unchecked_transaction().map_err(PersistError::sqlite)?;
    tx.execute("DELETE FROM lines WHERE ts_ms < ?1", params![cutoff_ms])
        .map_err(PersistError::sqlite)?;
    tx.execute(
        "DELETE FROM lines WHERE session_id IN (
            SELECT id FROM sessions WHERE ended_ms IS NOT NULL AND ended_ms < ?1
         )",
        params![cutoff_ms],
    )
    .map_err(PersistError::sqlite)?;
    tx.execute(
        "DELETE FROM sessions WHERE ended_ms IS NOT NULL AND ended_ms < ?1",
        params![cutoff_ms],
    )
    .map_err(PersistError::sqlite)?;
    tx.commit().map_err(PersistError::sqlite)?;
    Ok(())
}

fn apply_pragmas(conn: &Connection) -> Result<(), PersistError> {
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(PersistError::sqlite)?;
    for sql in ["PRAGMA journal_mode = WAL", "PRAGMA synchronous = FULL"] {
        let mut stmt = conn.prepare(sql).map_err(PersistError::sqlite)?;
        let mut rows = stmt.query([]).map_err(PersistError::sqlite)?;
        while rows.next().map_err(PersistError::sqlite)?.is_some() {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(name: &str) -> (std::path::PathBuf, ScrollStore) {
        let dir = std::env::temp_dir().join(format!(
            "jarvis-scroll-{name}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("scrollback.sqlite");
        let store = ScrollStore::open(&path).expect("open");
        (path, store)
    }

    fn record(id: &str, started_ms: i64) -> SessionRecord {
        SessionRecord {
            id: id.to_owned(),
            project_id: "jarvis".to_owned(),
            card_id: "card".to_owned(),
            agent_id: "codex".to_owned(),
            owner: "agent".to_owned(),
            program: "sh".to_owned(),
            args: vec!["-c".to_owned()],
            cwd: "/tmp".to_owned(),
            cols: 80,
            rows: 24,
            started_ms,
        }
    }

    #[test]
    fn fr_6_6_scrollback_older_than_seven_days_is_dropped() {
        let (_path, store) = temp_store("retain");
        let week_ms = i64::try_from(SCROLLBACK_RETENTION_SECS * 1000).expect("retention fits");
        let now = 1_800_000_000_000_i64;
        let record = record("s1", now - week_ms);
        store.begin_session(&record).expect("begin");
        store
            .append("s1", &["stale".to_owned()], now - week_ms - 1)
            .expect("old line");
        store
            .append("s1", &["edge".to_owned()], now - week_ms)
            .expect("edge line");

        let (hits, truncated) = store.search("s1", "stale", now, 10).expect("search old");
        assert!(!truncated);
        assert!(
            hits.is_empty(),
            "line older than 7 days is still searchable: {hits:?}"
        );
        let (kept, _) = store.search("s1", "edge", now, 10).expect("search edge");
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].text, "edge");
        assert_eq!(kept[0].line, 2);
        assert_eq!(retention_days(), 7);
        assert_eq!(SCROLLBACK_RETENTION_SECS, 7 * 24 * 60 * 60);

        store
            .finish("s1", Some(0), now - week_ms - 1)
            .expect("finish in the past");
        let listed = store.list_archived(now).expect("purge on list");
        assert!(
            listed.is_empty(),
            "a session ended more than 7 days ago is still listed: {listed:?}"
        );
    }

    #[test]
    fn a_like_wildcard_in_the_query_is_literal() {
        let (_path, store) = temp_store("like");
        let now = 1_700_000_000_000_i64;
        store.begin_session(&record("s1", now)).expect("begin");
        store
            .append("s1", &["100%_done".to_owned(), "100x".to_owned()], now)
            .expect("append");
        let (hits, _) = store.search("s1", "100%_", now, 10).expect("search");
        assert_eq!(
            hits.iter().map(|hit| hit.text.as_str()).collect::<Vec<_>>(),
            vec!["100%_done"]
        );
    }

    #[test]
    fn reopening_the_file_returns_the_same_line_numbers() {
        let (path, store) = temp_store("reopen");
        let now = now_ms();
        let id = store.alloc_id().expect("id");
        assert_eq!(id, 1);
        let mut record = record("1", now);
        record.id = id.to_string();
        store.begin_session(&record).expect("begin");
        store
            .append("1", &["one".to_owned(), "two".to_owned()], now)
            .expect("append");
        drop(store);

        let restored = ScrollStore::open(&path).expect("reopen");
        assert_eq!(restored.alloc_id().expect("next"), 2);
        let (hits, truncated) = restored.search("1", "two", now_ms(), 10).expect("search");
        assert!(!truncated);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].line, 2);
        assert_eq!(hits[0].text, "two");
    }
}
