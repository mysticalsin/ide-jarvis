import { useCallback, useEffect, useState, type FormEvent } from "react";
import { showToast } from "../chrome/Toast";
import { openWelcome, PROVIDERS_CHANGED_EVENT } from "../onboarding/WelcomeFlow";

type LlmProtocol = "openai_compatible" | "anthropic" | "google_gemini" | "ollama";
type AuthMode = "keychain" | "env_var" | "none";

interface LlmProvider {
  id: string;
  name: string;
  protocol: LlmProtocol;
  family: string;
  base_url: string;
  default_model: string;
  models: string[];
  auth_mode: AuthMode;
  api_key_env: string;
  headers: Record<string, string>;
  is_default: boolean;
  has_credential: boolean;
  credential_source: string;
}

interface LlmPreset {
  id: string;
  name: string;
  protocol: LlmProtocol;
  family: string;
  base_url: string;
  default_model: string;
  auth_mode: AuthMode;
  api_key_env: string;
  models: string[];
  note: string;
}

interface TestResult {
  ok: boolean;
  status_code?: number;
  latency_ms?: number;
  discovered_models: string[];
  error?: string;
}

interface ChatReply {
  provider_id: string;
  provider_name: string;
  protocol: string;
  model: string;
  text: string;
  latency_ms: number;
  usage: { tokens_in: number | null; tokens_out: number | null };
  scrubbed_secrets: number;
}

const PROTOCOLS: ReadonlyArray<{ value: LlmProtocol; label: string }> = [
  { value: "openai_compatible", label: "OpenAI-compatible (/chat/completions)" },
  { value: "anthropic", label: "Anthropic (/v1/messages)" },
  { value: "google_gemini", label: "Google Gemini (generateContent)" },
  { value: "ollama", label: "Ollama (/api/chat)" },
];

const FAMILIES = ["open_ai", "anthropic", "google", "local", "other"] as const;

/** P0-4: presets offered as one-click form fills in the "no provider" empty state. */
const EMPTY_STATE_PRESETS = ["openai", "anthropic", "google-gemini", "ollama"] as const;

function projectFromSearch(search: string): string {
  return new URLSearchParams(search).get("project") || "jarvis";
}

function slugify(value: string): string {
  return value
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "")
    .slice(0, 64);
}

function splitCsv(raw: string): string[] {
  return raw
    .split(",")
    .map((item) => item.trim())
    .filter((item) => item.length > 0);
}

function protocolLabel(protocol: LlmProtocol): string {
  switch (protocol) {
    case "openai_compatible":
      return "OpenAI-compat";
    case "anthropic":
      return "Anthropic";
    case "google_gemini":
      return "Gemini";
    case "ollama":
      return "Ollama";
  }
}

function familyDisplay(family: string): string {
  switch (family) {
    case "open_ai":
      return "OpenAI";
    case "anthropic":
      return "Anthropic";
    case "google":
      return "Google";
    case "local":
      return "Local";
    case "other":
      return "Other";
    default:
      return family;
  }
}

function credentialSourceDisplay(source: string): string {
  switch (source) {
    case "keychain":
      return "OS Keychain";
    case "session_memory":
      return "Session memory";
    case "env_var":
      return "Env var";
    case "none":
      return "Local (no key)";
    default:
      return source.replace(/_/g, " ");
  }
}

