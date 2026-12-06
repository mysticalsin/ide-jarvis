//! Voice provider trait (ADR-009, PRD M14 / FR-14.1) and a MOCK voice channel.
//!
//! Settings pick the pipeline and, for speech-to-speech, the model. Call sites
//! keep using [`resolve`]. [`channel`] maps text onto the palette and onto
//! board and control hooks. This crate does not open sockets, read credentials,
//! read a microphone, or write the event log.

#![forbid(unsafe_code)]

pub mod channel;

use serde::{Deserialize, Serialize};
use std::fmt;

/// OpenAI speech-to-speech model named in the PRD.
pub const GPT_REALTIME_2: &str = "gpt-realtime-2";

/// Gemini 3.8 Live model id (`gemini-3.8-live`).
pub const GEMINI_3_8_LIVE: &str = "gemini-3.8-live";

/// Config id for ElevenLabs ElevenAgents.
///
/// ElevenAgents is the product in the PRD, not an ElevenLabs `realtime_model`
/// slug. The conversation socket is [`ELEVEN_AGENTS_CONVERSATION_URL`].
pub const ELEVEN_AGENTS: &str = "elevenagents";

/// ElevenAgents conversation websocket from the PRD. Not a credential.
pub const ELEVEN_AGENTS_CONVERSATION_URL: &str = "wss://api.elevenlabs.io/v1/convai/conversation";

/// Google discontinued this native-audio model on 2026-12-13. Never a target.
pub const RETIRED_GEMINI_LIVE_NATIVE_AUDIO: &str = "gemini-live-2.5-flash-native-audio";

/// Speech-to-speech models settings may name. The retired native-audio id is absent.
pub const SPEECH_TO_SPEECH_MODELS: [&str; 3] = [GPT_REALTIME_2, GEMINI_3_8_LIVE, ELEVEN_AGENTS];

/// Local pipeline engines: WhisperKit STT and Kokoro TTS. No audio leaves the machine.
pub const LOCAL_MODEL: &str = "whisperkit+kokoro";

/// Cascade pipeline: cloud STT `gpt-realtime-whisper` plus ElevenLabs TTS.
pub const CASCADE_MODEL: &str = "gpt-realtime-whisper+elevenlabs";

/// The three voice pipelines. Settings choose one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoicePipeline {
    Local,
    Cascade,
    SpeechToSpeech,
}

impl VoicePipeline {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Cascade => "cascade",
            Self::SpeechToSpeech => "speech_to_speech",
        }
    }
}

impl fmt::Display for VoicePipeline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Settings that pick the pipeline and, when the pipeline has a model choice, the model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoiceConfig {
    pub pipeline: VoicePipeline,
    /// Required for [`VoicePipeline::SpeechToSpeech`]. Local and cascade accept
    /// only their documented id, or omit the field to use that default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// Why settings could not be turned into a provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceConfigError {
    /// The configured id is `gemini-live-2.5-flash-native-audio` or a path to it.
    RetiredModel {
        model: String,
    },
    ModelRequired {
        pipeline: VoicePipeline,
    },
    ModelNotAllowed {
        pipeline: VoicePipeline,
        model: String,
    },
    InvalidConfig {
        message: String,
    },
}

impl fmt::Display for VoiceConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RetiredModel { model } => write!(
                f,
                "retired model {model} is not a voice target ({RETIRED_GEMINI_LIVE_NATIVE_AUDIO} discontinued 2026-12-13)"
            ),
            Self::ModelRequired { pipeline } => {
                write!(f, "{pipeline} requires a model")
            }
            Self::ModelNotAllowed { pipeline, model } => {
                let allowed = allowed_models(*pipeline).join(", ");
                write!(f, "{pipeline} model `{model}` is not allowed; allowed: {allowed}")
            }
            Self::InvalidConfig { message } => write!(f, "invalid voice config: {message}"),
        }
    }
}

impl std::error::Error for VoiceConfigError {}

/// Provider selected by settings. Adapters do not write events.
pub trait VoiceProvider: Send + Sync {
    fn id(&self) -> &str;
    fn pipeline(&self) -> VoicePipeline;
    /// Model id taken from config (or the pipeline default when settings omit it).
    fn model_id(&self) -> &str;
    /// FR-14.7: the local pipeline keeps audio on the machine.
    fn audio_leaves_machine(&self) -> bool;
}

/// Local pipeline: WhisperKit STT, the text model, Kokoro TTS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalVoice {
    model_id: String,
}

/// Cascade pipeline: cloud STT, the text model, ElevenLabs TTS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CascadeVoice {
    model_id: String,
}

/// Speech-to-speech pipeline. The model id is the one settings named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeechToSpeechVoice {
    model_id: String,
}

impl SpeechToSpeechVoice {
    /// Socket the PRD names for this model. Other models have no URL in the PRD.
    pub fn conversation_endpoint(&self) -> Option<&'static str> {
        if self.model_id == ELEVEN_AGENTS {
            Some(ELEVEN_AGENTS_CONVERSATION_URL)
        } else {
            None
        }
    }
}

