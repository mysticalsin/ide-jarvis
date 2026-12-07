import { useEffect, useMemo, useRef, useState } from "react";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { familyLabel, LANE_LABEL } from "./format";
import { HunkReview } from "./HunkReview";
import { SignalRow } from "./MergeIntel";
import type { Card, MergeIntel } from "./types";
import { attachTerminalTheme, readTerminalTheme } from "../theme/terminalTheme";
import {
  fetchHarnessCatalog,
  formatTokenBudget,
  selectHarnessForTask,
  type HarnessProfile,
  type TaskSelectionResult,
} from "../studio/types";

interface InspectorEvent {
  id: string;
  ts_ms: number;
  seq: number;
  kind: Record<string, unknown> & { type: string };
}

interface InspectorBody {
  card_id: string;
  terminal_id: string | null;
  workspace: { path: string; branch: string; base_commit: string } | null;
  events: InspectorEvent[];
}

type Tab = "terminal" | "diff" | "timeline";

const TABS = ["terminal", "diff", "timeline"] as const;

function laneTone(lane: string, card?: Card): "wait" | "fail" | "pass" | "accent" | "muted" {
  if (card?.blocked) return "fail";
  if (lane === "needs_you" || lane === "qa") return "wait";
  if (lane === "working" || lane === "review") return "accent";
  if (lane === "ready_to_merge" || lane === "merged" || lane === "shipped" || lane === "learned") return "pass";
  if (lane === "dropped") return "fail";
  return "muted";
}

function eventDetail(kind: Record<string, unknown>): string {
  const parts: string[] = [];
  if (typeof kind.title === "string" && kind.title) parts.push(kind.title);
  if (typeof kind.spec_ref === "string" && kind.spec_ref) parts.push(kind.spec_ref);
  if (typeof kind.branch === "string" && kind.branch) parts.push(kind.branch);
  if (typeof kind.reason === "string" && kind.reason) parts.push(kind.reason);
  if (typeof kind.gate === "string" && kind.gate) {
    const passed = kind.passed === true ? "passed" : kind.passed === false ? "failed" : "";
    parts.push(`${kind.gate}${passed ? ` (${passed})` : ""}`);
  }
  if (typeof kind.by === "string" && kind.by) parts.push(`by ${kind.by}`);
  return parts.join(" · ");
}

function formatEventTime(tsMs: number): string {
  if (!Number.isFinite(tsMs) || tsMs <= 0) return String(tsMs);
  if (tsMs < 1_000_000_000_000) return `t=${tsMs}`;
  try {
    return new Date(tsMs).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
  } catch {
    return String(tsMs);
  }
}

