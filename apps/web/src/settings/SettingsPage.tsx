import { useCallback, useEffect, useState, type FormEvent } from "react";

type Remote = { name: string; url: string };

type SettingsDocument = {
  project_id: string;
  exists: boolean;
  source: "file" | "missing";
  config_path: string;
  name: string;
  remotes: Remote[];
  default_model_gateway: string;
};

type Phase =
  | { kind: "loading" }
  | { kind: "unavailable"; message: string }
  | { kind: "invalid"; message: string }
  | { kind: "ready"; document: SettingsDocument };

function projectFromSearch(search: string): string {
  return new URLSearchParams(search).get("project") || "jarvis";
}

function isRemote(value: unknown): value is Remote {
  if (!value || typeof value !== "object") return false;
  const remote = value as Remote;
  return typeof remote.name === "string" && typeof remote.url === "string";
}

function isDocument(value: unknown): value is SettingsDocument {
  if (!value || typeof value !== "object") return false;
  const document = value as SettingsDocument;
  return (
    typeof document.project_id === "string" &&
    typeof document.exists === "boolean" &&
    (document.source === "file" || document.source === "missing") &&
    typeof document.config_path === "string" &&
    typeof document.name === "string" &&
    typeof document.default_model_gateway === "string" &&
    Array.isArray(document.remotes) &&
    document.remotes.every(isRemote)
  );
}

async function readError(response: Response): Promise<string> {
  try {
    const body = (await response.json()) as { message?: string; error?: string };
    return body.message || body.error || response.statusText;
  } catch {
    return response.statusText;
  }
}

function configSource(phase: Phase): string {
  if (phase.kind === "ready") return phase.document.source;
  return phase.kind;
}

function showMock(phase: Phase): boolean {
  if (phase.kind === "unavailable" || phase.kind === "invalid") return true;
  return phase.kind === "ready" && phase.document.source !== "file";
}

