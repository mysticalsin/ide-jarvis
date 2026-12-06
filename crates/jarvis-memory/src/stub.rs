//! Local SQLite engine for the memory contracts.
//!
//! Rows survive a closed connection. Recall ranks by ASCII token overlap with
//! the stored text. It is not an embedding search, and reflect returns that
//! stored text unchanged. Nothing in this file writes an event or dials a service.

use std::path::Path;
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension, Transaction};

use crate::fold::{self, BrainFold, StoredRecall};
use crate::model::{
    bank_id, require_id, require_text, valid_date, valid_id, Bank, BankScope, Caller, EffectWindow,
    LearnedSummary, Lesson, LessonDraft, LessonQuery, LessonScope, LessonStatus, Memory,
    MemoryError, MemoryKind, NewMemory, PersistenceKind, Recall, RecallQuery, Reflection,
    DEFAULT_RECALL_LIMIT,
};
use crate::port::{BrainFoldSource, LearnedMemory, LessonRegister, MemoryAdmin, MemoryBanks};
use crate::rank::{self, overlap};
use crate::Result;

/// File name inside the daemon data directory.
pub const STUB_FILE: &str = "memory.sqlite";

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS banks (
    id TEXT PRIMARY KEY NOT NULL,
    org_id TEXT NOT NULL,
    scope_kind TEXT NOT NULL,
    scope_key TEXT NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS banks_scope ON banks (org_id, scope_kind, scope_key);
CREATE TABLE IF NOT EXISTS registry (
    agent_id TEXT NOT NULL,
    bank_id TEXT NOT NULL,
    PRIMARY KEY (agent_id, bank_id),
    FOREIGN KEY (bank_id) REFERENCES banks(id)
);
CREATE TABLE IF NOT EXISTS memories (
    id TEXT PRIMARY KEY NOT NULL,
    bank_id TEXT NOT NULL,
    content TEXT NOT NULL,
    context TEXT NOT NULL,
    kind TEXT NOT NULL,
    ts_ms INTEGER NOT NULL,
    card_id TEXT,
    event_ids TEXT NOT NULL,
    done TEXT,
    failed TEXT,
    why TEXT,
    FOREIGN KEY (bank_id) REFERENCES banks(id)
);
CREATE TABLE IF NOT EXISTS lessons (
    id TEXT PRIMARY KEY NOT NULL,
    source_run TEXT NOT NULL,
    project TEXT,
    repo TEXT,
    language TEXT,
    path TEXT,
    root_cause TEXT NOT NULL,
    evidence TEXT NOT NULL,
    corrective_action TEXT NOT NULL,
    status TEXT NOT NULL,
    confidence_millis INTEGER NOT NULL,
    version INTEGER NOT NULL,
    date TEXT NOT NULL,
    observations INTEGER NOT NULL,
    failures_in_prompt INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS recalls (
    id TEXT PRIMARY KEY NOT NULL,
    agent_id TEXT NOT NULL,
    bank_id TEXT NOT NULL,
    query TEXT NOT NULL,
    memory_ids TEXT NOT NULL,
    ts_ms INTEGER NOT NULL,
    FOREIGN KEY (bank_id) REFERENCES banks(id)
);
CREATE TABLE IF NOT EXISTS counters (
    name TEXT PRIMARY KEY NOT NULL,
    n INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS effect_window (
    id INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    min_observations INTEGER NOT NULL,
    min_effect_millis INTEGER NOT NULL
);
";

const REFLECT_LIMIT: usize = 5;

pub struct StubStore {
    conn: Connection,
}

impl StubStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_inner(path, None)
    }

    /// Open the file and store `window` as the effect policy for later observes.
    pub fn open_with_window(path: impl AsRef<Path>, window: EffectWindow) -> Result<Self> {
        window.validate()?;
        Self::open_inner(path, Some(window))
    }

    pub fn effect_window(&self) -> Result<EffectWindow> {
        read_window(&self.conn)
    }

    fn open_inner(path: impl AsRef<Path>, window: Option<EffectWindow>) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        apply_pragmas(&conn)?;
        conn.execute_batch(SCHEMA)?;
        match window {
            Some(window) => write_window(&conn, window)?,
            None => {
                if read_window_optional(&conn)?.is_none() {
                    write_window(&conn, EffectWindow::default())?;
                }
            }
        }
        Ok(StubStore { conn })
    }
}

