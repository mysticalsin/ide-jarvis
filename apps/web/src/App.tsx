import { lazy, Suspense, type ReactNode } from "react";
import { AuditLogPage } from "./audit/AuditLogPage";
import { BoardPage } from "./board/BoardPage";
import { PresenceMark } from "./chrome/PresenceMark";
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
import { readRoute, type AppRouteKind } from "./routes";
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

type EditorRoute = AppRouteKind;

function Home({ prepHref }: { prepHref: string | null }) {
  return (
    <main className="home">
      <header className="topbar" data-topbar="">
        <h1>Jarvis editor benchmark</h1>
        <PresenceMark />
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
  const location = readRoute({
    pathname: window.location.pathname,
    hash: window.location.hash,
    search,
  });
  const route: EditorRoute = location.kind;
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
