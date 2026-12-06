import { useCallback, useEffect, useState } from "react";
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

type Entry = {
  manifest: Manifest;
  enabled: boolean;
  approval: Approval;
  health: { status: string; check: string };
};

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
  const [status, setStatus] = useState<"loading" | "ready" | "unavailable">("loading");
  const [error, setError] = useState("");

  const reload = useCallback(async () => {
    try {
      const [marketResponse, registryResponse] = await Promise.all([
        fetch("/v1/marketplace", { cache: "no-store" }),
        fetch("/v1/registry", { cache: "no-store" }),
      ]);
      if (!marketResponse.ok || !registryResponse.ok) {
        setStatus("unavailable");
        setError("Registry unavailable");
        return;
      }
      const market = (await marketResponse.json()) as { entries: Manifest[] };
      const registry = (await registryResponse.json()) as { entries: Entry[] };
      setCatalog(market.entries);
      setEntries(registry.entries);
      setStatus("ready");
      setError("");
    } catch {
      setStatus("unavailable");
      setError("Registry unavailable");
    }
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    void reload();
    return () => controller.abort();
  }, [reload]);

  async function act(path: string, body?: unknown) {
    const response = await fetch(path, {
      method: "POST",
      headers: body ? { "content-type": "application/json" } : undefined,
      body: body ? JSON.stringify(body) : undefined,
    });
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
        </div>
        <div className="registry-actions">
          <ThemeSwitch />
          <a href="/">Home</a>
        </div>
      </header>
      {error ? (
        <p className="registry-error" data-error>
          {error}
        </p>
      ) : null}

      <section className="settings-section" data-section="runtime-registry" aria-label="Runtime registry">
        <h2>Installed</h2>
        {entries.length === 0 ? <p className="muted settings-empty">Nothing installed.</p> : null}
        {entries.map((entry) => {
          const state = approvalState(entry.approval);
          const privileged = isPrivileged(entry.manifest);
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
              </div>
            </article>
          );
        })}
      </section>

      <section className="settings-section" data-section="marketplace" aria-label="Marketplace">
        <h2>Marketplace</h2>
        <p className="muted settings-empty">Discovery only. Installing copies an entry into the runtime registry.</p>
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
    </main>
  );
}