/// The provider [`resolve`] built. Each arm implements [`VoiceProvider`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenedVoice {
    Local(LocalVoice),
    Cascade(CascadeVoice),
    SpeechToSpeech(SpeechToSpeechVoice),
}

impl OpenedVoice {
    pub fn as_provider(&self) -> &dyn VoiceProvider {
        match self {
            Self::Local(voice) => voice,
            Self::Cascade(voice) => voice,
            Self::SpeechToSpeech(voice) => voice,
        }
    }
}

impl VoiceProvider for OpenedVoice {
    fn id(&self) -> &str {
        self.as_provider().id()
    }

    fn pipeline(&self) -> VoicePipeline {
        self.as_provider().pipeline()
    }

    fn model_id(&self) -> &str {
        self.as_provider().model_id()
    }

    fn audio_leaves_machine(&self) -> bool {
        self.as_provider().audio_leaves_machine()
    }
}

impl VoiceProvider for LocalVoice {
    fn id(&self) -> &str {
        "local"
    }

    fn pipeline(&self) -> VoicePipeline {
        VoicePipeline::Local
    }

    fn model_id(&self) -> &str {
        &self.model_id
    }

    fn audio_leaves_machine(&self) -> bool {
        false
    }
}

impl VoiceProvider for CascadeVoice {
    fn id(&self) -> &str {
        "cascade"
    }

    fn pipeline(&self) -> VoicePipeline {
        VoicePipeline::Cascade
    }

    fn model_id(&self) -> &str {
        &self.model_id
    }

    fn audio_leaves_machine(&self) -> bool {
        true
    }
}

impl VoiceProvider for SpeechToSpeechVoice {
    fn id(&self) -> &str {
        "speech-to-speech"
    }

    fn pipeline(&self) -> VoicePipeline {
        VoicePipeline::SpeechToSpeech
    }

    fn model_id(&self) -> &str {
        &self.model_id
    }

    fn audio_leaves_machine(&self) -> bool {
        true
    }
}

/// Parse settings JSON into [`VoiceConfig`].
pub fn config_from_json(text: &str) -> Result<VoiceConfig, VoiceConfigError> {
    serde_json::from_str(text).map_err(|err| VoiceConfigError::InvalidConfig {
        message: err.to_string(),
    })
}

/// Build the provider settings asked for.
///
/// The retired native-audio model is refused on every pipeline. Speech-to-speech
/// accepts only [`SPEECH_TO_SPEECH_MODELS`].
pub fn resolve(config: &VoiceConfig) -> Result<OpenedVoice, VoiceConfigError> {
    let model = normalize_model(config.model.as_deref());
    if let Some(model) = model.as_deref() {
        if is_retired(model) {
            return Err(VoiceConfigError::RetiredModel {
                model: model.to_string(),
            });
        }
    }

    match config.pipeline {
        VoicePipeline::Local => {
            let model_id = match model {
                None => LOCAL_MODEL.to_string(),
                Some(model) if model == LOCAL_MODEL => model,
                Some(model) => {
                    return Err(VoiceConfigError::ModelNotAllowed {
                        pipeline: VoicePipeline::Local,
                        model,
                    });
                }
            };
            Ok(OpenedVoice::Local(LocalVoice { model_id }))
        }
        VoicePipeline::Cascade => {
            let model_id = match model {
                None => CASCADE_MODEL.to_string(),
                Some(model) if model == CASCADE_MODEL => model,
                Some(model) => {
                    return Err(VoiceConfigError::ModelNotAllowed {
                        pipeline: VoicePipeline::Cascade,
                        model,
                    });
                }
            };
            Ok(OpenedVoice::Cascade(CascadeVoice { model_id }))
        }
        VoicePipeline::SpeechToSpeech => {
            let Some(model) = model else {
                return Err(VoiceConfigError::ModelRequired {
                    pipeline: VoicePipeline::SpeechToSpeech,
                });
            };
            if !SPEECH_TO_SPEECH_MODELS.contains(&model.as_str()) {
                return Err(VoiceConfigError::ModelNotAllowed {
                    pipeline: VoicePipeline::SpeechToSpeech,
                    model,
                });
            }
            Ok(OpenedVoice::SpeechToSpeech(SpeechToSpeechVoice {
                model_id: model,
            }))
        }
    }
}

/// Parse settings JSON and build the provider.
pub fn resolve_json(text: &str) -> Result<OpenedVoice, VoiceConfigError> {
    resolve(&config_from_json(text)?)
}

fn normalize_model(model: Option<&str>) -> Option<String> {
    model
        .map(str::trim)
        .filter(|model| !model.is_empty())
        .map(str::to_string)
}

fn is_retired(model: &str) -> bool {
    let tail = model.rsplit(['/', ':']).next().unwrap_or(model);
    tail.eq_ignore_ascii_case(RETIRED_GEMINI_LIVE_NATIVE_AUDIO)
}

fn allowed_models(pipeline: VoicePipeline) -> Vec<&'static str> {
    match pipeline {
        VoicePipeline::Local => vec![LOCAL_MODEL],
        VoicePipeline::Cascade => vec![CASCADE_MODEL],
        VoicePipeline::SpeechToSpeech => SPEECH_TO_SPEECH_MODELS.to_vec(),
    }
}
