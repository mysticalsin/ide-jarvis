import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";

/**
 * P0-1 Welcome & Auto-Detect.
 *
 * - `WelcomeNudge` is a small, non-blocking card in the rail ("Set up Jarvis in 60s").
 *   It reads the cheap `GET /v1/onboarding/status` once and only shows when the wizard
 *   was never completed or skipped, no LLM provider is configured, the user has not
 *   dismissed it (`localStorage["jarvis.welcome.dismissed"]`), and the URL has no
 *   `?nowelcome=1`. It never blocks the page.
 * - `WelcomeHost` renders the 4-step dialog when `jarvis-open-welcome` fires (from the
 *   nudge or the "Open welcome" palette command). Every step talks to real endpoints:
 *   `/v1/onboarding/detect`, `/v1/llm/providers`, `/v1/projects`, `/v1/projects/{p}/vm`.
 */

export const WELCOME_DISMISSED_KEY = "jarvis.welcome.dismissed";
export const OPEN_WELCOME_EVENT = "jarvis-open-welcome";
const COMPLETED_EVENT = "jarvis-welcome-completed";
/** Fired after the wizard saves a provider so open pages (Models) can reload. */
export const PROVIDERS_CHANGED_EVENT = "jarvis-llm-providers-changed";

type LlmProtocol = "openai_compatible" | "anthropic" | "google_gemini" | "ollama";
type AuthMode = "keychain" | "env_var" | "none";

interface DetectLlm {
  kind: "provider" | "ollama" | "env_key";
  id: string;
  name: string;
  available: boolean;
  configured: boolean;
  address?: string;
  models?: string[];
  detail?: string;
  env?: string;
  protocol?: LlmProtocol;
  family?: string;
  base_url?: string;
  default_model?: string;
}

interface DetectCli {
  name: string;
  found: boolean;
  path: string | null;
}

interface DetectRepo {
  name: string;
  path: string;
  branch: string | null;
  worktree: boolean;
}

interface DetectResponse {
  completed: boolean;
  providers_configured: number;
  llms: DetectLlm[];
  clis: DetectCli[];
  repos: DetectRepo[];
  workspace_root: string;
  vm_tiers: Array<{ id: string; label?: string; available: boolean; detail?: string }>;
  recommended_vm: string | null;
}

interface Provider {
  id: string;
  name: string;
  default_model: string;
  has_credential: boolean;
  is_default: boolean;
}

interface Preset {
  id: string;
  name: string;
  protocol: LlmProtocol;
  family: string;
  base_url: string;
  default_model: string;
  auth_mode: AuthMode;
  api_key_env: string;
  models: string[];
}

interface VmBackend {
  id: string;
  backend: string;
  label: string;
  available: boolean;
  recommended: boolean;
  detail: string;
}

interface VmState {
  recommended_backend: string | null;
  backends: VmBackend[];
  vm: { state: string; backend: string; backend_label: string; egress_mode: string } | null;
}

export const FIRST_TASKS: ReadonlyArray<{ id: string; label: string; prompt: string }> = [
  {
    id: "fix-test",
    label: "Fix a failing test",
    prompt: "Run the test suite, find the first failing test, explain the cause, and fix it with the smallest change.",
  },
  {
    id: "add-feature",
    label: "Add a feature",
    prompt: "Add a small feature: <describe it>. Propose the plan first, then implement it with tests.",
  },
  {
    id: "explain-repo",
    label: "Explain this repo",
    prompt: "Explain how this repository is structured: entry points, main modules, and how to run and test it.",
  },
];

const STEPS = ["Connect a model", "Pick a project", "Boot the Project VM", "Run a first task"] as const;

export function openWelcome() {
  window.dispatchEvent(new CustomEvent(OPEN_WELCOME_EVENT));
}

function welcomeSuppressed(): boolean {
  try {
    if (new URLSearchParams(window.location.search).get("nowelcome") === "1") return true;
    return window.localStorage.getItem(WELCOME_DISMISSED_KEY) !== null;
  } catch {
    return false;
  }
}

