import { useCallback, useEffect, useState } from "react";

type SecretSlot = {
  name: string;
  purpose: string;
  bound: boolean;
};

type ProviderStub = {
  id: string;
  title: string;
  kind: string;
  summary: string;
  label: string;
  is_default: boolean;
  secrets: SecretSlot[];
};

type InjectionPreview = {
  card_id: string;
  label: string;
  manifest_names: string[];
  injected_names: string[];
  unavailable_names: string[];
  omitted_names: string[];
};

type SecretsDocument = {
  label: string;
  note: string;
  stores_values: boolean;
  writes_git: boolean;
  copies_user_environment: boolean;
  providers: ProviderStub[];
  preview: InjectionPreview;
};

function names(values: string[]): string {
  return values.length ? values.join(", ") : "none";
}

export function SecretsPage() {
  const [document, setDocument] = useState<SecretsDocument | null>(null);
  const [status, setStatus] = useState<"loading" | "ready" | "unavailable">("loading");

  const reload = useCallback(async () => {
    try {
      const response = await fetch("/v1/workspace/secrets", { cache: "no-store" });
      if (!response.ok) {
        setStatus("unavailable");
        setDocument(null);
        return;
      }
      const body = (await response.json()) as SecretsDocument;
      setDocument(body);
      setStatus("ready");
    } catch {
      setStatus("unavailable");
      setDocument(null);
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  const label = document?.label ?? "MOCK";

  return (
    <main
      className="registry-page"
      data-page="workspace-secrets"
      data-status={status}
      data-label={label}
    >
      <header className="registry-bar">
        <div>
          <h1>Workspace provider secrets</h1>
          <p className="muted">Secret names for each workspace provider.</p>
        </div>
        <div className="row-actions">
          <span className="badge badge-mock" data-mock="">
            {label}
          </span>
          <a href="/">Home</a>
        </div>
      </header>

      {status === "loading" ? <p className="muted">Loading secret names…</p> : null}
      {status === "unavailable" ? (
        <p className="registry-error" data-error="">
          Secrets catalog unavailable. {label}
        </p>
      ) : null}

      {document ? (
        <>
          <p
            data-note=""
            data-stores-values={document.stores_values ? "true" : "false"}
            data-writes-git={document.writes_git ? "true" : "false"}
            data-copies-environment={document.copies_user_environment ? "true" : "false"}
          >
            {document.note}
          </p>

          <section className="settings-section" data-section="providers" aria-label="Workspace providers">
            <h2>Providers</h2>
            {document.providers.map((provider) => (
              <article
                key={provider.id}
                className="settings-row"
                data-provider-id={provider.id}
                data-kind={provider.kind}
                data-default={provider.is_default ? "true" : "false"}
                data-secret-count={provider.secrets.length}
                data-label={provider.label}
              >
                <div>
                  <h3>{provider.title}</h3>
                  <p className="mono">
                    {provider.id} · {provider.kind}
                  </p>
                  <p>{provider.summary}</p>
                  {provider.secrets.length === 0 ? (
                    <p className="muted" data-no-secrets="">
                      No secret slots.
                    </p>
                  ) : (
                    <ul className="secret-slots">
                      {provider.secrets.map((slot) => (
                        <li key={slot.name} data-secret-name={slot.name} data-bound={slot.bound ? "true" : "false"}>
                          <span className="mono">{slot.name}</span>
                          <span>{slot.purpose}</span>
                          <span className="badge badge-wait">{slot.bound ? "Bound" : "Unbound"}</span>
                          <button type="button" data-action="bind" disabled>
                            MOCK · value not accepted
                          </button>
                        </li>
                      ))}
                    </ul>
                  )}
                </div>
                <div className="row-actions">
                  <span className="badge badge-mock">{provider.label}</span>
                  {provider.is_default ? <span className="badge">Default</span> : null}
                </div>
              </article>
            ))}
          </section>

          <section
            className="settings-section"
            data-section="injection-preview"
            aria-label="Injection preview"
            data-card={document.preview.card_id}
            data-injected={document.preview.injected_names.join(",")}
            data-omitted={document.preview.omitted_names.join(",")}
            data-unavailable={document.preview.unavailable_names.join(",")}
          >
            <h2>Injection preview</h2>
            <div className="settings-row">
              <div>
                <p>
                  <span className="badge badge-mock">{document.preview.label}</span> Card{" "}
                  <span className="mono">{document.preview.card_id}</span>
                </p>
                <p>Manifest names: {names(document.preview.manifest_names)}</p>
                <p data-injected-names="">Injected: {names(document.preview.injected_names)}</p>
                <p data-omitted-names="">Omitted: {names(document.preview.omitted_names)}</p>
                <p data-unavailable-names="">Unavailable: {names(document.preview.unavailable_names)}</p>
              </div>
            </div>
          </section>
        </>
      ) : null}
    </main>
  );
}
