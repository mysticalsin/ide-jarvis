//! Acceptance tests for the memory-bank scaffold.
//!
//! Each test names the PRD criterion it checks. The store is the SQLite stub.
//! Recall and reflect read rows this process wrote. They do not call a service.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use jarvis_memory::{
    BankScope, BrainFoldSource, Caller, EffectWindow, LearnedMemory, LearnedSummary, LessonDraft,
    LessonQuery, LessonRegister, LessonScope, LessonStatus, MemoryAdmin, MemoryBanks, MemoryError,
    MemoryKind, NewMemory, PersistenceKind, RecallQuery, StubStore, DEFAULT_LESSON_LIMIT,
};

const SECRET: &str = "SECRET-PHRASE-DO-NOT-LEAK";

/// FR-10.1: banks per user, project, and agent role. An agent reads only the banks its registry names.
#[test]
fn fr_10_1_hindsight_banks_per_user_project_and_agent_role_and_agent_reads_only_named_banks() {
    let dir = TempDir::new("fr101");
    let store = StubStore::open(dir.path().join("memory.sqlite")).expect("open");
    fr_10_1_body(&store);
}

fn fr_10_1_body(store: &(impl MemoryAdmin + MemoryBanks)) {
    let user = store
        .open_bank(
            "amaris",
            &BankScope::User {
                user_id: "tony".into(),
            },
        )
        .expect("user bank");
    let project = store
        .open_bank(
            "amaris",
            &BankScope::Project {
                project_id: "jarvis".into(),
            },
        )
        .expect("project bank");
    let role = store
        .open_bank(
            "amaris",
            &BankScope::AgentRole {
                role: "builder".into(),
            },
        )
        .expect("role bank");
    assert_eq!(
        user.scope,
        BankScope::User {
            user_id: "tony".into()
        }
    );
    assert_eq!(
        project.scope,
        BankScope::Project {
            project_id: "jarvis".into()
        }
    );
    assert_eq!(
        role.scope,
        BankScope::AgentRole {
            role: "builder".into()
        }
    );
    assert_eq!(user.id, "user:amaris:tony");
    assert_eq!(project.id, "project:amaris:jarvis");
    assert_eq!(role.id, "agent_role:amaris:builder");

    let again = store
        .open_bank(
            "amaris",
            &BankScope::Project {
                project_id: "jarvis".into(),
            },
        )
        .expect("idempotent project bank");
    assert_eq!(again.id, project.id);

    store
        .set_read_banks("devon", &[user.id.as_str(), project.id.as_str()])
        .expect("registry");
    assert_eq!(
        store.read_banks("devon").expect("read list"),
        vec![project.id.clone(), user.id.clone()]
    );

    store
        .retain(
            &Caller::System,
            &role.id,
            NewMemory {
                content: SECRET.to_owned(),
                context: "role note".into(),
                kind: MemoryKind::World,
                ts_ms: 10,
                card_id: None,
                event_ids: Vec::new(),
            },
        )
        .expect("system retain");
    store
        .retain(
            &Caller::System,
            &project.id,
            NewMemory {
                content: "project note about worktrees".into(),
                context: "project".into(),
                kind: MemoryKind::Experience,
                ts_ms: 11,
                card_id: Some("card-1".into()),
                event_ids: vec!["e1".into()],
            },
        )
        .expect("project retain");

    let devon = Caller::Agent {
        agent_id: "devon".into(),
    };
    let denied = store
        .recall(
            &devon,
            &role.id,
            &RecallQuery {
                text: "SECRET".into(),
                limit: None,
                ts_ms: 12,
            },
        )
        .expect_err("role bank is not on the read list");
    assert!(matches!(
        denied,
        MemoryError::ReadDenied { ref agent_id, ref bank_id }
            if agent_id == "devon" && bank_id == &role.id
    ));
    let rendered = format!("{denied}");
    let debug = format!("{denied:?}");
    assert!(!rendered.contains(SECRET), "{rendered}");
    assert!(!debug.contains(SECRET), "{debug}");

    let denied_write = store
        .retain(
            &devon,
            &role.id,
            NewMemory {
                content: "should not land".into(),
                context: String::new(),
                kind: MemoryKind::Observation,
                ts_ms: 13,
                card_id: None,
                event_ids: Vec::new(),
            },
        )
        .expect_err("retain uses the same read list");
    assert!(matches!(denied_write, MemoryError::ReadDenied { .. }));
    assert!(!format!("{denied_write}").contains(SECRET));

    let stranger = Caller::Agent {
        agent_id: "stranger".into(),
    };
    let no_grant = store
        .recall(
            &stranger,
            &project.id,
            &RecallQuery {
                text: "worktrees".into(),
                limit: None,
                ts_ms: 14,
            },
        )
        .expect_err("empty registry reads nothing");
    assert!(matches!(no_grant, MemoryError::ReadDenied { .. }));

    let allowed = store
        .recall(
            &devon,
            &project.id,
            &RecallQuery {
                text: "worktrees".into(),
                limit: None,
                ts_ms: 15,
            },
        )
        .expect("named bank");
    assert_eq!(allowed.memories.len(), 1);
    assert_eq!(allowed.memories[0].content, "project note about worktrees");
    assert!(allowed.spark_id.is_some());
}