function rememberDismissed() {
  try {
    window.localStorage.setItem(WELCOME_DISMISSED_KEY, String(Date.now()));
  } catch {
    // Storage may be unavailable; the daemon marker still records completion.
  }
}

async function readJson<T>(response: Response): Promise<T & { error?: string }> {
  return (await response.json().catch(() => ({}))) as T & { error?: string };
}

export function threadsHref(project: string, prompt: string, autorun = false): string {
  const params = new URLSearchParams();
  params.set("project", project);
  params.set("prompt", prompt);
  if (autorun) params.set("autorun", "1");
  return `/threads?${params.toString()}`;
}

/** Non-blocking first-run card for the rail. */
export function WelcomeNudge() {
  const [visible, setVisible] = useState(false);

  useEffect(() => {
    if (welcomeSuppressed()) return;
    let cancelled = false;
    void fetch("/v1/onboarding/status", { cache: "no-store" })
      .then(async (response) => {
        if (!response.ok || cancelled) return;
        const body = (await response.json()) as { completed?: boolean; providers_configured?: number };
        if (cancelled) return;
        setVisible(body.completed === false && (body.providers_configured ?? 0) === 0 && !welcomeSuppressed());
      })
      .catch(() => {
        // Daemon offline: say nothing rather than guess.
      });
    const hide = () => setVisible(false);
    window.addEventListener(COMPLETED_EVENT, hide);
    return () => {
      cancelled = true;
      window.removeEventListener(COMPLETED_EVENT, hide);
    };
  }, []);

  if (!visible) return null;
  return (
    <div className="welcome-nudge" data-welcome-nudge="">
      <div className="welcome-nudge-text">
        <strong>Set up Jarvis in 60s</strong>
        <span>Connect a model, pick a repo, boot a VM, run a task.</span>
      </div>
      <div className="welcome-nudge-actions">
        <button type="button" className="btn-accent" data-welcome-nudge-start="" onClick={openWelcome}>
          Start
        </button>
        <button
          type="button"
          className="welcome-nudge-dismiss"
          data-welcome-nudge-dismiss=""
          aria-label="Dismiss setup card"
          title="Dismiss (reopen from ⌘K → Open welcome)"
          onClick={() => {
            rememberDismissed();
            setVisible(false);
          }}
        >
          ×
        </button>
      </div>
    </div>
  );
}

/** App-level host: renders the wizard when `jarvis-open-welcome` fires. */
export function WelcomeHost({ project }: { project: string }) {
  const [open, setOpen] = useState(false);
  useEffect(() => {
    const onOpen = () => setOpen(true);
    window.addEventListener(OPEN_WELCOME_EVENT, onOpen);
    return () => window.removeEventListener(OPEN_WELCOME_EVENT, onOpen);
  }, []);
  if (!open) return null;
  return <WelcomeFlow initialProject={project} onClose={() => setOpen(false)} />;
}

