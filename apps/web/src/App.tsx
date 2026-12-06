import { lazy, Suspense, useEffect } from "react";
import { AuditLogPage } from "./audit/AuditLogPage";
import { BoardPage } from "./board/BoardPage";
import { AppShell } from "./chrome/Shell";
import { ControlPage } from "./control/ControlPage";
import { ControlRoom } from "./control/ControlRoom";
import { ControlRoomStub } from "./control/ControlRoomStub";
import { lineCountFromLocation } from "./document";
import { FactoryPage } from "./factory/FactoryPage";
import { LessonStudio } from "./lessons/LessonStudio";
import { RegistryPage } from "./registry/RegistryPage";
import { SettingsPage } from "./settings/SettingsPage";
import { HarnessStudio } from "./studio/HarnessStudio";
import { StudioPage } from "./studio/StudioPage";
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
  | "control"
  | "control-mock"
  | "control-room"
  | "studio"
  | "studio-mock"
  | "registry"
  | "lessons"
  | "settings"
  | "universe"
  | "brain"
  | "audit"
  | "home";

function editorFromLocation(pathname: string, hash: string, search: string): EditorRoute {
  const hashed = hash.startsWith("#/") ? hash.slice(1) : "";
  const raw = hashed || pathname;
  const [pathPart, hashQuery] = raw.split("?");
  const path = (pathPart || "/").replace(/\/+$/, "") || "/";
  const query = hashQuery ? `?${hashQuery}` : search;
  if (path.endsWith("/control-room")) return "control-room";
  if (path.endsWith("/control")) {
    return new URLSearchParams(query).get("fixture") === "mock" ? "control-mock" : "control";
  }
  if (path.endsWith("/board")) return "board";
  if (path.endsWith("/factory")) return "factory";
  if (path.endsWith("/registry")) return "registry";
  if (path.endsWith("/lessons")) return "lessons";
  if (path.endsWith("/audit")) return "audit";
  if (path.endsWith("/settings")) return "settings";
  if (path.endsWith("/studio")) {
    return new URLSearchParams(query).get("fixture") === "mock" ? "studio-mock" : "studio";
  }
  if (path.endsWith("/codemirror")) return "codemirror";
  if (path.endsWith("/monaco")) return "monaco";
  if (path.endsWith("/universe")) return "universe";
  if (path.endsWith("/brain")) return "brain";
  return "home";
}

function Home({ prepHref }: { prepHref: string | null }) {
  return (
    <main id="main" tabIndex={-1} className="home">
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

const PAGE_TITLE: Record<EditorRoute, string> = {
  home: "Jarvis editor benchmark",
  board: "Board",
  factory: "Factory",
  control: "Control Room",
  "control-mock": "Control Room",
  "control-room": "Control Room",
  studio: "Harness Studio",
  "studio-mock": "Harness Studio",
  registry: "Runtime registry",
  lessons: "Lessons",
  settings: "Project settings",
  audit: "RBAC audit",
  codemirror: "CodeMirror 6 benchmark",
  monaco: "Monaco benchmark",
  universe: "Universe",
  brain: "Brain",
};

export function App() {
  const search = locationSearch();
  if (new URLSearchParams(search).get("probe") === "error-boundary") {
    throw new Error("probe: error boundary");
  }
  const route = editorFromLocation(window.location.pathname, window.location.hash, search);
  const lineCount = lineCountFromLocation(search);

  useEffect(() => {
    if (route === "codemirror" || route === "monaco") return;
    document.title = PAGE_TITLE[route];
  }, [route]);
  const project = new URLSearchParams(search).get("project") || "jarvis";
  const universeFlag = import.meta.env.VITE_JARVIS_UNIVERSE;
  const prepHref = universePrepHref(search, universeFlag);

  if (route === "universe" || route === "brain") {
    return <UniversePage search={search} envFlag={universeFlag} initialMode={route} />;
  }

  if (route === "factory") {
    return <FactoryPage search={search} />;
  }

  if (route === "registry") {
    return <RegistryPage />;
  }

  if (route === "control-room") {
    return <ControlRoom search={search} />;
  }

  if (route === "studio") {
    return <HarnessStudio search={search} />;
  }

  const shellActive = route === "studio-mock" ? "studio" : route === "control-mock" ? "control" : route;

  return (
    <AppShell active={shellActive} project={project}>
      {route === "home" ? (
        <Home prepHref={prepHref} />
      ) : route === "lessons" ? (
        <LessonStudio search={search} />
      ) : route === "board" ? (
        <BoardPage search={search} />
      ) : route === "control" ? (
        <ControlRoomStub search={search} />
      ) : route === "audit" ? (
        <AuditLogPage />
      ) : route === "settings" ? (
        <SettingsPage search={window.location.search} />
      ) : route === "control-mock" ? (
        <ControlPage search={search} />
      ) : route === "studio-mock" ? (
        <StudioPage search={search} />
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
