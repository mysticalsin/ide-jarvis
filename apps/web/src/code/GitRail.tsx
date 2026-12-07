import { useCallback, useEffect, useState } from "react";

export interface CommitRef {
  name: string;
  kind: string;
}

export interface GraphEdge {
  from_lane: number;
  to_lane: number;
  to_row: number;
  color_idx: number;
}

export interface GraphCommit {
  row: number;
  hash: string;
  short_hash: string;
  parents: string[];
  refs: CommitRef[];
  author: string;
  ts_sec: number;
  subject: string;
  lane: number;
  color_idx: number;
  edges: GraphEdge[];
}

export interface GitBranchInfo {
  name: string;
  current: boolean;
  upstream: string | null;
  compare_base: string | null;
  ahead: number;
  behind: number;
  sha: string;
}

export interface GitWorktreeInfo {
  path: string;
  branch: string;
  head: string;
  is_main: boolean;
  prunable: boolean;
  ahead: number;
  behind: number;
}

export interface GitPrCheck {
  name?: string;
  status?: string;
  conclusion?: string | null;
}

export interface GitPrInfo {
  number?: number;
  title?: string;
  url?: string;
  state?: string;
  mergeStateStatus?: string;
  statusCheckRollup?: GitPrCheck[];
}

export interface GitGraphData {
  root: string;
  branch: string;
  max_lanes: number;
  commits: GraphCommit[];
  branches: GitBranchInfo[];
  worktrees: GitWorktreeInfo[];
  gh_available: boolean;
  pr: GitPrInfo | null;
}

const ROW_H = 28;
const LANE_W = 14;
const PAD_X = 10;

const LANE_COLORS = [
  "var(--accent)",
  "var(--pass)",
  "var(--wait)",
  "var(--fail)",
  "color-mix(in srgb, var(--accent) 60%, var(--pass))",
  "color-mix(in srgb, var(--wait) 65%, var(--accent))",
];

function laneStroke(colorIdx: number): string {
  return LANE_COLORS[colorIdx % LANE_COLORS.length];
}

function summarizePrChecks(rollup?: GitPrCheck[]): { pass: number; fail: number; pending: number } {
  let pass = 0;
  let fail = 0;
  let pending = 0;
  for (const item of rollup ?? []) {
    const c = (item.conclusion ?? "").toUpperCase();
    const s = (item.status ?? "").toUpperCase();
    if (c === "SUCCESS" || c === "NEUTRAL" || c === "SKIPPED") pass += 1;
    else if (c === "FAILURE" || c === "TIMED_OUT" || c === "CANCELLED" || c === "ACTION_REQUIRED")
      fail += 1;
    else if (s) pending += 1;
  }
  return { pass, fail, pending };
}