function WelcomeFlow({ initialProject, onClose }: { initialProject: string; onClose: () => void }) {
  const [step, setStep] = useState(0);
  const [detect, setDetect] = useState<DetectResponse | null>(null);
  const [detectError, setDetectError] = useState<string | null>(null);
  const [providers, setProviders] = useState<Provider[]>([]);
  const [presets, setPresets] = useState<Preset[]>([]);
  const [project, setProject] = useState(initialProject);
  const [repoPath, setRepoPath] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const dialogRef = useRef<HTMLDivElement>(null);

  const loadProviders = useCallback(async () => {
    try {
      const response = await fetch("/v1/llm/providers", { cache: "no-store" });
      if (!response.ok) return;
      const body = (await response.json()) as { providers?: Provider[]; presets?: Preset[] };
      setProviders(body.providers ?? []);
      setPresets(body.presets ?? []);
    } catch {
      // Shown through detectError when the daemon is down.
    }
  }, []);

  const runDetect = useCallback(async () => {
    setDetectError(null);
    try {
      const response = await fetch("/v1/onboarding/detect", { cache: "no-store" });
      const body = await readJson<DetectResponse>(response);
      if (!response.ok) {
        setDetectError(body.error ?? `detect failed (${response.status})`);
        return;
      }
      setDetect(body);
      setRepoPath((current) => current ?? body.repos[0]?.path ?? null);
    } catch (err) {
      setDetectError(err instanceof Error ? err.message : "jarvisd is not reachable");
    }
  }, []);

  useEffect(() => {
    void runDetect();
    void loadProviders();
  }, [runDetect, loadProviders]);

  useEffect(() => {
    dialogRef.current?.focus();
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  async function complete(skipped: boolean): Promise<boolean> {
    setError(null);
    try {
      const response = await fetch("/v1/onboarding/complete", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ skipped, project, repo: repoPath ?? undefined }),
      });
      if (!response.ok) {
        const body = await readJson<object>(response);
        setError(body.error ?? `could not save (${response.status})`);
        return false;
      }
      rememberDismissed();
      window.dispatchEvent(new CustomEvent(COMPLETED_EVENT));
      return true;
    } catch (err) {
      setError(err instanceof Error ? err.message : "could not reach jarvisd");
      return false;
    }
  }

  async function onSkip() {
    if (await complete(true)) onClose();
  }

  return (
    <div
      className="welcome-backdrop"
      data-welcome=""
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        ref={dialogRef}
        className="welcome-panel"
        role="dialog"
        aria-modal="true"
        aria-labelledby="welcome-title"
        tabIndex={-1}
        data-welcome-step={step + 1}
      >
        <header className="welcome-head">
          <div>
            <p className="welcome-kicker">Welcome to Jarvis</p>
            <h2 id="welcome-title">{STEPS[step]}</h2>
          </div>
          <div className="welcome-head-actions">
            <button type="button" className="welcome-skip" data-welcome-skip="" onClick={() => void onSkip()}>
              Skip setup
            </button>
            <button type="button" className="welcome-close" data-welcome-close="" aria-label="Close" onClick={onClose}>
              ×
            </button>
          </div>
        </header>
        <ol className="welcome-stepper" data-welcome-stepper="">
          {STEPS.map((label, idx) => (
            <li
              key={label}
              data-state={idx < step ? "done" : idx === step ? "current" : "todo"}
              aria-current={idx === step ? "step" : undefined}
            >
              <span className="welcome-step-num">{idx + 1}</span>
              <span className="welcome-step-label">{label}</span>
            </li>
          ))}
        </ol>

        <div className="welcome-body">
          {detectError ? (
            <p className="welcome-error" data-welcome-error="">
              Could not detect this machine: {detectError}
            </p>
          ) : null}
          {step === 0 ? (
            <ConnectStep detect={detect} providers={providers} presets={presets} onChanged={async () => {
              await loadProviders();
              await runDetect();
            }} />
          ) : step === 1 ? (
            <ProjectStep
              detect={detect}
              project={project}
              repoPath={repoPath}
              onProject={setProject}
              onRepo={setRepoPath}
            />
          ) : step === 2 ? (
            <VmStep project={project} repoPath={repoPath} />
          ) : (
            <FirstTaskStep
              project={project}
              onLaunch={async (href) => {
                if (await complete(false)) window.location.assign(href);
              }}
            />
          )}
          {error ? (
            <p className="welcome-error" data-welcome-error="">
              {error}
            </p>
          ) : null}
        </div>

        <footer className="welcome-foot">
          <button
            type="button"
            data-welcome-back=""
            disabled={step === 0}
            onClick={() => setStep((current) => Math.max(0, current - 1))}
          >
            Back
          </button>
          {step < STEPS.length - 1 ? (
            <button
              type="button"
              className="btn-accent"
              data-welcome-next=""
              onClick={() => setStep((current) => Math.min(STEPS.length - 1, current + 1))}
            >
              {step === 0 && providers.length === 0 ? "Continue without a model" : "Next"}
            </button>
          ) : (
            <button
              type="button"
              className="btn-accent"
              data-welcome-finish=""
              onClick={() => {
                void complete(false).then((ok) => {
                  if (ok) onClose();
                });
              }}
            >
              Finish
            </button>
          )}
        </footer>
      </div>
    </div>
  );
}

