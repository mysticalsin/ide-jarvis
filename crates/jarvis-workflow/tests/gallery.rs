//! Factory template gallery. Each test names the criterion it checks.

use jarvis_workflow::{gallery, Availability};

fn cards() -> Vec<jarvis_workflow::GalleryTemplate> {
    gallery().expect("gallery loads")
}

/// The gallery lists the five FR-5.5 templates by name.
#[test]
fn gallery_lists_the_five_fr_5_5_templates_by_name() {
    let names: Vec<_> = cards().into_iter().map(|card| card.name).collect();
    assert_eq!(
        names,
        vec![
            "Software factory 12-stage",
            "Seven-agent chain",
            "Bug fix loop",
            "Spec to PR (OpenSpec)",
            "Spec to PR (Spec Kit)",
        ]
    );
}

/// Software factory 12-stage is shipped, has twelve nodes, and a QA failure returns to build.
#[test]
fn software_factory_12_stage_is_shipped_and_qa_failure_returns_to_build() {
    let card = cards()
        .into_iter()
        .find(|card| card.id == "software-factory-12-stage")
        .expect("12-stage");
    assert_eq!(card.availability, Availability::Shipped);
    assert_eq!(card.nodes.len(), 12);
    assert!(card.note.contains("event log") || card.summary.contains("event log"));
    let qa_fail = card.edges.iter().find(|edge| {
        edge.from == "qa" && edge.to == "build" && edge.when == jarvis_workflow::When::Fail
    });
    assert!(qa_fail.is_some(), "QA failure edge returns to build");
    let text = serde_json::to_string(&card).expect("json");
    assert!(!text.contains("\"tokens\""));
    assert!(!text.contains("\"cost\""));
}

/// Seven-agent chain, Bug fix loop, and both Spec to PR templates are labeled mock.
#[test]
fn the_other_four_templates_are_labeled_mock_and_still_validate() {
    let mock = [
        ("seven-agent-chain", "Seven-agent chain", 7),
        ("bug-fix-loop", "Bug fix loop", 6),
        ("spec-to-pr-openspec", "Spec to PR (OpenSpec)", 6),
        ("spec-to-pr-spec-kit", "Spec to PR (Spec Kit)", 6),
    ];
    let cards = cards();
    for (id, name, count) in mock {
        let card = cards.iter().find(|card| card.id == id).expect(id);
        assert_eq!(card.name, name);
        assert_eq!(card.availability, Availability::Mock);
        assert_eq!(card.nodes.len(), count);
        assert!(
            card.note.contains("MOCK"),
            "{id} note must say MOCK: {}",
            card.note
        );
        assert!(
            card.summary.contains("does not run"),
            "{id} summary must say it does not run"
        );
    }
    assert_eq!(
        cards
            .iter()
            .filter(|card| card.availability == Availability::Shipped)
            .count(),
        1
    );
}

/// A gallery payload has no token or cost fields.
#[test]
fn gallery_payload_has_no_token_or_cost_fields() {
    let text = serde_json::to_string(&cards()).expect("json");
    assert!(!text.contains("\"tokens\""));
    assert!(!text.contains("\"cost\""));
}