export function GitRail({
  project,
  root,
  refreshSignal,
  onSelectRoot,
  onRepoChanged,
}: {
  project: string;
  root: string;
  refreshSignal?: unknown;
  onSelectRoot: (nextRoot: string) => void;
  onRepoChanged: () => Promise<void> | void;
}) {
  const [graph, setGraph] = useState<GitGraphData | null>(null);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [feedback, setFeedback] = useState<{ tone: "ok" | "err"; text: string } | null>(null);

  const [newBranch, setNewBranch] = useState("");
  const [rebaseOnto, setRebaseOnto] = useState("");
  const [squashOpen, setSquashOpen] = useState(false);
  const [squashCount, setSquashCount] = useState(2);
  const [squashMsg, setSquashMsg] = useState("");
  const [newWtBranch, setNewWtBranch] = useState("");

  const loadGraph = useCallback(async () => {
    if (!root) return;
    setLoading(true);
    try {
      const params = new URLSearchParams({ project, root, limit: "36" });
      const res = await fetch(`/v1/code/git/graph?${params.toString()}`, { cache: "no-store" });
      if (!res.ok) return;
      const body = (await res.json()) as GitGraphData;
      setGraph(body);
      setRebaseOnto((prev) => {
        if (prev && body.branches.some((b) => b.name === prev && !b.current)) return prev;
        return body.branches.find((b) => !b.current)?.name ?? "";
      });
    } finally {
      setLoading(false);
    }
  }, [project, root]);

  useEffect(() => {
    void loadGraph();
  }, [loadGraph, refreshSignal]);

  const runAction = async (
    endpoint: string,
    payload: Record<string, unknown>,
    successMsg: (body: Record<string, unknown>) => string,
  ) => {
    if (!root || busy) return false;
    setBusy(true);
    setFeedback(null);
    try {
      const res = await fetch(endpoint, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ project, root, ...payload }),
      });
      const body = (await res.json().catch(() => ({}))) as Record<string, unknown>;
      if (!res.ok) {
        setFeedback({
          tone: "err",
          text: String(body.error || `Git operation failed (${res.status})`),
        });
        return false;
      }
      setFeedback({ tone: "ok", text: successMsg(body) });
      await onRepoChanged();
      await loadGraph();
      return true;
    } finally {
      setBusy(false);
    }
  };

  const branches = graph?.branches ?? [];
  const worktrees = graph?.worktrees ?? [];
  const commits = graph?.commits ?? [];
  const otherBranches = branches.filter((b) => !b.current);
  const svgW = Math.max(24, PAD_X * 2 + Math.max(0, (graph?.max_lanes ?? 1) - 1) * LANE_W);
  const svgH = Math.max(ROW_H, commits.length * ROW_H);
  const prSummary = graph?.pr ? summarizePrChecks(graph.pr.statusCheckRollup) : null;

  return (
    <div className="git-rail" data-git-rail="">
      {/* PR / CI status */}
      <div className="git-rail-pr" data-git-pr-status="">
        {graph?.pr ? (
          <div className="git-pr-row">
            <a
              className="git-pr-link mono"
              href={graph.pr.url || "#"}
              target="_blank"
              rel="noreferrer"
            >
              PR #{graph.pr.number}
            </a>
            <span className="git-pr-title" title={graph.pr.title || ""}>
              {graph.pr.title}
            </span>
            {prSummary ? (
              <span className="git-pr-checks mono">
                {prSummary.pass > 0 ? <em className="add">✓{prSummary.pass}</em> : null}
                {prSummary.fail > 0 ? <em className="del">✗{prSummary.fail}</em> : null}
                {prSummary.pending > 0 ? <em className="wait">…{prSummary.pending}</em> : null}
              </span>
            ) : null}
          </div>
        ) : (
          <span className="muted git-pr-empty">
            {graph?.gh_available
              ? "No open pull request on current branch."
              : "PR checks unavailable (offline or no GitHub remote)."}
          </span>
        )}
      </div>

      {feedback ? (
        <div
          className={`git-rail-feedback ${feedback.tone === "err" ? "is-err" : "is-ok"}`}
          data-git-rail-feedback={feedback.tone}
          role="status"
        >
          {feedback.text}
        </div>
      ) : null}

      {/* Branches & Rebase / Squash */}
      <section className="git-rail-sec" data-git-branches="">
        <div className="git-rail-head">
          <span className="muted">Branches ({branches.length})</span>
          <button
            type="button"
            className={`code-mini-btn ${squashOpen ? "is-on" : ""}`}
            data-git-squash-toggle=""
            onClick={() => setSquashOpen((v) => !v)}
          >
            Squash
          </button>
        </div>

        <form
          className="git-inline-form"
          onSubmit={(e) => {
            e.preventDefault();
            const name = newBranch.trim();
            if (!name) return;
            void runAction("/v1/code/git/branch", { action: "create", name }, (b) =>
              `Checked out new branch ${String(b.branch || name)}`,
            ).then((ok) => {
              if (ok) setNewBranch("");
            });
          }}
        >
          <input
            type="text"
            className="git-rail-input mono"
            data-git-branch-create-input=""
            placeholder="new-branch-name…"
            value={newBranch}
            disabled={busy}
            onChange={(e) => setNewBranch(e.target.value)}
          />
          <button
            type="submit"
            className="code-mini-btn"
            data-git-branch-create-btn=""
            disabled={busy || !newBranch.trim()}
          >
            + Branch
          </button>
        </form>

        {otherBranches.length > 0 ? (
          <div className="git-rebase-row">
            <select
              className="git-rail-select mono"
              data-git-rebase-select=""
              aria-label="Rebase target branch"
              value={rebaseOnto}
              disabled={busy}
              onChange={(e) => setRebaseOnto(e.target.value)}
            >
              {otherBranches.map((b) => (
                <option key={b.name} value={b.name}>
                  onto {b.name}
                </option>
              ))}
            </select>
            <button
              type="button"
              className="code-mini-btn"
              data-git-rebase-btn=""
              disabled={busy || !rebaseOnto}
              onClick={() =>
                void runAction(
                  "/v1/code/git/rebase",
                  { onto: rebaseOnto },
                  (b) => `Rebased onto ${String(b.onto || rebaseOnto)} (${String(b.sha || "")})`,
                )
              }
            >
              Rebase
            </button>
          </div>
        ) : null}

        {squashOpen ? (
          <form
            className="git-squash-box"
            data-git-squash-form=""
            onSubmit={(e) => {
              e.preventDefault();
              if (!squashMsg.trim() || squashCount < 2) return;
              void runAction(
                "/v1/code/git/squash",
                { count: squashCount, message: squashMsg.trim() },
                (b) => `Squashed ${squashCount} commits → ${String(b.sha || "")}`,
              ).then((ok) => {
                if (ok) {
                  setSquashMsg("");
                  setSquashOpen(false);
                }
              });
            }}
          >
            <div className="git-squash-top">
              <label className="muted" htmlFor="git-squash-cnt">
                Last
              </label>
              <input
                id="git-squash-cnt"
                type="number"
                min={2}
                max={50}
                className="git-squash-num mono"
                data-git-squash-count=""
                value={squashCount}
                onChange={(e) => setSquashCount(Math.max(2, Number(e.target.value) || 2))}
              />
              <span className="muted">commits</span>
            </div>
            <div className="git-inline-form">
              <input
                type="text"
                className="git-rail-input"
                data-git-squash-msg=""
                placeholder="Squash commit message…"
                value={squashMsg}
                onChange={(e) => setSquashMsg(e.target.value)}
              />
              <button
                type="submit"
                className="btn-accent code-mini-btn"
                data-git-squash-run=""
                disabled={busy || !squashMsg.trim() || squashCount < 2}
              >
                Squash
              </button>
            </div>
          </form>
        ) : null}

        <ul className="git-branch-list">
          {branches.map((b) => (
            <li
              key={b.name}
              className={`git-branch-item ${b.current ? "is-current" : ""}`}
              data-git-branch={b.name}
            >
              <button
                type="button"
                className="git-branch-switch mono"
                data-git-branch-switch={b.name}
                disabled={busy || b.current}
                title={b.current ? `Current branch (${b.sha})` : `Checkout ${b.name}`}
                onClick={() =>
                  void runAction(
                    "/v1/code/git/branch",
                    { action: "switch", name: b.name },
                    () => `Switched to ${b.name}`,
                  )
                }
              >
                <span className="git-branch-dot" aria-hidden="true">
                  {b.current ? "●" : "○"}
                </span>
                <span className="git-branch-name">{b.name}</span>
              </button>
              <span className="git-ab-pills mono">
                {b.ahead > 0 ? (
                  <span className="git-ab-pill is-ahead" data-git-branch-ahead={b.name}>
                    ↑{b.ahead}
                  </span>
                ) : null}
                {b.behind > 0 ? (
                  <span className="git-ab-pill is-behind" data-git-branch-behind={b.name}>
                    ↓{b.behind}
                  </span>
                ) : null}
              </span>
              {!b.current ? (
                <button
                  type="button"
                  className="code-mini-btn git-branch-del"
                  aria-label={`Delete branch ${b.name}`}
                  data-git-branch-delete={b.name}
                  disabled={busy}
                  onClick={() =>
                    void runAction(
                      "/v1/code/git/branch",
                      { action: "delete", name: b.name },
                      () => `Deleted branch ${b.name}`,
                    )
                  }
                >
                  ×
                </button>
              ) : null}
            </li>
          ))}
        </ul>
      </section>

      {/* Worktrees */}
      <section className="git-rail-sec" data-git-worktrees="">
        <div className="git-rail-head">
          <span className="muted">Worktrees ({worktrees.length})</span>
          <button
            type="button"
            className="code-mini-btn"
            data-git-worktree-prune=""
            disabled={busy}
            onClick={() =>
              void runAction("/v1/code/git/worktree", { action: "prune" }, () => "Pruned stale worktrees")
            }
          >
            Prune
          </button>
        </div>
        <form
          className="git-inline-form"
          onSubmit={(e) => {
            e.preventDefault();
            const br = newWtBranch.trim();
            if (!br) return;
            void runAction("/v1/code/git/worktree", { action: "create", branch: br }, (body) =>
              `Created worktree on ${String(body.branch || br)}`,
            ).then((ok) => {
              if (ok) setNewWtBranch("");
            });
          }}
        >
          <input
            type="text"
            className="git-rail-input mono"
            data-git-worktree-branch=""
            placeholder="worktree branch…"
            value={newWtBranch}
            disabled={busy}
            onChange={(e) => setNewWtBranch(e.target.value)}
          />
          <button
            type="submit"
            className="code-mini-btn"
            data-git-worktree-create=""
            disabled={busy || !newWtBranch.trim()}
          >
            + Worktree
          </button>
        </form>
        <ul className="git-wt-list">
          {worktrees.map((wt) => {
            const active = wt.path === root;
            return (
              <li
                key={wt.path}
                className={`git-wt-item ${active ? "is-active" : ""}`}
                data-git-worktree-row={wt.path}
              >
                <button
                  type="button"
                  className="git-wt-open mono"
                  data-git-worktree-open={wt.path}
                  disabled={active}
                  title={wt.path}
                  onClick={() => onSelectRoot(wt.path)}
                >
                  <span>{wt.branch}</span>
                  {wt.is_main ? <span className="git-ref-badge">main</span> : null}
                  {wt.prunable ? <span className="git-ref-badge is-warn">prunable</span> : null}
                  {wt.ahead > 0 ? <span className="git-ab-pill is-ahead">↑{wt.ahead}</span> : null}
                  {wt.behind > 0 ? <span className="git-ab-pill is-behind">↓{wt.behind}</span> : null}
                </button>
                {!wt.is_main ? (
                  <button
                    type="button"
                    className="code-mini-btn"
                    data-git-worktree-remove={wt.path}
                    disabled={busy}
                    title="Remove worktree"
                    onClick={() =>
                      void runAction(
                        "/v1/code/git/worktree",
                        { action: "remove", path: wt.path, force: true },
                        () => `Removed worktree ${wt.branch}`,
                      )
                    }
                  >
                    ×
                  </button>
                ) : null}
              </li>
            );
          })}
        </ul>
      </section>

      {/* SVG Commit Graph */}
      <section className="git-rail-sec" data-git-graph-section="">
        <div className="git-rail-head">
          <span className="muted">Commit Graph</span>
          {loading ? <span className="muted mono">…</span> : null}
        </div>
        {commits.length === 0 ? (
          <p className="muted git-graph-empty">No commits recorded yet.</p>
        ) : (
          <div className="git-graph-wrap">
            <svg
              className="git-graph-svg"
              data-git-graph-svg=""
              width={svgW}
              height={svgH}
              viewBox={`0 0 ${svgW} ${svgH}`}
              aria-label="Git commit graph"
            >
              {commits.map((c) => {
                const x1 = PAD_X + c.lane * LANE_W;
                const y1 = c.row * ROW_H + ROW_H / 2;
                return c.edges.map((edge, idx) => {
                  const x2 = PAD_X + edge.to_lane * LANE_W;
                  const y2 = edge.to_row * ROW_H + ROW_H / 2;
                  const stroke = laneStroke(edge.color_idx);
                  if (x1 === x2) {
                    return (
                      <line
                        key={`${c.hash}-${idx}`}
                        x1={x1}
                        y1={y1}
                        x2={x2}
                        y2={y2}
                        stroke={stroke}
                        strokeWidth={1.75}
                      />
                    );
                  }
                  const midY = (y1 + y2) / 2;
                  return (
                    <path
                      key={`${c.hash}-${idx}`}
                      d={`M ${x1} ${y1} C ${x1} ${midY}, ${x2} ${midY}, ${x2} ${y2}`}
                      fill="none"
                      stroke={stroke}
                      strokeWidth={1.75}
                    />
                  );
                });
              })}
              {commits.map((c) => {
                const cx = PAD_X + c.lane * LANE_W;
                const cy = c.row * ROW_H + ROW_H / 2;
                const fill = laneStroke(c.color_idx);
                return (
                  <circle
                    key={c.hash}
                    data-git-commit={c.short_hash}
                    cx={cx}
                    cy={cy}
                    r={4}
                    fill={fill}
                    stroke="var(--bg)"
                    strokeWidth={1.5}
                  />
                );
              })}
            </svg>
            <ol className="git-commit-rows">
              {commits.map((c) => (
                <li key={c.hash} className="git-commit-row" title={`${c.short_hash} · ${c.author}`}>
                  <div className="git-commit-top">
                    <span className="git-commit-sha mono">{c.short_hash}</span>
                    {c.refs.slice(0, 2).map((r) => (
                      <span key={`${r.kind}-${r.name}`} className={`git-ref-badge is-${r.kind} mono`}>
                        {r.name}
                      </span>
                    ))}
                  </div>
                  <span className="git-commit-subj">{c.subject}</span>
                </li>
              ))}
            </ol>
          </div>
        )}
      </section>
    </div>
  );
}