function ConnectStep({
  detect,
  providers,
  presets,
  onChanged,
}: {
  detect: DetectResponse | null;
  providers: Provider[];
  presets: Preset[];
  onChanged: () => Promise<void>;
}) {
  const [presetId, setPresetId] = useState("");
  const [apiKey, setApiKey] = useState("");
  const [baseUrl, setBaseUrl] = useState("");
  const [model, setModel] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ tone: "ok" | "fail"; text: string } | null>(null);

  const preset = presets.find((item) => item.id === presetId) ?? null;

  useEffect(() => {
    if (!presetId && presets.length > 0) setPresetId(presets[0].id);
  }, [presetId, presets]);

  useEffect(() => {
    if (!preset) return;
    setBaseUrl(preset.base_url);
    setModel(preset.default_model);
    setApiKey("");
  }, [preset]);

  async function connect(body: Record<string, unknown>) {
    setBusy(true);
    setMessage(null);
    try {
      const response = await fetch("/v1/llm/providers", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ ...body, is_default: providers.length === 0 }),
      });
      const saved = await readJson<{ provider?: Provider }>(response);
      if (!response.ok || !saved.provider) {
        setMessage({ tone: "fail", text: saved.error ?? `save failed (${response.status})` });
        return;
      }
      window.dispatchEvent(new CustomEvent(PROVIDERS_CHANGED_EVENT));
      const id = saved.provider.id;
      const test = await fetch(`/v1/llm/providers/${encodeURIComponent(id)}/test`, { method: "POST" });
      const result = await readJson<{ ok?: boolean; latency_ms?: number; error?: string }>(test);
      if (result.ok) {
        setMessage({
          tone: "ok",
          text: `Connected ${saved.provider.name}${typeof result.latency_ms === "number" ? ` · test answered in ${result.latency_ms} ms` : ""}`,
        });
      } else {
        setMessage({
          tone: "fail",
          text: `Saved ${saved.provider.name}, but the connection test failed: ${result.error ?? "no answer"}`,
        });
      }
      await onChanged();
    } catch (err) {
      setMessage({ tone: "fail", text: err instanceof Error ? err.message : "could not reach jarvisd" });
    } finally {
      setBusy(false);
    }
  }

  function onSubmit(event: FormEvent) {
    event.preventDefault();
    if (!preset) return;
    const needsKey = preset.auth_mode !== "none";
    if (needsKey && !apiKey.trim()) {
      setMessage({ tone: "fail", text: "Paste an API key, or pick a local provider." });
      return;
    }
    void connect({
      id: preset.id,
      name: preset.name,
      protocol: preset.protocol,
      family: preset.family,
      base_url: baseUrl.trim(),
      default_model: model.trim(),
      models: [],
      auth_mode: needsKey ? "keychain" : "none",
      api_key_env: preset.api_key_env,
      api_key: needsKey ? apiKey.trim() : undefined,
    });
  }

  const ollama = detect?.llms.find((item) => item.kind === "ollama") ?? null;
  const envKeys = detect?.llms.filter((item) => item.kind === "env_key") ?? [];

  return (
    <div className="welcome-step" data-welcome-connect="">
      {providers.length > 0 ? (
        <ul className="welcome-list" data-welcome-providers="">
          {providers.map((provider) => (
            <li key={provider.id} data-welcome-provider={provider.id}>
              <span className="welcome-dot is-ok" aria-hidden="true" />
              <span>
                {provider.name} <span className="mono">{provider.default_model}</span>
              </span>
              {provider.is_default ? <span className="welcome-tag">default</span> : null}
            </li>
          ))}
        </ul>
      ) : (
        <p className="welcome-lead">Jarvis needs one model to run agents. Pick the fastest option below.</p>
      )}

      {detect === null ? (
        <p className="welcome-muted" data-welcome-detecting="">
          Detecting models, CLIs, repos and VM runtimes on this machine…
        </p>
      ) : (
        <div className="welcome-options">
          {ollama ? (
            <div className="welcome-option" data-welcome-ollama={ollama.available ? "available" : "unavailable"}>
              <div>
                <strong>Local Ollama</strong>
                <span className="welcome-muted">
                  {ollama.available
                    ? `Reachable at ${ollama.address}${ollama.models && ollama.models.length > 0 ? ` · ${ollama.models.length} model(s)` : ""}`
                    : `Not reachable at ${ollama.address}`}
                </span>
              </div>
              {ollama.available && !ollama.configured ? (
                <button
                  type="button"
                  data-welcome-use-ollama=""
                  disabled={busy}
                  onClick={() =>
                    void connect({
                      id: "ollama",
                      name: "Ollama (local)",
                      protocol: "ollama",
                      family: "local",
                      base_url: `http://${ollama.address}`,
                      default_model: ollama.models?.[0] ?? "llama3.3",
                      models: ollama.models ?? [],
                      auth_mode: "none",
                      api_key_env: "",
                    })
                  }
                >
                  Use Ollama
                </button>
              ) : ollama.configured ? (
                <span className="welcome-tag">connected</span>
              ) : null}
            </div>
          ) : null}
          {envKeys.map((item) => (
            <div key={item.id} className="welcome-option" data-welcome-env={item.env}>
              <div>
                <strong>{item.name}</strong>
                <span className="welcome-muted">
                  <span className="mono">{item.env}</span> is set in the daemon environment
                </span>
              </div>
              <button
                type="button"
                data-welcome-use-env={item.id}
                disabled={busy || providers.some((p) => p.id === item.id)}
                onClick={() =>
                  void connect({
                    id: item.id,
                    name: item.name,
                    protocol: item.protocol,
                    family: item.family,
                    base_url: item.base_url,
                    default_model: item.default_model,
                    models: [],
                    auth_mode: "env_var",
                    api_key_env: item.env,
                  })
                }
              >
                {providers.some((p) => p.id === item.id) ? "Connected" : `Use $${item.env}`}
              </button>
            </div>
          ))}
        </div>
      )}

      <form className="welcome-form" data-welcome-provider-form="" onSubmit={onSubmit}>
        <label>
          <span>Provider</span>
          <select data-welcome-preset="" value={presetId} onChange={(event) => setPresetId(event.target.value)}>
            {presets.map((item) => (
              <option key={item.id} value={item.id}>
                {item.name}
              </option>
            ))}
          </select>
        </label>
        {preset && preset.auth_mode !== "none" ? (
          <label>
            <span>API key</span>
            <input
              type="password"
              data-welcome-api-key=""
              autoComplete="off"
              value={apiKey}
              placeholder={preset.api_key_env ? `or set ${preset.api_key_env}` : "API key"}
              onChange={(event) => setApiKey(event.target.value)}
            />
          </label>
        ) : null}
        <label>
          <span>Base URL</span>
          <input data-welcome-base-url="" value={baseUrl} onChange={(event) => setBaseUrl(event.target.value)} />
        </label>
        <label>
          <span>Model</span>
          <input data-welcome-model="" value={model} onChange={(event) => setModel(event.target.value)} />
        </label>
        <button type="submit" className="btn-accent" data-welcome-connect-submit="" disabled={busy || !preset}>
          {busy ? "Connecting…" : "Connect & test"}
        </button>
      </form>
      <p className="welcome-muted">Keys go to the OS keychain when available, otherwise session memory only.</p>

      {message ? (
        <p className={`welcome-result is-${message.tone}`} data-welcome-test={message.tone} aria-live="polite">
          {message.text}
        </p>
      ) : null}

      {detect ? (
        <div className="welcome-clis" data-welcome-clis="">
          <span className="welcome-muted">CLIs on PATH</span>
          <ul>
            {detect.clis.map((cli) => (
              <li
                key={cli.name}
                data-welcome-cli={cli.name}
                data-found={cli.found ? "yes" : "no"}
                title={cli.path ?? "not found on PATH"}
              >
                <span className={`welcome-dot ${cli.found ? "is-ok" : ""}`} aria-hidden="true" />
                {cli.name}
              </li>
            ))}
          </ul>
        </div>
      ) : null}
    </div>
  );
}