/// FR-10.2: a learned card keeps what was done, what failed, and why, linked to the card's events.
#[test]
fn fr_10_2_learned_card_retains_done_failed_and_why_linked_to_the_cards_events() {
    let dir = TempDir::new("fr102");
    let store = StubStore::open(dir.path().join("memory.sqlite")).expect("open");
    fr_10_2_body(&store);
}

fn fr_10_2_body(store: &(impl LearnedMemory + MemoryBanks)) {
    let summary = LearnedSummary {
        org_id: "amaris".into(),
        project_id: "jarvis".into(),
        card_id: "card-7".into(),
        done: "shipped the stub".into(),
        failed: "compile failed".into(),
        why: "missing import".into(),
        event_ids: vec!["e10".into(), "e11".into()],
        ts_ms: 70,
    };
    let memory = store.retain_learned(summary).expect("retain learned");
    assert_eq!(memory.bank_id, "project:amaris:jarvis");
    assert_eq!(memory.kind, MemoryKind::Experience);
    assert_eq!(memory.card_id.as_deref(), Some("card-7"));
    assert_eq!(memory.event_ids, vec!["e10".to_owned(), "e11".to_owned()]);
    assert_eq!(memory.done.as_deref(), Some("shipped the stub"));
    assert_eq!(memory.failed.as_deref(), Some("compile failed"));
    assert_eq!(memory.why.as_deref(), Some("missing import"));
    assert_eq!(
        memory.content,
        "shipped the stub\ncompile failed\nmissing import"
    );

    let stored = store.memory(&memory.id).expect("read back");
    assert_eq!(stored, memory);

    let duplicate = store.retain_learned(LearnedSummary {
        org_id: "amaris".into(),
        project_id: "jarvis".into(),
        card_id: "card-7".into(),
        done: "a second summary".into(),
        failed: "no".into(),
        why: "already kept".into(),
        event_ids: vec!["e12".into()],
        ts_ms: 71,
    });
    assert!(matches!(duplicate, Err(MemoryError::Duplicate { .. })));
    assert_eq!(
        store
            .memory(&memory.id)
            .expect("original remains")
            .done
            .as_deref(),
        Some("shipped the stub")
    );
}

/// FR-10.3: a lesson stores id, source run, scope, root cause, evidence, action, status, confidence, version, and date.
#[test]
fn fr_10_3_lesson_stores_id_source_run_scope_root_cause_evidence_action_status_confidence_version_and_date(
) {
    let dir = TempDir::new("fr103");
    let store = StubStore::open(dir.path().join("memory.sqlite")).expect("open");
    fr_10_3_body(&store);
}

