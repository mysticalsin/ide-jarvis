//! Lesson records, the before/after effect stub, and the append-only lesson log.
//!
//! Counts are samples the caller records. The metric is labeled MOCK. Replaying
//! the log rebuilds the lesson. An update or delete of a log line is rejected.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use jarvis_memory::{
    EffectMetric, EffectPhase, EffectSample, EffectWindow, Lesson, LessonDraft, LessonEffects,
    LessonLogKind, LessonRegister, LessonScope, LessonStatus, StubStore, EFFECT_STUB_LABEL,
};
use rusqlite::{params, Connection};

#[test]
fn lesson_record_round_trips_through_the_append_only_log() {
    let dir = TempDir::new("record");
    let store = StubStore::open(dir.path().join("memory.sqlite")).expect("open");
    let draft = sample_draft("import-gap", LessonStatus::Active, 0, 0);
    let stored = store
        .capture_lesson("amaris", draft.clone())
        .expect("capture");
    assert_eq!(stored, lesson_from(&draft));
    assert_eq!(store.lesson("import-gap").expect("read"), stored);

    let log = store.lesson_log("import-gap").expect("log");
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].seq, 1);
    assert_eq!(log[0].org_id, "amaris");
    assert_eq!(log[0].project_id, "jarvis");
    match &log[0].kind {
        LessonLogKind::Recorded { lesson } => assert_eq!(lesson.as_ref(), &stored),
        other => panic!("first line is {other:?}"),
    }

    let folded = store.replay_lesson("import-gap").expect("replay");
    assert_eq!(folded.lesson, stored);
    assert_eq!(folded.before_observations, 0);
    assert_eq!(folded.before_failures, 0);

    let listed = store.lessons_for_project("amaris", "jarvis").expect("list");
    assert_eq!(listed, vec![stored]);
    let hidden = store
        .lessons_for_project("other", "jarvis")
        .expect("other org");
    assert!(hidden.is_empty());
}

#[test]
fn before_and_after_effect_metric_stub_subtracts_in_prompt_failure_rate_from_baseline() {
    let dir = TempDir::new("effect");
    let store = StubStore::open(dir.path().join("memory.sqlite")).expect("open");
    store
        .capture_lesson(
            "amaris",
            sample_draft("import-gap", LessonStatus::Active, 0, 0),
        )
        .expect("capture");

    let unmeasured = store.effect("import-gap").expect("empty effect");
    assert!(unmeasured.stub);
    assert_eq!(unmeasured.label, EFFECT_STUB_LABEL);
    assert_eq!(unmeasured.before_failure_millis, None);
    assert_eq!(unmeasured.after_failure_millis, None);
    assert_eq!(unmeasured.delta_millis, None);
    assert_eq!(
        unmeasured,
        EffectMetric::from_counts("import-gap", 0, 0, 0, 0).expect("stub")
    );

    for failure in [true, true, true, true, false] {
        store
            .record_effect(
                "import-gap",
                EffectSample {
                    phase: EffectPhase::Before,
                    failure_happened: failure,
                    ts_ms: 10,
                },
            )
            .expect("baseline");
    }
    for failure in [false, false, false, false, true] {
        store
            .record_effect(
                "import-gap",
                EffectSample {
                    phase: EffectPhase::After,
                    failure_happened: failure,
                    ts_ms: 20,
                },
            )
            .expect("in prompt");
    }

    let metric = store.effect("import-gap").expect("effect");
    assert_eq!(metric.before_observations, 5);
    assert_eq!(metric.before_failures, 4);
    assert_eq!(metric.after_observations, 5);
    assert_eq!(metric.after_failures, 1);
    assert_eq!(metric.before_failure_millis, Some(800));
    assert_eq!(metric.after_failure_millis, Some(200));
    assert_eq!(metric.delta_millis, Some(600));
    assert!(metric.stub);
    assert_eq!(metric.label, "MOCK");

    let stored = store.lesson("import-gap").expect("lesson");
    assert_eq!(stored.status, LessonStatus::Active);
    assert_eq!(stored.observations, 5);
    assert_eq!(stored.failures_in_prompt, 1);
    let folded = store.replay_lesson("import-gap").expect("replay");
    assert_eq!(folded.lesson, stored);
    assert_eq!(folded.before_observations, metric.before_observations);
    assert_eq!(folded.before_failures, metric.before_failures);

    let only_after = EffectMetric::from_counts("import-gap", 0, 0, 5, 1).expect("partial");
    assert_eq!(only_after.delta_millis, None);
    assert!(only_after.stub);
}

