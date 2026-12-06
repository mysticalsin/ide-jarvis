//! Acceptance tests for the voice provider trait and config selection.
//!
//! Each test names the criterion it checks. Nothing here opens a socket or
//! presents a live voice session as running.

use jarvis_voice::{
    config_from_json, resolve, resolve_json, VoiceConfig, VoiceConfigError, VoicePipeline,
    VoiceProvider, CASCADE_MODEL, ELEVEN_AGENTS, ELEVEN_AGENTS_CONVERSATION_URL, GEMINI_3_8_LIVE,
    GPT_REALTIME_2, LOCAL_MODEL, RETIRED_GEMINI_LIVE_NATIVE_AUDIO, SPEECH_TO_SPEECH_MODELS,
};

/// ADR-009: `VoiceProvider` with Local, Cascade, and Speech-to-speech, chosen in settings (FR-14.1).
#[test]
fn voice_provider_trait_config_selects_local_cascade_and_speech_to_speech() {
    let cases = [
        (
            r#"{"pipeline":"local"}"#,
            VoicePipeline::Local,
            "local",
            LOCAL_MODEL,
            false,
        ),
        (
            r#"{"pipeline":"cascade"}"#,
            VoicePipeline::Cascade,
            "cascade",
            CASCADE_MODEL,
            true,
        ),
        (
            r#"{"pipeline":"speech_to_speech","model":"gpt-realtime-2"}"#,
            VoicePipeline::SpeechToSpeech,
            "speech-to-speech",
            GPT_REALTIME_2,
            true,
        ),
    ];

    let mut providers: Vec<Box<dyn VoiceProvider>> = Vec::new();
    for (json, pipeline, id, model, audio_leaves) in cases {
        let opened = resolve_json(json).expect(json);
        let provider = opened.as_provider();
        assert_eq!(provider.pipeline(), pipeline, "{json}");
        assert_eq!(provider.id(), id, "{json}");
        assert_eq!(provider.model_id(), model, "{json}");
        assert_eq!(provider.audio_leaves_machine(), audio_leaves, "{json}");
        providers.push(Box::new(opened));
    }

    assert_eq!(providers.len(), 3);
    assert_eq!(providers[0].pipeline(), VoicePipeline::Local);
    assert_eq!(providers[1].pipeline(), VoicePipeline::Cascade);
    assert_eq!(providers[2].pipeline(), VoicePipeline::SpeechToSpeech);
}

/// FR-14.1: speech-to-speech model is gpt-realtime-2, Gemini 3.8 Live, or ElevenAgents, from config.
#[test]
fn speech_to_speech_config_picks_gpt_realtime_2_gemini_3_8_live_or_elevenagents() {
    assert_eq!(
        SPEECH_TO_SPEECH_MODELS,
        [GPT_REALTIME_2, GEMINI_3_8_LIVE, ELEVEN_AGENTS]
    );
    assert_eq!(GPT_REALTIME_2, "gpt-realtime-2");
    assert_eq!(GEMINI_3_8_LIVE, "gemini-3.8-live");
    assert_eq!(ELEVEN_AGENTS, "elevenagents");
    for model in SPEECH_TO_SPEECH_MODELS {
        assert_ne!(model, RETIRED_GEMINI_LIVE_NATIVE_AUDIO);
    }

    for model in SPEECH_TO_SPEECH_MODELS {
        let opened = resolve(&VoiceConfig {
            pipeline: VoicePipeline::SpeechToSpeech,
            model: Some((*model).to_string()),
        })
        .expect(model);
        let provider = opened.as_provider();
        assert_eq!(provider.pipeline(), VoicePipeline::SpeechToSpeech);
        assert_eq!(provider.model_id(), model);
        assert_eq!(provider.id(), "speech-to-speech");
    }
}

