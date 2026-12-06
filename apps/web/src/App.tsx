import { lazy, Suspense } from "react";
import { BoardPage } from "./board/BoardPage";
import { AppShell } from "./chrome/Shell";
import { lineCountFromLocation } from "./document";

const CodeMirrorPane = lazy(() =>
  import("./editors/CodeMirrorPane").then((mod) => ({ default: mod.CodeMirrorPane })),
);
const MonacoPane = lazy(() =>
  import("./editors/MonacoPane").then((mod) => ({ default: mod.MonacoPane })),
);

type EditorRoute = "codemirror" | "monaco" | "board" | "home";

function editorFromLocation(pathname: string, hash: string): EditorRoute {
  const hashed = hash.startsWith("#/") ? hash.slice(1) : "";
  const path = (hashed || pathname).replace(/\/+$/, "") || "/";
  if (path.endsWith("/board")) return "board";
  if (path.endsWith("/codemirror")) return "codemirror";
  if (path.endsWith("/monaco")) return "monaco";
  return "home";
}

function Home() {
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
            <a href="/codemirror">CodeMirror 6</a>
          </li>
          <li>
            <a href="/monaco">Monaco</a>
          </li>
        </ul>
      </div>
    </main>
  );
}

export function App() {
  const route = editorFromLocation(window.location.pathname, window.location.hash);
  const lineCount = lineCountFromLocation(window.location.search);
  const project = new URLSearchParams(window.location.search).get("project") || "jarvis";

  return (
    <AppShell active={route} project={project}>
      {route === "home" ? (
        <Home />
      ) : route === "board" ? (
        <BoardPage search={window.location.search} />
      ) : (
        <Suspense fallback={<p className="status">Loading editor…</p>}>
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
