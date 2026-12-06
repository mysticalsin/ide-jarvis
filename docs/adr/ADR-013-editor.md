# ADR-013: Editor component

**Status.** Accepted
**Date.** 2026-12-06
**Story.** US-024
**Evidence.** [docs/evidence/us-024/benchmark.json](../evidence/us-024/benchmark.json)

## Decision

**Choice.** CodeMirror 6

CodeMirror 6 keystroke-to-paint p95 (17.299999999813735 ms) is lower than Monaco (17.899999999906868 ms).

CodeMirror 6 p95 of 17.299999999813735 ms is not below the 16 ms product target in PRD section 9. Monaco p95 of 17.899999999906868 ms is not below the 16 ms product target in PRD section 9.

The product target is context. The choice follows the rule in the evidence file: lower keystroke-to-paint p95, then lower CDP JS heap after typing if the p95 values are equal. A failed measurement names no winner.

## Context

The web client needs one editor component. The candidates measured here are CodeMirror 6 and Monaco. This record is the US-024 editor selection. It does not change the pack note about Universe and Brain views.

## Method

`apps/web` builds with Vite and serves the production bundle through `vite preview`. Playwright launches headless Chromium (159.0.8154.6) at 1280×800, device scale 1, with launch args `--enable-precise-memory-info --disable-dev-shm-usage`. Node v22.23.5 ran the harness at 2026-12-06T12:43:55.622Z.

Each route generates the document in the browser and mounts one editor. The official run does not pass a line-count override. CodeMirror 6 uses `basicSetup` from the `codemirror` package and a dark 14px theme, with no language mode. Monaco uses `monaco.editor.create` with `language: "plaintext"`, theme `vs-dark`, and a 14px monospace font. Every other Monaco option stays at the library default, including the EditContext input path in Monaco 0.58. The harness focuses CodeMirror's `.cm-content` and Monaco's `.native-edit-context`. Monaco's `.ime-text-area` is read-only and does not accept the typed characters. The cursor is placed at the end of the document before typing starts.

Keystroke-to-paint is measured in the page. A capture-phase `keydown` listener stores `performance.now()` for a single printable character. The editor reports the document change (a CodeMirror user-event `input` transaction, or a Monaco content change that adds text and is not a flush or undo). The page then waits for one animation frame and a message-channel task, which runs after that frame's paint. The next character is sent only after that sample is stored. The characters are the lowercase letters a through z, cycling, 1000 of them. p95 is the nearest-rank percentile: sort ascending and take index `ceil(0.95 * n) - 1`.

Memory for the decision is Chromium's CDP `Performance.getMetrics` value `JSHeapUsedSize` after the last keystroke paint, without a forced collection. The same metric before typing, `performance.memory` when the browser exposes it, a post-GC read when `HeapProfiler.collectGarbage` succeeds, and the browser process-tree RSS are recorded in the evidence file and are not substituted when the primary read fails.

CodeMirror 6 Event Timing keydown duration p95 was 16 ms across 997 entries. The count is not 1,000, so that figure is not used for the decision.
Monaco Event Timing keydown duration p95 was 32 ms across 1000 entries. That figure is not the decision metric.

CodeMirror 6 CDP JSHeapUsedSize was 13276544 bytes before typing and 12297176 bytes after typing. After HeapProfiler.collectGarbage the same metric was 8525312 bytes. Browser process tree RSS after typing was 505405440 bytes across 6 processes.
Monaco CDP JSHeapUsedSize was 23681740 bytes before typing and 30033928 bytes after typing. After HeapProfiler.collectGarbage the same metric was 26101744 bytes. Browser process tree RSS after typing was 541741056 bytes across 6 processes.

## Results

| Editor | Package | Keystroke-to-paint p95 | Samples | JS heap after typing | Characters inserted |
| --- | --- | --- | --- | --- | --- |
| CodeMirror 6 | codemirror@6.0.2 | 17.299999999813735 ms | 1000 | 12297176 bytes | 1000 |
| Monaco | monaco-editor@0.58.0 | 17.899999999906868 ms | 1000 | 30033928 bytes | 1000 |

## Why

CodeMirror 6 keystroke-to-paint p95 (17.299999999813735 ms) is lower than Monaco (17.899999999906868 ms). On the same run, CodeMirror 6's CDP JS heap after typing was 12297176 bytes and Monaco's was 30033928 bytes. Syntax highlighting and language services were left off so the run compares the editing surface rather than a language server. One headless Chromium run is not a distribution; a later run can reverse the order.

## What would reverse it

Run the same harness in the desktop webview, or turn on a language mode and language service, and get a lower p95 for the editor this record did not choose. Also revisit it if the retained heap of the chosen editor, on that later run, is too large for the client budget.

## Dependencies checked 2026-12-06

Versions and license fields below were read from the installed `package.json` files on the measurement machine. Direct dependencies are pinned without ranges in `apps/web/package.json`. The lockfile pins the resolved tree. Registry metadata for the direct dependencies was checked the same day before install.

| Package | Version | License |
| --- | --- | --- |
| react | 19.3.1 | MIT |
| react-dom | 19.3.1 | MIT |
| typescript | 7.0.2 | Apache-2.0 |
| vite | 8.4.1 | MIT |
| @vitejs/plugin-react | 6.3.1 | MIT |
| @types/react | 19.3.3 | MIT |
| @types/react-dom | 19.3.0 | MIT |
| codemirror | 6.0.2 | MIT |
| @codemirror/state | 6.7.6 | MIT |
| @codemirror/view | 6.44.2 | MIT |
| @codemirror/commands | 6.11.2 | MIT |
| @codemirror/language | 6.13.1 | MIT |
| @codemirror/autocomplete | 6.20.4 | MIT |
| @codemirror/search | 6.7.3 | MIT |
| @codemirror/lint | 6.9.8 | MIT |
| monaco-editor | 0.58.0 | MIT |
| playwright | 1.65.2 | Apache-2.0 |
