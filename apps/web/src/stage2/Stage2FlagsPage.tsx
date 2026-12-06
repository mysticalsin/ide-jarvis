import { useEffect, useState } from "react";
import { fixtureCatalog, isStubFlag, stage2PageEnabled, STUB_NOTE, type Stage2Flag } from "./flags.ts";

type Source = "reading" | "daemon" | "mock";

export function Stage2FlagsPage({ search, envFlag }: { search: string; envFlag?: string }) {
  if (!stage2PageEnabled(search, envFlag)) {
    return (
      <main className="home" data-stage2-flag="off">
        <header className="topbar" data-topbar="">
          <h1>Stage 2 feature flags are off</h1>
        </header>
        <div className="home-body">
          <p>The module switches stay behind the stage2 flag.</p>
        </div>
      </main>
    );
  }
  return <FlagList />;
}

function FlagList() {
  const [source, setSource] = useState<Source>("reading");
  const [modules, setModules] = useState<Stage2Flag[]>(() => fixtureCatalog());

  useEffect(() => {
    const controller = new AbortController();
    const load = async () => {
      try {
        const response = await fetch(`/v1/stage2/flags?t=${Date.now()}`, {
          cache: "no-store",
          signal: controller.signal,
        });
        if (!response.ok) {
          setSource("mock");
          setModules(fixtureCatalog());
          return;
        }
        const body = (await response.json()) as {
          stub?: unknown;
          label?: unknown;
          modules?: unknown;
        };
        const rawModules = Array.isArray(body.modules) ? body.modules : null;
        const listed = rawModules ? rawModules.filter(isStubFlag) : [];
        if (body.stub !== true || body.label !== "MOCK" || !rawModules || listed.length !== rawModules.length) {
          setSource("mock");
          setModules(fixtureCatalog());
          return;
        }
        setModules(listed);
        setSource("daemon");
      } catch {
        if (!controller.signal.aborted) {
          setSource("mock");
          setModules(fixtureCatalog());
        }
      }
    };
    void load();
    return () => controller.abort();
  }, []);

  const banner =
    source === "daemon"
      ? "MOCK stub · read from the daemon"
      : source === "mock"
        ? "MOCK fixture · daemon not connected"
        : "MOCK stub · reading the daemon";

  return (
    <main className="home" data-stage2-flag="on" data-stage2-flags={source}>
      <header className="topbar" data-topbar="">
        <h1>Stage 2 feature flags</h1>
      </header>
      <div className="home-body">
        <p className="stub-banner" data-banner="stub">
          {banner}
        </p>
        <p data-note="stub">{STUB_NOTE}</p>
        <ul className="stage2-flags">
          {modules.map((module) => (
            <li
              key={module.id}
              data-module={module.id}
              data-epic={module.epic}
              data-enabled={module.enabled ? "true" : "false"}
              data-stub="true"
            >
              <span data-label="MOCK">MOCK</span>
              <span>
                {module.epic} {module.title}
              </span>
              <span data-state={module.enabled ? "on" : "off"}>{module.enabled ? "on" : "off"}</span>
            </li>
          ))}
        </ul>
      </div>
    </main>
  );
}