function ProjectStep({
  detect,
  project,
  repoPath,
  onProject,
  onRepo,
}: {
  detect: DetectResponse | null;
  project: string;
  repoPath: string | null;
  onProject: (id: string) => void;
  onRepo: (path: string | null) => void;
}) {
  const [projects, setProjects] = useState<Array<{ id: string; name: string }>>([]);
  const [newName, setNewName] = useState("");
  const [createError, setCreateError] = useState<string | null>(null);

  const loadProjects = useCallback(async () => {
    try {
      const response = await fetch("/v1/projects", { cache: "no-store" });
      if (!response.ok) return;
      const body = (await response.json()) as { projects?: Array<{ id: string; name: string }> };
      setProjects(body.projects ?? []);
    } catch {
      // Keep the current project only.
    }
  }, []);

  useEffect(() => {
    void loadProjects();
  }, [loadProjects]);

  async function onCreate(event: FormEvent) {
    event.preventDefault();
    const name = newName.trim();
    const slug = name
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-|-$/g, "");
    if (!slug) {
      setCreateError("Use letters or numbers in the project name.");
      return;
    }
    try {
      const response = await fetch("/v1/projects", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ id: slug, name }),
      });
      const body = await readJson<{ id?: string }>(response);
      if (!response.ok) {
        setCreateError(body.error ?? `create failed (${response.status})`);
        return;
      }
      setCreateError(null);
      setNewName("");
      onProject(body.id ?? slug);
      await loadProjects();
    } catch (err) {
      setCreateError(err instanceof Error ? err.message : "could not reach jarvisd");
    }
  }

  const list = projects.some((entry) => entry.id === project) ? projects : [{ id: project, name: project }, ...projects];

  return (
    <div className="welcome-step" data-welcome-project-step="">
      <p className="welcome-lead">Which code should agents work on?</p>
      <fieldset className="welcome-fieldset">
        <legend>Repository</legend>
        {detect === null ? (
          <p className="welcome-muted">Scanning the workspace root…</p>
        ) : detect.repos.length === 0 ? (
          <p className="welcome-muted" data-welcome-no-repos="">
            No git repositories found in <span className="mono">{detect.workspace_root}</span>. Start jarvisd with
            <span className="mono"> JARVIS_WORKSPACE_ROOT</span> pointing at your code.
          </p>
        ) : (
          <ul className="welcome-list">
            {detect.repos.map((repo) => (
              <li key={repo.path}>
                <label className="welcome-radio">
                  <input
                    type="radio"
                    name="welcome-repo"
                    data-welcome-repo={repo.name}
                    checked={repoPath === repo.path}
                    onChange={() => onRepo(repo.path)}
                  />
                  <span>{repo.name}</span>
                  {repo.branch ? <span className="mono welcome-muted">{repo.branch}</span> : null}
                  <span className="mono welcome-muted welcome-path">{repo.path}</span>
                </label>
              </li>
            ))}
          </ul>
        )}
      </fieldset>
      <fieldset className="welcome-fieldset">
        <legend>Project</legend>
        <select data-welcome-project="" value={project} onChange={(event) => onProject(event.target.value)}>
          {list.map((entry) => (
            <option key={entry.id} value={entry.id}>
              {entry.name && entry.name !== entry.id ? `${entry.name} (${entry.id})` : entry.id}
            </option>
          ))}
        </select>
        <form className="welcome-inline-form" onSubmit={(event) => void onCreate(event)}>
          <input
            data-welcome-new-project=""
            value={newName}
            placeholder="or create a new project…"
            aria-label="New project name"
            onChange={(event) => setNewName(event.target.value)}
          />
          <button type="submit" disabled={!newName.trim()}>
            Create
          </button>
        </form>
        {createError ? <p className="welcome-error">{createError}</p> : null}
      </fieldset>
    </div>
  );
}