impl MemoryAdmin for StubStore {
    fn open_bank(&self, org_id: &str, scope: &BankScope) -> Result<Bank> {
        require_id(org_id, "org id is empty")?;
        require_id(scope.key(), "scope key is empty")?;
        let bank = Bank {
            id: bank_id(org_id, scope),
            org_id: org_id.to_owned(),
            scope: scope.clone(),
        };
        with_tx(&self.conn, |tx| {
            upsert_bank(tx, &bank)?;
            Ok(bank)
        })
    }

    fn banks(&self, org_id: &str) -> Result<Vec<Bank>> {
        require_id(org_id, "org id is empty")?;
        let mut stmt = self.conn.prepare(
            "SELECT id, org_id, scope_kind, scope_key FROM banks WHERE org_id = ?1 ORDER BY id",
        )?;
        let rows = stmt.query_map(params![org_id], bank_row)?;
        let mut banks = Vec::new();
        for bank in rows {
            banks.push(bank?);
        }
        Ok(banks)
    }

    fn set_read_banks(&self, agent_id: &str, bank_ids: &[&str]) -> Result<()> {
        require_id(agent_id, "agent id is empty")?;
        with_tx(&self.conn, |tx| {
            for bank_id in bank_ids {
                if load_bank(tx, bank_id)?.is_none() {
                    return Err(MemoryError::BankNotFound {
                        bank_id: (*bank_id).to_owned(),
                    });
                }
            }
            tx.execute(
                "DELETE FROM registry WHERE agent_id = ?1",
                params![agent_id],
            )?;
            for bank_id in bank_ids {
                tx.execute(
                    "INSERT OR IGNORE INTO registry (agent_id, bank_id) VALUES (?1, ?2)",
                    params![agent_id, bank_id],
                )?;
            }
            Ok(())
        })
    }

    fn read_banks(&self, agent_id: &str) -> Result<Vec<String>> {
        require_id(agent_id, "agent id is empty")?;
        let mut stmt = self
            .conn
            .prepare("SELECT bank_id FROM registry WHERE agent_id = ?1 ORDER BY bank_id")?;
        let rows = stmt.query_map(params![agent_id], |row| row.get::<_, String>(0))?;
        let mut ids = Vec::new();
        for id in rows {
            ids.push(id?);
        }
        Ok(ids)
    }
}

impl MemoryBanks for StubStore {
    fn retain(&self, caller: &Caller, bank_id: &str, memory: NewMemory) -> Result<Memory> {
        require_text(&memory.content, "content is empty")?;
        validate_event_ids(&memory.event_ids)?;
        if let Some(card_id) = memory.card_id.as_deref() {
            require_id(card_id, "card id is empty")?;
        }
        with_tx(&self.conn, |tx| {
            ensure_read(tx, caller, bank_id)?;
            let n = next_counter(tx, "memory")?;
            let stored = Memory {
                id: format!("mem:{n}"),
                bank_id: bank_id.to_owned(),
                content: memory.content,
                context: memory.context,
                kind: memory.kind,
                ts_ms: memory.ts_ms,
                card_id: memory.card_id,
                event_ids: memory.event_ids,
                done: None,
                failed: None,
                why: None,
            };
            insert_memory(tx, &stored)?;
            Ok(stored)
        })
    }

    fn memory(&self, id: &str) -> Result<Memory> {
        load_memory(&self.conn, id)?.ok_or_else(|| MemoryError::NotFound {
            kind: "memory",
            id: id.to_owned(),
        })
    }

