import { useCallback, useEffect, useRef, useState } from "react";
import { SurfaceState } from "../chrome/SurfaceState";
import { ThemeSwitch } from "../theme/ThemeSwitch";

type Capability = { capability: string };

type Manifest = {
  id: string;
  version: string;
  kind: string;
  title: string;
  summary: string;
  compatibility: string;
  permissions: Capability[];
  secrets: { name: string }[];
  health_check: string;
  install_hook: string;
  remove_hook: string;
};

type Approval =
  | { state: "not_required" }
  | { state: "pending" }
  | { state: "approved"; by: string }
  | { state: "denied"; by: string };

type Health = {
  status: string;
  check: string;
  label?: string;
  process_started?: boolean;
  note?: string;
};

type Entry = {
  manifest: Manifest;
  enabled: boolean;
  approval: Approval;
  health: Health;
};

type McpLog = { label: string; text: string };

type SkillSource =
  | { kind: "skill_md" }
  | { kind: "folder"; locator: string }
  | { kind: "catalog" };

type SkillBinding = {
  label: string;
  user: string;
  project: string;
  skill_id: string;
  title: string;
  source: SkillSource;
  executed: boolean;
  note: string;
};

type Scope = { user: string; project: string };

const PRIVILEGED = new Set(["shell_on_host", "network_any_host", "secrets"]);

function isPrivileged(manifest: Manifest): boolean {
  return (
    manifest.secrets.length > 0 ||
    manifest.permissions.some((permission) => PRIVILEGED.has(permission.capability))
  );
}

function approvalState(approval: Approval): Approval["state"] {
  return approval.state;
}

function badgeLabel(enabled: boolean, state: Approval["state"]): string {
  if (enabled) return "Enabled";
  if (state === "pending") return "Pending approval";
  if (state === "denied") return "Denied";
  if (state === "approved") return "Approved";
  return "Installed";
}

async function readError(response: Response): Promise<string> {
  try {
    const body = (await response.json()) as { message?: string; error?: string };
    return body.message || body.error || response.statusText;
  } catch {
    return response.statusText;
  }
}