/// The same resolver serves every allowed speech model; the id comes from config.
#[test]
fn switching_speech_model_is_a_config_change() {
    let gpt = resolve_json(r#"{"pipeline":"speech_to_speech","model":"gpt-realtime-2"}"#).unwrap();
    let gemini =
        resolve_json(r#"{"pipeline":"speech_to_speech","model":"gemini-3.8-live"}"#).unwrap();
    let eleven = resolve_json(r#"{"pipeline":"speech_to_speech","model":"elevenagents"}"#).unwrap();

    assert_eq!(gpt.as_provider().model_id(), "gpt-realtime-2");
    assert_eq!(gemini.as_provider().model_id(), "gemini-3.8-live");
    assert_eq!(eleven.as_provider().model_id(), "elevenagents");
    assert!(gpt.audio_leaves_machine());
    assert!(gemini.audio_leaves_machine());
    assert!(eleven.audio_leaves_machine());
}

/// ElevenAgents uses the conversation websocket named in the PRD.
#[test]
fn elevenagents_conversation_endpoint_is_the_prd_websocket() {
    let opened = resolve_json(r#"{"pipeline":"speech_to_speech","model":"elevenagents"}"#).unwrap();
    let jarvis_voice::OpenedVoice::SpeechToSpeech(voice) = &opened else {
        panic!("elevenagents must resolve to speech-to-speech");
    };
    assert_eq!(
        voice.conversation_endpoint(),
        Some(ELEVEN_AGENTS_CONVERSATION_URL)
    );
    assert_eq!(
        ELEVEN_AGENTS_CONVERSATION_URL,
        "wss://api.elevenlabs.io/v1/convai/conversation"
    );

    for model in [GPT_REALTIME_2, GEMINI_3_8_LIVE] {
        let opened = resolve(&VoiceConfig {
            pipeline: VoicePipeline::SpeechToSpeech,
            model: Some((*model).to_string()),
        })
        .unwrap();
        let jarvis_voice::OpenedVoice::SpeechToSpeech(voice) = &opened else {
            panic!("{model} must resolve to speech-to-speech");
        };
        assert_eq!(voice.conversation_endpoint(), None, "{model}");
    }
}

/// Never target `gemini-live-2.5-flash-native-audio` (discontinued 2026-12-13).
#[test]
fn gemini_live_2_5_flash_native_audio_is_rejected() {
    let retired = RETIRED_GEMINI_LIVE_NATIVE_AUDIO;
    assert_eq!(retired, "gemini-live-2.5-flash-native-audio");

    let submitted = [
        retired,
        "  Gemini-Live-2.5-Flash-Native-Audio  ",
        "models/gemini-live-2.5-flash-native-audio",
        "google/gemini-live-2.5-flash-native-audio",
    ];
    let pipelines = [
        VoicePipeline::Local,
        VoicePipeline::Cascade,
        VoicePipeline::SpeechToSpeech,
    ];

    for pipeline in pipelines {
        for model in submitted {
            let err = resolve(&VoiceConfig {
                pipeline,
                model: Some(model.to_string()),
            })
            .expect_err(model);
            let message = err.to_string();
            assert!(
                message.contains(RETIRED_GEMINI_LIVE_NATIVE_AUDIO),
                "{message}"
            );
            let VoiceConfigError::RetiredModel { model: got } = err else {
                panic!("{pipeline} {model}: {message}");
            };
            assert_eq!(got, model.trim());
        }
    }
}

/// A speech-to-speech id outside the three targets is refused.
#[test]
fn unknown_speech_model_is_not_allowed() {
    let err =
        resolve_json(r#"{"pipeline":"speech_to_speech","model":"gemini-2.5-flash"}"#).unwrap_err();
    assert_eq!(
        err,
        VoiceConfigError::ModelNotAllowed {
            pipeline: VoicePipeline::SpeechToSpeech,
            model: "gemini-2.5-flash".into(),
        }
    );
}

/// Speech-to-speech without a model does not guess one.
#[test]
fn speech_to_speech_requires_a_configured_model() {
    let err = resolve(&VoiceConfig {
        pipeline: VoicePipeline::SpeechToSpeech,
        model: None,
    })
    .unwrap_err();
    assert_eq!(
        err,
        VoiceConfigError::ModelRequired {
            pipeline: VoicePipeline::SpeechToSpeech,
        }
    );

    let blank = resolve_json(r#"{"pipeline":"speech_to_speech","model":"   "}"#).unwrap_err();
    assert_eq!(
        blank,
        VoiceConfigError::ModelRequired {
            pipeline: VoicePipeline::SpeechToSpeech,
        }
    );
}

/// FR-14.7: the local pipeline does not send audio off the machine.
#[test]
fn local_pipeline_audio_stays_on_the_machine() {
    let opened = resolve_json(r#"{"pipeline":"local"}"#).unwrap();
    assert_eq!(opened.pipeline(), VoicePipeline::Local);
    assert_eq!(opened.model_id(), LOCAL_MODEL);
    assert!(!opened.audio_leaves_machine());

    let explicit = resolve(&VoiceConfig {
        pipeline: VoicePipeline::Local,
        model: Some(LOCAL_MODEL.into()),
    })
    .unwrap();
    assert!(!explicit.audio_leaves_machine());

    let cloud_on_local = resolve(&VoiceConfig {
        pipeline: VoicePipeline::Local,
        model: Some(GPT_REALTIME_2.into()),
    })
    .unwrap_err();
    assert_eq!(
        cloud_on_local,
        VoiceConfigError::ModelNotAllowed {
            pipeline: VoicePipeline::Local,
            model: GPT_REALTIME_2.into(),
        }
    );
}

/// Cascade stays on its documented cloud STT and ElevenLabs TTS pair.
#[test]
fn cascade_config_uses_gpt_realtime_whisper_and_elevenlabs() {
    let opened = resolve_json(r#"{"pipeline":"cascade"}"#).unwrap();
    assert_eq!(opened.id(), "cascade");
    assert_eq!(opened.model_id(), "gpt-realtime-whisper+elevenlabs");
    assert_eq!(CASCADE_MODEL, "gpt-realtime-whisper+elevenlabs");
    assert!(opened.audio_leaves_machine());

    let speech_model =
        resolve_json(r#"{"pipeline":"cascade","model":"gpt-realtime-2"}"#).unwrap_err();
    assert!(matches!(
        speech_model,
        VoiceConfigError::ModelNotAllowed {
            pipeline: VoicePipeline::Cascade,
            ..
        }
    ));
}

/// Settings JSON round-trips and a bad document fails closed.
#[test]
fn voice_config_json_round_trip_and_invalid_json_fails() {
    let config =
        config_from_json(r#"{"pipeline":"speech_to_speech","model":"gemini-3.8-live"}"#).unwrap();
    assert_eq!(
        config,
        VoiceConfig {
            pipeline: VoicePipeline::SpeechToSpeech,
            model: Some(GEMINI_3_8_LIVE.into()),
        }
    );
    let encoded = serde_json::to_string(&config).unwrap();
    assert_eq!(config_from_json(&encoded).unwrap(), config);

    let err = config_from_json("{").unwrap_err();
    assert!(matches!(err, VoiceConfigError::InvalidConfig { .. }));

    let unknown = config_from_json(r#"{"pipeline":"local","secret":"nope"}"#).unwrap_err();
    assert!(matches!(unknown, VoiceConfigError::InvalidConfig { .. }));
}
