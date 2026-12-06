export type SettingSource = "mock" | "daemon" | "client";

export type SettingsControl = {
  id: string;
  label: string;
  value: string;
  options: string[];
  source: SettingSource;
  note: string;
};

export type SettingsSection = {
  id: string;
  epic: string;
  title: string;
  summary: string;
  href?: string;
  controls: SettingsControl[];
};

export type SettingsDocument = {
  stage: string;
  persisted: boolean;
  writes_events: boolean;
  sections: SettingsSection[];
};

export type VoicePreview = {
  ok: boolean;
  persisted: boolean;
  writes_events: boolean;
  pipeline: string;
  model: string;
  audio_leaves_machine: boolean;
  error?: string;
};