export function ModelsPage({ search }: { search: string }) {
  const project = projectFromSearch(search);
  const [status, setStatus] = useState<"loading" | "ready" | "unavailable">("loading");
  const [providers, setProviders] = useState<LlmProvider[]>([]);
  const [presets, setPresets] = useState<LlmPreset[]>([]);
  const [keychainLabel, setKeychainLabel] = useState("");
  const [loadError, setLoadError] = useState<string | null>(null);

  // Form state
  const [editingId, setEditingId] = useState<string | null>(null);
  const [id, setId] = useState("openai");
  const [name, setName] = useState("OpenAI");
  const [protocol, setProtocol] = useState<LlmProtocol>("openai_compatible");
  const [family, setFamily] = useState("open_ai");
  const [baseUrl, setBaseUrl] = useState("https://api.openai.com/v1");
  const [defaultModel, setDefaultModel] = useState("gpt-5.4");
  const [extraModels, setExtraModels] = useState("gpt-5-mini, o3");
  const [authMode, setAuthMode] = useState<AuthMode>("keychain");
  const [apiKey, setApiKey] = useState("");
  const [apiKeyEnv, setApiKeyEnv] = useState("OPENAI_API_KEY");
  const [isDefault, setIsDefault] = useState(true);
  const [saving, setSaving] = useState(false);
  const [saveMessage, setSaveMessage] = useState<string | null>(null);
  const [saveError, setSaveError] = useState<string | null>(null);

  // Live probe state
  const [testingId, setTestingId] = useState<string | null>(null);
  const [testResults, setTestResults] = useState<Record<string, TestResult>>({});

  // Live Playground state
  const [chatProviderId, setChatProviderId] = useState("");
  const [chatModel, setChatModel] = useState("");
  const [chatSystem, setChatSystem] = useState("You are a concise, precise engineering assistant.");
  const [chatPrompt, setChatPrompt] = useState("");
  const [scrubSecrets, setScrubSecrets] = useState(true);
  const [chatLoading, setChatLoading] = useState(false);
  const [chatReply, setChatReply] = useState<ChatReply | null>(null);
  const [chatError, setChatError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const response = await fetch("/v1/llm/providers", { cache: "no-store" });
      if (!response.ok) {
        setStatus("unavailable");
        setLoadError(`jarvisd returned ${response.status}`);
        return;
      }
      const body = (await response.json()) as {
        providers: LlmProvider[];
        presets: LlmPreset[];
        keychain?: string;
      };
      setProviders(body.providers ?? []);
      setPresets(body.presets ?? []);
      setKeychainLabel(body.keychain ?? "");
      setStatus("ready");
      setLoadError(null);
      setChatProviderId((current) => {
        if (current && body.providers.some((p) => p.id === current)) return current;
        return body.providers.find((p) => p.is_default)?.id ?? body.providers[0]?.id ?? "";
      });
    } catch (err) {
      setStatus("unavailable");
      setLoadError(err instanceof Error ? err.message : "jarvisd is not reachable");
    }
  }, []);

  useEffect(() => {
    void load();
    const reload = () => void load();
    window.addEventListener(PROVIDERS_CHANGED_EVENT, reload);
    return () => window.removeEventListener(PROVIDERS_CHANGED_EVENT, reload);
  }, [load]);

  const activeChatProvider = providers.find((p) => p.id === chatProviderId) ?? null;

  useEffect(() => {
    if (!activeChatProvider) {
      setChatModel("");
      return;
    }
    setChatModel((current) =>
      current && activeChatProvider.models.includes(current)
        ? current
        : activeChatProvider.default_model,
    );
  }, [activeChatProvider]);

  function applyPreset(preset: LlmPreset) {
    setEditingId(null);
    setId(preset.id);
    setName(preset.name);
    setProtocol(preset.protocol);
    setFamily(preset.family);
    setBaseUrl(preset.base_url);
    setDefaultModel(preset.default_model);
    setExtraModels(preset.models.filter((m) => m !== preset.default_model).join(", "));
    setAuthMode(preset.auth_mode);
    setApiKey("");
    setApiKeyEnv(preset.api_key_env);
    setIsDefault(providers.length === 0);
    setSaveError(null);
    setSaveMessage(null);
  }

  function editProvider(provider: LlmProvider) {
    setEditingId(provider.id);
    setId(provider.id);
    setName(provider.name);
    setProtocol(provider.protocol);
    setFamily(provider.family);
    setBaseUrl(provider.base_url);
    setDefaultModel(provider.default_model);
    setExtraModels(provider.models.filter((m) => m !== provider.default_model).join(", "));
    setAuthMode(provider.auth_mode);
    setApiKey("");
    setApiKeyEnv(provider.api_key_env);
    setIsDefault(provider.is_default);
    setSaveError(null);
    setSaveMessage(null);
  }

  function cancelEdit() {
    setEditingId(null);
    const first = presets[0];
    if (first) {
      applyPreset(first);
    } else {
      setId("openai");
      setName("OpenAI");
      setApiKey("");
    }
  }

  async function onSave(event: FormEvent) {
    event.preventDefault();
    setSaving(true);
    setSaveError(null);
    setSaveMessage(null);
    const cleanId = slugify(id || name);
    try {
      const response = await fetch("/v1/llm/providers", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          id: cleanId,
          name: name.trim(),
          protocol,
          family,
          base_url: baseUrl.trim(),
          default_model: defaultModel.trim(),
          models: splitCsv(extraModels),
          auth_mode: authMode,
          api_key_env: apiKeyEnv.trim(),
          api_key: apiKey.trim() || undefined,
          is_default: isDefault,
        }),
      });
      const body = (await response.json().catch(() => ({}))) as {
        provider?: LlmProvider;
        error?: string;
      };
      if (!response.ok || !body.provider) {
        setSaveError(body.error ?? `save failed (${response.status})`);
        return;
      }
      setApiKey("");
      setEditingId(null);
      setSaveMessage(
        `Connected "${body.provider.name}" (${body.provider.default_model}) — available in Playground, Agent Builder, and Factory Studio.`,
      );
      setChatProviderId(body.provider.id);
      await load();
    } catch (err) {
      setSaveError(err instanceof Error ? err.message : "could not reach jarvisd");
    } finally {
      setSaving(false);
    }
  }

  async function onTest(providerId: string) {
    setTestingId(providerId);
    try {
      const response = await fetch(`/v1/llm/providers/${encodeURIComponent(providerId)}/test`, {
        method: "POST",
      });
      const body = (await response.json()) as TestResult;
      setTestResults((current) => ({ ...current, [providerId]: body }));
      if (body.ok) await load();
    } catch (err) {
      setTestResults((current) => ({
        ...current,
        [providerId]: {
          ok: false,
          discovered_models: [],
          error: err instanceof Error ? err.message : "test failed",
        },
      }));
    } finally {
      setTestingId(null);
    }
  }

  async function onSetDefault(provider: LlmProvider) {
    await fetch("/v1/llm/providers", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        id: provider.id,
        name: provider.name,
        protocol: provider.protocol,
        family: provider.family,
        base_url: provider.base_url,
        default_model: provider.default_model,
        models: provider.models,
        auth_mode: provider.auth_mode,
        api_key_env: provider.api_key_env,
        headers: provider.headers,
        is_default: true,
      }),
    });
    await load();
  }

  async function onDelete(providerId: string) {
    const removed = providers.find((p) => p.id === providerId) ?? null;
    const response = await fetch(`/v1/llm/providers/${encodeURIComponent(providerId)}`, {
      method: "DELETE",
    });
    if (!response.ok) {
      showToast({ message: `Could not delete ${removed?.name ?? providerId} (${response.status})`, tone: "error", kind: "llm-provider-delete" });
      return;
    }
    if (removed) {
      showToast({
        message: `Deleted ${removed.name}`,
        kind: "llm-provider-delete",
        detail:
          removed.auth_mode === "keychain"
            ? "Undo restores the connection settings, not the secret. A key kept in session memory must be re-entered."
            : undefined,
        undo: {
          run: async () => {
            // Re-upsert the saved config. The API key is never sent back to the browser,
            // so it cannot be restored from here.
            const restore = await fetch("/v1/llm/providers", {
              method: "POST",
              headers: { "content-type": "application/json" },
              body: JSON.stringify({
                id: removed.id,
                name: removed.name,
                protocol: removed.protocol,
                family: removed.family,
                base_url: removed.base_url,
                default_model: removed.default_model,
                models: removed.models,
                auth_mode: removed.auth_mode,
                api_key_env: removed.api_key_env,
                headers: removed.headers,
                is_default: removed.is_default,
              }),
            });
            const body = (await restore.json().catch(() => ({}))) as { provider?: LlmProvider; error?: string };
            if (!restore.ok || !body.provider) throw new Error(body.error ?? `Restore failed (${restore.status})`);
            await load();
            return body.provider.has_credential || body.provider.auth_mode === "none"
              ? `Restored ${body.provider.name}`
              : `Restored ${body.provider.name} — re-enter its API key`;
          },
        },
      });
    }
    if (editingId === providerId) setEditingId(null);
    setTestResults((current) => {
      const next = { ...current };
      delete next[providerId];
      return next;
    });
    await load();
  }

  async function submitChat() {
    if (!chatProviderId || !chatPrompt.trim() || chatLoading) return;
    setChatLoading(true);
    setChatError(null);
    setChatReply(null);
    try {
      const response = await fetch("/v1/llm/chat", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          provider_id: chatProviderId,
          model: chatModel || undefined,
          system: chatSystem.trim() || undefined,
          prompt: chatPrompt.trim(),
          scrub_secrets: scrubSecrets,
        }),
      });
      const body = (await response.json().catch(() => ({}))) as ChatReply & { error?: string };
      if (!response.ok) {
        setChatError(body.error ?? `chat failed (${response.status})`);
        return;
      }
      setChatReply(body);
    } catch (err) {
      setChatError(err instanceof Error ? err.message : "chat request failed");
    } finally {
      setChatLoading(false);
    }
  }

  async function onChat(event: FormEvent) {
    event.preventDefault();
    await submitChat();
  }

  return (
    <main className="models-page" data-page="models" data-status={status}>
      <header className="agent-roster-bar">
        <div>
          <h1>Models &amp; LLMs</h1>
          <p className="muted">
            Connect any LLM via OpenAI-compatible API, Anthropic, Google Gemini, or local Ollama. API keys stay in your{" "}
            <span className="mono">{keychainLabel === "os" ? "OS Keychain" : "session memory / env"}</span> and are never saved in plaintext.
          </p>
        </div>
        <div className="agent-roster-actions">
          <a className="btn-link" href={`/roster?project=${encodeURIComponent(project)}#builder`}>
            Agent Builder →
          </a>
          <a className="btn-link" href={`/factory?project=${encodeURIComponent(project)}`}>
            Factory Studio →
          </a>
        </div>
      </header>

      {status === "unavailable" ? (
        <p className="registry-error" data-models-error="">
          LLM hub unavailable: {loadError ?? "jarvisd did not answer"}.
        </p>
      ) : null}

      {status === "ready" ? (
        <>
          <section className="models-presets-bar" aria-label="LLM provider presets">
            <span className="agent-dock-title">1-click presets — connect any provider</span>
            <div className="builder-presets models-preset-grid">
              {presets.map((preset) => (
                <button
                  key={preset.id}
                  type="button"
                  className={!editingId && id === preset.id ? "preset-chip preset-chip-on" : "preset-chip"}
                  data-llm-preset={preset.id}
                  title={preset.note}
                  onClick={() => applyPreset(preset)}
                >
                  {preset.name}
                </button>
              ))}
            </div>
          </section>

          <section className="builder-studio">
            <div className="builder-column">
              <div className="builder-head">
                <div>
                  <h2>{editingId ? `Editing ${name || editingId}` : "Connect an LLM provider"}</h2>
                  <p className="muted">
                    Works with hosted APIs, OpenRouter, LiteLLM, vLLM, Azure, LM Studio, Ollama, or any custom endpoint.
                  </p>
                </div>
                {editingId ? (
                  <button type="button" className="btn-ghost-xs" onClick={cancelEdit}>
                    Cancel edit
                  </button>
                ) : null}
              </div>

              <form className="builder-form" data-llm-form="" onSubmit={(event) => void onSave(event)}>
                <div className="builder-grid-2">
                  <label>
                    Provider name
                    <input
                      required
                      data-llm-name=""
                      placeholder="e.g. OpenAI Production"
                      value={name}
                      onChange={(event) => {
                        setName(event.target.value);
                      }}
                    />
                  </label>
                  <label>
                    Connection ID
                    <input
                      required
                      data-llm-id=""
                      placeholder="openai"
                      value={id}
                      onChange={(event) => setId(event.target.value)}
                    />
                  </label>
                </div>

                <div className="builder-grid-2">
                  <label>
                    Wire protocol
                    <select
                      data-llm-protocol=""
                      value={protocol}
                      onChange={(event) => setProtocol(event.target.value as LlmProtocol)}
                    >
                      {PROTOCOLS.map((opt) => (
                        <option key={opt.value} value={opt.value}>
                          {opt.label}
                        </option>
                      ))}
                    </select>
                  </label>
                  <label>
                    Model family (cross-family review)
                    <select
                      data-llm-family=""
                      value={family}
                      onChange={(event) => setFamily(event.target.value)}
                    >
                      {FAMILIES.map((fam) => (
                        <option key={fam} value={fam}>
                          {familyDisplay(fam)}
                        </option>
                      ))}
                    </select>
                  </label>
                </div>

                <label>
                  Base URL (API endpoint)
                  <input
                    required
                    data-llm-base-url=""
                    placeholder="https://api.openai.com/v1 or http://127.0.0.1:11434"
                    value={baseUrl}
                    onChange={(event) => setBaseUrl(event.target.value)}
                  />
                </label>

                <div className="builder-grid-2">
                  <label>
                    Default model ID
                    <input
                      required
                      data-llm-default-model=""
                      placeholder="gpt-5.4 / claude-sonnet-4-6 / llama3.3"
                      value={defaultModel}
                      onChange={(event) => setDefaultModel(event.target.value)}
                    />
                  </label>
                  <label>
                    Additional models (optional CSV)
                    <input
                      data-llm-extra-models=""
                      placeholder="o3, gpt-5-mini"
                      value={extraModels}
                      onChange={(event) => setExtraModels(event.target.value)}
                    />
                  </label>
                </div>

                <div className="builder-grid-3">
                  <label>
                    Authentication
                    <select
                      data-llm-auth-mode=""
                      value={authMode}
                      onChange={(event) => setAuthMode(event.target.value as AuthMode)}
                    >
                      <option value="keychain">API Key (Keychain)</option>
                      <option value="env_var">Environment variable</option>
                      <option value="none">None (Local server)</option>
                    </select>
                  </label>
                  <label>
                    API key {authMode === "none" ? "(unused)" : "(masked)"}
                    <input
                      type="password"
                      autoComplete="off"
                      data-llm-api-key=""
                      disabled={authMode !== "keychain"}
                      placeholder={authMode === "keychain" ? "Paste key (never echoed)" : "Not required"}
                      value={apiKey}
                      onChange={(event) => setApiKey(event.target.value)}
                    />
                  </label>
                  <label>
                    Env var fallback
                    <input
                      data-llm-api-key-env=""
                      disabled={authMode === "none"}
                      placeholder="OPENAI_API_KEY"
                      value={apiKeyEnv}
                      onChange={(event) => setApiKeyEnv(event.target.value)}
                    />
                  </label>
                </div>

                <label className="llm-check-row">
                  <input
                    type="checkbox"
                    data-llm-default=""
                    checked={isDefault}
                    onChange={(event) => setIsDefault(event.target.checked)}
                  />
                  <span>Use as default IDE LLM provider</span>
                </label>

                <div className="builder-submit-row">
                  <button type="submit" className="btn-accent" data-llm-save="" disabled={saving}>
                    {saving ? "Saving…" : editingId ? "Update connection" : "Save LLM connection"}
                  </button>
                  {editingId ? (
                    <button type="button" onClick={cancelEdit}>
                      Cancel
                    </button>
                  ) : null}
                  {saveMessage ? (
                    <p className="builder-ok" data-llm-saved="">
                      {saveMessage}
                    </p>
                  ) : null}
                  {saveError ? (
                    <p className="builder-err" data-llm-save-error="">
                      {saveError}
                    </p>
                  ) : null}
                </div>
              </form>
            </div>

            <div className="builder-roster-col" data-llm-providers="">
              <div className="builder-head">
                <h2>Connected LLMs ({providers.length})</h2>
                <span className="wf-stat-chip">
                  {providers.filter((p) => p.has_credential).length} ready
                </span>
              </div>
              {providers.length === 0 ? (
                <div className="settings-empty llm-empty" data-llm-empty="">
                  <p>
                    No LLM connected yet. Pick any preset on the left — OpenAI, Anthropic, Gemini, OpenRouter, Ollama, or your own custom endpoint — and save.
                  </p>
                  <button type="button" className="btn-accent" data-llm-empty-setup="" onClick={openWelcome}>
                    Auto-detect &amp; set up
                  </button>
                  <div className="empty-templates" data-empty-templates="models">
                    <span className="empty-templates-label">Or fill the form for</span>
                    {EMPTY_STATE_PRESETS.map((presetId) => {
                      const preset = presets.find((item) => item.id === presetId);
                      if (!preset) return null;
                      return (
                        <button
                          key={preset.id}
                          type="button"
                          className="empty-template"
                          data-llm-empty-preset={preset.id}
                          onClick={() => {
                            applyPreset(preset);
                            window.requestAnimationFrame(() => {
                              const target =
                                preset.auth_mode === "keychain"
                                  ? document.querySelector<HTMLInputElement>("[data-llm-api-key]")
                                  : document.querySelector<HTMLInputElement>("[data-llm-default-model]");
                              target?.focus();
                            });
                          }}
                        >
                          {preset.name}
                        </button>
                      );
                    })}
                  </div>
                </div>
              ) : (
                <div className="hired-cards">
                  {providers.map((provider) => {
                    const probe = testResults[provider.id];
                    return (
                      <article
                        key={provider.id}
                        className={editingId === provider.id ? "hired-card is-editing" : "hired-card"}
                        data-llm-provider={provider.id}
                        data-llm-protocol={provider.protocol}
                        data-llm-ready={provider.has_credential ? "true" : "false"}
                      >
                        <header className="hired-card-head">
                          <span className="hired-avatar">
                            {provider.name.slice(0, 2).toUpperCase()}
                          </span>
                          <div className="hired-title-wrap">
                            <h3>
                              {provider.name}
                              {provider.is_default ? (
                                <span className="llm-default-tag">default</span>
                              ) : null}
                            </h3>
                            <span className="mono hired-meta">
                              {protocolLabel(provider.protocol)} · {familyDisplay(provider.family)} · {provider.base_url}
                            </span>
                          </div>
                          <span
                            className={
                              provider.has_credential
                                ? "badge badge-pass"
                                : "badge badge-wait"
                            }
                          >
                            {provider.auth_mode === "none"
                              ? "Local"
                              : provider.has_credential
                                ? "Ready"
                                : "Key missing"}
                          </span>
                        </header>

                        <div className="hired-chips">
                          {provider.models.slice(0, 8).map((model) => (
                            <span
                              key={model}
                              className={model === provider.default_model ? "chip chip-tool" : "chip"}
                            >
                              {model}
                            </span>
                          ))}
                          {provider.models.length > 8 ? (
                            <span className="chip">+{provider.models.length - 8} more</span>
                          ) : null}
                        </div>

                        {probe ? (
                          <p
                            className={probe.ok ? "llm-probe-ok" : "llm-probe-fail"}
                            data-llm-test-result={provider.id}
                            data-probe-ok={probe.ok ? "true" : "false"}
                          >
                            {probe.ok
                              ? `Connected (${probe.latency_ms ?? 0} ms) · ${probe.discovered_models.length} models discovered`
                              : `Connection failed: ${probe.error ?? "unknown error"}`}
                          </p>
                        ) : null}

                        <footer className="hired-card-foot">
                          <span className="mono muted">
                            {credentialSourceDisplay(provider.credential_source)}
                          </span>
                          <div className="llm-card-actions">
                            <button
                              type="button"
                              data-llm-test={provider.id}
                              disabled={testingId === provider.id}
                              onClick={() => void onTest(provider.id)}
                            >
                              {testingId === provider.id ? "Testing…" : "Test & discover"}
                            </button>
                            <button
                              type="button"
                              data-llm-edit={provider.id}
                              onClick={() => editProvider(provider)}
                            >
                              Edit
                            </button>
                            {!provider.is_default ? (
                              <button
                                type="button"
                                data-llm-set-default={provider.id}
                                onClick={() => void onSetDefault(provider)}
                              >
                                Set default
                              </button>
                            ) : null}
                            <button
                              type="button"
                              className="btn-ghost-danger"
                              data-llm-delete={provider.id}
                              onClick={() => void onDelete(provider.id)}
                            >
                              Remove
                            </button>
                          </div>
                        </footer>
                      </article>
                    );
                  })}
                </div>
              )}
            </div>
          </section>

          <section className="llm-playground" data-llm-playground="" aria-label="Live LLM test playground">
            <div className="builder-head">
              <div>
                <h2>Live LLM playground</h2>
                <p className="muted">
                  Send a real prompt to any connected model through jarvisd. Secrets and email addresses are scrubbed automatically before leaving your machine.
                </p>
              </div>
            </div>
            <form className="builder-form" onSubmit={(event) => void onChat(event)}>
              <div className="builder-grid-2">
                <label>
                  Provider
                  <select
                    data-playground-provider=""
                    value={chatProviderId}
                    onChange={(event) => setChatProviderId(event.target.value)}
                  >
                    <option value="">Select a connected LLM…</option>
                    {providers.map((provider) => (
                      <option key={provider.id} value={provider.id}>
                        {provider.name} ({protocolLabel(provider.protocol)})
                      </option>
                    ))}
                  </select>
                </label>
                <label>
                  Model
                  <input
                    list="jarvis-playground-models"
                    data-playground-model=""
                    placeholder="Select or type any model id…"
                    value={chatModel}
                    onChange={(event) => setChatModel(event.target.value)}
                  />
                  <datalist id="jarvis-playground-models">
                    {(activeChatProvider?.models ?? []).map((model) => (
                      <option key={model} value={model} />
                    ))}
                  </datalist>
                </label>
              </div>

              <label>
                System instruction (optional)
                <input
                  data-playground-system=""
                  value={chatSystem}
                  onChange={(event) => setChatSystem(event.target.value)}
                />
              </label>

              <label>
                Prompt
                <textarea
                  rows={3}
                  data-playground-prompt=""
                  placeholder="Ask your connected LLM anything to verify end-to-end completion… (⌘↵ to send)"
                  value={chatPrompt}
                  onChange={(event) => setChatPrompt(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
                      event.preventDefault();
                      void submitChat();
                    }
                  }}
                />
              </label>

              <div className="builder-submit-row">
                <button
                  type="submit"
                  className="btn-accent"
                  data-playground-send=""
                  disabled={chatLoading || !chatProviderId || !chatPrompt.trim()}
                >
                  {chatLoading ? "Calling LLM…" : "Send to LLM"}
                </button>
                <label className="llm-check-row">
                  <input
                    type="checkbox"
                    data-playground-scrub=""
                    checked={scrubSecrets}
                    onChange={(event) => setScrubSecrets(event.target.checked)}
                  />
                  <span>Scrub secrets &amp; emails via privacy hook</span>
                </label>
              </div>
            </form>

            {chatError ? (
              <p className="builder-err" data-playground-error="">
                {chatError}
              </p>
            ) : null}

            {chatReply ? (
              <div className="llm-reply-box" data-playground-reply="">
                <header className="llm-reply-head">
                  <strong>
                    {chatReply.provider_name} · <span className="mono">{chatReply.model}</span>
                  </strong>
                  <span className="mono muted">
                    {chatReply.latency_ms} ms
                    {chatReply.usage.tokens_in != null
                      ? ` · ${chatReply.usage.tokens_in} in / ${chatReply.usage.tokens_out ?? 0} out`
                      : ""}
                    {chatReply.scrubbed_secrets > 0
                      ? ` · ${chatReply.scrubbed_secrets} secret(s) scrubbed`
                      : ""}
                  </span>
                </header>
                <pre className="llm-reply-text" data-playground-reply-text="">
                  {chatReply.text}
                </pre>
              </div>
            ) : null}
          </section>
        </>
      ) : null}
    </main>
  );
}