fn fr_10_3_body(store: &impl LessonRegister) {
    let draft = LessonDraft {
        id: "lesson-1".into(),
        source_run: "run-9".into(),
        scope: LessonScope {
            project: Some("jarvis".into()),
            repo: Some("ide-jarvis".into()),
            language: Some("rust".into()),
            path: Some("crates/jarvis-memory/src/lib.rs".into()),
        },
        root_cause: "the import path was wrong".into(),
        evidence: "rustc cannot find the module".into(),
        corrective_action: "use the crate path".into(),
        status: LessonStatus::Active,
        confidence_millis: 800,
        version: 3,
        date: "2026-12-06".into(),
        observations: 0,
        failures_in_prompt: 0,
    };
    let stored = store.put_lesson(draft.clone()).expect("put");
    assert_eq!(stored.id, "lesson-1");
    assert_eq!(stored.source_run, "run-9");
    assert_eq!(stored.scope, draft.scope);
    assert_eq!(stored.root_cause, draft.root_cause);
    assert_eq!(stored.evidence, draft.evidence);
    assert_eq!(stored.corrective_action, draft.corrective_action);
    assert_eq!(stored.status, LessonStatus::Active);
    assert_eq!(stored.confidence_millis, 800);
    assert_eq!(stored.version, 3);
    assert_eq!(stored.date, "2026-12-06");
    assert_eq!(store.lesson("lesson-1").expect("read"), stored);

    for status in [
        LessonStatus::Candidate,
        LessonStatus::Active,
        LessonStatus::Encoded,
        LessonStatus::Retracted,
    ] {
        let id = format!("status-{}", status.as_str());
        store
            .put_lesson(LessonDraft {
                id: id.clone(),
                status,
                ..draft.clone()
            })
            .expect("status");
        assert_eq!(store.lesson(&id).expect("status read").status, status);
    }

    let missing_scope = store.put_lesson(LessonDraft {
        id: "no-scope".into(),
        scope: LessonScope::default(),
        ..draft.clone()
    });
    assert!(matches!(missing_scope, Err(MemoryError::Invalid { .. })));
    assert!(matches!(
        store.lesson("no-scope"),
        Err(MemoryError::NotFound { .. })
    ));

    let bad_evidence = store.put_lesson(LessonDraft {
        id: "no-evidence".into(),
        evidence: "  ".into(),
        ..draft.clone()
    });
    assert!(matches!(bad_evidence, Err(MemoryError::Invalid { .. })));

    let bad_confidence = store.put_lesson(LessonDraft {
        id: "confidence".into(),
        confidence_millis: 1001,
        ..draft.clone()
    });
    assert!(matches!(bad_confidence, Err(MemoryError::Invalid { .. })));

    let bad_date = store.put_lesson(LessonDraft {
        id: "date".into(),
        date: "2026-13-01".into(),
        ..draft.clone()
    });
    assert!(matches!(bad_date, Err(MemoryError::Invalid { .. })));

    let duplicate = store.put_lesson(LessonDraft {
        root_cause: "replaced".into(),
        ..draft.clone()
    });
    assert!(matches!(duplicate, Err(MemoryError::Duplicate { .. })));
    assert_eq!(
        store.lesson("lesson-1").expect("unchanged").root_cause,
        "the import path was wrong"
    );
}

/// FR-10.4: at most N lessons, default 5, ranked by scope match then measured effect. Never the whole register.
#[test]
fn fr_10_4_retrieve_at_most_n_lessons_default_5_ranked_by_scope_match_and_measured_effect() {
    let dir = TempDir::new("fr104");
    let store = StubStore::open(dir.path().join("memory.sqlite")).expect("open");
    fr_10_4_body(&store);
}