    fn recall(&self, caller: &Caller, bank_id: &str, query: &RecallQuery) -> Result<Recall> {
        let limit = query.limit.unwrap_or(DEFAULT_RECALL_LIMIT);
        with_tx(&self.conn, |tx| {
            ensure_read(tx, caller, bank_id)?;
            let memories = rank_memories(tx, bank_id, &query.text, limit)?;
            let spark_id = match caller {
                Caller::System => None,
                Caller::Agent { agent_id } => {
                    let n = next_counter(tx, "recall")?;
                    let id = format!("recall:{n}");
                    let ids: Vec<&str> = memories.iter().map(|memory| memory.id.as_str()).collect();
                    let encoded = serde_json::to_string(&ids)?;
                    tx.execute(
                        "INSERT INTO recalls (id, agent_id, bank_id, query, memory_ids, ts_ms)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        params![id, agent_id, bank_id, query.text, encoded, query.ts_ms],
                    )?;
                    Some(id)
                }
            };
            Ok(Recall { memories, spark_id })
        })
    }

    fn reflect(&self, caller: &Caller, bank_id: &str, query: &str) -> Result<Reflection> {
        with_tx(&self.conn, |tx| {
            ensure_read(tx, caller, bank_id)?;
            let memories = rank_memories(tx, bank_id, query, REFLECT_LIMIT)?;
            let text = memories
                .iter()
                .map(|memory| memory.content.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            let memory_ids = memories.into_iter().map(|memory| memory.id).collect();
            Ok(Reflection {
                bank_id: bank_id.to_owned(),
                query: query.to_owned(),
                text,
                memory_ids,
                engine: PersistenceKind::LocalStub,
            })
        })
    }
}

impl LessonRegister for StubStore {
    fn put_lesson(&self, draft: LessonDraft) -> Result<Lesson> {
        let lesson = validate_lesson(draft)?;
        with_tx(&self.conn, |tx| {
            insert_lesson(tx, &lesson)?;
            Ok(lesson)
        })
    }

    fn lesson(&self, id: &str) -> Result<Lesson> {
        load_lesson(&self.conn, id)?.ok_or_else(|| MemoryError::NotFound {
            kind: "lesson",
            id: id.to_owned(),
        })
    }

    fn observe_lesson(&self, id: &str, failure_still_happened: bool) -> Result<Lesson> {
        let window = read_window(&self.conn)?;
        with_tx(&self.conn, |tx| {
            let Some(mut lesson) = load_lesson(tx, id)? else {
                return Err(MemoryError::NotFound {
                    kind: "lesson",
                    id: id.to_owned(),
                });
            };
            if !matches!(lesson.status, LessonStatus::Active | LessonStatus::Encoded) {
                return Err(MemoryError::NotMeasurable {
                    id: id.to_owned(),
                    status: lesson.status,
                });
            }
            lesson.observations = lesson.observations.saturating_add(1);
            if failure_still_happened {
                lesson.failures_in_prompt = lesson.failures_in_prompt.saturating_add(1);
            }
            if lesson.fails_window(window) {
                lesson.status = LessonStatus::Retracted;
                lesson.version = lesson.version.saturating_add(1);
            }
            tx.execute(
                "UPDATE lessons
                 SET observations = ?1, failures_in_prompt = ?2, status = ?3, version = ?4
                 WHERE id = ?5",
                params![
                    i64::from(lesson.observations),
                    i64::from(lesson.failures_in_prompt),
                    lesson.status.as_str(),
                    i64::from(lesson.version),
                    lesson.id,
                ],
            )?;
            Ok(lesson)
        })
    }