export function Inspector({
  cardId,
  card,
  project,
  streamBase,
  focusToken,
  onClose,
  onSelectCard,
  onStartAgent,
  onAnswerCard,
  onMarkReady,
  onApproveMerge,
  onApproveSpec,
  onDropCard,
  intel,
  permalink,
}: {
  cardId: string;
  card?: Card;
  project: string;
  streamBase: string | null;
  focusToken: number;
  onClose: () => void;
  onSelectCard?: (cardId: string) => void;
  onStartAgent?: (cardId: string, agentId: "claude-code" | "codex") => void;
  onAnswerCard?: (cardId: string, action: "approve" | "deny" | "reply", text?: string) => void;
  onMarkReady?: (cardId: string) => void;
  onApproveMerge?: (cardId: string) => void;
  onApproveSpec?: (cardId: string, specRef: string, size: string, touchedPaths: string[]) => void;
  onDropCard?: (cardId: string) => void;
  intel?: MergeIntel;
  permalink?: string;
}) {
  const [tab, setTab] = useState<Tab>("terminal");
  const [body, setBody] = useState<InspectorBody | null>(null);
  const [diff, setDiff] = useState<string>("");
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [copied, setCopied] = useState(false);
  const [replyText, setReplyText] = useState("");
  const [specRef, setSpecRef] = useState("");
  const [specSize, setSpecSize] = useState("M");
  const [touchedDraft, setTouchedDraft] = useState("");
  const [harnessProfiles, setHarnessProfiles] = useState<HarnessProfile[]>([]);
  const [harnessSelection, setHarnessSelection] = useState<TaskSelectionResult | null>(null);
  const [harnessPinEpoch, setHarnessPinEpoch] = useState(0);
  const closeRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (focusToken > 0) closeRef.current?.focus();
  }, [focusToken]);

  useEffect(() => {
    setCopied(false);
    setReplyText("");
    setSpecRef("");
    setSpecSize("M");
    setTouchedDraft("");
    setHarnessSelection(null);
  }, [cardId]);

  useEffect(() => {
    const controller = new AbortController();
    void fetchHarnessCatalog(project, controller.signal).then((cat) => {
      if (cat) setHarnessProfiles(cat.profiles);
    });
    return () => controller.abort();
  }, [project]);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setBody(null);
    setError(null);
    setDiff("");
    const load = async () => {
      try {
        const response = await fetch(
          `/v1/cards/${encodeURIComponent(cardId)}/inspector?project_id=${encodeURIComponent(project)}&t=${Date.now()}`,
          { cache: "no-store" },
        );
        if (!response.ok) {
          if (!cancelled) setError(`inspector request failed: ${response.status}`);
          return;
        }
        const payload = (await response.json()) as InspectorBody;
        if (!cancelled) {
          setBody(payload);
          setError(null);
        }
      } catch (err) {
        if (!cancelled) setError(err instanceof Error ? err.message : "inspector request failed");
      } finally {
        if (!cancelled) setLoading(false);
      }
    };
    void load();
    const timer = window.setInterval(() => void load(), 400);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [cardId, project]);

  const workspace = body?.workspace ?? null;
  const lane = card?.lane ?? "";
  const laneName = lane ? (LANE_LABEL[lane] ?? lane) : "";
  const tone = lane ? laneTone(lane, card) : "muted";
  const family = card ? familyLabel(card.author_family) : "—";
  const overlaps = intel?.conflict.overlaps ?? [];
  const shortLinkLabel = `/board/cards/${cardId}`;

  const touchedPathsKey = useMemo(() => {
    const set = new Set<string>();
    for (const overlap of overlaps) {
      for (const path of overlap.paths) set.add(path);
    }
    for (const ev of body?.events ?? []) {
      const raw = ev.kind.touched_paths;
      if (Array.isArray(raw)) {
        for (const item of raw) {
          if (typeof item === "string" && item.trim()) set.add(item.trim());
        }
      }
    }
    return [...set].sort().join("|");
  }, [overlaps, body?.events]);

  const cardTitle = card?.title ?? "";

  useEffect(() => {
    if (!cardTitle && !lane) return;
    const controller = new AbortController();
    const touched_paths = touchedPathsKey ? touchedPathsKey.split("|") : [];
    void selectHarnessForTask(
      project,
      {
        title: cardTitle,
        lane: lane || null,
        touched_paths,
        card_id: cardId,
      },
      controller.signal,
    ).then((result) => {
      if (result) setHarnessSelection(result);
    });
    return () => controller.abort();
  }, [project, cardId, cardTitle, lane, touchedPathsKey, harnessPinEpoch]);

  const handlePinHarness = async (value: string) => {
    try {
      const response = await fetch(
        `/v1/projects/${encodeURIComponent(project)}/harness/cards/${encodeURIComponent(cardId)}/assign`,
        {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ harness_id: value === "auto" ? null : value }),
        },
      );
      if (response.ok) {
        setHarnessPinEpoch((n) => n + 1);
      }
    } catch {
      // ignore if daemon harness endpoint is unavailable
    }
  };

  return (
    <aside className="inspector" data-inspector={cardId} data-panel="inspector">
      <header className="panel-header">
        <div className="panel-header-title">
          <h2 title={card?.title || cardId}>{card?.title || cardId}</h2>
          <div className="panel-header-sub">
            <span className="mono">{cardId}</span>
            {laneName ? (
              <span className={`lane-pill lane-pill-${tone}`} data-inspector-lane={lane}>
                {laneName}
              </span>
            ) : null}
          </div>
        </div>
        <button ref={closeRef} type="button" data-inspector-close="" onClick={onClose}>
          Close
        </button>
      </header>

      <div className="inspector-context">
        {permalink ? (
          <div className="inspector-link-row">
            <a className="card-permalink" data-card-permalink="" href={permalink} title={permalink}>
              {shortLinkLabel}
            </a>
            <a
              className="btn-ghost-xs inspector-open-code"
              data-inspector-open-code={cardId}
              href={`/code?project=${encodeURIComponent(project)}&card=${encodeURIComponent(cardId)}`}
            >
              Open in Code →
            </a>
            <button
              type="button"
              className="btn-ghost-xs"
              onClick={() => {
                const full = new URL(permalink, window.location.origin).toString();
                void navigator.clipboard?.writeText(full).then(() => {
                  setCopied(true);
                  window.setTimeout(() => setCopied(false), 1600);
                });
              }}
            >
              {copied ? "Copied" : "Copy link"}
            </button>
          </div>
        ) : null}

        {card ? (
          <div className="inspector-objects" data-linked-objects="">
            {card.agent_id ? (
              <span className="obj-chip">
                <span className="obj-k">Agent</span>
                <span className="obj-v">
                  {card.agent_id}
                  {family !== "—" ? ` · ${family}` : ""}
                </span>
              </span>
            ) : null}
            {card.branch ? (
              <span className="obj-chip">
                <span className="obj-k">Branch</span>
                <span className="obj-v mono">{card.branch}</span>
              </span>
            ) : null}
            {card.pr ? (
              <span className="obj-chip">
                <span className="obj-k">PR</span>
                <span className="obj-v mono">{card.pr}</span>
              </span>
            ) : null}
            {overlaps.map((overlap) => (
              <button
                key={overlap.card_id}
                type="button"
                className="obj-chip obj-backlink"
                data-backlink={overlap.card_id}
                title={`Overlaps on ${overlap.paths.join(", ")}`}
                onClick={() => onSelectCard?.(overlap.card_id)}
              >
                <span className="obj-k">Overlap</span>
                <span className="obj-v">↔ {overlap.card_id}</span>
              </button>
            ))}
          </div>
        ) : null}

        {harnessSelection ? (
          <div
            className="inspector-harness-card"
            data-inspector-harness={harnessSelection.selected.id}
            data-inspector-harness-mode={harnessSelection.selection_mode}
          >
            <div className="inspector-harness-top">
              <div className="inspector-harness-title">
                <span
                  className={`hb-dot hb-dot-${harnessSelection.selected.accent || "blue"}`}
                  aria-hidden="true"
                />
                <span className="inspector-harness-mode">
                  {harnessSelection.pinned_on_card
                    ? "Pinned harness"
                    : harnessSelection.selection_mode === "auto"
                      ? `Auto harness · ${harnessSelection.confidence}%`
                      : "Default harness"}
                </span>
                <strong>{harnessSelection.selected.name}</strong>
              </div>
              <a
                className="inspector-harness-link"
                href={`/studio?project=${encodeURIComponent(project)}&harness=${encodeURIComponent(harnessSelection.selected.id)}`}
              >
                Studio →
              </a>
            </div>
            <p className="inspector-harness-reason muted">
              {harnessSelection.reasons[0] || harnessSelection.selected.tagline}
              {" · "}
              <span className="mono">
                {harnessSelection.selected.file.loop_budgets.max_iterations}× /{" "}
                {formatTokenBudget(harnessSelection.selected.file.loop_budgets.max_tokens)}
              </span>
            </p>
            {harnessProfiles.length > 0 ? (
              <div className="inspector-harness-override">
                <label>
                  <span>Routing</span>
                  <select
                    aria-label="Card harness routing"
                    data-inspector-harness-select=""
                    value={harnessSelection.pinned_on_card ? harnessSelection.selected.id : "auto"}
                    onChange={(event) => void handlePinHarness(event.target.value)}
                  >
                    <option value="auto">
                      Auto ({harnessSelection.candidates[0]?.name ?? harnessSelection.selected.name})
                    </option>
                    {harnessProfiles.map((profile) => (
                      <option key={profile.id} value={profile.id}>
                        Pin: {profile.name} (v{profile.file.version})
                      </option>
                    ))}
                  </select>
                </label>
              </div>
            ) : null}
          </div>
        ) : null}

        {card && lane === "needs_you" && onAnswerCard ? (
          <div className="inspector-action-card inspector-action-wait">
            <span className="ask-label">Waiting on you</span>
            <p className="inspector-ask-text">{card.needs_input || "Agent requested input"}</p>
            <div className="needs-answer-buttons">
              <button type="button" className="btn-pass" onClick={() => onAnswerCard(card.id, "approve")}>
                Approve
              </button>
              <button type="button" className="btn-fail" onClick={() => onAnswerCard(card.id, "deny")}>
                Deny
              </button>
            </div>
            <form
              className="needs-reply-form"
              onSubmit={(event) => {
                event.preventDefault();
                const trimmed = replyText.trim();
                if (!trimmed) return;
                onAnswerCard(card.id, "reply", trimmed);
                setReplyText("");
              }}
            >
              <input
                type="text"
                value={replyText}
                placeholder="Send reply to live agent…"
                aria-label="Reply from inspector"
                onChange={(event) => setReplyText(event.target.value)}
              />
              <button type="submit">Reply</button>
            </form>
          </div>
        ) : null}

        {card && lane === "ready" && onStartAgent ? (
          <div className="inspector-quick-bar">
            <button type="button" className="btn-accent" onClick={() => onStartAgent(card.id, "claude-code")}>
              Start Claude Code
            </button>
            <button type="button" onClick={() => onStartAgent(card.id, "codex")}>
              Start Codex
            </button>
          </div>
        ) : null}

        {card && lane === "ideas" && onApproveSpec && onDropCard ? (
          <div className="inspector-action-card" data-inspector-idea-actions={card.id}>
            <div className="idea-spec-grid">
              <div className="idea-spec-row">
                <input
                  data-inspector-spec-ref={card.id}
                  placeholder="openspec/changes/…"
                  value={specRef}
                  onChange={(event) => setSpecRef(event.target.value)}
                />
                <select
                  data-inspector-spec-size={card.id}
                  aria-label="Spec size"
                  value={specSize}
                  onChange={(event) => setSpecSize(event.target.value)}
                >
                  <option>S</option>
                  <option>M</option>
                  <option>L</option>
                </select>
              </div>
              <input
                data-inspector-touched-paths={card.id}
                placeholder="Touched paths (src/a.rs, src/b.rs)"
                aria-label="Touched paths"
                value={touchedDraft}
                onChange={(event) => setTouchedDraft(event.target.value)}
              />
              <div className="idea-spec-buttons">
                <button
                  type="button"
                  className="btn-accent"
                  data-inspector-approve-spec={card.id}
                  onClick={() => {
                    const paths = touchedDraft
                      .split(/[\s,]+/)
                      .map((p) => p.trim())
                      .filter((p) => p.length > 0);
                    onApproveSpec(card.id, specRef, specSize, paths);
                  }}
                >
                  Approve spec
                </button>
                <button
                  type="button"
                  className="btn-ghost-danger"
                  data-inspector-drop={card.id}
                  onClick={() => onDropCard(card.id)}
                >
                  Drop
                </button>
              </div>
            </div>
          </div>
        ) : null}

        {card && lane === "specced" && onMarkReady ? (
          <div className="inspector-quick-bar">
            <button type="button" className="btn-accent" onClick={() => onMarkReady(card.id)}>
              Mark ready
            </button>
          </div>
        ) : null}

        {card && lane === "ready_to_merge" && card.ci_passed === true && onApproveMerge ? (
          <div className="inspector-quick-bar">
            <button type="button" className="btn-pass" onClick={() => onApproveMerge(card.id)}>
              Approve merge
            </button>
          </div>
        ) : null}

        {intel ? <SignalRow cardId={cardId} intel={intel} scope="panel" /> : null}
      </div>

      <div
        className="tabs"
        role="tablist"
        aria-label="Card inspector"
        onKeyDown={(event) => {
          if (event.key !== "ArrowRight" && event.key !== "ArrowLeft") return;
          event.preventDefault();
          event.stopPropagation();
          const index = TABS.indexOf(tab);
          const next =
            event.key === "ArrowRight"
              ? (index + 1) % TABS.length
              : (index - 1 + TABS.length) % TABS.length;
          const name = TABS[next] ?? "terminal";
          setTab(name);
          event.currentTarget.querySelector<HTMLButtonElement>(`[data-tab="${name}"]`)?.focus();
        }}
      >
        {TABS.map((name) => (
          <button
            key={name}
            type="button"
            role="tab"
            data-tab={name}
            aria-pressed={tab === name}
            aria-selected={tab === name}
            tabIndex={tab === name ? 0 : -1}
            onClick={() => setTab(name)}
          >
            {name === "terminal"
              ? "Terminal"
              : name === "diff"
                ? "Diff"
                : `Timeline${body ? ` (${body.events.length})` : ""}`}
          </button>
        ))}
      </div>
      {workspace ? (
        <p className="inspector-path" data-workspace={workspace.path} title={workspace.path}>
          {workspace.branch || "detached"} · {workspace.path}
        </p>
      ) : null}
      <div className="panel-body">
        {error ? <p className="status">{error}</p> : null}
        {loading && !body ? (
          <p className="muted loading" data-loading="inspector" role="status">
            Loading inspector…
          </p>
        ) : null}
        {body ? (
          tab === "terminal" ? (
            workspace && body.terminal_id ? (
              <LiveTerminal terminalId={body.terminal_id} streamBase={streamBase} onError={setError} />
            ) : (
              <EmptyState
                kicker="No live terminal"
                kind="terminal"
                detail="no workspace yet"
                hint={
                  lane === "ideas"
                    ? "Approve a spec on this card, then mark ready to start an agent workspace."
                    : lane === "ready"
                      ? "Start Claude Code or Codex to launch an isolated worktree and PTY."
                      : "A workspace PTY attaches automatically when an agent starts."
                }
              />
            )
          ) : tab === "diff" ? (
            workspace ? (
              <>
                <HunkReview cardId={cardId} project={project} onRaw={setDiff} />
                <pre data-diff="">{diff}</pre>
              </>
            ) : (
              <EmptyState
                kicker="No diff yet"
                kind="diff"
                detail="no workspace yet"
                hint="Workspace file diffs and hunk review controls appear once an agent edits files."
              />
            )
          ) : (body.events.length ?? 0) === 0 ? (
            <EmptyState
              kicker="No events"
              kind="timeline"
              detail="no events yet"
              hint="Every state change on this card is recorded here in append-only order."
            />
          ) : (
            <ol className="inspector-timeline" data-timeline="">
              {(body.events ?? []).map((event) => {
                const detail = eventDetail(event.kind);
                return (
                  <li key={event.id} className="timeline-item">
                    <span className="timeline-seq">#{event.seq}</span>
                    <div className="timeline-content">
                      <div className="timeline-top">
                        <span className="timeline-kind">{event.kind.type}</span>
                        <span className="timeline-time" title={String(event.ts_ms)}>
                          {formatEventTime(event.ts_ms)}
                        </span>
                      </div>
                      {detail ? <span className="timeline-detail">{detail}</span> : null}
                    </div>
                  </li>
                );
              })}
            </ol>
          )
        ) : null}
      </div>
    </aside>
  );
}

