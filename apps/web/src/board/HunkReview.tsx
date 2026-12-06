import { useCallback, useEffect, useRef, useState, type KeyboardEvent } from "react";
import { commandForDiffKey, moveFocus, type DiffFocus } from "./diffKeys.ts";

interface HunkDecision {
  action: "accept" | "reject" | "comment";
  comment?: string;
  agent_handoff?: "sent" | "mock";
  event_id: string;
}

interface Hunk {
  id: string;
  header: string;
  body: string;
  decision?: HunkDecision | null;
}

interface DiffFile {
  path: string;
  hunks: Hunk[];
}

interface DiffPayload {
  diff?: string;
  source?: string;
  error?: string;
  files?: DiffFile[];
}

type Action = "accept" | "reject" | "comment";

/**
 * Multi-file review of one card's worktree diff.
 * j/k move between hunks, [ ] move between files, and a/r/c decide the focused hunk.
 */
export function HunkReview({
  cardId,
  project,
  onRaw,
}: {
  cardId: string;
  project: string;
  onRaw: (text: string) => void;
}) {
  const rootRef = useRef<HTMLDivElement>(null);
  const [payload, setPayload] = useState<DiffPayload | null>(null);
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [openComment, setOpenComment] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [focus, setFocus] = useState<DiffFocus | null>(null);

  const load = useCallback(async () => {
    const response = await fetch(
      `/v1/cards/${encodeURIComponent(cardId)}/diff?project_id=${encodeURIComponent(project)}&t=${Date.now()}`,
      { cache: "no-store" },
    );
    const body = (await response.json()) as DiffPayload;
    setPayload(body);
    onRaw(body.diff ?? body.error ?? "");
  }, [cardId, project, onRaw]);

  useEffect(() => {
    let cancelled = false;
    const tick = () => {
      if (!cancelled) void load();
    };
    tick();
    const timer = window.setInterval(tick, 400);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [load]);

  const files = payload?.files ?? [];

  useEffect(() => {
    rootRef.current?.focus();
  }, []);

  useEffect(() => {
    const stillThere =
      focus !== null &&
      files.some((file) => file.path === focus.path && file.hunks.some((hunk) => hunk.id === focus.hunkId));
    if (stillThere) return;
    const firstFile = files[0];
    const firstHunk = firstFile?.hunks[0];
    const next = firstFile && firstHunk ? { path: firstFile.path, hunkId: firstHunk.id } : null;
    if (focus?.path === next?.path && focus?.hunkId === next?.hunkId) return;
    setFocus(next);
  }, [files, focus]);

  useEffect(() => {
    rootRef.current?.querySelector('[data-hunk-focus="true"]')?.scrollIntoView({ block: "nearest" });
  }, [focus]);

  useEffect(() => {
    if (!openComment || !rootRef.current) return;
    const node = rootRef.current.querySelector(`[data-comment-text="${cssEscape(openComment)}"]`);
    if (node instanceof HTMLTextAreaElement) node.focus();
  }, [openComment]);

  async function decide(file: DiffFile, hunk: Hunk, action: Action) {
    const comment = drafts[hunk.id]?.trim() ?? "";
    if (action === "comment" && comment === "") {
      setNotice("comment is empty");
      return;
    }
    setBusy(hunk.id);
    setNotice(null);
    const response = await fetch(`/v1/cards/${encodeURIComponent(cardId)}/hunks`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        project_id: project,
        hunk_id: hunk.id,
        path: file.path,
        action,
        comment: action === "comment" ? comment : undefined,
      }),
    });
    const body = (await response.json()) as { error?: string; agent_handoff?: string };
    setBusy(null);
    if (!response.ok) {
      setNotice(body.error ?? "decision failed");
      return;
    }
    if (action === "comment") setOpenComment(null);
    await load();
  }

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    const target = event.target;
    const typing =
      target instanceof HTMLTextAreaElement ||
      target instanceof HTMLInputElement ||
      (target instanceof HTMLElement && target.isContentEditable);
    const command = commandForDiffKey(event.key, typing, event.metaKey || event.ctrlKey || event.altKey);
    if (!command) return;
    event.preventDefault();
    if (command === "next-hunk" || command === "prev-hunk" || command === "next-file" || command === "prev-file") {
      setFocus(moveFocus(files, focus, command));
      rootRef.current?.focus();
      return;
    }
    const hit = findHunk(files, focus);
    if (!hit || busy === hit.hunk.id) return;
    if (command === "comment") {
      setOpenComment(hit.hunk.id);
      return;
    }
    void decide(hit.file, hit.hunk, command);
  }

  return (
    <div
      className="hunk-review"
      data-hunk-review=""
      tabIndex={0}
      ref={rootRef}
      onKeyDown={onKeyDown}
      role="region"
      aria-label="Multi-file diff"
      aria-keyshortcuts="j k [ ] a r c"
      data-focused-hunk={focus?.hunkId ?? ""}
    >
      <p className="diff-keys" data-diff-keys="">
        <kbd>j</kbd> <kbd>k</kbd> hunk <kbd>[</kbd> <kbd>]</kbd> file <kbd>a</kbd> accept <kbd>r</kbd> reject{" "}
        <kbd>c</kbd> comment
      </p>
      <p className="muted" data-diff-source={payload?.source ?? ""}>
        {payload?.source === "worktree" ? "Worktree vs base" : "Diff"}
      </p>
      {notice ? <p className="status">{notice}</p> : null}
      {files.length === 0 ? <p data-empty-hunks="">no changes</p> : null}
      <div className="hunk-layout">
        <nav className="hunk-files" aria-label="Changed files">
          {files.map((file) => (
            <a
              key={file.path}
              href={`#hunk-file-${cssId(file.path)}`}
              data-file={file.path}
              data-file-focus={focus?.path === file.path ? "true" : "false"}
              onClick={(event) => {
                event.preventDefault();
                const hunk = file.hunks[0];
                if (hunk) setFocus({ path: file.path, hunkId: hunk.id });
                rootRef.current?.focus();
              }}
            >
              {file.path}
            </a>
          ))}
        </nav>
        <div className="hunk-files-body">
          {files.map((file) => (
            <section key={file.path} id={`hunk-file-${cssId(file.path)}`} data-file-section={file.path}>
              <h3>{file.path}</h3>
              {file.hunks.map((hunk) => (
                <article
                  key={hunk.id}
                  data-hunk={hunk.id}
                  data-hunk-focus={focus?.hunkId === hunk.id && focus.path === file.path ? "true" : "false"}
                  data-decision={hunk.decision?.action ?? ""}
                >
                  <header>{hunk.header}</header>
                  <HunkLines body={hunk.body} />
                  <div className="hunk-actions">
                    <button
                      type="button"
                      data-accept={hunk.id}
                      disabled={busy === hunk.id}
                      onClick={() => void decide(file, hunk, "accept")}
                    >
                      Accept
                    </button>
                    <button
                      type="button"
                      data-reject={hunk.id}
                      disabled={busy === hunk.id}
                      onClick={() => void decide(file, hunk, "reject")}
                    >
                      Reject
                    </button>
                    <button
                      type="button"
                      data-comment={hunk.id}
                      disabled={busy === hunk.id}
                      onClick={() => setOpenComment(hunk.id)}
                    >
                      Comment
                    </button>
                  </div>
                  {openComment === hunk.id ? (
                    <form
                      onSubmit={(event) => {
                        event.preventDefault();
                        void decide(file, hunk, "comment");
                      }}
                    >
                      <label htmlFor={`comment-${cssId(hunk.id)}`}>Comment to the agent</label>
                      <textarea
                        id={`comment-${cssId(hunk.id)}`}
                        data-comment-text={hunk.id}
                        value={drafts[hunk.id] ?? ""}
                        onChange={(event) =>
                          setDrafts((current) => ({ ...current, [hunk.id]: event.target.value }))
                        }
                      />
                      <button type="submit" data-send-comment={hunk.id} disabled={busy === hunk.id}>
                        Send to agent
                      </button>
                    </form>
                  ) : null}
                  {hunk.decision ? (
                    <p data-decision-label={hunk.id}>
                      {hunk.decision.action}
                      {hunk.decision.comment ? `: ${hunk.decision.comment}` : ""}
                    </p>
                  ) : null}
                  {hunk.decision?.agent_handoff === "mock" ? (
                    <p data-mock="agent" data-hunk-mock={hunk.id}>
                      <strong>MOCK</strong> comment stored on the event log. No live agent session received it.
                    </p>
                  ) : null}
                  {hunk.decision?.agent_handoff === "sent" ? (
                    <p data-agent-handoff="sent" data-hunk-sent={hunk.id}>
                      Comment sent to the agent terminal.
                    </p>
                  ) : null}
                </article>
              ))}
            </section>
          ))}
        </div>
      </div>
    </div>
  );
}

function findHunk(files: DiffFile[], focus: DiffFocus | null): { file: DiffFile; hunk: Hunk } | null {
  if (!focus) return null;
  for (const file of files) {
    if (file.path !== focus.path) continue;
    const hunk = file.hunks.find((item) => item.id === focus.hunkId);
    if (hunk) return { file, hunk };
  }
  return null;
}

function HunkLines({ body }: { body: string }) {
  const lines = body.endsWith("\n") ? body.slice(0, -1).split("\n") : body.split("\n");
  return (
    <pre>
      {lines.map((line, index) => (
        <div key={`${index}-${line}`} className={lineClass(line)}>
          {line.length === 0 ? " " : line}
        </div>
      ))}
    </pre>
  );
}

function lineClass(line: string): string | undefined {
  if (line.startsWith("+")) return "hunk-add";
  if (line.startsWith("-")) return "hunk-del";
  return undefined;
}

function cssId(value: string): string {
  return value.replace(/[^a-zA-Z0-9_-]+/g, "-");
}

function cssEscape(value: string): string {
  if (typeof CSS !== "undefined" && typeof CSS.escape === "function") return CSS.escape(value);
  return value.replace(/["\\]/g, "\\$&");
}