    fn retrieve_lessons(&self, query: &LessonQuery, limit: Option<usize>) -> Result<Vec<Lesson>> {
        let lessons = load_lessons(&self.conn)?;
        Ok(rank::retrieve(&lessons, query, limit)
            .into_iter()
            .cloned()
            .collect())
    }
}

impl LearnedMemory for StubStore {
    fn retain_learned(&self, summary: LearnedSummary) -> Result<Memory> {
        require_id(&summary.org_id, "org id is empty")?;
        require_id(&summary.project_id, "project id is empty")?;
        require_id(&summary.card_id, "card id is empty")?;
        require_text(&summary.done, "done is empty")?;
        require_text(&summary.failed, "failed is empty")?;
        require_text(&summary.why, "why is empty")?;
        if summary.event_ids.is_empty() {
            return Err(MemoryError::Invalid {
                reason: "learned summary is missing event ids",
            });
        }
        validate_event_ids(&summary.event_ids)?;
        let scope = BankScope::Project {
            project_id: summary.project_id.clone(),
        };
        let bank = Bank {
            id: bank_id(&summary.org_id, &scope),
            org_id: summary.org_id.clone(),
            scope,
        };
        let memory = Memory {
            id: format!(
                "learned:{}:{}:{}",
                summary.org_id, summary.project_id, summary.card_id
            ),
            bank_id: bank.id.clone(),
            content: format!("{}\n{}\n{}", summary.done, summary.failed, summary.why),
            context: format!("card:{}", summary.card_id),
            kind: MemoryKind::Experience,
            ts_ms: summary.ts_ms,
            card_id: Some(summary.card_id),
            event_ids: summary.event_ids,
            done: Some(summary.done),
            failed: Some(summary.failed),
            why: Some(summary.why),
        };
        with_tx(&self.conn, |tx| {
            upsert_bank(tx, &bank)?;
            insert_memory(tx, &memory)?;
            Ok(memory)
        })
    }
}

impl BrainFoldSource for StubStore {
    fn persistence_kind(&self) -> PersistenceKind {
        PersistenceKind::LocalStub
    }

    fn brain_fold(&self, org_id: &str, project_id: &str) -> Result<BrainFold> {
        require_id(org_id, "org id is empty")?;
        require_id(project_id, "project id is empty")?;
        let window = read_window(&self.conn)?;
        with_tx(&self.conn, |tx| {
            let banks = load_banks(tx, org_id)?;
            let mut memories = Vec::new();
            let mut recalls = Vec::new();
            for bank in &banks {
                memories.extend(load_memories(tx, &bank.id)?);
                recalls.extend(load_recalls(tx, &bank.id)?);
            }
            let lessons = load_lessons(tx)?;
            Ok(fold::project(fold::FoldRows {
                org_id,
                project_id,
                window,
                banks: &banks,
                memories: &memories,
                lessons: &lessons,
                recalls: &recalls,
            }))
        })
    }
}

fn validate_lesson(draft: LessonDraft) -> Result<Lesson> {
    require_id(&draft.id, "lesson id is empty")?;
    require_text(&draft.source_run, "source run is empty")?;
    require_text(&draft.root_cause, "root cause is empty")?;
    require_text(&draft.evidence, "evidence is empty")?;
    require_text(&draft.corrective_action, "corrective action is empty")?;
    crate::model::validate_scope(&draft.scope)?;
    if draft.confidence_millis > 1000 {
        return Err(MemoryError::Invalid {
            reason: "confidence is above 1000 millis",
        });
    }
    if draft.version == 0 {
        return Err(MemoryError::Invalid {
            reason: "lesson version starts at 1",
        });
    }
    if !valid_date(&draft.date) {
        return Err(MemoryError::Invalid {
            reason: "lesson date must be YYYY-MM-DD",
        });
    }
    if draft.failures_in_prompt > draft.observations {
        return Err(MemoryError::Invalid {
            reason: "failures exceed observations",
        });
    }
    if !valid_id(&draft.source_run) {
        return Err(MemoryError::Invalid {
            reason: "source run contains whitespace or a colon",
        });
    }
    Ok(Lesson {
        id: draft.id,
        source_run: draft.source_run,
        scope: draft.scope,
        root_cause: draft.root_cause,
        evidence: draft.evidence,
        corrective_action: draft.corrective_action,
        status: draft.status,
        confidence_millis: draft.confidence_millis,
        version: draft.version,
        date: draft.date,
        observations: draft.observations,
        failures_in_prompt: draft.failures_in_prompt,
    })
}

fn validate_event_ids(ids: &[String]) -> Result<()> {
    for id in ids {
        require_text(id, "event id is empty")?;
        if id.chars().any(char::is_whitespace) {
            return Err(MemoryError::Invalid {
                reason: "event id contains whitespace",
            });
        }
    }
    Ok(())
}

fn ensure_read(conn: &Connection, caller: &Caller, bank_id: &str) -> Result<()> {
    if load_bank(conn, bank_id)?.is_none() {
        return Err(MemoryError::BankNotFound {
            bank_id: bank_id.to_owned(),
        });
    }
    match caller {
        Caller::System => Ok(()),
        Caller::Agent { agent_id } => {
            require_id(agent_id, "agent id is empty")?;
            let allowed: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM registry WHERE agent_id = ?1 AND bank_id = ?2",
                    params![agent_id, bank_id],
                    |row| row.get(0),
                )
                .optional()?;
            if allowed.is_some() {
                Ok(())
            } else {
                Err(MemoryError::ReadDenied {
                    agent_id: agent_id.clone(),
                    bank_id: bank_id.to_owned(),
                })
            }
        }
    }
}