fn fr_10_4_body(store: &impl LessonRegister) {
    let query = LessonQuery {
        project: Some("jarvis".into()),
        repo: Some("ide-jarvis".into()),
        language: Some("rust".into()),
        path: Some("crates/jarvis-memory/src/lib.rs".into()),
    };
    let full = LessonScope {
        project: Some("jarvis".into()),
        repo: Some("ide-jarvis".into()),
        language: Some("rust".into()),
        path: Some("crates/jarvis-memory/src/lib.rs".into()),
    };
    put_ranked(
        store,
        "b-exact-high",
        full.clone(),
        LessonStatus::Active,
        100,
        1,
        0,
    );
    put_ranked(
        store,
        "l-encoded",
        full.clone(),
        LessonStatus::Encoded,
        100,
        2,
        1,
    );
    put_ranked(store, "a-exact-low", full, LessonStatus::Active, 500, 1, 1);
    put_ranked(
        store,
        "c-prefix",
        LessonScope {
            project: Some("jarvis".into()),
            repo: Some("ide-jarvis".into()),
            language: Some("rust".into()),
            path: Some("crates/jarvis-memory".into()),
        },
        LessonStatus::Active,
        100,
        1,
        0,
    );
    put_ranked(
        store,
        "d-lang",
        LessonScope {
            project: Some("jarvis".into()),
            repo: Some("ide-jarvis".into()),
            language: Some("rust".into()),
            path: None,
        },
        LessonStatus::Active,
        100,
        1,
        0,
    );
    put_ranked(
        store,
        "e-repo",
        LessonScope {
            project: Some("jarvis".into()),
            repo: Some("ide-jarvis".into()),
            language: None,
            path: None,
        },
        LessonStatus::Active,
        100,
        1,
        0,
    );
    put_ranked(
        store,
        "f-project-high-conf",
        LessonScope {
            project: Some("jarvis".into()),
            ..LessonScope::default()
        },
        LessonStatus::Active,
        900,
        1,
        0,
    );
    put_ranked(
        store,
        "g-project-low-effect",
        LessonScope {
            project: Some("jarvis".into()),
            ..LessonScope::default()
        },
        LessonStatus::Active,
        1000,
        1,
        1,
    );
    put_ranked(
        store,
        "h-wrong-repo",
        LessonScope {
            project: Some("jarvis".into()),
            repo: Some("other-repo".into()),
            language: Some("rust".into()),
            path: Some("crates/jarvis-memory/src/lib.rs".into()),
        },
        LessonStatus::Active,
        1000,
        1,
        0,
    );
    put_ranked(
        store,
        "i-wrong-project",
        LessonScope {
            project: Some("other".into()),
            repo: Some("ide-jarvis".into()),
            language: Some("rust".into()),
            path: Some("crates/jarvis-memory/src/lib.rs".into()),
        },
        LessonStatus::Active,
        1000,
        1,
        0,
    );
    put_ranked(
        store,
        "j-candidate",
        LessonScope {
            project: Some("jarvis".into()),
            ..LessonScope::default()
        },
        LessonStatus::Candidate,
        1000,
        1,
        0,
    );
    put_ranked(
        store,
        "k-retracted",
        LessonScope {
            project: Some("jarvis".into()),
            ..LessonScope::default()
        },
        LessonStatus::Retracted,
        1000,
        4,
        0,
    );

    let ranked = store.retrieve_lessons(&query, None).expect("default");
    assert_eq!(DEFAULT_LESSON_LIMIT, 5);
    assert_eq!(
        ids(&ranked),
        vec![
            "b-exact-high",
            "l-encoded",
            "a-exact-low",
            "c-prefix",
            "d-lang",
        ]
    );
    let capped = store.retrieve_lessons(&query, Some(100)).expect("wide");
    assert_eq!(
        ids(&capped),
        vec![
            "b-exact-high",
            "l-encoded",
            "a-exact-low",
            "c-prefix",
            "d-lang",
            "e-repo",
            "f-project-high-conf",
            "g-project-low-effect",
        ]
    );
    assert_ne!(
        capped.len(),
        12,
        "retrieval must not return every stored lesson"
    );
    assert!(store
        .retrieve_lessons(&query, Some(0))
        .expect("zero")
        .is_empty());
    assert!(store
        .retrieve_lessons(&LessonQuery::default(), None)
        .expect("empty query")
        .is_empty());
    assert_eq!(
        ids(&store.retrieve_lessons(&query, Some(1)).expect("one")),
        vec!["b-exact-high"]
    );
}

