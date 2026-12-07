import { lazy, Suspense, type ReactNode } from "react";
import { AuditLogPage } from "./audit/AuditLogPage";
import { BoardPage } from "./board/BoardPage";
import { AppShell } from "./chrome/Shell";
import { ControlRoom } from "./control/ControlRoom";
import { ControlRoomStub } from "./control/ControlRoomStub";
import { CrashBundlePage } from "./crash/CrashBundlePage";
import { lineCountFromLocation } from "./document";
import { FactoryPage } from "./factory/FactoryPage";
import { LessonStudio } from "./lessons/LessonStudio";
import { CommandPalette } from "./palette/CommandPalette";
import { RegistryPage } from "./registry/RegistryPage";
import { RosterPage } from "./roster/RosterPage";
import { SettingsPage } from "./settings/SettingsPage";
import { HarnessStudio } from "./studio/HarnessStudio";
import { universePrepHref } from "./universe/flags";
import { UniversePage } from "./universe/UniversePage";

const CodeMirrorPane = lazy(() =>
  import("./editors/CodeMirrorPane").then((mod) => ({ default: mod.CodeMirrorPane })),
);
const MonacoPane = lazy(() =>
  import("./editors/MonacoPane").then((mod) => ({ default: mod.MonacoPane })),
);

type EditorRoute =
  | "codemirror"
  | "monaco"
  | "board"
  | "factory"
  | "registry"
  | "studio"
  | "lessons"
  | "settings"
  | "universe"
  | "brain"
  | "control-room"
  | "control"
  | "audit"
  | "roster"
  | "crash-bundle"
  | "home";

function editorFromLocation(pathname: string, hash: string): EditorRoute {
  const hashed = hash.startsWith("#/") ? hash.slice(1) : "";
  const raw = hashed || pathname;
  const path = raw.split("?")[0].replace(/\/+$/, "") || "/";
  if (path.endsWith("/control-room")) return "control-room";
  if (path.endsWith("/control")) return "control";
  if (path.endsWith("/crash-bundle")) return "crash-bundle";
  if (path.endsWith("/board")) return "board";
  if (path.endsWith("/factory")) return "factory";
  if (path.endsWith("/registry")) return "registry";
  if (path.endsWith("/lessons")) return "lessons";
  if (path.endsWith("/studio")) return "studio";
  if (path.endsWith("/audit")) return "audit";
  if (path.endsWith("/settings")) return "settings";
  if (path.endsWith("/codemirror")) return "codemirror";
  if (path.endsWith("/monaco")) return "monaco";
  if (path.endsWith("/universe")) return "universe";
  if (path.endsWith("/brain")) return "brain";
  if (path.endsWith("/roster")) return "roster";
  return "home";
}

function Home({ prepHref }: { prepHref: string | null }) {
  return (
    <main className="home">
      <header className="topbar" data-topbar="">
        <h1>Jarvis editor benchmark</h1>
      </header>
      <div className="home-body">
        <p>Open one editor with a generated 50,000-line file.</p>
        <ul>
          <li>
            <a href="/board">Board</a>
          </li>
          <li>
            <a href="/factory">Factory</a>
          </li>
          <li>
            <a href="/registry">Runtime registry</a>
          </li>
          <li>
            <a href="/control-room">Control Room</a>
          </li>
          <li>
            <a href="/studio">Harness Studio</a>
          </li>
          <li>
            <a href="/lessons">Lessons</a>
          </li>
          <li>
            <a href="/audit">RBAC audit</a>
          </li>
          <li>
            <a href="/settings">Project settings</a>
          </li>
          <li>
            <a href="/roster">Agent roster</a>
          </li>
          <li>
            <a href="/crash-bundle">Crash report</a>
          </li>
          <li>
            <a href="/codemirror">CodeMirror 6</a>
          </li>
          <li>
            <a href="/monaco">Monaco</a>
          </li>
          {prepHref ? (
            <li>
              <a href={prepHref}>Universe prep</a>
            </li>
          ) : null}
        </ul>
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

export function App() {
  const search = locationSearch();
  if (new URLSearchParams(search).get("probe") === "error-boundary") {
    throw new Error("probe: error boundary");
  }
  const route = editorFromLocation(window.location.pathname, window.location.hash);
  const lineCount = lineCountFromLocation(search);
  const project = new URLSearchParams(search).get("project") || "jarvis";
  const universeFlag = import.meta.env.VITE_JARVIS_UNIVERSE;
  const prepHref = universePrepHref(search, universeFlag);

  let page: ReactNode;
  if (route === "universe" || route === "brain") {
    page = <UniversePage search={search} envFlag={universeFlag} initialMode={route} />;
  } else if (route === "factory") {
    page = <FactoryPage search={search} />;
  } else if (route === "registry") {
    page = <RegistryPage />;
  } else if (route === "control-room") {
    page = <ControlRoom search={search} />;
  } else if (route === "studio") {
    page = <HarnessStudio search={search} />;
  } else {
    page = (
      <AppShell active={route} project={project} link={route !== "board"}>
        {route === "home" ? (
          <Home prepHref={prepHref} />
        ) : route === "lessons" ? (
          <LessonStudio search={search} />
        ) : route === "crash-bundle" ? (
          <CrashBundlePage search={search} />
        ) : route === "board" ? (
          <BoardPage search={search} />
        ) : route === "control" ? (
          <ControlRoomStub search={search} />
        ) : route === "audit" ? (
          <AuditLogPage />
        ) : route === "settings" ? (
          <SettingsPage search={search} />
        ) : (
          <Suspense fallback={<p className="status" data-loading="editor">Loading editor…</p>}>
            {route === "codemirror" ? (
              <CodeMirrorPane lineCount={lineCount} />
            ) : (
              <MonacoPane lineCount={lineCount} />
            )}
          </Suspense>
        )}
      </AppShell>
    );
  }

  if (route === "roster") {
    page = <RosterPage search={search} />;
  }

  return (
    <>
      {page}
      <CommandPalette project={project} search={search} />
    </>
  );
}