fn upsert_bank(conn: &Connection, bank: &Bank) -> Result<()> {
    conn.execute(
        "INSERT INTO banks (id, org_id, scope_kind, scope_key) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(id) DO NOTHING",
        params![bank.id, bank.org_id, bank.scope.kind(), bank.scope.key()],
    )?;
    Ok(())
}

fn insert_memory(conn: &Connection, memory: &Memory) -> Result<()> {
    let events = serde_json::to_string(&memory.event_ids)?;
    conn.execute(
        "INSERT INTO memories
         (id, bank_id, content, context, kind, ts_ms, card_id, event_ids, done, failed, why)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            memory.id,
            memory.bank_id,
            memory.content,
            memory.context,
            memory.kind.as_str(),
            memory.ts_ms,
            memory.card_id,
            events,
            memory.done,
            memory.failed,
            memory.why,
        ],
    )
    .map_err(|err| map_duplicate(err, "memory", &memory.id))?;
    Ok(())
}

fn insert_lesson(conn: &Connection, lesson: &Lesson) -> Result<()> {
    conn.execute(
        "INSERT INTO lessons (
            id, source_run, project, repo, language, path, root_cause, evidence,
            corrective_action, status, confidence_millis, version, date, observations,
            failures_in_prompt
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            lesson.id,
            lesson.source_run,
            lesson.scope.project,
            lesson.scope.repo,
            lesson.scope.language,
            lesson.scope.path,
            lesson.root_cause,
            lesson.evidence,
            lesson.corrective_action,
            lesson.status.as_str(),
            i64::from(lesson.confidence_millis),
            i64::from(lesson.version),
            lesson.date,
            i64::from(lesson.observations),
            i64::from(lesson.failures_in_prompt),
        ],
    )
    .map_err(|err| map_duplicate(err, "lesson", &lesson.id))?;
    Ok(())
}

fn rank_memories(
    conn: &Connection,
    bank_id: &str,
    query: &str,
    limit: usize,
) -> Result<Vec<Memory>> {
    let mut scored: Vec<(u32, Memory)> = load_memories(conn, bank_id)?
        .into_iter()
        .filter_map(|memory| {
            let score = overlap(query, &memory.content, &memory.context);
            if score == 0 {
                None
            } else {
                Some((score, memory))
            }
        })
        .collect();
    scored.sort_by(|left, right| {
        right
            .0
            .cmp(&left.0)
            .then_with(|| right.1.ts_ms.cmp(&left.1.ts_ms))
            .then_with(|| left.1.id.cmp(&right.1.id))
    });
    Ok(scored
        .into_iter()
        .take(limit)
        .map(|(_, memory)| memory)
        .collect())
}

fn load_banks(conn: &Connection, org_id: &str) -> Result<Vec<Bank>> {
    let mut stmt = conn.prepare(
        "SELECT id, org_id, scope_kind, scope_key FROM banks WHERE org_id = ?1 ORDER BY id",
    )?;
    let rows = stmt.query_map(params![org_id], bank_row)?;
    let mut banks = Vec::new();
    for bank in rows {
        banks.push(bank?);
    }
    Ok(banks)
}

fn load_bank(conn: &Connection, id: &str) -> Result<Option<Bank>> {
    conn.query_row(
        "SELECT id, org_id, scope_kind, scope_key FROM banks WHERE id = ?1",
        params![id],
        bank_row,
    )
    .optional()
    .map_err(MemoryError::from)
}

