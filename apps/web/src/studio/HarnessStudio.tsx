import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { HarnessBlueprint, type BlueprintStage } from "./HarnessBlueprint";
import {
  formatTokenBudget,
  safetyPosture,
  selectHarnessForTask,
  type CatalogSnapshot,
  type DiffReport,
  type HarnessAccent,
  type HarnessFile,
  type HarnessProfile,
  type Snapshot,
  type TaskSelectionResult,
} from "./types";

const ACCENTS: { id: HarnessAccent; label: string }[] = [
  { id: "blue", label: "Blue" },
  { id: "amber", label: "Amber" },
  { id: "emerald", label: "Emerald" },
  { id: "violet", label: "Violet" },
  { id: "rose", label: "Rose" },
  { id: "cyan", label: "Cyan" },
];

const TASK_TYPES = [
  "feature",
  "bugfix",
  "ui",
  "security",
  "review",
  "refactor",
  "testing",
  "devops",
  "docs",
  "research",
  "performance",
];

const LANES = ["ideas", "specced", "ready", "working", "review", "qa", "ready_to_merge"];
const SIZES = ["S", "M", "L"];

const CONTEXT_POLICIES = ["surgical", "full-file", "repo-map", "diff-only"];
const MEMORY_POLICIES = [
  "project-and-lessons",
  "security-lessons",
  "read-only-history",
  "stateless",
];

const SKILL_PALETTE = [
  "plan",
  "edit",
  "test",
  "typecheck",
  "reproduce-first",
  "root-cause",
  "bisect",
  "design-system",
  "accessibility",
  "browser-qa",
  "threat-model",
  "diff-audit",
  "spec-conformance",
  "e2e-playwright",
  "refactor",
];

const TOOL_PALETTE = [
  "filesystem",
  "shell",
  "git",
  "search",
  "diff",
  "browser",
  "screenshot",
  "logs",
  "mcp",
];

const PERMISSION_PALETTE = [
  "workspace-write",
  "read-only",
  "run-tests",
  "git-branch",
  "no-network-exfil",
  "redact-secrets",
  "ask-before-shell",
];

const STOP_CONDITION_PALETTE = [
  "tests-pass",
  "typecheck-pass",
  "clippy-clean",
  "regression-test-added",
  "visual-qa-clean",
  "no-console-errors",
  "zero-secret-leaks",
  "verdict-issued",
  "all-gates-green",
];

interface SampleTask {
  label: string;
  title: string;
  task_type: string;
  lane: string;
  paths: string;
  size: string;
}

const SAMPLE_TASKS: SampleTask[] = [
  {
    label: "Bugfix crash",
    title: "Fix panic crash race on worktree teardown",
    task_type: "",
    lane: "ready",
    paths: "crates/jarvis-control/src/lib.rs",
    size: "S",
  },
  {
    label: "Security audit",
    title: "Rotate OAuth token secret in OS keychain RBAC",
    task_type: "",
    lane: "working",
    paths: "crates/jarvis-gateway/src/credentials.rs",
    size: "M",
  },
  {
    label: "UI polish",
    title: "Redesign dark mode drag canvas layout and modal",
    task_type: "",
    lane: "ready",
    paths: "apps/web/src/styles.css, apps/web/src/App.tsx",
    size: "M",
  },
  {
    label: "PR review",
    title: "Audit pull request architecture diff",
    task_type: "",
    lane: "review",
    paths: "",
    size: "M",
  },
  {
    label: "QA E2E gate",
    title: "Add Playwright E2E smoke suite to CI pipeline",
    task_type: "",
    lane: "qa",
    paths: "apps/web/scripts/check-harness.mjs",
    size: "S",
  },
];

interface ConnectedModelEntry {
  provider_id: string;
  provider_name: string;
  model: string;
}

function query(search: string): {
  project: string;
  from: string | null;
  to: string | null;
  harness: string | null;
} {
  const params = new URLSearchParams(search);
  const from = params.get("from");
  const to = params.get("to");
  const harness = params.get("harness");
  return {
    project: params.get("project") || "jarvis",
    from: from === "" ? null : from,
    to: to === "" ? null : to,
    harness: harness === "" ? null : harness,
  };
}

function pair(
  snapshot: Snapshot,
  from: string | null,
  to: string | null,
): { from: string; to: string } | null {
  if (from && to) return { from, to };
  const versions = snapshot.versions.map((item) => item.file.version);
  if (versions.length < 2) return null;
  const production = snapshot.production ?? versions[0];
  const other = [...versions].reverse().find((version) => version !== production);
  if (!other) return null;
  return { from: production, to: other };
}

function list(values: string[]): string {
  return values.length === 0 ? "none" : values.join(", ");
}

function slugify(text: string): string {
  return text
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 64);
}

function bumpSemver(version: string, part: "minor" | "patch"): string {
  const pieces = version.split(".").map((n) => Number.parseInt(n, 10));
  if (pieces.length !== 3 || pieces.some((n) => Number.isNaN(n) || n < 0)) {
    return "1.0.0";
  }
  const [maj, min, pat] = pieces;
  return part === "minor" ? `${maj}.${min + 1}.0` : `${maj}.${min}.${pat + 1}`;
}

function toggleItem(items: string[], value: string): string[] {
  return items.includes(value) ? items.filter((item) => item !== value) : [...items, value];
}

function cloneProfile(profile: HarnessProfile): HarnessProfile {
  return {
    ...profile,
    file: {
      ...profile.file,
      skills: [...profile.file.skills],
      tools: [...profile.file.tools],
      permissions: [...profile.file.permissions],
      loop_budgets: { ...profile.file.loop_budgets },
      stop_conditions: [...profile.file.stop_conditions],
    },
    task_match: {
      ...profile.task_match,
      task_types: [...profile.task_match.task_types],
      keywords: [...profile.task_match.keywords],
      path_patterns: [...profile.task_match.path_patterns],
      lanes: [...profile.task_match.lanes],
      sizes: [...profile.task_match.sizes],
    },
  };
}

function blankProfile(): HarnessProfile {
  return {
    id: "",
    name: "",
    tagline: "",
    accent: "emerald",
    file: {
      id: "",
      version: "1.0.0",
      instructions:
        "Inspect the task requirements carefully, make minimal well-tested changes, and pass all verification gates before stopping.",
      model_routing: "auto: default connected LLM",
      context_policy: "surgical",
      memory_policy: "project-and-lessons",
      skills: ["plan", "edit", "test"],
      tools: ["filesystem", "shell", "git", "search"],
      permissions: ["workspace-write", "run-tests"],
      loop_budgets: { max_iterations: 10, max_tokens: 48_000 },
      stop_conditions: ["tests-pass", "typecheck-pass"],
    },
    task_match: {
      task_types: ["feature"],
      keywords: [],
      path_patterns: [],
      lanes: ["ready", "working"],
      sizes: ["S", "M"],
      priority: 70,
      enabled: true,
    },
    builtin: false,
    updated_at_ms: 0,
  };
}