/// FR-10.5: record whether the warned failure still happens, and retire a lesson with no effect after the window.
#[test]
fn fr_10_5_measure_whether_the_warned_failure_still_happens_and_retire_after_the_window() {
    let dir = TempDir::new("fr105");
    let window = EffectWindow {
        min_observations: 3,
        min_effect_millis: 1,
    };
    let store =
        StubStore::open_with_window(dir.path().join("memory.sqlite"), window).expect("open");
    fr_10_5_body(&store, window);
}

fn fr_10_5_body(store: &impl LessonRegister, window: EffectWindow) {
    let base = LessonDraft {
        id: "retire-me".into(),
        source_run: "run-5".into(),
        scope: LessonScope {
            project: Some("jarvis".into()),
            ..LessonScope::default()
        },
        root_cause: "tests were not run".into(),
        evidence: "the gate log is empty".into(),
        corrective_action: "run the gate before claiming done".into(),
        status: LessonStatus::Active,
        confidence_millis: 500,
        version: 1,
        date: "2026-12-06".into(),
        observations: 0,
        failures_in_prompt: 0,
    };
    store.put_lesson(base.clone()).expect("retire-me");
    store
        .put_lesson(LessonDraft {
            id: "still-dim".into(),
            ..base.clone()
        })
        .expect("dim");
    store
        .put_lesson(LessonDraft {
            id: "still-useful".into(),
            ..base.clone()
        })
        .expect("useful");
    store
        .put_lesson(LessonDraft {
            id: "not-yet".into(),
            status: LessonStatus::Candidate,
            ..base.clone()
        })
        .expect("candidate");

    let candidate = store.observe_lesson("not-yet", true);
    assert!(matches!(candidate, Err(MemoryError::NotMeasurable { .. })));
    assert_eq!(store.lesson("not-yet").expect("candidate").observations, 0);

    for _ in 0..2 {
        let dim = store
            .observe_lesson("still-dim", true)
            .expect("dim observe");
        assert_eq!(dim.status, LessonStatus::Active);
    }
    let dim = store.lesson("still-dim").expect("dim read");
    assert_eq!(dim.observations, 2);
    assert_eq!(dim.failures_in_prompt, 2);
    assert_eq!(dim.effect_millis(), Some(0));
    assert!(
        dim.dim(window),
        "below the floor and still inside the window"
    );
    assert!(!dim.dim(window) || dim.status == LessonStatus::Active);

    for _ in 0..3 {
        store
            .observe_lesson("retire-me", true)
            .expect("failing observe");
    }
    let retired = store.lesson("retire-me").expect("retired");
    assert_eq!(retired.observations, 3);
    assert_eq!(retired.failures_in_prompt, 3);
    assert_eq!(retired.effect_millis(), Some(0));
    assert_eq!(retired.status, LessonStatus::Retracted);
    assert_eq!(retired.version, 2);
    assert!(!retired.dim(window));

    store
        .observe_lesson("still-useful", true)
        .expect("one miss");
    store.observe_lesson("still-useful", false).expect("hit");
    store.observe_lesson("still-useful", false).expect("hit");
    let useful = store.lesson("still-useful").expect("useful");
    assert_eq!(useful.observations, 3);
    assert_eq!(useful.failures_in_prompt, 1);
    assert_eq!(useful.effect_millis(), Some(666));
    assert_eq!(useful.status, LessonStatus::Active);
    assert!(!useful.dim(window));
    assert_eq!(useful.version, 1);
}

