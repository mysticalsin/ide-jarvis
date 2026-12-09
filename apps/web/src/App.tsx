import { lazy, Suspense, useEffect, useState, type ReactNode } from "react";
import { AuditLogPage } from "./audit/AuditLogPage";
import { BoardPage } from "./board/BoardPage";
import { PresenceMark } from "./chrome/PresenceMark";
import { AppShell } from "./chrome/Shell";
import { ToastHost } from "./chrome/Toast";
import { ControlRoom } from "./control/ControlRoom";
import { ControlRoomStub } from "./control/ControlRoomStub";
import { CrashBundlePage } from "./crash/CrashBundlePage";
import { lineCountFromLocation } from "./document";
import { FactoryPage } from "./factory/FactoryPage";
import { FleetPage } from "./fleet/FleetPage";
import { LessonStudio } from "./lessons/LessonStudio";
import { ModelsPage } from "./models/ModelsPage";
import { WelcomeHost } from "./onboarding/WelcomeFlow";
import { CommandPalette } from "./palette/CommandPalette";
import { RegistryPage } from "./registry/RegistryPage";
import { RosterPage } from "./roster/RosterPage";
import { readRoute, type AppLocation, type AppRouteKind } from "./routes";
import { SettingsPage } from "./settings/SettingsPage";
import { HarnessStudio } from "./studio/HarnessStudio";
import { ActivityPage } from "./studio_workspace/ActivityPage";
import { InboxPage } from "./studio_workspace/InboxPage";
import { StudioHomePage } from "./studio_workspace/StudioHomePage";
import { TasksPage } from "./studio_workspace/TasksPage";
import { universePrepHref } from "./universe/flags";
import { UniversePage } from "./universe/UniversePage";

const CodeWorkspace = lazy(() =>
  import("./code/CodeWorkspace").then((mod) => ({ default: mod.CodeWorkspace })),
);
const ThreadsWorkspace = lazy(() =>
  import("./threads/ThreadsWorkspace").then((mod) => ({ default: mod.ThreadsWorkspace })),
);
const CodeMirrorPane = lazy(() =>
  import("./editors/CodeMirrorPane").then((mod) => ({ default: mod.CodeMirrorPane })),
);
const MonacoPane = lazy(() =>
  import("./editors/MonacoPane").then((mod) => ({ default: mod.MonacoPane })),
);

type EditorRoute = AppRouteKind;

function BenchmarkHome({ prepHref }: { prepHref: string | null }) {
  return (
    <main className="home">
      <header className="topbar" data-topbar="">
        <h1>Jarvis editor benchmark</h1>
        <PresenceMark />
      </header>
      <div className="home-body">
        <p>Open one editor with a generated 50,000-line file, or jump to any IDE Jarvis workspace.</p>
        <div className="benchmark-grid">
          <a className="benchmark-card" href="/threads">
            <strong>Threads</strong>
            <span>Calm thread-first agent control plane, worktrees, checkpoints &amp; 1-click ship</span>
          </a>
          <a className="benchmark-card" href="/code">
            <strong>Code IDE</strong>
            <span>Unified workspace editor, worktrees, inline AI edit, Composer &amp; terminal</span>
          </a>
          <a className="benchmark-card" href="/fleet">
            <strong>Fleet &amp; Autopilot</strong>
            <span>Global multi-project dashboard, approval queue, blast-radius &amp; mission dispatch</span>
          </a>
          <a className="benchmark-card" href="/codemirror">
            <strong>CodeMirror 6</strong>
            <span>Default lightweight code editor (ADR-013)</span>
          </a>
          <a className="benchmark-card" href="/monaco">
            <strong>Monaco</strong>
            <span>Comparison benchmark harness</span>
          </a>
          <a className="benchmark-card" href="/board">
            <strong>Board</strong>
            <span>12-lane fleet command center</span>
          </a>
          <a className="benchmark-card" href="/factory">
            <strong>Factory</strong>
            <span>12-stage workflow projection canvas</span>
          </a>
          <a className="benchmark-card" href="/control-room">
            <strong>Control Room</strong>
            <span>Live multi-agent PTY terminal wall, recipes, room bus &amp; telemetry</span>
          </a>
          <a className="benchmark-card" href="/models">
            <strong>Models &amp; LLMs</strong>
            <span>Connect OpenAI, Anthropic, Gemini, Ollama, or any custom LLM</span>
          </a>
          <a className="benchmark-card" href="/studio">
            <strong>Harness Studio</strong>
            <span>Visualize, build, and auto-route task harnesses</span>
          </a>
          {prepHref ? (
            <a className="benchmark-card" href={prepHref}>
              <strong>Universe prep</strong>
              <span>Codebase sky and Brain fold view</span>
            </a>
          ) : null}
        </div>
      </div>
    </main>
  );
}

