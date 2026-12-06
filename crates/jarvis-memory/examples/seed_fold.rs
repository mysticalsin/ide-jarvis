//! Writes `memory.sqlite` for the brain-fold UI check.
//!
//! The file is the local stub. This example does not start a memory service
//! and does not write the event log.

use std::env;
use std::path::Path;
use std::process::ExitCode;

use jarvis_memory::{
    BankScope, Caller, LearnedMemory, LearnedSummary, LessonDraft, LessonRegister, LessonScope,
    LessonStatus, MemoryAdmin, MemoryBanks, MemoryKind, NewMemory, RecallQuery, StubStore,
};

fn main() -> ExitCode {
    let Some(dir) = env::args().nth(1) else {
        eprintln!("usage: seed_fold <data-dir>");
        return ExitCode::from(2);
    };
    match seed(Path::new(&dir)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("seed_fold: {err}");
            ExitCode::from(1)
        }
    }
}

fn seed(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    let store = StubStore::open(dir.join("memory.sqlite")).map_err(|err| err.to_string())?;
    store
        .open_bank(
            "amaris",
            &BankScope::User {
                user_id: "tony".into(),
            },
        )
        .map_err(|err| err.to_string())?;
    let project = store
        .open_bank(
            "amaris",
            &BankScope::Project {
                project_id: "jarvis".into(),
            },
        )
        .map_err(|err| err.to_string())?;
    store
        .open_bank(
            "amaris",
            &BankScope::AgentRole {
                role: "builder".into(),
            },
        )
        .map_err(|err| err.to_string())?;
    let other = store
        .open_bank(
            "amaris",
            &BankScope::Project {
                project_id: "other".into(),
            },
        )
        .map_err(|err| err.to_string())?;
    store
        .retain(
            &Caller::System,
            &project.id,
            NewMemory {
                content: "compile failed on the import".into(),
                context: String::new(),
                kind: MemoryKind::World,
                ts_ms: 10,
                card_id: None,
                event_ids: vec!["e1".into()],
            },
        )
        .map_err(|err| err.to_string())?;
    store
        .retain_learned(LearnedSummary {
            org_id: "amaris".into(),
            project_id: "jarvis".into(),
            card_id: "card-1".into(),
            done: "shipped the stub".into(),
            failed: "the first build failed".into(),
            why: "a symbol was missing".into(),
            event_ids: vec!["e2".into()],
            ts_ms: 20,
        })
        .map_err(|err| err.to_string())?;
    store
        .retain(
            &Caller::System,
            &other.id,
            NewMemory {
                content: "other project only".into(),
                context: String::new(),
                kind: MemoryKind::World,
                ts_ms: 11,
                card_id: None,
                event_ids: Vec::new(),
            },
        )
        .map_err(|err| err.to_string())?;
    store
        .put_lesson(lesson("bright-lesson", "bright cause", "run-bright"))
        .map_err(|err| err.to_string())?;
    store
        .put_lesson(lesson("dim-lesson", "dim cause", "run-dim"))
        .map_err(|err| err.to_string())?;
    store
        .put_lesson(lesson("retired-lesson", "retired cause", "run-retired"))
        .map_err(|err| err.to_string())?;
    for _ in 0..4 {
        store
            .observe_lesson("bright-lesson", false)
            .map_err(|err| err.to_string())?;
    }
    store
        .observe_lesson("dim-lesson", true)
        .map_err(|err| err.to_string())?;
    for _ in 0..4 {
        store
            .observe_lesson("retired-lesson", true)
            .map_err(|err| err.to_string())?;
    }
    store
        .set_read_banks("devon", &[project.id.as_str()])
        .map_err(|err| err.to_string())?;
    store
        .recall(
            &Caller::Agent {
                agent_id: "devon".into(),
            },
            &project.id,
            &RecallQuery {
                text: "compile".into(),
                limit: None,
                ts_ms: 30,
            },
        )
        .map_err(|err| err.to_string())?;
    Ok(())
}

fn lesson(id: &str, cause: &str, run: &str) -> LessonDraft {
    LessonDraft {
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
    }
}
