//! Acceptance tests for the Stage 2 settings projection.
//!
//! Each test name states its criterion. The document is built in-process.
//! Nothing is saved and no event is appended.

use jarvis_settings::{
    speech_model_ids, speech_to_speech_models, stage2_document, EnterpriseView, SettingSource,
    SettingsDocument, FIRECRACKER_PROVIDER, SECTION_IDS,
};
use jarvis_voice::RETIRED_GEMINI_LIVE_NATIVE_AUDIO;
use jarvis_workspace::{APPLE_VZ_PROVIDER, CONTAINER_PROVIDER_KIND};

fn single_org() -> EnterpriseView {
    EnterpriseView {
        multi_org_rbac: false,
        mode: "single-org",
        default_org_id: "local",
        migration: Some(1),
    }
}

fn document() -> SettingsDocument {
    stage2_document(single_org())
}

fn control<'a>(doc: &'a SettingsDocument, section: &str, id: &str) -> &'a jarvis_settings::Control {
    doc.sections
        .iter()
        .find(|item| item.id == section)
        .unwrap_or_else(|| panic!("missing section {section}"))
        .controls
        .iter()
        .find(|item| item.id == id)
        .unwrap_or_else(|| panic!("missing control {section}.{id}"))
}

/// Stage 2 settings sections are voice, autonomy, gateway, memory, harness, workspaces, plugins, enterprise, mobile, and universe.
#[test]
fn stage2_settings_sections_are_voice_autonomy_gateway_memory_harness_workspaces_plugins_enterprise_mobile_and_universe(
) {
    let doc = document();
    let ids: Vec<&str> = doc
        .sections
        .iter()
        .map(|section| section.id.as_str())
        .collect();
    assert_eq!(ids, SECTION_IDS);
    assert_eq!(doc.stage, "2");
    assert!(!doc.persisted);
    assert!(!doc.writes_events);
}

/// Mock controls are labeled mock, and the enterprise mode is copied from the caller.
#[test]
fn mock_controls_are_labeled_mock_and_enterprise_mode_comes_from_the_caller() {
    let doc = document();
    let mode = control(&doc, "enterprise", "mode");
    assert_eq!(mode.source, SettingSource::Daemon);
    assert_eq!(mode.value, "single-org");
    assert_eq!(control(&doc, "enterprise", "multi_org_rbac").value, "false");
    assert_eq!(control(&doc, "enterprise", "default_org_id").value, "local");
    assert_eq!(control(&doc, "enterprise", "migration").value, "1");
    assert_eq!(
        control(&doc, "enterprise", "roles").source,
        SettingSource::Mock
    );

    let mut mock = 0;
    let mut daemon = 0;
    for section in &doc.sections {
        for item in &section.controls {
            match item.source {
                SettingSource::Mock => mock += 1,
                SettingSource::Daemon => daemon += 1,
            }
        }
    }
    assert!(mock > 0);
    assert_eq!(daemon, 4);

    let multi = stage2_document(EnterpriseView {
        multi_org_rbac: true,
        mode: "multi-org",
        default_org_id: "local",
        migration: None,
    });
    assert_eq!(control(&multi, "enterprise", "mode").value, "multi-org");
    assert_eq!(
        control(&multi, "enterprise", "multi_org_rbac").value,
        "true"
    );
    assert_eq!(
        control(&multi, "enterprise", "migration").value,
        "unavailable"
    );
}

/// Voice defaults are the local pipeline, and no control offers the retired native-audio model.
#[test]
fn voice_defaults_are_the_local_pipeline_and_no_control_offers_the_retired_native_audio_model() {
    let doc = document();
    let pipeline = control(&doc, "voice", "pipeline");
    assert_eq!(pipeline.value, "local");
    assert_eq!(pipeline.options, ["local", "cascade", "speech_to_speech"]);
    assert_eq!(pipeline.source, SettingSource::Mock);
    let models = control(&doc, "voice", "speech_to_speech_model");
    assert_eq!(speech_to_speech_models(), speech_model_ids().as_slice());
    assert_eq!(models.options, speech_model_ids());
    for section in &doc.sections {
        for item in &section.controls {
            assert_ne!(item.value, RETIRED_GEMINI_LIVE_NATIVE_AUDIO);
            assert!(!item
                .options
                .iter()
                .any(|option| option == RETIRED_GEMINI_LIVE_NATIVE_AUDIO));
        }
    }
}

/// Workspace provider options use the container and Apple Virtualization ids.
#[test]
fn workspace_provider_options_use_the_container_and_apple_virtualization_ids() {
    let doc = document();
    let provider = control(&doc, "workspaces", "provider");
    assert_eq!(provider.value, CONTAINER_PROVIDER_KIND);
    assert_eq!(
        provider.options,
        [
            CONTAINER_PROVIDER_KIND,
            FIRECRACKER_PROVIDER,
            APPLE_VZ_PROVIDER
        ]
    );
    assert!(provider.note.contains("not linked"));
    assert_eq!(provider.source, SettingSource::Mock);
}

/// The gray rollout value is the documented default share, not a measured rate.
#[test]
fn gray_rollout_is_the_documented_default_share_and_not_a_measured_rate() {
    let doc = document();
    let rollout = control(&doc, "harness", "gray_rollout");
    assert_eq!(rollout.value, "50");
    assert!(rollout.note.contains("Not a live rollout"));
    assert!(rollout.note.contains("not a measured rate"));
    assert_eq!(control(&doc, "gateway", "budget").value, "unset");
    assert!(control(&doc, "gateway", "credentials")
        .value
        .contains("not entered"));
}

/// Plugins point at the runtime registry and stay a separate marketplace.
#[test]
fn plugins_point_at_the_runtime_registry_and_keep_the_marketplace_separate() {
    let doc = document();
    let plugins = doc
        .sections
        .iter()
        .find(|section| section.id == "plugins")
        .expect("plugins");
    assert_eq!(plugins.href.as_deref(), Some("/registry"));
    assert_eq!(
        control(&doc, "plugins", "marketplace").value,
        "separate from the runtime registry"
    );
}
