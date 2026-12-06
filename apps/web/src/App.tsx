import { lazy, Suspense } from "react";
import { lineCountFromLocation } from "./document";

const CodeMirrorPane = lazy(() =>
  import("./editors/CodeMirrorPane").then((mod) => ({ default: mod.CodeMirrorPane })),
);
const MonacoPane = lazy(() =>
  import("./editors/MonacoPane").then((mod) => ({ default: mod.MonacoPane })),
);

type EditorRoute = "codemirror" | "monaco" | "home";

function editorFromLocation(pathname: string, hash: string): EditorRoute {
  const hashed = hash.startsWith("#/") ? hash.slice(1) : "";
  const path = (hashed || pathname).replace(/\/+$/, "") || "/";
  if (path.endsWith("/codemirror")) return "codemirror";
  if (path.endsWith("/monaco")) return "monaco";
  return "home";
}

export function App() {
  const route = editorFromLocation(window.location.pathname, window.location.hash);
  const lineCount = lineCountFromLocation(window.location.search);

  if (route === "home") {
    return (
      <main className="home">
        <h1>Jarvis editor benchmark</h1>
        <p>Open one editor with a generated 50,000-line file.</p>
        <ul>
          <li>
            <a href="/codemirror">CodeMirror 6</a>
          </li>
          <li>
            <a href="/monaco">Monaco</a>
          </li>
        </ul>
      </main>
    );
  }

  return (
    <Suspense fallback={<p className="status">Loading editor…</p>}>
      {route === "codemirror" ? <CodeMirrorPane lineCount={lineCount} /> : <MonacoPane lineCount={lineCount} />}
    </Suspense>
  );
}