function VersionDetail({ file }: { file: HarnessFile }) {
  return (
    <dl className="studio-def" data-harness-version={file.version}>
      <dt>Instructions</dt>
      <dd>{file.instructions}</dd>
      <dt>Model routing</dt>
      <dd>{file.model_routing}</dd>
      <dt>Context policy</dt>
      <dd>{file.context_policy}</dd>
      <dt>Memory policy</dt>
      <dd>{file.memory_policy}</dd>
      <dt>Skills</dt>
      <dd>{list(file.skills)}</dd>
      <dt>Tools</dt>
      <dd>{list(file.tools)}</dd>
      <dt>Permissions</dt>
      <dd>{list(file.permissions)}</dd>
      <dt>Loop budgets</dt>
      <dd>
        {file.loop_budgets.max_iterations} iterations, {file.loop_budgets.max_tokens} tokens
      </dd>
      <dt>Stop conditions</dt>
      <dd>{list(file.stop_conditions)}</dd>
    </dl>
  );
}

function ChipAdder({
  items,
  placeholder,
  inputAttr,
  onChange,
}: {
  items: string[];
  placeholder: string;
  inputAttr: string;
  onChange: (next: string[]) => void;
}) {
  const [text, setText] = useState("");
  const add = () => {
    const parts = text
      .split(",")
      .map((p) => p.trim())
      .filter((p) => p.length > 0);
    if (parts.length === 0) return;
    const next = [...items];
    for (const part of parts) {
      if (!next.includes(part)) next.push(part);
    }
    onChange(next);
    setText("");
  };
  return (
    <div className="hs-chip-adder">
      <div className="hs-tag-list">
        {items.map((item) => (
          <span key={item} className="hs-tag">
            <span>{item}</span>
            <button
              type="button"
              aria-label={`Remove ${item}`}
              onClick={() => onChange(items.filter((x) => x !== item))}
            >
              ×
            </button>
          </span>
        ))}
      </div>
      <div className="hs-inline-add">
        <input
          type="text"
          value={text}
          placeholder={placeholder}
          data-chip-input={inputAttr}
          onChange={(event) => setText(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              add();
            }
          }}
        />
        <button type="button" className="btn-ghost-xs" onClick={add}>
          + Add
        </button>
      </div>
    </div>
  );
}