export function RegistryPage() {
  const [catalog, setCatalog] = useState<Manifest[]>([]);
  const [entries, setEntries] = useState<Entry[]>([]);
  const [logs, setLogs] = useState<Record<string, McpLog[]>>({});
  const [bindings, setBindings] = useState<SkillBinding[]>([]);
  const [status, setStatus] = useState<"loading" | "ready" | "unavailable">("loading");
  const [libraryStatus, setLibraryStatus] = useState<"loading" | "ready">("loading");
  const [error, setError] = useState("");
  const [draftUser, setDraftUser] = useState("owner");
  const [draftProject, setDraftProject] = useState("jarvis");
  const [scope, setScope] = useState<Scope>({ user: "owner", project: "jarvis" });
  const [skillMd, setSkillMd] = useState("");
  const [folderLocator, setFolderLocator] = useState("");
  const [gitUrl, setGitUrl] = useState("");
  const [zipName, setZipName] = useState("");
  const [toolNotes, setToolNotes] = useState<Record<string, string>>({});
  const [invokeNotes, setInvokeNotes] = useState<Record<string, string>>({});
  const request = useRef(0);
  const loaded = useRef(false);

  const reload = useCallback(async () => {
    const requestId = ++request.current;
    if (!loaded.current) {
      setStatus("loading");
      setError("");
    }
    setLibraryStatus("loading");
    try {
      const skillsQuery = new URLSearchParams({ user: scope.user, project: scope.project });
      const [marketResponse, registryResponse, skillsResponse] = await Promise.all([
        fetch("/v1/marketplace", { cache: "no-store" }),
        fetch("/v1/registry", { cache: "no-store" }),
        fetch(`/v1/skills?${skillsQuery}`, { cache: "no-store" }),
      ]);
      if (requestId !== request.current) return;
      if (!marketResponse.ok || !registryResponse.ok || !skillsResponse.ok) {
        setLibraryStatus("ready");
        setError("Registry unavailable");
        if (!loaded.current) setStatus("unavailable");
        return;
      }
      const market = (await marketResponse.json()) as { entries: Manifest[] };
      const registry = (await registryResponse.json()) as {
        entries: Entry[];
        mcp_logs?: Record<string, McpLog[]>;
      };
      const skills = (await skillsResponse.json()) as { entries: SkillBinding[] };
      if (requestId !== request.current) return;
      setCatalog(market.entries);
      setEntries(registry.entries);
      setLogs(registry.mcp_logs ?? {});
      setBindings(skills.entries);
      loaded.current = true;
      setStatus("ready");
      setLibraryStatus("ready");
      setError("");
    } catch {
      if (requestId !== request.current) return;
      setLibraryStatus("ready");
      setError("Registry unavailable");
      if (!loaded.current) setStatus("unavailable");
    }
  }, [scope]);

  useEffect(() => {
    const controller = new AbortController();
    void reload();
    return () => controller.abort();
  }, [reload]);

  async function act(path: string, body?: unknown): Promise<{ note?: string } | null> {
    const response = await fetch(path, {
      method: "POST",
      headers: body ? { "content-type": "application/json" } : undefined,
      body: body ? JSON.stringify(body) : undefined,
    });
    if (!response.ok) {
      setError(await readError(response));
      return null;
    }
    const parsed = (await response.json()) as { note?: string };
    await reload();
    return parsed;
  }

  async function removeSkill(skillId: string) {
    const params = new URLSearchParams({ user: scope.user, project: scope.project });
    const response = await fetch(`/v1/skills/${skillId}?${params}`, { method: "DELETE" });
    if (!response.ok) {
      setError(await readError(response));
      return;
    }
    await reload();
  }

  const installed = new Set(entries.map((entry) => entry.manifest.id));

  return (
    <main className="registry-page" data-page="runtime-registry" data-status={status}>
      <header className="registry-bar">
        <div>
          <h1>Runtime registry</h1>
          <p className="muted">Installed plugins, skills, and MCP servers. Approval is recorded here.</p>
          <p className="badge badge-wait runtime-banner" data-runtime-banner="MOCK">
            MOCK — MCP health, logs, tool calls, and skill invocation are stubs. No process is started and
            no skill body is executed.
          </p>
        </div>
        <div className="registry-actions">
          <ThemeSwitch />
          <a href="/">Home</a>
        </div>
      </header>
      {status === "loading" ? (
        <SurfaceState
          kind="loading"
          kicker="Runtime registry"
          title="Loading registry…"
          detail="Installed entries and the marketplace are read from the daemon."
        />
      ) : null}
      {status === "unavailable" ? (
        <SurfaceState
          kind="error"
          kicker="Runtime registry"
          title={error || "Registry unavailable"}
          detail="Approval and install stay disabled until the registry can be read."
          errorMarker
          onRetry={() => void reload()}
        />
      ) : null}
      {error && status === "ready" ? (
        <p className="registry-error banner banner-fail" data-error role="alert">
          {error}
        </p>
      ) : null}

      {status === "ready" ? (
      <>
      <section className="settings-section" data-section="runtime-registry" aria-label="Runtime registry">
        <h2>Installed</h2>
        {entries.length === 0 ? (
          <SurfaceState
            kind="empty"
            title="Nothing installed."
            detail="Plugins, skills, and MCP servers you install show up here."
          />
        ) : null}
        {entries.map((entry) => {
          const state = approvalState(entry.approval);
          const privileged = isPrivileged(entry.manifest);
          const mcp = entry.manifest.kind === "mcp";
          const entryLogs = logs[entry.manifest.id] ?? [];
          return (
            <article
              key={entry.manifest.id}
              className="settings-row"
              data-entry-id={entry.manifest.id}
              data-kind={entry.manifest.kind}
              data-approval={state}
              data-enabled={entry.enabled ? "true" : "false"}
              data-privileged={privileged ? "true" : "false"}
              data-health={entry.health.status}
              data-process-started={entry.health.process_started ? "true" : "false"}
            >
              <div>
                <h3>{entry.manifest.title}</h3>
                <p className="mono">
                  {entry.manifest.id} {entry.manifest.version}
                </p>
                <p>{entry.manifest.summary}</p>
                <p className="muted">
                  {entry.manifest.permissions.map((permission) => permission.capability).join(", ") ||
                    "no permissions"}
                  {entry.manifest.secrets.length
                    ? ` · secrets ${entry.manifest.secrets.map((secret) => secret.name).join(", ")}`
                    : ""}
                  {" · "}health {entry.health.status}
                  {entry.health.label ? ` · ${entry.health.label}` : ""}
                </p>
                {privileged && state === "pending" ? (
                  <p data-approval-stub>
                    Admin approval is required before this entry can be enabled. This stub records the
                    approver name. It does not check an identity provider.
                  </p>
                ) : null}
                {state === "approved" && "by" in entry.approval ? (
                  <p className="muted">Approved by {entry.approval.by}</p>
                ) : null}
                {entry.health.status === "mock" && entry.health.label === "MOCK" ? (
                  <p data-runtime-stub>{entry.health.note}</p>
                ) : null}
                {entryLogs.length > 0 ? (
                  <ul data-mcp-logs>
                    {entryLogs.map((line, index) => (
                      <li key={`${line.text}-${index}`} data-mcp-log data-log-label={line.label}>
                        {line.text}
                      </li>
                    ))}
                  </ul>
                ) : null}
                {toolNotes[entry.manifest.id] ? (
                  <p data-tool-result>{toolNotes[entry.manifest.id]}</p>
                ) : null}
              </div>
              <div className="row-actions">
                <span
                  className={`badge ${entry.enabled ? "badge-pass" : state === "denied" ? "badge-fail" : "badge-wait"}`}
                >
                  {badgeLabel(entry.enabled, state)}
                </span>
                {state === "pending" ? (
                  <button type="button" data-action="approve" onClick={() => void act(`/v1/registry/${entry.manifest.id}/approval`, { decision: "approve", by: "owner" })}>
                    Approve as owner
                  </button>
                ) : null}
                {state === "pending" ? (
                  <button type="button" data-action="deny" onClick={() => void act(`/v1/registry/${entry.manifest.id}/approval`, { decision: "deny", by: "owner" })}>
                    Deny
                  </button>
                ) : null}
                {!entry.enabled && state === "approved" ? (
                  <button type="button" data-action="enable" onClick={() => void act(`/v1/registry/${entry.manifest.id}/enable`)}>
                    Enable
                  </button>
                ) : null}
                {mcp && entry.enabled ? (
                  <button
                    type="button"
                    data-action="health"
                    onClick={() => void act(`/v1/registry/${entry.manifest.id}/health`)}
                  >
                    Run health check
                  </button>
                ) : null}
                {mcp && entry.enabled ? (
                  <button
                    type="button"
                    data-action="call-tool"
                    onClick={() =>
                      void act(`/v1/registry/${entry.manifest.id}/call`, { tool: "ping" }).then((result) => {
                        const note = result?.note;
                        if (note) {
                          setToolNotes((current) => ({ ...current, [entry.manifest.id]: note }));
                        }
                      })
                    }
                  >
                    Call tool
                  </button>
                ) : null}
                {entry.manifest.kind === "skill" ? (
                  <button
                    type="button"
                    data-action="add-to-library"
                    onClick={() =>
                      void act("/v1/skills/import", {
                        user: scope.user,
                        project: scope.project,
                        source: "catalog",
                        id: entry.manifest.id,
                      })
                    }
                  >
                    Add to library
                  </button>
                ) : null}
              </div>
            </article>
          );
        })}
      </section>

      <section className="settings-section" data-section="marketplace" aria-label="Marketplace">
        <h2>Marketplace</h2>
        <p className="muted settings-empty">Discovery only. Installing copies an entry into the runtime registry.</p>
        {catalog.length === 0 ? (
          <SurfaceState
            kind="empty"
            title="No catalog entries."
            detail="Discovery only. Nothing is listed until the marketplace responds."
          />
        ) : null}
        {catalog.map((manifest) => {
          const present = installed.has(manifest.id);
          return (
            <article
              key={manifest.id}
              className="settings-row"
              data-entry-id={manifest.id}
              data-installed={present ? "true" : "false"}
              data-kind={manifest.kind}
            >
              <div>
                <h3>{manifest.title}</h3>
                <p className="mono">
                  {manifest.id} {manifest.version} · {manifest.kind}
                </p>
                <p>{manifest.summary}</p>
                <p className="muted">compatibility {manifest.compatibility}</p>
              </div>
              <div className="row-actions">
                <button
                  type="button"
                  data-action="install"
                  disabled={present}
                  onClick={() => void act("/v1/registry/install", { source: "catalog", id: manifest.id })}
                >
                  {present ? "Installed" : "Install"}
                </button>
              </div>
            </article>
          );
        })}
      </section>

      <section
        className="settings-section"
        data-section="skills-library"
        data-scope={`${scope.user}/${scope.project}`}
        data-library={libraryStatus}
        aria-label="Skills library"
      >
        <h2>Skills library</h2>
        <p className="muted settings-empty">
          MOCK library for {scope.user} / {scope.project}. Bindings are stored. Skill bodies are not executed.
          Git URLs are not fetched. Zip archives are not unpacked. A folder locator is recorded and the
          directory is not walked.
        </p>
        <form
          className="skill-form"
          onSubmit={(event) => {
            event.preventDefault();
            setLibraryStatus("loading");
            setBindings([]);
            setScope({ user: draftUser.trim(), project: draftProject.trim() });
          }}
        >
          <label>
            User
            <input
              type="text"
              data-field="skill-user"
              value={draftUser}
              onChange={(event) => setDraftUser(event.target.value)}
            />
          </label>
          <label>
            Project
            <input
              type="text"
              data-field="skill-project"
              value={draftProject}
              onChange={(event) => setDraftProject(event.target.value)}
            />
          </label>
          <button type="submit" data-action="show-library">
            Show library
          </button>
          <label>
            SKILL.md
            <textarea
              data-field="skill-md"
              rows={5}
              value={skillMd}
              onChange={(event) => setSkillMd(event.target.value)}
            />
          </label>
          <button
            type="button"
            data-action="import-skill-md"
            onClick={() =>
              void act("/v1/skills/import", {
                user: scope.user,
                project: scope.project,
                source: "skill_md",
                skill_md: skillMd,
              })
            }
          >
            Import SKILL.md
          </button>
          <label>
            Folder locator
            <input
              type="text"
              data-field="folder-locator"
              value={folderLocator}
              onChange={(event) => setFolderLocator(event.target.value)}
            />
          </label>
          <button
            type="button"
            data-action="import-folder"
            onClick={() =>
              void act("/v1/skills/import", {
                user: scope.user,
                project: scope.project,
                source: "folder",
                locator: folderLocator,
                skill_md: skillMd,
              })
            }
          >
            Import folder
          </button>
          <label>
            Git URL
            <input type="text" data-field="git-url" value={gitUrl} onChange={(event) => setGitUrl(event.target.value)} />
          </label>
          <button
            type="button"
            data-action="import-git"
            onClick={() =>
              void act("/v1/skills/import", {
                user: scope.user,
                project: scope.project,
                source: "git",
                locator: gitUrl,
              })
            }
          >
            Import git
          </button>
          <label>
            Zip name
            <input type="text" data-field="zip-name" value={zipName} onChange={(event) => setZipName(event.target.value)} />
          </label>
          <button
            type="button"
            data-action="import-zip"
            onClick={() =>
              void act("/v1/skills/import", {
                user: scope.user,
                project: scope.project,
                source: "zip",
                locator: zipName,
              })
            }
          >
            Import zip
          </button>
        </form>
        {bindings.length === 0 ? <p className="muted settings-empty">No skills in this library.</p> : null}
        {bindings.map((binding) => (
          <article
            key={`${binding.user}/${binding.project}/${binding.skill_id}`}
            className="settings-row"
            data-skill-id={binding.skill_id}
            data-label={binding.label}
            data-executed={binding.executed ? "true" : "false"}
          >
            <div>
              <h3>{binding.title}</h3>
              <p className="mono">
                {binding.skill_id} · {binding.label}
              </p>
              <p data-skill-note>{binding.note}</p>
              {invokeNotes[binding.skill_id] ? (
                <p data-invoke-result>{invokeNotes[binding.skill_id]}</p>
              ) : null}
            </div>
            <div className="row-actions">
              <button
                type="button"
                data-action="invoke-skill"
                onClick={() =>
                  void act(`/v1/skills/${binding.skill_id}/invoke`, {
                    user: scope.user,
                    project: scope.project,
                  }).then((result) => {
                    const note = result?.note;
                    if (note) {
                      setInvokeNotes((current) => ({ ...current, [binding.skill_id]: note }));
                    }
                  })
                }
              >
                Invoke
              </button>
              <button type="button" data-action="remove-skill" onClick={() => void removeSkill(binding.skill_id)}>
                Remove
              </button>
            </div>
          </article>
        ))}
      </section>
      </>
      ) : null}
    </main>
  );
}