fn bank_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Bank> {
    let kind: String = row.get(2)?;
    let key: String = row.get(3)?;
    let scope = match kind.as_str() {
        "user" => BankScope::User { user_id: key },
        "project" => BankScope::Project { project_id: key },
        "agent_role" => BankScope::AgentRole { role: key },
        other => {
            return Err(rusqlite::Error::FromSqlConversionFailure(
                2,
                rusqlite::types::Type::Text,
                Box::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("unknown bank scope {other}"),
                )),
            ));
        }
    };
    Ok(Bank {
        id: row.get(0)?,
        org_id: row.get(1)?,
        scope,
    })
}

fn load_memory(conn: &Connection, id: &str) -> Result<Option<Memory>> {
    conn.query_row(
        "SELECT id, bank_id, content, context, kind, ts_ms, card_id, event_ids, done, failed, why
         FROM memories WHERE id = ?1",
        params![id],
        memory_row,
    )
    .optional()?
    .transpose()
}

fn load_memories(conn: &Connection, bank_id: &str) -> Result<Vec<Memory>> {
    let mut stmt = conn.prepare(
        "SELECT id, bank_id, content, context, kind, ts_ms, card_id, event_ids, done, failed, why
         FROM memories WHERE bank_id = ?1 ORDER BY id",
    )?;
    let rows = stmt.query_map(params![bank_id], memory_row)?;
    let mut memories = Vec::new();
    for memory in rows {
        memories.push(memory??);
    }
    Ok(memories)
}

fn memory_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Result<Memory>> {
    let kind_text: String = row.get(4)?;
    let events: String = row.get(7)?;
    let kind = MemoryKind::parse(&kind_text).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            4,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("unknown memory kind {kind_text}"),
            )),
        )
    })?;
    let event_ids: std::result::Result<Vec<String>, MemoryError> =
        serde_json::from_str(&events).map_err(MemoryError::from);
    match event_ids {
        Ok(event_ids) => Ok(Ok(Memory {
            id: row.get(0)?,
            bank_id: row.get(1)?,
            content: row.get(2)?,
            context: row.get(3)?,
            kind,
            ts_ms: row.get(5)?,
            card_id: row.get(6)?,
            event_ids,
            done: row.get(8)?,
            failed: row.get(9)?,
            why: row.get(10)?,
        })),
        Err(err) => Ok(Err(err)),
    }
}

fn load_lesson(conn: &Connection, id: &str) -> Result<Option<Lesson>> {
    conn.query_row(
        "SELECT id, source_run, project, repo, language, path, root_cause, evidence,
                corrective_action, status, confidence_millis, version, date, observations,
                failures_in_prompt
         FROM lessons WHERE id = ?1",
        params![id],
        lesson_row,
    )
    .optional()?
    .transpose()
}

fn load_lessons(conn: &Connection) -> Result<Vec<Lesson>> {
    let mut stmt = conn.prepare(
        "SELECT id, source_run, project, repo, language, path, root_cause, evidence,
                corrective_action, status, confidence_millis, version, date, observations,
                failures_in_prompt
         FROM lessons ORDER BY id",
    )?;
    let rows = stmt.query_map(params![], lesson_row)?;
    let mut lessons = Vec::new();
    for lesson in rows {
        lessons.push(lesson??);
    }
    Ok(lessons)
}

fn lesson_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Result<Lesson>> {
    let status_text: String = row.get(9)?;
    let Some(status) = LessonStatus::parse(&status_text) else {
        return Ok(Err(MemoryError::Corrupt {
            reason: format!("unknown lesson status {status_text}"),
        }));
    };
    let confidence = match u32_column(row, 10) {
        Ok(value) => value,
        Err(err) => return Ok(Err(err)),
    };
    let version = match u32_column(row, 11) {
        Ok(value) => value,
        Err(err) => return Ok(Err(err)),
    };
    let observations = match u32_column(row, 13) {
        Ok(value) => value,
        Err(err) => return Ok(Err(err)),
    };
    let failures = match u32_column(row, 14) {
        Ok(value) => value,
        Err(err) => return Ok(Err(err)),
    };
    Ok(Ok(Lesson {
        id: row.get(0)?,
        source_run: row.get(1)?,
        scope: LessonScope {
            project: row.get(2)?,
            repo: row.get(3)?,
            language: row.get(4)?,
            path: row.get(5)?,
        },
        root_cause: row.get(6)?,
        evidence: row.get(7)?,
        corrective_action: row.get(8)?,
        status,
        confidence_millis: confidence,
        version,
        date: row.get(12)?,
        observations,
        failures_in_prompt: failures,
    }))
}

