//! Acceptance tests for multi-harness profiles and automatic task-based selection.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use jarvis_harness::{
    HarnessCatalog, HarnessFile, HarnessProfile, LoopBudgets, TaskMatchRules, TaskSelectionRequest,
};

fn temp_dir(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "jarvis-harness-catalog-{label}-{n}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn builtin_harnesses_auto_select_by_task_type_keywords_paths_and_lane() {
    let dir = temp_dir("auto-select");
    let catalog = HarnessCatalog::open(&dir).unwrap();
    let snap = catalog.snapshot("demo");
    assert!(snap.auto_select_enabled);
    assert_eq!(snap.profiles.len(), 6);

    // 1. Bugfix task -> bug-hunter
    let bug = catalog
        .select_for_task(
            &TaskSelectionRequest {
                title: "Fix panic crash race when killing worktree".into(),
                lane: Some("ready".into()),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(bug.selected.id, "bug-hunter");
    assert_eq!(bug.selection_mode, "auto");
    assert!(bug.confidence >= 60);
    assert!(bug.matched_signals.keywords.contains(&"fix".to_owned()));

    // 2. Security task + path -> security-auditor
    let sec = catalog
        .select_for_task(
            &TaskSelectionRequest {
                title: "Rotate OAuth secret token storage in keychain".into(),
                touched_paths: vec!["crates/jarvis-gateway/src/credentials.rs".into()],
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(sec.selected.id, "security-auditor");
    assert_eq!(sec.selection_mode, "auto");
    assert!(sec.confidence >= 80);

    // 3. UI task + CSS/TSX path -> ui-craftsman
    let ui = catalog
        .select_for_task(
            &TaskSelectionRequest {
                title: "Improve dark mode responsive layout on canvas".into(),
                touched_paths: vec!["apps/web/src/styles.css".into()],
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(ui.selected.id, "ui-craftsman");
    assert_eq!(ui.selection_mode, "auto");

    // 4. Review lane -> cross-family-reviewer
    let review = catalog
        .select_for_task(
            &TaskSelectionRequest {
                title: "Audit pull request architecture diff".into(),
                lane: Some("review".into()),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(review.selected.id, "cross-family-reviewer");
    assert_eq!(review.selection_mode, "auto");

    // 5. QA lane + Playwright keyword -> qa-verifier
    let qa = catalog
        .select_for_task(
            &TaskSelectionRequest {
                title: "Run Playwright E2E smoke suite in CI".into(),
                lane: Some("qa".into()),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(qa.selected.id, "qa-verifier");
    assert_eq!(qa.selection_mode, "auto");

    // 6. Generic unrelated title -> default fallback
    let generic = catalog
        .select_for_task(
            &TaskSelectionRequest {
                title: "Quarterly planning notes".into(),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(generic.selected.id, "feature-builder");
    assert_eq!(generic.selection_mode, "fallback");
}

#[test]
fn custom_harness_persists_auto_selects_and_supports_card_pin_and_delete() {
    let dir = temp_dir("custom");
    let mut catalog = HarnessCatalog::open(&dir).unwrap();

    let custom = HarnessProfile {
        id: "db-migrator".into(),
        name: "Database Migrator".into(),
        tagline: "Zero-downtime SQL schema migrations and rollback verification.".into(),
        accent: "emerald".into(),
        file: HarnessFile {
            id: "db-migrator".into(),
            version: "1.0.0".into(),
            instructions: "Write reversible SQL migrations and verify rollback scripts.".into(),
            model_routing: "claude-sonnet-4-6".into(),
            context_policy: "full-file".into(),
            memory_policy: "project-and-lessons".into(),
            skills: vec!["plan".into(), "test".into()],
            tools: vec!["filesystem".into(), "shell".into()],
            permissions: vec!["workspace-write".into(), "run-tests".into()],
            loop_budgets: LoopBudgets {
                max_iterations: 9,
                max_tokens: 42_000,
            },
            stop_conditions: vec!["tests-pass".into(), "rollback-verified".into()],
        },
        task_match: TaskMatchRules {
            task_types: vec!["devops".into(), "feature".into()],
            keywords: vec![
                "postgres".into(),
                "migration".into(),
                "schema".into(),
                "sql".into(),
            ],
            path_patterns: vec!["migrations/".into(), ".sql".into()],
            lanes: vec!["ready".into(), "working".into()],
            sizes: vec!["M".into(), "L".into()],
            priority: 85,
            enabled: true,
        },
        builtin: false,
        updated_at_ms: 0,
    };

    let saved = catalog.save_profile(custom).unwrap();
    assert_eq!(saved.id, "db-migrator");
    assert!(!saved.builtin);

    // Reopen from append-only profiles.jsonl log and verify persistence & auto-selection
    let mut reopened = HarnessCatalog::open(&dir).unwrap();
    let pick = reopened
        .select_for_task(
            &TaskSelectionRequest {
                title: "Add Postgres schema migration for billing ledger".into(),
                touched_paths: vec!["migrations/0042_ledger.sql".into()],
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(pick.selected.id, "db-migrator");
    assert_eq!(pick.selection_mode, "auto");
    assert!(pick.confidence >= 80);

    // Pin a specific card to security-auditor manually
    reopened
        .pin_card("card-sql-1", Some("security-auditor"))
        .unwrap();
    let pinned = reopened
        .select_for_task(
            &TaskSelectionRequest {
                title: "Add Postgres schema migration for billing ledger".into(),
                touched_paths: vec!["migrations/0042_ledger.sql".into()],
                card_id: Some("card-sql-1".into()),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(pinned.selected.id, "security-auditor");
    assert_eq!(pinned.selection_mode, "manual_override");
    assert!(pinned.pinned_on_card);

    // Clear pin back to auto
    reopened.pin_card("card-sql-1", None).unwrap();
    let auto_again = reopened
        .select_for_task(
            &TaskSelectionRequest {
                title: "Add Postgres schema migration for billing ledger".into(),
                touched_paths: vec!["migrations/0042_ledger.sql".into()],
                card_id: Some("card-sql-1".into()),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(auto_again.selected.id, "db-migrator");
    assert_eq!(auto_again.selection_mode, "auto");
    assert!(!auto_again.pinned_on_card);

    // Toggle auto-select off -> falls back
    reopened.set_auto_select(false).unwrap();
    let paused = reopened
        .select_for_task(
            &TaskSelectionRequest {
                title: "Add Postgres schema migration".into(),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(paused.selection_mode, "fallback");

    // Delete custom harness -> removed cleanly
    reopened.delete_or_reset_profile("db-migrator").unwrap();
    let snap = HarnessCatalog::open(&dir).unwrap().snapshot("demo");
    assert!(!snap.profiles.iter().any(|p| p.id == "db-migrator"));
    assert_eq!(snap.profiles.len(), 6);
}
