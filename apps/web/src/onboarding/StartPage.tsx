import { useEffect, useState } from "react";

type Health =
  | { state: "checking" }
  | { state: "down" }
  | { state: "ok"; version: string };

/** Same commands as HOW_TO_RUN.md. The screen does not invent a daemon. */
export const DAEMON_COMMAND = "cargo run -p jarvisd -- --data-dir .jarvis-data";
export const WEB_COMMAND = "pnpm --dir apps/web dev";
export const REPLAY_COMMAND = "cargo run -p jarvisctl -- board examples/events.jsonl";

function isAbort(err: unknown): boolean {
  return err instanceof Error && err.name === "AbortError";
}

export function StartPage({ prepHref }: { prepHref: string | null }) {
  const [health, setHealth] = useState<Health>({ state: "checking" });

  useEffect(() => {
    const controller = new AbortController();
    fetch("/v1/health", { cache: "no-store", signal: controller.signal })
      .then(async (response) => {
        if (!response.ok) throw new Error(String(response.status));
        const body = (await response.json()) as { status?: string; version?: string };
        if (body.status !== "ok" || typeof body.version !== "string" || body.version.length === 0) {
          throw new Error("health");
        }
        setHealth({ state: "ok", version: body.version });
      })
      .catch((err: unknown) => {
        if (isAbort(err)) return;
        setHealth({ state: "down" });
      });
    return () => controller.abort();
  }, []);

  const daemonText =
    health.state === "checking"
      ? "Checking the daemon…"
      : health.state === "down"
        ? "daemon not reachable"
        : `Daemon ok · ${health.version}`;

  return (
    <main className="home" data-page="how-to-run">
      <header className="topbar" data-topbar="">
        <h1>How to run</h1>
      </header>
      <div className="home-body" data-onboarding="">
        <p>
          Start the daemon, then this client. The status line is a live <code>GET /v1/health</code> probe.
        </p>
        <p
          className="home-status"
          role="status"
          data-daemon={health.state}
          data-daemon-version={health.state === "ok" ? health.version : ""}
        >
          {daemonText}
        </p>

        <h2>Steps</h2>
        <ol className="home-steps">
          <li>
            Daemon on <code>127.0.0.1:7341</code>
            <code data-command="daemon">{DAEMON_COMMAND}</code>
          </li>
          <li>
            Web client on <code>127.0.0.1:4173</code>. <code>JARVIS_API</code> overrides the proxy target.
            <code data-command="web">{WEB_COMMAND}</code>
          </li>
          <li>
            Open this page, then the board. Replay without an agent:
            <code data-command="replay">{REPLAY_COMMAND}</code>
          </li>
        </ol>

        <h2>Surfaces</h2>
        <ul data-surfaces="">
          <li>
            <a href="/board?project=jarvis" data-surface="board">
              Board
            </a>
            <span>Event log projection.</span>
          </li>
          <li>
            <a href="/factory?project=jarvis" data-surface="factory">
              Factory
            </a>
            <span>Stage projection of the same log.</span>
          </li>
          <li>
            <a href="/registry" data-surface="registry">
              Runtime registry
            </a>
            <span>Installed plugins, skills, and MCP servers.</span>
          </li>
          <li>
            <a href="/control-room" data-surface="control-room">
              Control Room
            </a>
            <span>Terminals the daemon owns.</span>
          </li>
          <li>
            <a href="/codemirror" data-surface="codemirror">
              CodeMirror 6
            </a>
            <span>Generated file. Editor benchmark.</span>
          </li>
          <li>
            <a href="/monaco" data-surface="monaco">
              Monaco
            </a>
            <span>Generated file. Editor benchmark.</span>
          </li>
          {prepHref ? (
            <li>
              <a href={prepHref} data-surface="universe" data-mock="MOCK">
                Universe prep MOCK
              </a>
              <span>MOCK fixture. Not a live project.</span>
            </li>
          ) : (
            <li data-surface="universe" data-universe="off">
              Universe and Brain are a MOCK fixture and stay off until the address has{" "}
              <code>universe=1</code> or <code>VITE_JARVIS_UNIVERSE=1</code>.
            </li>
          )}
        </ul>

        <h2>Open work</h2>
        <p data-open-stories="US-011 US-014 US-023">
          US-011, US-014, and US-023 stay open. A missing Claude Code or Codex CLI makes{" "}
          <code>POST /v1/cards/{"{id}"}/start</code> return 424 and leaves the card in Ready. That
          response is not those stories.
        </p>
        <p data-factory-hint="factory not connected">
          Without <code>JARVIS_FACTORY_ROOT</code> the board shows factory not connected. Jarvis-native
          cards keep working. <code>examples/events.jsonl</code> is a sample log, not a live session.
        </p>
      </div>
    </main>
  );
}
