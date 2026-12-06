import { useCallback, useEffect, useState } from "react";
import { universeBrainEnabled } from "../universe/flags";
import type { SettingsControl, SettingsDocument, SettingsSection, VoicePreview } from "./types";

type Props = {
  search: string;
  envFlag?: string;
};

export function SettingsPage({ search, envFlag }: Props) {
  const universeOn = universeBrainEnabled(search, envFlag);
  const [document, setDocument] = useState<SettingsDocument | null>(null);
  const [status, setStatus] = useState<"loading" | "ready" | "unavailable">("loading");
  const [error, setError] = useState("");
  const [overrides, setOverrides] = useState<Record<string, string>>({});
  const [dirty, setDirty] = useState<Record<string, boolean>>({});
  const [preview, setPreview] = useState<VoicePreview | null>(null);
  const [voiceError, setVoiceError] = useState("");

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const response = await fetch("/v1/settings", { cache: "no-store" });
        if (!response.ok) {
          if (!cancelled) {
            setStatus("unavailable");
            setError("Settings unavailable");
          }
          return;
        }
        const body = (await response.json()) as SettingsDocument;
        if (!cancelled) {
          setDocument(body);
          setStatus("ready");
          setError("");
        }
      } catch {
        if (!cancelled) {
          setStatus("unavailable");
          setError("Settings unavailable");
        }
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  const onChange = useCallback(
    async (sectionId: string, controlId: string, value: string) => {
      const key = `${sectionId}.${controlId}`;
      const nextOverrides = { ...overrides, [key]: value };
      setOverrides(nextOverrides);
      setDirty((current) => ({ ...current, [key]: true }));
      if (sectionId !== "voice") return;
      if (!document) return;
      const pipeline =
        controlId === "pipeline" ? value : shown(document, nextOverrides, "voice", "pipeline");
      const model = shown(document, nextOverrides, "voice", "speech_to_speech_model");
      const payload =
        pipeline === "speech_to_speech" ? { pipeline, model } : { pipeline };
      try {
        const response = await fetch("/v1/settings/voice", {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify(payload),
        });
        const body = (await response.json()) as VoicePreview;
        if (!response.ok || !body.ok) {
          setPreview(null);
          setVoiceError(body.error || "Voice preview failed");
          return;
        }
        setVoiceError("");
        setPreview(body);
      } catch {
        setPreview(null);
        setVoiceError("Voice preview failed");
      }
    },
    [document, overrides],
  );

  const sections = (document?.sections ?? []).map((section) =>
    section.id === "universe" ? withClientPrep(section, universeOn) : section,
  );

  return (
    <main
      className="registry-page settings-page"
      data-page="settings"
      data-status={status}
      data-stage={document?.stage ?? ""}
      data-persisted={document ? String(document.persisted) : ""}
      data-writes-events={document ? String(document.writes_events) : ""}
    >
      <header className="registry-bar">
        <div>
          <h1>Settings</h1>
          <p className="muted">
            Stage 2. A mock control is a documented default. It is not saved and it does not write an
            event.
          </p>
        </div>
        <a href="/">Home</a>
      </header>
      {error ? (
        <p className="registry-error" data-error>
          {error}
        </p>
      ) : null}
      {voiceError ? (
        <p className="registry-error" data-voice-error>
          {voiceError}
        </p>
      ) : null}
      {preview ? (
        <p
          data-voice-preview
          data-persisted={String(preview.persisted)}
          data-writes-events={String(preview.writes_events)}
          data-audio-leaves={preview.audio_leaves_machine ? "true" : "false"}
        >
          Not saved. Resolved model {preview.model}.{" "}
          {preview.audio_leaves_machine
            ? "Audio can leave the machine."
            : "Audio stays on the machine."}
        </p>
      ) : null}
      {sections.map((section) => (
        <section
          key={section.id}
          className="settings-section"
          data-section={section.id}
          data-epic={section.epic}
          aria-label={section.title}
        >
          <h2>
            {section.title} <span className="mono">{section.epic}</span>
          </h2>
          <p className="muted settings-empty">{section.summary}</p>
          {section.id === "plugins" && section.href ? (
            <p className="settings-empty">
              <a href={section.href}>Open runtime registry</a>
            </p>
          ) : null}
          {section.controls.map((control) => {
            const key = `${section.id}.${control.id}`;
            const value = overrides[key] ?? control.value;
            const editable = control.source === "mock" && control.options.length > 0;
            const pipeline = shown(document, overrides, "voice", "pipeline");
            const modelLocked =
              section.id === "voice" &&
              control.id === "speech_to_speech_model" &&
              pipeline !== "speech_to_speech";
            return (
              <article
                key={control.id}
                className="settings-row"
                data-control={control.id}
                data-source={control.source}
                data-value={value}
              >
                <div>
                  <h3>{control.label}</h3>
                  <p className="muted">{control.note}</p>
                  {dirty[key] ? <p data-not-saved>Not saved.</p> : null}
                </div>
                <div className="row-actions">
                  {control.source === "mock" ? <span className="mock-label">MOCK</span> : null}
                  {editable ? (
                    <select
                      aria-label={control.label}
                      value={value}
                      disabled={modelLocked}
                      onChange={(event) => void onChange(section.id, control.id, event.target.value)}
                    >
                      {control.options.map((option) => (
                        <option key={option} value={option}>
                          {optionLabel(option)}
                        </option>
                      ))}
                    </select>
                  ) : (
                    <p className="mono">{value}</p>
                  )}
                </div>
              </article>
            );
          })}
        </section>
      ))}
    </main>
  );
}

function shown(
  document: SettingsDocument | null,
  overrides: Record<string, string>,
  sectionId: string,
  controlId: string,
): string {
  const key = `${sectionId}.${controlId}`;
  if (overrides[key]) return overrides[key];
  const section = document?.sections.find((item) => item.id === sectionId);
  return section?.controls.find((item) => item.id === controlId)?.value ?? "";
}

function withClientPrep(section: SettingsSection, universeOn: boolean): SettingsSection {
  return {
    ...section,
    controls: section.controls.map((control) =>
      control.id === "prep" ? clientPrep(control, universeOn) : control,
    ),
  };
}

function clientPrep(control: SettingsControl, universeOn: boolean): SettingsControl {
  return {
    ...control,
    value: universeOn ? "on" : "off",
    source: "client",
    note: "Read from the page flag. Not saved.",
  };
}

function optionLabel(option: string): string {
  switch (option) {
    case "local":
      return "Local";
    case "cascade":
      return "Cascade";
    case "speech_to_speech":
      return "Speech-to-speech";
    case "manual":
      return "Manual";
    case "assisted":
      return "Assisted";
    case "supervised":
      return "Supervised";
    case "policy_autonomous":
      return "Policy-autonomous";
    case "container":
      return "Container";
    case "firecracker":
      return "Firecracker";
    case "apple_vz":
      return "Apple Virtualization";
    case "off":
      return "Off";
    case "on":
      return "On";
    case "gpt-realtime-2":
      return "gpt-realtime-2";
    case "gemini-3.8-live":
      return "Gemini 3.8 Live";
    case "elevenagents":
      return "ElevenAgents";
    default:
      return option;
  }
}