/// The SQLite file is the persistence stub. Reopening it returns the same rows. It is not a Hindsight service.
#[test]
fn persistence_stub_reopens_the_same_sqlite_file_and_is_not_a_hindsight_service() {
    let manifest = include_str!("../Cargo.toml");
    assert!(
        !manifest.to_ascii_lowercase().contains("reqwest"),
        "the stub must not depend on an HTTP client"
    );
    assert!(
        !manifest.contains("hindsight") && !manifest.contains("jarvis-events"),
        "the stub does not vendor a memory service and does not write events"
    );

    let dir = TempDir::new("persist");
    let path = dir.path().join("memory.sqlite");
    let window = EffectWindow {
        min_observations: 3,
        min_effect_millis: 1,
    };
    let spark_id = {
        let store = StubStore::open_with_window(&path, window).expect("open");
        assert_eq!(store.persistence_kind(), PersistenceKind::LocalStub);
        let bank = store
            .open_bank(
                "amaris",
                &BankScope::Project {
                    project_id: "jarvis".into(),
                },
            )
            .expect("bank");
        store
            .set_read_banks("devon", &[bank.id.as_str()])
            .expect("registry");
        store
            .put_lesson(LessonDraft {
                id: "kept".into(),
                source_run: "run-1".into(),
                scope: LessonScope {
                    project: Some("jarvis".into()),
                    ..LessonScope::default()
                },
                root_cause: "kept across reopen".into(),
                evidence: "the row is in sqlite".into(),
                corrective_action: "reopen the file".into(),
                status: LessonStatus::Active,
                confidence_millis: 400,
                version: 1,
                date: "2026-12-06".into(),
                observations: 0,
                failures_in_prompt: 0,
            })
            .expect("lesson");
        for n in 1..=12 {
            store
                .retain(
                    &Caller::System,
                    &bank.id,
                    NewMemory {
                        content: format!("alpha signal {n}"),
                        context: String::new(),
                        kind: MemoryKind::World,
                        ts_ms: n,
                        card_id: None,
                        event_ids: Vec::new(),
                    },
                )
                .expect("alpha");
        }
        store
            .retain(
                &Caller::System,
                &bank.id,
                NewMemory {
                    content: "unrelated words".into(),
                    context: String::new(),
                    kind: MemoryKind::World,
                    ts_ms: 100,
                    card_id: None,
                    event_ids: Vec::new(),
                },
            )
            .expect("unrelated");
        store
            .retain(
                &Caller::System,
                &bank.id,
                NewMemory {
                    content: "unique-phrase stored here".into(),
                    context: String::new(),
                    kind: MemoryKind::Observation,
                    ts_ms: 50,
                    card_id: None,
                    event_ids: Vec::new(),
                },
            )
            .expect("unique");
        let reflection = store
            .reflect(
                &Caller::Agent {
                    agent_id: "devon".into(),
                },
                &bank.id,
                "unique-phrase",
            )
            .expect("reflect");
        assert_eq!(reflection.engine, PersistenceKind::LocalStub);
        assert_eq!(reflection.text, "unique-phrase stored here");
        assert_eq!(reflection.memory_ids.len(), 1);

        let recalled = store
            .recall(
                &Caller::Agent {
                    agent_id: "devon".into(),
                },
                &bank.id,
                &RecallQuery {
                    text: "alpha".into(),
                    limit: None,
                    ts_ms: 200,
                },
            )
            .expect("recall");
        assert_eq!(recalled.memories.len(), 10, "default recall is capped");
        assert_eq!(
            recalled.memories.first().expect("first").content,
            "alpha signal 12"
        );
        assert_eq!(
            recalled.memories.last().expect("last").content,
            "alpha signal 3"
        );
        assert!(recalled
            .memories
            .iter()
            .all(|memory| memory.content.starts_with("alpha signal")));
        let system = store
            .recall(
                &Caller::System,
                &bank.id,
                &RecallQuery {
                    text: "unrelated".into(),
                    limit: Some(5),
                    ts_ms: 201,
                },
            )
            .expect("system recall");
        assert!(
            system.spark_id.is_none(),
            "system recall does not invent a spark"
        );
        assert_eq!(system.memories.len(), 1);
        recalled.spark_id.expect("agent spark")
    };

    let store = StubStore::open(&path).expect("reopen");
    assert_eq!(store.persistence_kind(), PersistenceKind::LocalStub);
    assert_eq!(store.effect_window().expect("window"), window);
    assert_eq!(
        store.lesson("kept").expect("lesson survived").root_cause,
        "kept across reopen"
    );
    assert_eq!(
        store.read_banks("devon").expect("registry survived"),
        vec!["project:amaris:jarvis".to_owned()]
    );
    let fold = store.brain_fold("amaris", "jarvis").expect("fold");
    assert_eq!(fold.source, PersistenceKind::LocalStub);
    assert!(
        fold.sparks.iter().any(|spark| spark.id == spark_id),
        "the recorded recall is still a spark after reopen: {spark_id:?} {:?}",
        fold.sparks
    );
    assert!(path.is_file());
    assert!(fs::metadata(&path).expect("meta").len() > 0);
}