function EmptyState({
  kicker,
  kind,
  detail,
  hint,
}: {
  kicker: string;
  kind: string;
  detail: string;
  hint?: string;
}) {
  return (
    <div className="empty-state">
      <p className="empty-title">{kicker}</p>
      <p data-empty={kind}>{detail}</p>
      {hint ? <p className="empty-hint">{hint}</p> : null}
    </div>
  );
}

function LiveTerminal({
  terminalId,
  streamBase,
  onError,
}: {
  terminalId: string;
  streamBase: string | null;
  onError: (message: string) => void;
}) {
  const host = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const node = host.current;
    if (!node) return;
    const term = new Terminal({
      fontSize: 12,
      fontFamily: 'ui-monospace, "SF Mono", SFMono-Regular, Menlo, Consolas, monospace',
      theme: readTerminalTheme(),
    });
    term.open(node);
    const detachTheme = attachTerminalTheme(term);
    const protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
    const base = streamBase
      ? streamBase.replace(/\/$/, "")
      : `${protocol}//${window.location.host}`;
    const socket = new WebSocket(`${base}/v1/terminals/${encodeURIComponent(terminalId)}/attach`);
    socket.binaryType = "arraybuffer";
    socket.onmessage = (message) => {
      if (message.data instanceof ArrayBuffer) term.write(new Uint8Array(message.data));
    };
    socket.onerror = () => onError("terminal attach failed");
    const subscription = term.onData((data) => {
      if (socket.readyState === WebSocket.OPEN) socket.send(data);
    });
    return () => {
      detachTheme();
      subscription.dispose();
      socket.close();
      term.dispose();
    };
  }, [terminalId, streamBase, onError]);

  return <div className="terminal-host" ref={host} data-terminal={terminalId} />;
}
