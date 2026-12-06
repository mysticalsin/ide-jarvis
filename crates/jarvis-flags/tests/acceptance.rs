//! Acceptance tests for the Stage 2 feature-flag stub.
//!
//! Each test name states its criterion. Enabling a switch does not start the
//! module. The catalog is not an event log.

use std::collections::BTreeSet;

use jarvis_flags::{
    catalog_with, evaluate, is_on, module_by_id, CatalogBody, MOCK_LABEL, MODULES, STAGE, STUB_NOTE,
};

const EXPECTED: &[(&str, &str, &str, &str)] = &[
    (
        "factory-canvas",
        "E2",
        "Factory canvas",
        "JARVIS_STAGE2_FACTORY_CANVAS",
    ),
    (
        "merge-intelligence",
        "E3",
        "Merge intelligence",
        "JARVIS_STAGE2_MERGE_INTELLIGENCE",
    ),
    ("workspaces", "E4", "Workspaces", "JARVIS_STAGE2_WORKSPACES"),
    (
        "memory-harness",
        "E5",
        "Memory and harness",
        "JARVIS_STAGE2_MEMORY_HARNESS",
    ),
    ("voice", "E6", "Voice", "JARVIS_STAGE2_VOICE"),
    (
        "control-room",
        "E7",
        "Control Room",
        "JARVIS_STAGE2_CONTROL_ROOM",
    ),
    (
        "plugins",
        "E8",
        "Plugins and skills",
        "JARVIS_STAGE2_PLUGINS",
    ),
    ("enterprise", "E9", "Enterprise", "JARVIS_STAGE2_ENTERPRISE"),
    ("mobile", "E10", "Mobile", "JARVIS_STAGE2_MOBILE"),
    (
        "universe-brain",
        "E11",
        "Universe and Brain",
        "JARVIS_STAGE2_UNIVERSE_BRAIN",
    ),
];

/// Every Stage 2 module has a flag that defaults off.
#[test]
fn every_stage_2_module_has_a_flag_that_defaults_off() {
    assert_eq!(MODULES.len(), EXPECTED.len());
    let mut ids = BTreeSet::new();
    let mut envs = BTreeSet::new();
    for (module, expected) in MODULES.iter().zip(EXPECTED) {
        assert_eq!(
            (module.id, module.epic, module.title, module.env),
            *expected
        );
        assert!(ids.insert(module.id), "duplicate id {}", module.id);
        assert!(envs.insert(module.env), "duplicate env {}", module.env);
        assert!(module.env.starts_with("JARVIS_STAGE2_"));
        let flag = evaluate(module, None);
        assert!(!flag.enabled);
        assert!(flag.stub);
        assert_eq!(flag.label, MOCK_LABEL);
    }

    let off = catalog_with(|_| None);
    assert!(off.iter().all(|flag| !flag.enabled && flag.stub));
    let body = CatalogBody::from_modules(off);
    assert_eq!(body.stage, STAGE);
    assert!(body.stub);
    assert_eq!(body.label, MOCK_LABEL);
    assert_eq!(body.note, STUB_NOTE);
    assert_eq!(body.modules.len(), 10);
}

/// Only the value 1 turns a stage 2 flag on.
#[test]
fn only_the_value_1_turns_a_stage_2_flag_on() {
    for value in [
        None,
        Some(""),
        Some("0"),
        Some("true"),
        Some("TRUE"),
        Some("on"),
        Some("yes"),
        Some("11"),
        Some(" 0 "),
    ] {
        assert!(!is_on(value), "{value:?} must stay off");
    }
    for value in [Some("1"), Some(" 1 "), Some("1\n")] {
        assert!(is_on(value), "{value:?} must be on");
    }

    let voice = module_by_id("voice").expect("voice");
    assert!(!evaluate(voice, Some("true")).enabled);
    assert!(evaluate(voice, Some(" 1 ")).enabled);

    let flags = catalog_with(|key| {
        if key == "JARVIS_STAGE2_VOICE" {
            Some("1".to_owned())
        } else if key == "JARVIS_STAGE2_PLUGINS" {
            Some("true".to_owned())
        } else {
            None
        }
    });
    let voice_flag = flags.iter().find(|flag| flag.id == "voice").expect("voice");
    let plugins = flags
        .iter()
        .find(|flag| flag.id == "plugins")
        .expect("plugins");
    assert!(voice_flag.enabled);
    assert!(!plugins.enabled);
    assert!(flags
        .iter()
        .filter(|flag| flag.id != "voice")
        .all(|flag| !flag.enabled));
}

/// Turning a flag on keeps the module a MOCK stub.
#[test]
fn turning_a_flag_on_keeps_the_module_a_mock_stub() {
    let flags = catalog_with(|key| {
        if key == "JARVIS_STAGE2_VOICE" {
            Some("1".to_owned())
        } else {
            None
        }
    });
    for flag in &flags {
        assert!(flag.stub, "{}", flag.id);
        assert_eq!(flag.label, MOCK_LABEL, "{}", flag.id);
    }
    let body = CatalogBody::from_modules(flags);
    assert!(body.stub);
    assert_eq!(body.label, MOCK_LABEL);
    assert_eq!(body.note, STUB_NOTE);
    assert_eq!(body.stage, STAGE);
}

/// The flag stub does not write the event log.
#[test]
fn the_flag_stub_does_not_write_the_event_log() {
    let source = include_str!("../src/lib.rs").to_ascii_lowercase();
    let cargo = include_str!("../Cargo.toml").to_ascii_lowercase();
    for needle in [
        "eventstore",
        "eventkind",
        "jarvis_events",
        "jarvis_store",
        "append",
    ] {
        assert!(!source.contains(needle), "{needle} in lib.rs");
        assert!(!cargo.contains(needle), "{needle} in Cargo.toml");
    }
    assert!(
        !cargo.contains("jarvis-events") && !cargo.contains("jarvis-store"),
        "the flag crate must not depend on the event log"
    );

    let module = module_by_id("voice").expect("voice");
    let on = evaluate(module, Some("1"));
    let off = evaluate(module, None);
    assert_ne!(on.enabled, off.enabled);
    assert_eq!(on.stub, off.stub);
    assert_eq!(on.label, off.label);
}