/** Search from the real query, or from a hash route the desktop shell uses. */
function locationSearch(): string {
  if (window.location.search) return window.location.search;
  const queryAt = window.location.hash.indexOf("?");
  if (queryAt === -1) return "";
  return window.location.hash.slice(queryAt);
}

function readBrowserLocation(): AppLocation {
  return {
    pathname: window.location.pathname,
    hash: window.location.hash,
    search: locationSearch(),
  };
}

const SELF_LINKED_ROUTES = new Set<EditorRoute>([
  "home",
  "board",
  "threads",
  "code",
  "fleet",
  "factory",
  "registry",
  "control-room",
]);

export function App() {
  const [browserLoc, setBrowserLoc] = useState<AppLocation>(readBrowserLocation);

  useEffect(() => {
    const sync = () => setBrowserLoc(readBrowserLocation());
    window.addEventListener("hashchange", sync);
    window.addEventListener("popstate", sync);
    return () => {
      window.removeEventListener("hashchange", sync);
      window.removeEventListener("popstate", sync);
    };
  }, []);

  const search = browserLoc.search;
  if (new URLSearchParams(search).get("probe") === "error-boundary") {
    throw new Error("probe: error boundary");
  }
  const location = readRoute(browserLoc);
  const route: EditorRoute = location.kind;
  const lineCount = lineCountFromLocation(search);
  const project = new URLSearchParams(search).get("project") || "jarvis";
  const universeFlag = import.meta.env.VITE_JARVIS_UNIVERSE;
  const prepHref = universePrepHref(search, universeFlag);

  let content: ReactNode;
  if (route === "home" || route === "board") {
    content = <BoardPage search={search} />;
  } else if (route === "overview") {
    content = <StudioHomePage search={search} />;
  } else if (route === "inbox") {
    content = <InboxPage search={search} />;
  } else if (route === "tasks") {
    content = <TasksPage search={search} />;
  } else if (route === "activity") {
    content = <ActivityPage search={search} />;
  } else if (route === "threads") {
    content = (
      <Suspense fallback={<p className="status" data-loading="threads">Loading Threads…</p>}>
        <ThreadsWorkspace search={search} />
      </Suspense>
    );
  } else if (route === "code") {
    content = (
      <Suspense fallback={<p className="status" data-loading="editor">Loading Code IDE…</p>}>
        <CodeWorkspace search={search} />
      </Suspense>
    );
  } else if (route === "fleet") {
    content = <FleetPage search={search} />;
  } else if (route === "benchmark") {
    content = <BenchmarkHome prepHref={prepHref} />;
  } else if (route === "universe" || route === "brain") {
    content = <UniversePage search={search} envFlag={universeFlag} initialMode={route} />;
  } else if (route === "factory") {
    content = <FactoryPage search={search} />;
  } else if (route === "registry") {
    content = <RegistryPage />;
  } else if (route === "control-room") {
    content = <ControlRoom search={search} />;
  } else if (route === "control") {
    content = <ControlRoomStub search={search} />;
  } else if (route === "studio") {
    content = <HarnessStudio search={search} />;
  } else if (route === "models") {
    content = <ModelsPage search={search} />;
  } else if (route === "roster") {
    content = <RosterPage search={search} />;
  } else if (route === "lessons") {
    content = <LessonStudio search={search} />;
  } else if (route === "crash-bundle") {
    content = <CrashBundlePage search={search} />;
  } else if (route === "audit") {
    content = <AuditLogPage />;
  } else if (route === "settings") {
    content = <SettingsPage search={search} />;
  } else {
    content = (
      <Suspense fallback={<p className="status" data-loading="editor">Loading editor…</p>}>
        {route === "codemirror" ? (
          <CodeMirrorPane lineCount={lineCount} />
        ) : (
          <MonacoPane lineCount={lineCount} />
        )}
      </Suspense>
    );
  }

  return (
    <>
      <AppShell
        active={route === "home" ? "board" : route}
        project={project}
        link={!SELF_LINKED_ROUTES.has(route)}
        universeEnabled={Boolean(prepHref)}
      >
        {content}
      </AppShell>
      <CommandPalette project={project} search={search} />
      <WelcomeHost project={project} />
      <ToastHost />
    </>
  );
}