fn u32_column(row: &rusqlite::Row<'_>, index: usize) -> Result<u32> {
    let value: i64 = row.get(index)?;
    u32::try_from(value).map_err(|_| MemoryError::Corrupt {
        reason: format!("column {index} is out of range"),
    })
}

fn load_recalls(conn: &Connection, bank_id: &str) -> Result<Vec<StoredRecall>> {
    let mut stmt = conn.prepare(
        "SELECT id, agent_id, bank_id, memory_ids FROM recalls WHERE bank_id = ?1 ORDER BY id",
    )?;
    let rows = stmt.query_map(params![bank_id], |row| {
        let encoded: String = row.get(3)?;
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            encoded,
        ))
    })?;
    let mut recalls = Vec::new();
    for row in rows {
        let (id, agent_id, bank_id, encoded) = row?;
        let memory_ids = serde_json::from_str(&encoded)?;
        recalls.push(StoredRecall {
            id,
            agent_id,
            bank_id,
            memory_ids,
        });
    }
    Ok(recalls)
}

fn next_counter(conn: &Connection, name: &str) -> Result<i64> {
    let n = conn.query_row(
        "INSERT INTO counters (name, n) VALUES (?1, 1)
         ON CONFLICT(name) DO UPDATE SET n = n + 1
         RETURNING n",
        params![name],
        |row| row.get(0),
    )?;
    Ok(n)
}

fn read_window(conn: &Connection) -> Result<EffectWindow> {
    read_window_optional(conn)?.ok_or_else(|| MemoryError::Corrupt {
        reason: "effect window row is missing".to_owned(),
    })
}

fn read_window_optional(conn: &Connection) -> Result<Option<EffectWindow>> {
    let row = conn
        .query_row(
            "SELECT min_observations, min_effect_millis FROM effect_window WHERE id = 1",
            params![],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        )
        .optional()?;
    let Some((observations, effect)) = row else {
        return Ok(None);
    };
    let min_observations = u32::try_from(observations).map_err(|_| MemoryError::Corrupt {
        reason: "effect window observations are out of range".to_owned(),
    })?;
    let min_effect_millis = u32::try_from(effect).map_err(|_| MemoryError::Corrupt {
        reason: "effect window floor is out of range".to_owned(),
    })?;
    Ok(Some(EffectWindow {
        min_observations,
        min_effect_millis,
    }))
}

fn write_window(conn: &Connection, window: EffectWindow) -> Result<()> {
    conn.execute(
        "INSERT INTO effect_window (id, min_observations, min_effect_millis) VALUES (1, ?1, ?2)
         ON CONFLICT(id) DO UPDATE SET
            min_observations = excluded.min_observations,
            min_effect_millis = excluded.min_effect_millis",
        params![
            i64::from(window.min_observations),
            i64::from(window.min_effect_millis)
        ],
    )?;
    Ok(())
}

fn map_duplicate(err: rusqlite::Error, kind: &'static str, id: &str) -> MemoryError {
    if is_unique(err.sqlite_extended_error_code()) {
        MemoryError::Duplicate {
            kind,
            id: id.to_owned(),
        }
    } else {
        MemoryError::Sqlite(err)
    }
}

fn is_unique(code: Option<i32>) -> bool {
    code == Some(rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY)
        || code == Some(rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE)
}

fn with_tx<T>(conn: &Connection, body: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
    let tx = conn.unchecked_transaction()?;
    let value = body(&tx)?;
    tx.commit()?;
    Ok(value)
}

fn apply_pragmas(conn: &Connection) -> Result<()> {
    for sql in [
        "PRAGMA foreign_keys = ON",
        "PRAGMA journal_mode = WAL",
        "PRAGMA synchronous = FULL",
    ] {
        let mut stmt = conn.prepare(sql)?;
        let mut rows = stmt.query(params![])?;
        while rows.next()?.is_some() {}
    }
    Ok(())
}