export function SettingsPage({ search }: { search: string }) {
  const project = projectFromSearch(search);
  const [phase, setPhase] = useState<Phase>({ kind: "loading" });
  const [name, setName] = useState("");
  const [remotes, setRemotes] = useState<Remote[]>([]);
  const [gateway, setGateway] = useState("");
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);

  const applyDocument = useCallback((document: SettingsDocument) => {
    setPhase({ kind: "ready", document });
    setName(document.name);
    setRemotes(document.remotes);
    setGateway(document.default_model_gateway);
    setError("");
  }, []);

  const clearForm = useCallback(() => {
    setName("");
    setRemotes([]);
    setGateway("");
  }, []);

  const load = useCallback(async () => {
    try {
      const response = await fetch(`/v1/projects/${encodeURIComponent(project)}/settings`, {
        cache: "no-store",
      });
      if (response.status === 409) {
        setPhase({ kind: "invalid", message: await readError(response) });
        clearForm();
        setError("");
        return;
      }
      if (!response.ok) {
        setPhase({ kind: "unavailable", message: await readError(response) });
        clearForm();
        setError("");
        return;
      }
      const body: unknown = await response.json();
      if (!isDocument(body)) {
        setPhase({
          kind: "unavailable",
          message: "jarvisd returned a settings document this page does not understand",
        });
        clearForm();
        return;
      }
      applyDocument(body);
    } catch (err) {
      setPhase({
        kind: "unavailable",
        message: err instanceof Error ? err.message : "jarvisd is not reachable",
      });
      clearForm();
      setError("");
    }
  }, [applyDocument, clearForm, project]);

  useEffect(() => {
    void load();
  }, [load]);

  function updateRemote(index: number, patch: Partial<Remote>) {
    setRemotes((current) =>
      current.map((remote, remoteIndex) => (remoteIndex === index ? { ...remote, ...patch } : remote)),
    );
  }

  async function onSubmit(event: FormEvent) {
    event.preventDefault();
    const payloadRemotes = remotes.filter((remote) => remote.name.trim() || remote.url.trim());
    const partial = payloadRemotes.find((remote) => !remote.name.trim() || !remote.url.trim());
    if (partial) {
      setError("Each remote needs both a name and a url.");
      return;
    }
    setSaving(true);
    setError("");
    try {
      const response = await fetch(`/v1/projects/${encodeURIComponent(project)}/settings`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          name: name.trim(),
          remotes: payloadRemotes.map((remote) => ({
            name: remote.name.trim(),
            url: remote.url.trim(),
          })),
          default_model_gateway: gateway.trim(),
        }),
      });
      if (!response.ok) {
        setError(await readError(response));
        return;
      }
      const body: unknown = await response.json();
      if (!isDocument(body) || body.source !== "file") {
        setError("jarvisd did not confirm the config file was written");
        return;
      }
      applyDocument(body);
    } catch (err) {
      setError(err instanceof Error ? err.message : "jarvisd is not reachable");
    } finally {
      setSaving(false);
    }
  }

  const mock = showMock(phase);
  const source = configSource(phase);
  const saveDisabled = saving || phase.kind === "loading" || phase.kind === "unavailable";

  return (
    <main
      className="settings-page"
      data-page="project-settings"
      data-status={phase.kind === "ready" ? "ready" : phase.kind}
      data-config-source={source}
      data-project={project}
    >
      <header className="registry-bar">
        <div>
          <h1>Project settings</h1>
          <p className="muted">
            Project id <span className="mono">{project}</span>
          </p>
        </div>
        <a href="/">Home</a>
      </header>

      <p className="settings-banner" data-config-source={source}>
        {mock ? (
          <span className="mock-label" data-mock="true">
            MOCK
          </span>
        ) : null}
        {phase.kind === "loading" ? "Reading jarvisd config…" : null}
        {phase.kind === "ready" && phase.document.source === "missing"
          ? `No jarvisd config file yet. Saving writes ${phase.document.config_path}. Nothing on this page is saved.`
          : null}
        {phase.kind === "ready" && phase.document.source === "file"
          ? `Read from jarvisd config ${phase.document.config_path}.`
          : null}
        {phase.kind === "unavailable"
          ? `jarvisd is not reachable (${phase.message}). These fields are not project config.`
          : null}
        {phase.kind === "invalid"
          ? `${phase.message} Saving replaces that file.`
          : null}
      </p>

      {error ? (
        <p className="registry-error" data-error>
          {error}
        </p>
      ) : null}

      <form className="settings-form" onSubmit={(event) => void onSubmit(event)}>
        <section className="settings-section" data-section="name" aria-label="Project name">
          <h2>Name</h2>
          <label>
            Display name
            <input
              data-field="name"
              value={name}
              maxLength={80}
              autoComplete="off"
              onChange={(event) => setName(event.target.value)}
            />
          </label>
        </section>

        <section className="settings-section" data-section="remotes" aria-label="Remotes">
          <h2>Remotes</h2>
          {remotes.length === 0 ? <p className="muted settings-empty">No remotes in the form.</p> : null}
          {remotes.map((remote, index) => (
            <div className="remote-row" key={index} data-remote-row={index}>
              <label>
                Name
                <input
                  data-field="remote-name"
                  value={remote.name}
                  autoComplete="off"
                  spellCheck={false}
                  onChange={(event) => updateRemote(index, { name: event.target.value })}
                />
              </label>
              <label>
                URL
                <input
                  data-field="remote-url"
                  value={remote.url}
                  autoComplete="off"
                  spellCheck={false}
                  onChange={(event) => updateRemote(index, { url: event.target.value })}
                />
              </label>
              <button type="button" data-action="remove-remote" onClick={() => setRemotes((current) => current.filter((_, remoteIndex) => remoteIndex !== index))}>
                Remove
              </button>
            </div>
          ))}
          <div className="settings-actions">
            <button
              type="button"
              data-action="add-remote"
              onClick={() => setRemotes((current) => [...current, { name: "", url: "" }])}
            >
              Add remote
            </button>
          </div>
        </section>

        <section className="settings-section" data-section="gateway" aria-label="Default model gateway">
          <h2>Default model gateway</h2>
          <label>
            Gateway
            <input
              data-field="default-model-gateway"
              value={gateway}
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => setGateway(event.target.value)}
            />
          </label>
          <p className="muted settings-empty">
            An http(s) URL or host:port. Leave this empty for no default gateway.{" "}
            <a href={`/models?project=${encodeURIComponent(project)}`} data-open-llm-hub="">
              Connect any LLM provider →
            </a>
          </p>
        </section>

        <div className="settings-actions">
          <button type="submit" data-action="save" disabled={saveDisabled}>
            {saving ? "Saving…" : "Save"}
          </button>
        </div>
      </form>
    </main>
  );
}