#[test]
fn lesson_log_appends_only_and_replay_equals_the_stored_lesson() {
    let dir = TempDir::new("log");
    let path = dir.path().join("memory.sqlite");
    let first_body = {
        let store = StubStore::open_with_window(
            &path,
            EffectWindow {
                min_observations: 2,
                min_effect_millis: 500,
            },
        )
        .expect("open");
        store
            .put_lesson(sample_draft("retire-me", LessonStatus::Active, 0, 0))
            .expect("put");
        let log = store.lesson_log("retire-me").expect("log");
        assert_eq!(log.len(), 1);
        let body = raw_body(&path, 1);
        store.observe_lesson("retire-me", true).expect("miss");
        assert_eq!(raw_body(&path, 1), body);
        let still = store.lesson("retire-me").expect("still active");
        assert_eq!(still.status, LessonStatus::Active);
        assert_eq!(still.version, 1);
        store.observe_lesson("retire-me", true).expect("retire");
        let retired = store.lesson("retire-me").expect("retired");
        assert_eq!(retired.status, LessonStatus::Retracted);
        assert_eq!(retired.version, 2);
        assert_eq!(retired.observations, 2);
        assert_eq!(retired.failures_in_prompt, 2);
        let folded = store.replay_lesson("retire-me").expect("replay");
        assert_eq!(folded.lesson, retired);
        let again = store.lesson_log("retire-me").expect("log grew");
        assert!(again.len() > log.len());
        assert_eq!(again[0], log[0]);
        assert!(again.windows(2).all(|pair| pair[0].seq < pair[1].seq));
        match &again[0].kind {
            LessonLogKind::Recorded { lesson } => {
                assert_eq!(lesson.status, LessonStatus::Active);
                assert_eq!(lesson.version, 1);
                assert_eq!(lesson.root_cause, "missing import");
            }
            other => panic!("first line changed to {other:?}"),
        }
        body
    };

    let conn = Connection::open(&path).expect("probe");
    let update = conn.execute("UPDATE lesson_log SET body = 'rewritten' WHERE seq = 1", []);
    assert!(
        update
            .expect_err("update")
            .to_string()
            .contains("append-only"),
        "update must be rejected"
    );
    let delete = conn.execute("DELETE FROM lesson_log WHERE seq = 1", []);
    assert!(
        delete
            .expect_err("delete")
            .to_string()
            .contains("append-only"),
        "delete must be rejected"
    );
    let after = conn
        .query_row("SELECT body FROM lesson_log WHERE seq = 1", [], |row| {
            row.get::<_, String>(0)
        })
        .expect("body");
    assert_eq!(after, first_body);
}

#[test]
fn migrated_lesson_table_gains_baseline_columns_and_a_recorded_log_line() {
    let dir = TempDir::new("migrate");
    let path = dir.path().join("memory.sqlite");
    {
        let conn = Connection::open(&path).expect("old file");
        conn.execute_batch(
            "CREATE TABLE lessons (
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
            );",
        )
        .expect("old schema");
        conn.execute(
            "INSERT INTO lessons (
                id, source_run, project, repo, language, path, root_cause, evidence,
                corrective_action, status, confidence_millis, version, date, observations,
                failures_in_prompt
            ) VALUES ('old-1', 'run-old', 'jarvis', NULL, NULL, NULL, 'old cause', 'old evidence',
                      'old action', 'active', 500, 1, '2026-12-06', 0, 0)",
            [],
        )
        .expect("old row");
    }

    let store = StubStore::open(&path).expect("migrated");
    let lesson = store.lesson("old-1").expect("row survived");
    assert_eq!(lesson.root_cause, "old cause");
    let metric = store.effect("old-1").expect("effect");
    assert_eq!(metric.before_observations, 0);
    assert!(metric.stub);
    let log = store.lesson_log("old-1").expect("backfill");
    assert_eq!(log.len(), 1);
    assert!(matches!(log[0].kind, LessonLogKind::Recorded { .. }));
    assert_eq!(store.replay_lesson("old-1").expect("replay").lesson, lesson);
}

fn sample_draft(id: &str, status: LessonStatus, observations: u32, failures: u32) -> LessonDraft {
    LessonDraft {
        id: id.to_owned(),
        source_run: "run-1".into(),
        scope: LessonScope {
            project: Some("jarvis".into()),
            repo: Some("ide-jarvis".into()),
            language: Some("rust".into()),
            path: Some("crates/jarvisd/src/lib.rs".into()),
        },
        root_cause: "missing import".into(),
        evidence: "rustc error on the build".into(),
        corrective_action: "add the import before the call".into(),
        status,
        confidence_millis: 700,
        version: 1,
        date: "2026-12-06".into(),
        observations,
        failures_in_prompt: failures,
    }
}

fn lesson_from(draft: &LessonDraft) -> Lesson {
    Lesson {
        id: draft.id.clone(),
        source_run: draft.source_run.clone(),
        scope: draft.scope.clone(),
        root_cause: draft.root_cause.clone(),
        evidence: draft.evidence.clone(),
        corrective_action: draft.corrective_action.clone(),
        status: draft.status,
        confidence_millis: draft.confidence_millis,
        version: draft.version,
        date: draft.date.clone(),
        observations: draft.observations,
        failures_in_prompt: draft.failures_in_prompt,
    }
}

fn raw_body(path: &Path, seq: i64) -> String {
    let conn = Connection::open(path).expect("read log");
    conn.query_row(
        "SELECT body FROM lesson_log WHERE seq = ?1",
        params![seq],
        |row| row.get(0),
    )
    .expect("seq")
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "jarvis-lesson-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap_or_else(|err| panic!("create {}: {err}", path.display()));
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