/// FR-20.5: the fold regroups by bank and lights lessons by measured effect. It does not invent neurons.
#[test]
fn fr_20_5_brain_fold_regroups_by_bank_and_lights_lessons_by_measured_effect() {
    let dir = TempDir::new("fr205");
    let window = EffectWindow {
        min_observations: 3,
        min_effect_millis: 1,
    };
    let store =
        StubStore::open_with_window(dir.path().join("memory.sqlite"), window).expect("open");
    let empty = store.brain_fold("amaris", "jarvis").expect("empty");
    assert_eq!(empty.source, PersistenceKind::LocalStub);
    assert!(empty.lobes.is_empty());
    assert!(empty.neurons.is_empty());
    assert!(empty.synapses.is_empty());
    assert!(empty.sparks.is_empty());

    store
        .open_bank(
            "amaris",
            &BankScope::User {
                user_id: "tony".into(),
            },
        )
        .expect("user");
    let project = store
        .open_bank(
            "amaris",
            &BankScope::Project {
                project_id: "jarvis".into(),
            },
        )
        .expect("project");
    store
        .open_bank(
            "amaris",
            &BankScope::AgentRole {
                role: "builder".into(),
            },
        )
        .expect("role");
    let other = store
        .open_bank(
            "amaris",
            &BankScope::Project {
                project_id: "other".into(),
            },
        )
        .expect("other");
    store
        .set_read_banks("devon", &[project.id.as_str()])
        .expect("registry");
    store
        .retain(
            &Caller::System,
            &other.id,
            NewMemory {
                content: "other project only".into(),
                context: String::new(),
                kind: MemoryKind::World,
                ts_ms: 1,
                card_id: None,
                event_ids: Vec::new(),
            },
        )
        .expect("other memory");

    let learned = store
        .retain_learned(LearnedSummary {
            org_id: "amaris".into(),
            project_id: "jarvis".into(),
            card_id: "card-1".into(),
            done: "shipped the stub".into(),
            failed: "compile failed".into(),
            why: "missing import".into(),
            event_ids: vec!["e1".into()],
            ts_ms: 20,
        })
        .expect("learned");
    store
        .recall(
            &Caller::Agent {
                agent_id: "devon".into(),
            },
            &project.id,
            &RecallQuery {
                text: "compile".into(),
                limit: None,
                ts_ms: 21,
            },
        )
        .expect("recall");

    let lesson = |id: &str, cause: &str, run: &str| LessonDraft {
        id: id.into(),
        source_run: run.into(),
        scope: LessonScope {
            project: Some("jarvis".into()),
            ..LessonScope::default()
        },
        root_cause: cause.into(),
        evidence: "a failing gate".into(),
        corrective_action: "fix the cause".into(),
        status: LessonStatus::Active,
        confidence_millis: 500,
        version: 1,
        date: "2026-12-06".into(),
        observations: 0,
        failures_in_prompt: 0,
    };
    store
        .put_lesson(lesson("dim-lesson", "dim cause", "run-dim"))
        .expect("dim");
    store
        .put_lesson(lesson("bright-lesson", "bright cause", "run-bright"))
        .expect("bright");
    store
        .put_lesson(lesson("retired-lesson", "retired cause", "run-retired"))
        .expect("retired");
    store.observe_lesson("dim-lesson", true).expect("dim 1");
    store.observe_lesson("dim-lesson", true).expect("dim 2");
    store
        .observe_lesson("bright-lesson", false)
        .expect("bright");
    for _ in 0..3 {
        store
            .observe_lesson("retired-lesson", true)
            .expect("retire");
    }

    let fold = store.brain_fold("amaris", "jarvis").expect("fold");
    assert_eq!(fold.source, PersistenceKind::LocalStub);
    assert_eq!(
        fold.lobes
            .iter()
            .map(|lobe| lobe.id.as_str())
            .collect::<Vec<_>>(),
        vec![
            "user:amaris:tony",
            "project:amaris:jarvis",
            "agent_role:amaris:builder",
        ]
    );
    assert!(fold.lobes.iter().all(|lobe| lobe.id != other.id));
    assert_eq!(
        fold.neurons
            .iter()
            .map(|neuron| neuron.id.as_str())
            .collect::<Vec<_>>(),
        vec![
            "bright-lesson",
            "dim-lesson",
            learned.id.as_str(),
            "retired-lesson",
        ]
    );
    assert!(fold
        .neurons
        .iter()
        .all(|neuron| neuron.title != "other project only"));

    let dim = neuron(&fold, "dim-lesson");
    assert_eq!(dim.lobe_id, project.id);
    assert_eq!(dim.brightness_millis, 0);
    assert!(dim.measured);
    assert!(dim.dim);
    assert!(!dim.retired);
    assert_eq!(dim.title, "dim cause");

    let bright = neuron(&fold, "bright-lesson");
    assert_eq!(bright.brightness_millis, 1000);
    assert!(bright.measured);
    assert!(!bright.dim);
    assert!(!bright.retired);

    let retired = neuron(&fold, "retired-lesson");
    assert!(retired.retired);
    assert!(!retired.dim);
    assert_eq!(retired.brightness_millis, 0);
    assert!(retired.measured);

    let memory = neuron(&fold, &learned.id);
    assert_eq!(memory.card_id.as_deref(), Some("card-1"));
    assert!(memory.title.contains("shipped the stub"));

    assert!(fold
        .synapses
        .iter()
        .any(|synapse| { synapse.from_id == learned.id && synapse.to_id == "event:e1" }));
    assert!(fold
        .synapses
        .iter()
        .any(|synapse| { synapse.from_id == "dim-lesson" && synapse.to_id == "run:run-dim" }));
    assert!(fold
        .synapses
        .iter()
        .any(|synapse| { synapse.from_id == "bright-lesson" && synapse.to_id == project.id }));
    assert_eq!(fold.sparks.len(), 1);
    assert_eq!(fold.sparks[0].agent_id, "devon");
    assert_eq!(fold.sparks[0].bank_id, project.id);
    assert_eq!(fold.sparks[0].memory_ids, vec![learned.id]);
}

fn neuron<'a>(fold: &'a jarvis_memory::BrainFold, id: &str) -> &'a jarvis_memory::Neuron {
    fold.neurons
        .iter()
        .find(|neuron| neuron.id == id)
        .unwrap_or_else(|| panic!("missing neuron {id}"))
}

fn put_ranked(
    store: &impl LessonRegister,
    id: &str,
    scope: LessonScope,
    status: LessonStatus,
    confidence_millis: u32,
    observations: u32,
    failures_in_prompt: u32,
) {
    store
        .put_lesson(LessonDraft {
            id: id.into(),
            source_run: "run-rank".into(),
            scope,
            root_cause: id.into(),
            evidence: "ranked from stored fields".into(),
            corrective_action: "keep the match narrow".into(),
            status,
            confidence_millis,
            version: 1,
            date: "2026-12-06".into(),
            observations,
            failures_in_prompt,
        })
        .unwrap_or_else(|err| panic!("put {id}: {err}"));
}

fn ids(lessons: &[jarvis_memory::Lesson]) -> Vec<&str> {
    lessons.iter().map(|lesson| lesson.id.as_str()).collect()
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "jarvis-memory-{label}-{}-{n}-{nanos}",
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