function VmStep({ project, repoPath }: { project: string; repoPath: string | null }) {
  const [state, setState] = useState<VmState | null>(null);
  const [backend, setBackend] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ tone: "ok" | "fail"; text: string } | null>(null);

  const load = useCallback(async () => {
    try {
      const response = await fetch(`/v1/projects/${encodeURIComponent(project)}/vm`, { cache: "no-store" });
      if (!response.ok) return;
      const body = (await response.json()) as VmState;
      setState(body);
      setBackend((current) => current || body.vm?.backend || body.recommended_backend || "");
    } catch {
      setMessage({ tone: "fail", text: "jarvisd is not reachable" });
    }
  }, [project]);

  useEffect(() => {
    void load();
  }, [load]);

  async function boot() {
    setBusy(true);
    setMessage(null);
    try {
      const response = await fetch(`/v1/projects/${encodeURIComponent(project)}/vm/start`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ backend: backend || "auto", egress_mode: "offline", root: repoPath ?? undefined }),
      });
      const body = await readJson<{ vm?: { backend_label: string; egress_mode: string } }>(response);
      if (!response.ok || !body.vm) {
        setMessage({ tone: "fail", text: body.error ?? `start failed (${response.status})` });
        return;
      }
      setMessage({ tone: "ok", text: `Project VM running on ${body.vm.backend_label} (${body.vm.egress_mode} egress)` });
      await load();
    } catch (err) {
      setMessage({ tone: "fail", text: err instanceof Error ? err.message : "start failed" });
    } finally {
      setBusy(false);
    }
  }

  const running = state?.vm?.state === "running";
  return (
    <div className="welcome-step" data-welcome-vm-step="" data-welcome-vm-state={running ? "running" : "idle"}>
      <p className="welcome-lead">
        Agents run commands inside an isolated Project VM with offline egress by default. Optional — you can boot it
        later from the VM pill.
      </p>
      {state === null ? (
        <p className="welcome-muted">Probing VM runtimes…</p>
      ) : (
        <ul className="welcome-list" data-welcome-vm-tiers="">
          {state.backends.map((tier) => (
            <li key={tier.id}>
              <label className={`welcome-radio ${tier.available ? "" : "is-disabled"}`}>
                <input
                  type="radio"
                  name="welcome-vm"
                  data-welcome-vm-tier={tier.id}
                  disabled={!tier.available}
                  checked={backend === tier.id}
                  onChange={() => setBackend(tier.id)}
                />
                <span>{tier.label}</span>
                <span className="welcome-muted">
                  {tier.recommended ? "Recommended" : tier.available ? "Ready" : "Unavailable"}
                </span>
              </label>
            </li>
          ))}
        </ul>
      )}
      <div className="welcome-row">
        <button
          type="button"
          className="btn-accent"
          data-welcome-boot-vm=""
          disabled={busy || running || state === null}
          onClick={() => void boot()}
        >
          {running ? `Running on ${state?.vm?.backend_label ?? "VM"}` : busy ? "Booting…" : "Boot Project VM"}
        </button>
      </div>
      {message ? (
        <p className={`welcome-result is-${message.tone}`} data-welcome-vm-result={message.tone} aria-live="polite">
          {message.text}
        </p>
      ) : null}
    </div>
  );
}

function FirstTaskStep({ project, onLaunch }: { project: string; onLaunch: (href: string) => Promise<void> }) {
  return (
    <div className="welcome-step" data-welcome-task-step="">
      <p className="welcome-lead">Pick a starter. It opens Threads with the prompt filled in — you review before sending.</p>
      <div className="welcome-templates">
        {FIRST_TASKS.map((task) => {
          const href = threadsHref(project, task.prompt);
          const runHref = threadsHref(project, task.prompt, true);
          return (
            <div key={task.id} className="welcome-template-card">
              <a
                className="welcome-template"
                href={href}
                data-welcome-template={task.id}
                onClick={(event) => {
                  if (event.metaKey || event.ctrlKey || event.shiftKey || event.button !== 0) return;
                  event.preventDefault();
                  void onLaunch(href);
                }}
              >
                <strong>{task.label}</strong>
                <span>{task.prompt}</span>
              </a>
              <button
                type="button"
                className="btn-accent welcome-run-now"
                data-welcome-run-now={task.id}
                onClick={() => void onLaunch(runHref)}
              >
                Run now
              </button>
            </div>
          );
        })}
      </div>
    </div>
  );
}
