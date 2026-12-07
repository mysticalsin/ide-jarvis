//! Acceptance tests for the shared command catalog.
//!
//! Each test names the criterion it checks. `resolve` does not run a command
//! and does not write the event log.

use jarvis_commands::{resolve, resolve_in, Availability, Catalog, Command, Effect, ResolveError};

/// Cmd+1 through Cmd+8: eight modes, one shortcut each.
#[test]
fn command_palette_lists_eight_modes_with_shortcuts_mod_1_through_mod_8() {
    let catalog = jarvis_commands::load().expect("catalog");
    let modes: Vec<&Command> = catalog
        .commands
        .iter()
        .filter(|command| command.mode_index.is_some())
        .collect();
    assert_eq!(modes.len(), 8, "eight modes, one shortcut each");
    for index in 1..=8 {
        let command = modes
            .iter()
            .find(|command| command.mode_index == Some(index))
            .unwrap_or_else(|| panic!("missing mode {index}"));
        let expected = format!("Mod+{index}");
        assert_eq!(command.shortcut.as_deref(), Some(expected.as_str()));
        assert_eq!(command.effect, Effect::Navigate);
        assert!(command
            .href
            .as_deref()
            .is_some_and(|href| href.starts_with('/')));
    }
    let ids: Vec<&str> = modes.iter().map(|command| command.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "mode.code",
            "mode.board",
            "mode.factory",
            "mode.control",
            "mode.memory",
            "mode.studio",
            "mode.universe",
            "mode.brain",
        ]
    );
}

/// A spoken phrase resolves to the same command id the palette lists.
#[test]
fn spoken_phrase_resolves_to_the_same_command_id_as_the_palette() {
    let catalog = jarvis_commands::catalog();
    for command in &catalog.commands {
        let by_title = resolve(&command.title).expect(&command.title);
        assert_eq!(by_title.id, command.id);
        for phrase in &command.phrases {
            let found = resolve(&format!("  {phrase}  ")).expect(phrase);
            assert_eq!(found.id, command.id, "{phrase}");
        }
    }
    let board = resolve("  Open   Board ").expect("spaced title");
    assert_eq!(board.id, "mode.board");
    assert_eq!(board.effect, Effect::Navigate);
}

/// Merge, drop, and deploy are one-way doors. Resolve names them and does not run them.
#[test]
fn one_way_doors_are_merge_drop_and_deploy_and_resolve_does_not_run_them() {
    let doors: Vec<&str> = jarvis_commands::catalog()
        .commands
        .iter()
        .filter(|command| command.one_way_door)
        .map(|command| command.id.as_str())
        .collect();
    assert_eq!(doors, ["merge.approve", "card.drop", "deploy.start"]);

    let merge = resolve("approve the merge").expect("merge");
    assert_eq!(merge.id, "merge.approve");
    assert!(merge.one_way_door);
    assert!(merge.needs_card);
    assert_eq!(merge.availability, Availability::Live);
    assert_eq!(merge.effect, Effect::OneWay);

    let drop = resolve("drop this card").expect("drop");
    assert_eq!(drop.id, "card.drop");
    assert!(drop.needs_card);

    let deploy = resolve("DEPLOY").expect("deploy");
    assert_eq!(deploy.id, "deploy.start");
    assert_eq!(deploy.availability, Availability::Mock);
    assert!(deploy.one_way_door);
}

/// Memory, Studio, and Deploy are MOCK in this build.
#[test]
fn mock_commands_are_memory_studio_and_deploy() {
    let mocks: Vec<&str> = jarvis_commands::catalog()
        .commands
        .iter()
        .filter(|command| command.availability == Availability::Mock)
        .map(|command| command.id.as_str())
        .collect();
    assert_eq!(mocks, ["mode.memory", "mode.studio", "deploy.start"]);
}

/// An unknown phrase does not invent a command.
#[test]
fn an_unknown_phrase_does_not_invent_a_command() {
    assert_eq!(resolve("make me a sandwich"), Err(ResolveError::Unknown));
    assert_eq!(resolve("   "), Err(ResolveError::Unknown));
    assert_eq!(resolve("board"), Err(ResolveError::Unknown));
}

/// Two commands claiming one phrase are refused.
#[test]
fn ambiguous_phrases_are_refused() {
    let catalog = Catalog {
        commands: vec![command("a", "alpha"), command("b", "alpha")],
    };
    match resolve_in(&catalog, "alpha") {
        Err(ResolveError::Ambiguous { ids }) => assert_eq!(ids, ["a", "b"]),
        other => panic!("expected ambiguous, got {other:?}"),
    }
}

fn command(id: &str, title: &str) -> Command {
    Command {
        id: id.to_owned(),
        title: title.to_owned(),
        group: "Test".to_owned(),
        shortcut: None,
        mode_index: None,
        phrases: Vec::new(),
        one_way_door: false,
        needs_card: false,
        availability: Availability::Live,
        effect: Effect::Dispatch,
        href: None,
    }
}