export function HarnessStudio({ search }: { search: string }) {
  const { project, from: queryFrom, to: queryTo, harness: queryHarness } = query(search);
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [catalog, setCatalog] = useState<CatalogSnapshot | null>(null);
  const [connectedModels, setConnectedModels] = useState<ConnectedModelEntry[]>([]);
  const [diff, setDiff] = useState<DiffReport | null>(null);
  const [diffFrom, setDiffFrom] = useState<string>(queryFrom ?? "");
  const [diffTo, setDiffTo] = useState<string>(queryTo ?? "");
  const [error, setError] = useState<string | null>(null);
  const [ready, setReady] = useState(false);

  // Selected & draft harness profile state
  const [selectedId, setSelectedId] = useState<string | null>(queryHarness);
  const [isNewMode, setIsNewMode] = useState(false);
  const [draft, setDraft] = useState<HarnessProfile>(() => blankProfile());
  const [activeStage, setActiveStage] = useState<BlueprintStage>("triggers");
  const [saving, setSaving] = useState(false);
  const [saveNotice, setSaveNotice] = useState<{ tone: "ok" | "err"; text: string } | null>(null);

  // Simulator state
  const [simTitle, setSimTitle] = useState("Fix panic crash race on worktree teardown");
  const [simTaskType, setSimTaskType] = useState("");
  const [simLane, setSimLane] = useState("ready");
  const [simPaths, setSimPaths] = useState("crates/jarvis-control/src/lib.rs");
  const [simSize, setSimSize] = useState("S");
  const [simResult, setSimResult] = useState<TaskSelectionResult | null>(null);
  const [simEpoch, setSimEpoch] = useState(0);

  // Custom chip inputs for palettes
  const [customSkill, setCustomSkill] = useState("");
  const [customTool, setCustomTool] = useState("");
  const [customStop, setCustomStop] = useState("");

  const stageRefs = useRef<Record<BlueprintStage, HTMLElement | null>>({
    triggers: null,
    brain: null,
    capabilities: null,
    guardrails: null,
    gates: null,
  });

  const loadAll = useCallback(async () => {
    try {
      const [snapRes, catRes, llmRes] = await Promise.all([
        fetch(`/v1/projects/${encodeURIComponent(project)}/harness`, { cache: "no-store" }),
        fetch(`/v1/projects/${encodeURIComponent(project)}/harness/profiles`, {
          cache: "no-store",
        }).catch(() => null),
        fetch("/v1/llm/models", { cache: "no-store" }).catch(() => null),
      ]);
      if (!snapRes.ok) throw new Error(await snapRes.text());
      const snapBody = (await snapRes.json()) as Snapshot;
      setSnapshot(snapBody);

      const ends = pair(snapBody, queryFrom, queryTo);
      if (ends) {
        setDiffFrom(ends.from);
        setDiffTo(ends.to);
        const diffResponse = await fetch(
          `/v1/projects/${encodeURIComponent(project)}/harness/diff?from=${encodeURIComponent(ends.from)}&to=${encodeURIComponent(ends.to)}`,
        );
        if (diffResponse.ok) {
          setDiff((await diffResponse.json()) as DiffReport);
        }
      } else {
        setDiff(null);
      }

      if (catRes && catRes.ok) {
        const catBody = (await catRes.json()) as CatalogSnapshot;
        setCatalog(catBody);
        setSelectedId((prev) => {
          const desired = queryHarness || prev || catBody.default_harness_id;
          const match = catBody.profiles.find((p) => p.id === desired) ?? catBody.profiles[0];
          if (match && !isNewMode) {
            setDraft(cloneProfile(match));
            return match.id;
          }
          return prev;
        });
      }

      if (llmRes && llmRes.ok) {
        const payload = (await llmRes.json()) as { models?: ConnectedModelEntry[] };
        if (Array.isArray(payload.models)) {
          setConnectedModels(payload.models);
        }
      }
      setError(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : "harness studio unavailable");
    } finally {
      setReady(true);
    }
  }, [project, queryFrom, queryTo, queryHarness, isNewMode]);

  useEffect(() => {
    void loadAll();
  }, [loadAll]);

  // Live Auto-Selection Simulator query
  useEffect(() => {
    if (!ready) return;
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      const paths = simPaths
        .split(/[\s,]+/)
        .map((p) => p.trim())
        .filter((p) => p.length > 0);
      void selectHarnessForTask(
        project,
        {
          title: simTitle,
          task_type: simTaskType || null,
          lane: simLane || null,
          size: simSize || null,
          touched_paths: paths,
        },
        controller.signal,
      ).then((result) => {
        if (result) setSimResult(result);
      });
    }, 100);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [project, ready, simTitle, simTaskType, simLane, simPaths, simSize, simEpoch]);

  const savedSelected = useMemo(
    () => catalog?.profiles.find((p) => p.id === selectedId) ?? null,
    [catalog, selectedId],
  );

  const isDirty = useMemo(() => {
    if (isNewMode) return Boolean(draft.name.trim() || draft.id.trim());
    if (!savedSelected) return false;
    return JSON.stringify(draft) !== JSON.stringify(savedSelected);
  }, [draft, savedSelected, isNewMode]);

  const handleSelectProfile = (profile: HarnessProfile) => {
    setIsNewMode(false);
    setSelectedId(profile.id);
    setDraft(cloneProfile(profile));
    setSaveNotice(null);
  };

  const handleStartNew = (template?: HarnessProfile) => {
    setIsNewMode(true);
    setSelectedId(null);
    setSaveNotice(null);
    if (template) {
      const copy = cloneProfile(template);
      copy.id = `${template.id}-custom`;
      copy.file.id = copy.id;
      copy.name = `${template.name} Copy`;
      copy.builtin = false;
      setDraft(copy);
    } else {
      setDraft(blankProfile());
    }
    setActiveStage("triggers");
  };

  const handleSelectStage = (stage: BlueprintStage) => {
    setActiveStage(stage);
    stageRefs.current[stage]?.scrollIntoView({ behavior: "smooth", block: "nearest" });
  };

  const handleSaveProfile = async (event: React.FormEvent) => {
    event.preventDefault();
    setSaving(true);
    setSaveNotice(null);
    try {
      const finalId = slugify(draft.id || draft.name);
      if (!finalId) {
        setSaveNotice({ tone: "err", text: "Enter a harness name or slug ID first." });
        return;
      }
      const payload: HarnessProfile = {
        ...draft,
        id: finalId,
        file: { ...draft.file, id: finalId },
      };
      const response = await fetch(
        `/v1/projects/${encodeURIComponent(project)}/harness/profiles`,
        {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify(payload),
        },
      );
      const body = await response.json();
      if (!response.ok) {
        throw new Error(body?.message || body?.error || `Save failed (${response.status})`);
      }
      const saved = body as HarnessProfile;
      setIsNewMode(false);
      setSelectedId(saved.id);
      setDraft(cloneProfile(saved));
      const catRes = await fetch(`/v1/projects/${encodeURIComponent(project)}/harness/profiles`, {
        cache: "no-store",
      });
      if (catRes.ok) {
        setCatalog((await catRes.json()) as CatalogSnapshot);
      }
      setSimEpoch((e) => e + 1);
      setSaveNotice({
        tone: "ok",
        text: `Saved '${saved.name}' (v${saved.file.version}) — active for automatic task selection.`,
      });
    } catch (err) {
      setSaveNotice({
        tone: "err",
        text: err instanceof Error ? err.message : "Failed to save harness",
      });
    } finally {
      setSaving(false);
    }
  };

  const handleQuickToggleEnabled = async (profile: HarnessProfile) => {
    const updated = cloneProfile(profile);
    updated.task_match.enabled = !profile.task_match.enabled;
    const response = await fetch(`/v1/projects/${encodeURIComponent(project)}/harness/profiles`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(updated),
    });
    if (response.ok) {
      const saved = (await response.json()) as HarnessProfile;
      setCatalog((prev) =>
        prev
          ? {
              ...prev,
              profiles: prev.profiles.map((item) => (item.id === saved.id ? saved : item)),
            }
          : prev,
      );
      if (selectedId === saved.id && !isNewMode) {
        setDraft(cloneProfile(saved));
      }
      setSimEpoch((e) => e + 1);
    }
  };

  const handleToggleGlobalAuto = async () => {
    if (!catalog) return;
    const next = !catalog.auto_select_enabled;
    const response = await fetch(
      `/v1/projects/${encodeURIComponent(project)}/harness/auto-select`,
      {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ enabled: next }),
      },
    );
    if (response.ok) {
      setCatalog((prev) => (prev ? { ...prev, auto_select_enabled: next } : prev));
      setSimEpoch((e) => e + 1);
    }
  };

  const handleDeleteOrReset = async () => {
    if (!selectedId || isNewMode) return;
    const response = await fetch(
      `/v1/projects/${encodeURIComponent(project)}/harness/profiles/${encodeURIComponent(selectedId)}`,
      { method: "DELETE" },
    );
    if (response.ok) {
      const updated = (await response.json()) as CatalogSnapshot;
      setCatalog(updated);
      const next =
        updated.profiles.find((p) => p.id === selectedId) ?? updated.profiles[0] ?? blankProfile();
      setSelectedId(next.id || null);
      setDraft(cloneProfile(next));
      setSimEpoch((e) => e + 1);
      setSaveNotice({
        tone: "ok",
        text: savedSelected?.builtin
          ? `Reset '${next.name}' back to shipped defaults.`
          : "Deleted custom harness.",
      });
    }
  };

  const handlePublishToFr11 = async () => {
    setSaveNotice(null);
    const targetId = snapshot?.versions[0]?.file.id || slugify(draft.id || draft.name) || "default";
    const fileToPublish: HarnessFile = {
      ...draft.file,
      id: targetId,
    };
    const response = await fetch(`/v1/projects/${encodeURIComponent(project)}/harness/versions`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        actor: { kind: "human", id: "owner" },
        file: fileToPublish,
      }),
    });
    const body = await response.json();
    if (!response.ok) {
      setSaveNotice({
        tone: "err",
        text: body?.message || `FR-11 publish failed (${response.status})`,
      });
      return;
    }
    setSaveNotice({
      tone: "ok",
      text: `Published immutable FR-11 version ${fileToPublish.version} (${body.path}).`,
    });
    void loadAll();
  };

  const handleCompareDiff = async (nextFrom: string, nextTo: string) => {
    setDiffFrom(nextFrom);
    setDiffTo(nextTo);
    if (!nextFrom || !nextTo) return;
    const res = await fetch(
      `/v1/projects/${encodeURIComponent(project)}/harness/diff?from=${encodeURIComponent(nextFrom)}&to=${encodeURIComponent(nextTo)}`,
    );
    if (res.ok) {
      setDiff((await res.json()) as DiffReport);
    }
  };

  if (!ready || !snapshot) {
    return (
      <main className="studio-page" data-surface="harness-studio" data-ready={ready ? "yes" : "no"}>
        <h1>Harness Studio</h1>
        <p data-error={error ? "yes" : "no"}>{error ?? "Loading harness studio…"}</p>
      </main>
    );
  }

  const detail =
    snapshot.versions.find((item) => item.file.version === diff?.to) ?? snapshot.versions.at(-1);
  const profiles = catalog?.profiles ?? [];
  const enabledCount = profiles.filter((p) => p.task_match.enabled).length;

  return (
    <main className="studio-page hs-studio" data-surface="harness-studio" data-ready="yes">
      {/* Hero bar */}
      <header className="hs-hero">
        <div className="hs-hero-title">
          <div className="hs-kicker">Visual Harness Designer &amp; Automatic Task Router</div>
          <h1>Harness Studio</h1>
          <p className="muted">
            Project <strong className="mono">{project}</strong> · Visualize agent execution loops,
            build harnesses with clickable blocks, and automatically match the right harness to
            every task on your board.
          </p>
        </div>
        <div className="hs-hero-actions">
          <button
            type="button"
            className={`hs-auto-toggle ${catalog?.auto_select_enabled ? "is-on" : "is-off"}`}
            data-toggle-auto-select=""
            onClick={() => void handleToggleGlobalAuto()}
          >
            <span className="hs-toggle-dot" aria-hidden="true" />
            {catalog?.auto_select_enabled
              ? `Auto-Select ON (${enabledCount}/${profiles.length})`
              : "Auto-Select Paused"}
          </button>
          <a className="btn-ghost-sm" href={`/models?project=${encodeURIComponent(project)}`}>
            Models &amp; LLMs ({connectedModels.length})
          </a>
          <button
            type="button"
            className="btn-accent"
            data-new-harness=""
            onClick={() => handleStartNew()}
          >
            + New Harness
          </button>
        </div>
      </header>

      {error ? <p data-error="yes">{error}</p> : null}

      {/* Compact KPI / Production bar (preserves exact [data-production] contract) */}
      <div className="hs-kpi-strip">
        <div className="hs-kpi">
          <span className="hs-kpi-label">Task Harnesses</span>
          <strong className="hs-kpi-val">{profiles.length}</strong>
        </div>
        <div className="hs-kpi">
          <span className="hs-kpi-label">Auto-Eligible</span>
          <strong className="hs-kpi-val">{enabledCount}</strong>
        </div>
        <div className="hs-kpi">
          <span className="hs-kpi-label">FR-11 Production</span>
          <strong className="hs-kpi-val mono" data-production="">
            {snapshot.production ?? "none"}
          </strong>
        </div>
        <div className="hs-kpi">
          <span className="hs-kpi-label">Pinned Cards</span>
          <strong className="hs-kpi-val">{Object.keys(catalog?.card_pins ?? {}).length}</strong>
        </div>
      </div>

      {/* Section 1: Visual Harness Library */}
      <section className="hs-section" data-harness-library="">
        <div className="hs-section-head">
          <div>
            <h2>1. Task Harness Library</h2>
            <p className="muted">
              Click any harness to visualize and edit it. Toggle Auto to include or exclude it from
              automatic task routing.
            </p>
          </div>
          <div className="hs-section-actions">
            {savedSelected && !isNewMode ? (
              <button
                type="button"
                className="btn-ghost-xs"
                onClick={() => handleStartNew(savedSelected)}
              >
                Clone selected
              </button>
            ) : null}
          </div>
        </div>
        <div className="hs-library-grid">
          {profiles.map((profile) => {
            const active = !isNewMode && selectedId === profile.id;
            const posture = safetyPosture(profile.file.permissions);
            return (
              <div
                key={profile.id}
                className={`hs-lib-card hs-accent-${profile.accent || "blue"} ${active ? "is-selected" : ""}`}
                data-harness-card={profile.id}
                onClick={() => handleSelectProfile(profile)}
                role="button"
                tabIndex={0}
                onKeyDown={(event) => {
                  if (event.key === "Enter" || event.key === " ") {
                    event.preventDefault();
                    handleSelectProfile(profile);
                  }
                }}
              >
                <div className="hs-lib-card-top">
                  <div className="hs-lib-card-title">
                    <span className={`hb-dot hb-dot-${profile.accent || "blue"}`} />
                    <strong>{profile.name}</strong>
                  </div>
                  <label
                    className="hs-mini-switch"
                    title="Enable automatic selection for this harness"
                    onClick={(event) => event.stopPropagation()}
                  >
                    <input
                      type="checkbox"
                      checked={profile.task_match.enabled}
                      onChange={() => void handleQuickToggleEnabled(profile)}
                    />
                    <span>Auto</span>
                  </label>
                </div>
                <p className="hs-lib-tagline">{profile.tagline || profile.id}</p>
                <div className="hs-lib-chips">
                  {profile.task_match.task_types.slice(0, 3).map((t) => (
                    <span key={t} className="hs-pill-type">
                      {t}
                    </span>
                  ))}
                  {!profile.builtin ? <span className="hs-pill-custom">custom</span> : null}
                </div>
                <div className="hs-lib-foot mono">
                  <span>v{profile.file.version}</span>
                  <span>
                    {profile.file.loop_budgets.max_iterations}× ·{" "}
                    {formatTokenBudget(profile.file.loop_budgets.max_tokens)}
                  </span>
                  <span className={`hs-posture-text tone-${posture.tone}`}>{posture.label}</span>
                </div>
              </div>
            );
          })}
        </div>
      </section>

      {/* Section 2: Interactive 5-Stage Visual Blueprint */}
      <section className="hs-section hs-blueprint-section">
        <div className="hs-section-head">
          <div>
            <h2>2. Live Visual Execution Blueprint</h2>
            <p className="muted">
              Real-time architecture diagram of how this harness triggers, reasons, uses tools, and
              stops.
            </p>
          </div>
          <div className="hs-section-actions">
            <button
              type="button"
              className="btn-ghost-xs"
              data-publish-fr11=""
              onClick={() => void handlePublishToFr11()}
            >
              Publish FR-11 version
            </button>
            {!isNewMode && selectedId ? (
              <button
                type="button"
                className="btn-ghost-danger-xs"
                data-delete-harness=""
                onClick={() => void handleDeleteOrReset()}
              >
                {savedSelected?.builtin ? "Reset to default" : "Delete harness"}
              </button>
            ) : null}
          </div>
        </div>
        <HarnessBlueprint
          profile={draft}
          activeStage={activeStage}
          onSelectStage={handleSelectStage}
          autoSelectGlobal={catalog?.auto_select_enabled ?? true}
          isDirty={isDirty}
        />
      </section>

      {/* Section 3: Two-Column Workbench (Visual Builder + Live Auto-Selection Simulator) */}
      <div className="hs-workbench">
        {/* Left: Guided Visual Harness Builder */}
        <section className="hs-section hs-builder" data-harness-builder="">
          <div className="hs-section-head">
            <div>
              <h2>
                3. Visual Harness Builder{" "}
                <span className="muted mono">
                  {isNewMode ? "· New Harness" : `· ${draft.id || "draft"}`}
                </span>
              </h2>
              <p className="muted">
                Toggle pills, adjust sliders, and define task triggers — no JSON required.
              </p>
            </div>
          </div>

          {saveNotice ? (
            <div
              className={`hs-notice ${saveNotice.tone === "ok" ? "hs-notice-ok" : "hs-notice-err"}`}
              data-save-notice={saveNotice.tone}
              role="status"
            >
              {saveNotice.text}
            </div>
          ) : null}

          <form onSubmit={(event) => void handleSaveProfile(event)} className="hs-form">
            {/* Stage 1: Identity & Automatic Task Matching */}
            <div
              ref={(el) => {
                stageRefs.current.triggers = el;
              }}
              className={`hs-stage-card ${activeStage === "triggers" ? "is-focused" : ""}`}
              onFocus={() => setActiveStage("triggers")}
            >
              <div className="hs-stage-title">
                <span className="hb-step">01</span>
                <h3>Identity &amp; Automatic Task Selection Rules</h3>
              </div>

              <div className="hs-grid-3">
                <label>
                  Harness name
                  <input
                    required
                    data-builder-name=""
                    placeholder="e.g. Database Migrator"
                    value={draft.name}
                    onChange={(event) => {
                      const name = event.target.value;
                      setDraft((prev) => ({
                        ...prev,
                        name,
                        id: isNewMode && !prev.id ? slugify(name) : prev.id,
                      }));
                    }}
                  />
                </label>
                <label>
                  Slug ID
                  <input
                    required
                    data-builder-id=""
                    placeholder="e.g. db-migrator"
                    value={draft.id}
                    disabled={!isNewMode}
                    onChange={(event) => {
                      const slug = slugify(event.target.value);
                      setDraft((prev) => ({
                        ...prev,
                        id: slug,
                        file: { ...prev.file, id: slug },
                      }));
                    }}
                  />
                </label>
                <label>
                  Semantic version
                  <div className="hs-version-row">
                    <input
                      required
                      data-builder-version=""
                      value={draft.file.version}
                      onChange={(event) =>
                        setDraft((prev) => ({
                          ...prev,
                          file: { ...prev.file, version: event.target.value },
                        }))
                      }
                    />
                    <button
                      type="button"
                      className="btn-ghost-xs"
                      title="Bump patch version (x.y.Z+1)"
                      aria-label="Bump patch version"
                      onClick={() =>
                        setDraft((prev) => ({
                          ...prev,
                          file: { ...prev.file, version: bumpSemver(prev.file.version, "patch") },
                        }))
                      }
                    >
                      +patch
                    </button>
                    <button
                      type="button"
                      className="btn-ghost-xs"
                      title="Bump minor version (x.Y+1.0)"
                      aria-label="Bump minor version"
                      onClick={() =>
                        setDraft((prev) => ({
                          ...prev,
                          file: { ...prev.file, version: bumpSemver(prev.file.version, "minor") },
                        }))
                      }
                    >
                      +minor
                    </button>
                  </div>
                </label>
              </div>

              <div className="hs-grid-2">
                <label>
                  Tagline
                  <input
                    data-builder-tagline=""
                    placeholder="One-line description of when to use this harness"
                    value={draft.tagline}
                    onChange={(event) =>
                      setDraft((prev) => ({ ...prev, tagline: event.target.value }))
                    }
                  />
                </label>
                <div className="hs-field-group">
                  <span className="hs-field-label">Accent &amp; Routing Priority</span>
                  <div className="hs-accent-priority">
                    <div className="hs-swatches">
                      {ACCENTS.map((accent) => (
                        <button
                          key={accent.id}
                          type="button"
                          className={`hs-swatch hb-dot-${accent.id} ${draft.accent === accent.id ? "is-active" : ""}`}
                          title={accent.label}
                          aria-label={`Accent ${accent.label}`}
                          onClick={() => setDraft((prev) => ({ ...prev, accent: accent.id }))}
                        />
                      ))}
                    </div>
                    <label className="hs-priority-slider">
                      <span className="mono">P{draft.task_match.priority}</span>
                      <input
                        type="range"
                        min={0}
                        max={100}
                        value={draft.task_match.priority}
                        data-builder-priority=""
                        onChange={(event) =>
                          setDraft((prev) => ({
                            ...prev,
                            task_match: {
                              ...prev.task_match,
                              priority: Number(event.target.value),
                            },
                          }))
                        }
                      />
                    </label>
                  </div>
                </div>
              </div>

              <div className="hs-field-group">
                <span className="hs-field-label">Auto-select for Task Types</span>
                <div className="hs-palette">
                  {TASK_TYPES.map((type) => {
                    const active = draft.task_match.task_types.includes(type);
                    return (
                      <button
                        key={type}
                        type="button"
                        className={`hs-chip-btn ${active ? "is-on" : ""}`}
                        data-task-type-chip={type}
                        aria-pressed={active}
                        onClick={() =>
                          setDraft((prev) => ({
                            ...prev,
                            task_match: {
                              ...prev.task_match,
                              task_types: toggleItem(prev.task_match.task_types, type),
                            },
                          }))
                        }
                      >
                        {type}
                      </button>
                    );
                  })}
                </div>
              </div>

              <div className="hs-grid-2">
                <div className="hs-field-group">
                  <span className="hs-field-label">Trigger Keywords (title &amp; details)</span>
                  <ChipAdder
                    items={draft.task_match.keywords}
                    placeholder="e.g. postgres, migration, sql (Enter)"
                    inputAttr="keywords"
                    onChange={(keywords) =>
                      setDraft((prev) => ({
                        ...prev,
                        task_match: { ...prev.task_match, keywords },
                      }))
                    }
                  />
                </div>
                <div className="hs-field-group">
                  <span className="hs-field-label">File Path Patterns</span>
                  <ChipAdder
                    items={draft.task_match.path_patterns}
                    placeholder="e.g. migrations/, .sql, auth (Enter)"
                    inputAttr="paths"
                    onChange={(path_patterns) =>
                      setDraft((prev) => ({
                        ...prev,
                        task_match: { ...prev.task_match, path_patterns },
                      }))
                    }
                  />
                </div>
              </div>

              <div className="hs-grid-2">
                <div className="hs-field-group">
                  <span className="hs-field-label">Board Lane Affinity</span>
                  <div className="hs-palette">
                    {LANES.map((lane) => {
                      const active = draft.task_match.lanes.includes(lane);
                      return (
                        <button
                          key={lane}
                          type="button"
                          className={`hs-chip-btn ${active ? "is-on" : ""}`}
                          aria-pressed={active}
                          onClick={() =>
                            setDraft((prev) => ({
                              ...prev,
                              task_match: {
                                ...prev.task_match,
                                lanes: toggleItem(prev.task_match.lanes, lane),
                              },
                            }))
                          }
                        >
                          {lane}
                        </button>
                      );
                    })}
                  </div>
                </div>
                <div className="hs-field-group">
                  <span className="hs-field-label">Task Size Affinity</span>
                  <div className="hs-palette">
                    {SIZES.map((size) => {
                      const active = draft.task_match.sizes.includes(size);
                      return (
                        <button
                          key={size}
                          type="button"
                          className={`hs-chip-btn ${active ? "is-on" : ""}`}
                          aria-pressed={active}
                          onClick={() =>
                            setDraft((prev) => ({
                              ...prev,
                              task_match: {
                                ...prev.task_match,
                                sizes: toggleItem(prev.task_match.sizes, size),
                              },
                            }))
                          }
                        >
                          Size {size}
                        </button>
                      );
                    })}
                  </div>
                </div>
              </div>
            </div>

            {/* Stage 2: Brain, LLM Routing & Policies */}
            <div
              ref={(el) => {
                stageRefs.current.brain = el;
              }}
              className={`hs-stage-card ${activeStage === "brain" ? "is-focused" : ""}`}
              onFocus={() => setActiveStage("brain")}
            >
              <div className="hs-stage-title">
                <span className="hb-step">02</span>
                <h3>Brain, Connected LLM Routing &amp; Policies</h3>
              </div>

              <label>
                Model routing (pick any connected LLM or strategy)
                <input
                  list="jarvis-harness-llm-models"
                  data-builder-model-routing=""
                  value={draft.file.model_routing}
                  placeholder="e.g. claude-sonnet-4-6 or frontier: plan · fast: lint"
                  onChange={(event) =>
                    setDraft((prev) => ({
                      ...prev,
                      file: { ...prev.file, model_routing: event.target.value },
                    }))
                  }
                />
                <datalist id="jarvis-harness-llm-models">
                  {connectedModels.map((entry) => (
                    <option
                      key={`${entry.provider_id}-${entry.model}`}
                      value={entry.model}
                      label={`${entry.provider_name} · ${entry.model}`}
                    />
                  ))}
                  <option value="frontier: plan & implement · fast: lint & format" />
                  <option value="reasoning: root-cause · frontier: minimal patch" />
                  <option value="cross-family: opposite of author family" />
                </datalist>
              </label>

              <div className="hs-grid-2">
                <div className="hs-field-group">
                  <span className="hs-field-label">Context Policy</span>
                  <div className="hs-palette">
                    {CONTEXT_POLICIES.map((policy) => (
                      <button
                        key={policy}
                        type="button"
                        className={`hs-chip-btn ${draft.file.context_policy === policy ? "is-on" : ""}`}
                        onClick={() =>
                          setDraft((prev) => ({
                            ...prev,
                            file: { ...prev.file, context_policy: policy },
                          }))
                        }
                      >
                        {policy}
                      </button>
                    ))}
                  </div>
                </div>
                <div className="hs-field-group">
                  <span className="hs-field-label">Memory Policy</span>
                  <div className="hs-palette">
                    {MEMORY_POLICIES.map((policy) => (
                      <button
                        key={policy}
                        type="button"
                        className={`hs-chip-btn ${draft.file.memory_policy === policy ? "is-on" : ""}`}
                        onClick={() =>
                          setDraft((prev) => ({
                            ...prev,
                            file: { ...prev.file, memory_policy: policy },
                          }))
                        }
                      >
                        {policy}
                      </button>
                    ))}
                  </div>
                </div>
              </div>

              <label>
                System instructions
                <textarea
                  required
                  rows={3}
                  data-builder-instructions=""
                  value={draft.file.instructions}
                  onChange={(event) =>
                    setDraft((prev) => ({
                      ...prev,
                      file: { ...prev.file, instructions: event.target.value },
                    }))
                  }
                />
              </label>
            </div>

            {/* Stage 3: Skills & Tools */}
            <div
              ref={(el) => {
                stageRefs.current.capabilities = el;
              }}
              className={`hs-stage-card ${activeStage === "capabilities" ? "is-focused" : ""}`}
              onFocus={() => setActiveStage("capabilities")}
            >
              <div className="hs-stage-title">
                <span className="hb-step">03</span>
                <h3>Skills &amp; Tools</h3>
              </div>

              <div className="hs-field-group">
                <span className="hs-field-label">Skills</span>
                <div className="hs-palette">
                  {[...new Set([...SKILL_PALETTE, ...draft.file.skills])].map((skill) => {
                    const active = draft.file.skills.includes(skill);
                    return (
                      <button
                        key={skill}
                        type="button"
                        className={`hs-chip-btn ${active ? "is-on" : ""}`}
                        aria-pressed={active}
                        onClick={() =>
                          setDraft((prev) => ({
                            ...prev,
                            file: { ...prev.file, skills: toggleItem(prev.file.skills, skill) },
                          }))
                        }
                      >
                        {skill}
                      </button>
                    );
                  })}
                </div>
                <div className="hs-inline-add">
                  <input
                    type="text"
                    value={customSkill}
                    placeholder="Add custom skill…"
                    onChange={(event) => setCustomSkill(event.target.value)}
                    onKeyDown={(event) => {
                      if (event.key === "Enter" && customSkill.trim()) {
                        event.preventDefault();
                        const val = customSkill.trim();
                        if (!draft.file.skills.includes(val)) {
                          setDraft((prev) => ({
                            ...prev,
                            file: { ...prev.file, skills: [...prev.file.skills, val] },
                          }));
                        }
                        setCustomSkill("");
                      }
                    }}
                  />
                  <button
                    type="button"
                    className="btn-ghost-xs"
                    onClick={() => {
                      const val = customSkill.trim();
                      if (!val) return;
                      if (!draft.file.skills.includes(val)) {
                        setDraft((prev) => ({
                          ...prev,
                          file: { ...prev.file, skills: [...prev.file.skills, val] },
                        }));
                      }
                      setCustomSkill("");
                    }}
                  >
                    + Skill
                  </button>
                </div>
              </div>

              <div className="hs-field-group">
                <span className="hs-field-label">Tools</span>
                <div className="hs-palette">
                  {[...new Set([...TOOL_PALETTE, ...draft.file.tools])].map((tool) => {
                    const active = draft.file.tools.includes(tool);
                    return (
                      <button
                        key={tool}
                        type="button"
                        className={`hs-chip-btn ${active ? "is-on" : ""}`}
                        aria-pressed={active}
                        onClick={() =>
                          setDraft((prev) => ({
                            ...prev,
                            file: { ...prev.file, tools: toggleItem(prev.file.tools, tool) },
                          }))
                        }
                      >
                        {tool}
                      </button>
                    );
                  })}
                </div>
                <div className="hs-inline-add">
                  <input
                    type="text"
                    value={customTool}
                    placeholder="Add custom tool or MCP server…"
                    onChange={(event) => setCustomTool(event.target.value)}
                    onKeyDown={(event) => {
                      if (event.key === "Enter" && customTool.trim()) {
                        event.preventDefault();
                        const val = customTool.trim();
                        if (!draft.file.tools.includes(val)) {
                          setDraft((prev) => ({
                            ...prev,
                            file: { ...prev.file, tools: [...prev.file.tools, val] },
                          }));
                        }
                        setCustomTool("");
                      }
                    }}
                  />
                  <button
                    type="button"
                    className="btn-ghost-xs"
                    onClick={() => {
                      const val = customTool.trim();
                      if (!val) return;
                      if (!draft.file.tools.includes(val)) {
                        setDraft((prev) => ({
                          ...prev,
                          file: { ...prev.file, tools: [...prev.file.tools, val] },
                        }));
                      }
                      setCustomTool("");
                    }}
                  >
                    + Tool
                  </button>
                </div>
              </div>
            </div>

            {/* Stage 4: Guardrails & Loop Budgets */}
            <div
              ref={(el) => {
                stageRefs.current.guardrails = el;
              }}
              className={`hs-stage-card ${activeStage === "guardrails" ? "is-focused" : ""}`}
              onFocus={() => setActiveStage("guardrails")}
            >
              <div className="hs-stage-title">
                <span className="hb-step">04</span>
                <h3>Guardrails &amp; Loop Budgets</h3>
              </div>

              <div className="hs-field-group">
                <span className="hs-field-label">Permissions</span>
                <div className="hs-palette">
                  {[...new Set([...PERMISSION_PALETTE, ...draft.file.permissions])].map((perm) => {
                    const active = draft.file.permissions.includes(perm);
                    return (
                      <button
                        key={perm}
                        type="button"
                        className={`hs-chip-btn ${active ? "is-on" : ""}`}
                        aria-pressed={active}
                        onClick={() =>
                          setDraft((prev) => ({
                            ...prev,
                            file: {
                              ...prev.file,
                              permissions: toggleItem(prev.file.permissions, perm),
                            },
                          }))
                        }
                      >
                        {perm}
                      </button>
                    );
                  })}
                </div>
              </div>

              <div className="hs-grid-2">
                <label className="hs-slider-field">
                  <div className="hs-slider-head">
                    <span>Max Iterations</span>
                    <strong className="mono">{draft.file.loop_budgets.max_iterations}×</strong>
                  </div>
                  <input
                    type="range"
                    min={1}
                    max={40}
                    value={draft.file.loop_budgets.max_iterations}
                    onChange={(event) =>
                      setDraft((prev) => ({
                        ...prev,
                        file: {
                          ...prev.file,
                          loop_budgets: {
                            ...prev.file.loop_budgets,
                            max_iterations: Number(event.target.value),
                          },
                        },
                      }))
                    }
                  />
                </label>
                <label className="hs-slider-field">
                  <div className="hs-slider-head">
                    <span>Max Token Budget</span>
                    <strong className="mono">
                      {formatTokenBudget(draft.file.loop_budgets.max_tokens)} tokens
                    </strong>
                  </div>
                  <input
                    type="range"
                    min={4000}
                    max={200000}
                    step={4000}
                    value={draft.file.loop_budgets.max_tokens}
                    onChange={(event) =>
                      setDraft((prev) => ({
                        ...prev,
                        file: {
                          ...prev.file,
                          loop_budgets: {
                            ...prev.file.loop_budgets,
                            max_tokens: Number(event.target.value),
                          },
                        },
                      }))
                    }
                  />
                </label>
              </div>
            </div>

            {/* Stage 5: Stop Gates */}
            <div
              ref={(el) => {
                stageRefs.current.gates = el;
              }}
              className={`hs-stage-card ${activeStage === "gates" ? "is-focused" : ""}`}
              onFocus={() => setActiveStage("gates")}
            >
              <div className="hs-stage-title">
                <span className="hb-step">05</span>
                <h3>Stop Gates</h3>
              </div>

              <div className="hs-palette">
                {[...new Set([...STOP_CONDITION_PALETTE, ...draft.file.stop_conditions])].map(
                  (stop) => {
                    const active = draft.file.stop_conditions.includes(stop);
                    return (
                      <button
                        key={stop}
                        type="button"
                        className={`hs-chip-btn ${active ? "is-on" : ""}`}
                        aria-pressed={active}
                        onClick={() =>
                          setDraft((prev) => ({
                            ...prev,
                            file: {
                              ...prev.file,
                              stop_conditions: toggleItem(prev.file.stop_conditions, stop),
                            },
                          }))
                        }
                      >
                        {stop}
                      </button>
                    );
                  },
                )}
              </div>
              <div className="hs-inline-add">
                <input
                  type="text"
                  value={customStop}
                  placeholder="Add custom stop gate…"
                  onChange={(event) => setCustomStop(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === "Enter" && customStop.trim()) {
                      event.preventDefault();
                      const val = customStop.trim();
                      if (!draft.file.stop_conditions.includes(val)) {
                        setDraft((prev) => ({
                          ...prev,
                          file: {
                            ...prev.file,
                            stop_conditions: [...prev.file.stop_conditions, val],
                          },
                        }));
                      }
                      setCustomStop("");
                    }
                  }}
                />
                <button
                  type="button"
                  className="btn-ghost-xs"
                  onClick={() => {
                    const val = customStop.trim();
                    if (!val) return;
                    if (!draft.file.stop_conditions.includes(val)) {
                      setDraft((prev) => ({
                        ...prev,
                        file: {
                          ...prev.file,
                          stop_conditions: [...prev.file.stop_conditions, val],
                        },
                      }));
                    }
                    setCustomStop("");
                  }}
                >
                  + Stop gate
                </button>
              </div>
            </div>

            <div className="hs-save-bar">
              <button
                type="submit"
                className="btn-accent"
                data-save-harness=""
                disabled={saving}
              >
                {saving ? "Saving…" : isNewMode ? "Create Harness" : "Save Harness"}
              </button>
              {savedSelected && isDirty ? (
                <button
                  type="button"
                  className="btn-ghost-sm"
                  onClick={() => {
                    setDraft(cloneProfile(savedSelected));
                    setSaveNotice(null);
                  }}
                >
                  Revert changes
                </button>
              ) : null}
            </div>
          </form>
        </section>

        {/* Right: Live Task -> Automatic Harness Selector Simulator */}
        <aside className="hs-section hs-simulator" data-auto-selector-sim="">
          <div className="hs-section-head">
            <div>
              <h2>Live Auto-Selector</h2>
              <p className="muted">
                Test any task title, path, or lane to see which harness Jarvis selects
                automatically — and why.
              </p>
            </div>
          </div>

          <div className="hs-samples">
            {SAMPLE_TASKS.map((sample) => (
              <button
                key={sample.label}
                type="button"
                className="hs-sample-btn"
                data-sim-sample={sample.label}
                onClick={() => {
                  setSimTitle(sample.title);
                  setSimTaskType(sample.task_type);
                  setSimLane(sample.lane);
                  setSimPaths(sample.paths);
                  setSimSize(sample.size);
                }}
              >
                {sample.label}
              </button>
            ))}
          </div>

          <div className="hs-sim-form">
            <label>
              Task title
              <input
                type="text"
                data-sim-title=""
                placeholder="Describe any task…"
                value={simTitle}
                onChange={(event) => setSimTitle(event.target.value)}
              />
            </label>
            <div className="hs-grid-3">
              <label>
                Task type
                <select
                  data-sim-type=""
                  value={simTaskType}
                  onChange={(event) => setSimTaskType(event.target.value)}
                >
                  <option value="">Auto-detect</option>
                  {TASK_TYPES.map((t) => (
                    <option key={t} value={t}>
                      {t}
                    </option>
                  ))}
                </select>
              </label>
              <label>
                Board lane
                <select
                  data-sim-lane=""
                  value={simLane}
                  onChange={(event) => setSimLane(event.target.value)}
                >
                  <option value="">Any lane</option>
                  {LANES.map((l) => (
                    <option key={l} value={l}>
                      {l}
                    </option>
                  ))}
                </select>
              </label>
              <label>
                Size
                <select
                  data-sim-size=""
                  value={simSize}
                  onChange={(event) => setSimSize(event.target.value)}
                >
                  <option value="">Any</option>
                  {SIZES.map((s) => (
                    <option key={s} value={s}>
                      {s}
                    </option>
                  ))}
                </select>
              </label>
            </div>
            <label>
              Touched file paths
              <input
                type="text"
                data-sim-paths=""
                placeholder="e.g. apps/web/src/styles.css, migrations/001.sql"
                value={simPaths}
                onChange={(event) => setSimPaths(event.target.value)}
              />
            </label>
          </div>

          {simResult ? (
            <div
              className={`hs-sim-winner hs-accent-${simResult.selected.accent || "blue"}`}
              data-sim-winner={simResult.selected.id}
            >
              <div className="hs-sim-winner-top">
                <span className="hs-sim-badge" data-sim-mode={simResult.selection_mode}>
                  {simResult.selection_mode === "auto"
                    ? "Auto-selected"
                    : simResult.selection_mode === "manual_override"
                      ? "Manual override"
                      : "Default fallback"}
                </span>
                <span className="hs-sim-confidence mono" data-sim-confidence="">
                  {simResult.confidence}% match
                </span>
              </div>
              <div className="hs-sim-winner-title">
                <span className={`hb-dot hb-dot-${simResult.selected.accent || "blue"}`} />
                <strong>{simResult.selected.name}</strong>
                <span className="mono muted">v{simResult.selected.file.version}</span>
              </div>
              <p className="muted hs-sim-route mono">{simResult.selected.file.model_routing}</p>

              <div className="hs-sim-reasons">
                <span className="hs-field-label">Why this harness won</span>
                <ul>
                  {simResult.reasons.map((reason) => (
                    <li key={reason}>{reason}</li>
                  ))}
                </ul>
              </div>

              <div className="hs-sim-ranks">
                <span className="hs-field-label">Candidate Scoreboard</span>
                {simResult.candidates.slice(0, 5).map((cand) => {
                  const maxScore = Math.max(1, simResult.candidates[0]?.score || 1);
                  const pct = Math.min(100, Math.round((cand.score / maxScore) * 100));
                  return (
                    <div key={cand.id} className="hs-rank-row">
                      <div className="hs-rank-head">
                        <span className={cand.id === simResult.selected.id ? "is-winner" : ""}>
                          {cand.name}
                        </span>
                        <span className="mono muted">
                          {cand.enabled ? `${cand.score} pts` : "off"}
                        </span>
                      </div>
                      <div className="hb-meter-track">
                        <div
                          className={`hb-meter-fill hs-fill-${cand.accent || "blue"}`}
                          style={{ width: `${cand.enabled ? pct : 0}%` }}
                        />
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          ) : (
            <p className="muted">Evaluating task signals…</p>
          )}
        </aside>
      </div>

      {/* Section 4: FR-11 Version Governance, Structural Diff, Frozen Eval, Replay, Rollout & Promotion */}
      <div className="hs-governance-header">
        <h2>4. Version Governance, Replay &amp; Rollout (FR-11)</h2>
        <p className="muted">
          Immutable semantic versions, structural diff, frozen evaluation set, 0-model-call
          recorded replay, gray rollout, and human-approved promotion.
        </p>
      </div>

      <div className="hs-governance-grid" data-fr11-governance="">
        <section>
          <h3>Versions</h3>
          {snapshot.versions.length > 0 ? (
            <ul className="hs-list">
              {snapshot.versions.map((item) => (
                <li key={item.file.version} data-version={item.file.version}>
                  <span className="mono">{item.path}</span>
                  {snapshot.production === item.file.version ? " production" : ""}
                </li>
              ))}
            </ul>
          ) : null}
          {detail ? <VersionDetail file={detail.file} /> : <p className="muted">No harness versions yet.</p>}
        </section>

        <section>
          <div className="hs-diff-head">
            <h3>Diff {diff ? `${diff.from} to ${diff.to}` : ""}</h3>
            {snapshot.versions.length >= 2 ? (
              <div className="hs-diff-pickers">
                <select
                  aria-label="Diff from version"
                  value={diffFrom}
                  onChange={(event) => void handleCompareDiff(event.target.value, diffTo)}
                >
                  {snapshot.versions.map((v) => (
                    <option key={v.file.version} value={v.file.version}>
                      {v.file.version}
                    </option>
                  ))}
                </select>
                <span>→</span>
                <select
                  aria-label="Diff to version"
                  value={diffTo}
                  onChange={(event) => void handleCompareDiff(diffFrom, event.target.value)}
                >
                  {snapshot.versions.map((v) => (
                    <option key={v.file.version} value={v.file.version}>
                      {v.file.version}
                    </option>
                  ))}
                </select>
              </div>
            ) : null}
          </div>
          {diff && diff.changes.length > 0 ? (
            <table className="diff">
              <thead>
                <tr>
                  <th>Field</th>
                  <th>Before</th>
                  <th>After</th>
                </tr>
              </thead>
              <tbody>
                {diff.changes.map((change) => (
                  <tr key={change.field} data-diff-field={change.field}>
                    <th>{change.field}</th>
                    <td data-diff-before>{change.before}</td>
                    <td data-diff-after>{change.after}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          ) : (
            <p className="muted">No differences.</p>
          )}
        </section>

        <section>
          <h3>Frozen evaluation set</h3>
          <p data-agents-can-edit={snapshot.eval_set.agents_can_edit ? "yes" : "no"}>
            {snapshot.eval_set.frozen
              ? "Frozen evaluation set. Agents cannot edit."
              : "No frozen evaluation set."}
          </p>
          <ul className="hs-list">
            {snapshot.eval_set.cases.map((item) => (
              <li key={item.id} data-eval-case={item.id}>
                {item.title}
                {item.mandatory ? " mandatory" : ""}: {item.input}
              </li>
            ))}
          </ul>
          <p className="muted">
            Regression offers: <span data-regression-offers>{snapshot.offers.length}</span>
          </p>
        </section>

        <section>
          <h3>Recorded replay</h3>
          {snapshot.replay ? (
            <div data-replay>
              <p className="hs-inline-meta">
                Model calls: <strong data-replay-model-calls>{snapshot.replay.model_calls}</strong>{" "}
                · Source: <strong data-replay-source>{snapshot.replay.source}</strong>
              </p>
              <p>
                Pass {snapshot.replay.baseline_passed}/{snapshot.replay.case_count} to{" "}
                {snapshot.replay.candidate_passed}/{snapshot.replay.case_count}. Cost{" "}
                {snapshot.replay.baseline_cost} to {snapshot.replay.candidate_cost}. Tokens{" "}
                {snapshot.replay.baseline_tokens} to {snapshot.replay.candidate_tokens}. Duration{" "}
                {snapshot.replay.baseline_duration_ms} to {snapshot.replay.candidate_duration_ms} ms.
                Candidate {snapshot.replay.candidate} against {snapshot.replay.baseline}{" "}
                {snapshot.replay.passed ? "passed" : "did not pass"}.
              </p>
            </div>
          ) : (
            <p className="muted">
              Model calls: <span data-replay-model-calls>none</span>
            </p>
          )}
        </section>

        <section>
          <h3>Gray rollout</h3>
          <p className="hs-inline-meta">
            Share (%): <strong data-rollout-share>{snapshot.rollout ? snapshot.rollout.share_percent : "not started"}</strong>
          </p>
          {snapshot.rollout ? (
            <p>
              {snapshot.rollout.share_percent}% of new cards use {snapshot.rollout.candidate}. The
              rest stay on {snapshot.rollout.baseline}.
            </p>
          ) : null}
          <p className="muted">
            <strong data-mock="live-fleet">{snapshot.mock_live_fleet_metrics}</strong> No live fleet
            is connected, so live pass rate, cost, tokens, and duration are not shown.
            {snapshot.rollout && !snapshot.rollout.live_agents_connected
              ? " Live agents connected: no."
              : ""}
          </p>
        </section>

        <section>
          <h3>Promotion</h3>
          <p className="muted">
            <strong data-mock="promotion-deploy">{snapshot.mock_promotion_deploy}</strong> Promotion
            deploy is a stub. A human approval with evidence updates the recorded production pointer
            only.
          </p>
          <p className="hs-inline-meta">
            Effect: <strong data-promotion-effect>{snapshot.promotion_effect}</strong> · Deployed:{" "}
            <strong data-deployed-to-live-agents>
              {snapshot.deployed_to_live_agents ? "true" : "false"}
            </strong>
          </p>
          <ul className="hs-list">
            {snapshot.approvals.map((approval, index) => (
              <li
                key={`${approval.action}-${approval.version}-${index}`}
                data-approval={approval.version}
              >
                {approval.action} {approval.version} by {approval.by}: {approval.evidence} (
                {approval.effect}, deployed {approval.deployed_to_live_agents ? "true" : "false"})
              </li>
            ))}
          </ul>
        </section>
      </div>
    </main>
  );
}
