import type { HarnessProfile } from "./types";
import { formatTokenBudget, safetyPosture } from "./types";

export type BlueprintStage = "triggers" | "brain" | "capabilities" | "guardrails" | "gates";

interface Props {
  profile: HarnessProfile;
  activeStage: BlueprintStage;
  onSelectStage: (stage: BlueprintStage) => void;
  autoSelectGlobal: boolean;
  isDirty?: boolean;
}

function PillList({ items, empty, limit = 5 }: { items: string[]; empty: string; limit?: number }) {
  if (items.length === 0) {
    return <span className="hb-empty">{empty}</span>;
  }
  const visible = items.slice(0, limit);
  const rest = items.length - visible.length;
  return (
    <div className="hb-pills">
      {visible.map((item) => (
        <span key={item} className="hb-pill">
          {item}
        </span>
      ))}
      {rest > 0 ? <span className="hb-pill hb-pill-more">+{rest}</span> : null}
    </div>
  );
}

export function HarnessBlueprint({
  profile,
  activeStage,
  onSelectStage,
  autoSelectGlobal,
  isDirty = false,
}: Props) {
  const { file, task_match: rules } = profile;
  const posture = safetyPosture(file.permissions);
  const iterPct = Math.min(100, Math.round((file.loop_budgets.max_iterations / 30) * 100));
  const tokenPct = Math.min(100, Math.round((file.loop_budgets.max_tokens / 150_000) * 100));
  const autoActive = autoSelectGlobal && rules.enabled;

  return (
    <div
      className={`hb-canvas hb-accent-${profile.accent || "blue"}`}
      data-harness-blueprint={profile.id}
    >
      <div className="hb-header">
        <div className="hb-header-left">
          <span className={`hb-dot hb-dot-${profile.accent || "blue"}`} aria-hidden="true" />
          <div>
            <div className="hb-title-row">
              <strong data-blueprint-name="">{profile.name || "Untitled Harness"}</strong>
              <span className="hb-version mono">v{file.version || "1.0.0"}</span>
              <span className={`hb-status-pill ${autoActive ? "is-on" : "is-off"}`}>
                {autoActive ? `Auto-select · P${rules.priority}` : "Manual only"}
              </span>
              <span className={`hb-posture-pill tone-${posture.tone}`}>{posture.label}</span>
              {isDirty ? <span className="hb-dirty-pill">Unsaved draft</span> : null}
            </div>
            <p className="hb-tagline muted">
              {profile.tagline || "Click any stage below to visually configure this harness."}
            </p>
          </div>
        </div>
        <span className="hb-hint muted">Click any stage node to jump to its controls</span>
      </div>

      <div className="hb-pipeline" role="list" aria-label="Harness execution blueprint">
        {/* Stage 1: Task Auto-Selection Triggers */}
        <button
          type="button"
          role="listitem"
          className={`hb-node ${activeStage === "triggers" ? "is-active" : ""}`}
          data-blueprint-stage="triggers"
          onClick={() => onSelectStage("triggers")}
        >
          <div className="hb-node-head">
            <span className="hb-step">01</span>
            <span className="hb-node-title">Task Triggers</span>
          </div>
          <div className="hb-node-body">
            <div className="hb-kv">
              <span>Types</span>
              <PillList items={rules.task_types} empty="Any" limit={3} />
            </div>
            <div className="hb-kv">
              <span>Keywords</span>
              <PillList items={rules.keywords} empty="None" limit={4} />
            </div>
            <div className="hb-kv">
              <span>Paths / Lanes</span>
              <PillList
                items={[...rules.path_patterns, ...rules.lanes.map((l) => `lane:${l}`)]}
                empty="All paths"
                limit={3}
              />
            </div>
          </div>
        </button>

        <div className="hb-arrow" aria-hidden="true">
          <svg viewBox="0 0 28 20" width="28" height="20">
            <path d="M2 10h21M18 5l6 5-6 5" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
        </div>

        {/* Stage 2: Brain, LLM Routing & Policies */}
        <button
          type="button"
          role="listitem"
          className={`hb-node ${activeStage === "brain" ? "is-active" : ""}`}
          data-blueprint-stage="brain"
          onClick={() => onSelectStage("brain")}
        >
          <div className="hb-node-head">
            <span className="hb-step">02</span>
            <span className="hb-node-title">Brain &amp; Policy</span>
          </div>
          <div className="hb-node-body">
            <div className="hb-kv">
              <span>LLM Route</span>
              <span className="hb-code mono" title={file.model_routing}>
                {file.model_routing || "auto: default LLM"}
              </span>
            </div>
            <div className="hb-kv-row">
              <span className="hb-mini-tag">ctx: {file.context_policy || "surgical"}</span>
              <span className="hb-mini-tag">mem: {file.memory_policy || "project"}</span>
            </div>
            <p className="hb-instructions-preview" title={file.instructions}>
              {file.instructions || "No system instructions yet."}
            </p>
          </div>
        </button>

        <div className="hb-arrow" aria-hidden="true">
          <svg viewBox="0 0 28 20" width="28" height="20">
            <path d="M2 10h21M18 5l6 5-6 5" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
        </div>

        {/* Stage 3: Skills & Tools */}
        <button
          type="button"
          role="listitem"
          className={`hb-node ${activeStage === "capabilities" ? "is-active" : ""}`}
          data-blueprint-stage="capabilities"
          onClick={() => onSelectStage("capabilities")}
        >
          <div className="hb-node-head">
            <span className="hb-step">03</span>
            <span className="hb-node-title">Skills &amp; Tools</span>
          </div>
          <div className="hb-node-body">
            <div className="hb-kv">
              <span>Skills ({file.skills.length})</span>
              <PillList items={file.skills} empty="None" limit={4} />
            </div>
            <div className="hb-kv">
              <span>Tools ({file.tools.length})</span>
              <PillList items={file.tools} empty="None" limit={4} />
            </div>
          </div>
        </button>

        <div className="hb-arrow" aria-hidden="true">
          <svg viewBox="0 0 28 20" width="28" height="20">
            <path d="M2 10h21M18 5l6 5-6 5" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
        </div>

        {/* Stage 4: Guardrails & Loop Budgets */}
        <button
          type="button"
          role="listitem"
          className={`hb-node ${activeStage === "guardrails" ? "is-active" : ""}`}
          data-blueprint-stage="guardrails"
          onClick={() => onSelectStage("guardrails")}
        >
          <div className="hb-node-head">
            <span className="hb-step">04</span>
            <span className="hb-node-title">Guardrails &amp; Budget</span>
          </div>
          <div className="hb-node-body">
            <div className="hb-kv">
              <span>Permissions</span>
              <PillList items={file.permissions} empty="Restricted" limit={3} />
            </div>
            <div className="hb-meter">
              <div className="hb-meter-label">
                <span>Iterations</span>
                <span className="mono">{file.loop_budgets.max_iterations}×</span>
              </div>
              <div className="hb-meter-track">
                <div className="hb-meter-fill" style={{ width: `${iterPct}%` }} />
              </div>
            </div>
            <div className="hb-meter">
              <div className="hb-meter-label">
                <span>Token ceiling</span>
                <span className="mono">{formatTokenBudget(file.loop_budgets.max_tokens)}</span>
              </div>
              <div className="hb-meter-track">
                <div className="hb-meter-fill" style={{ width: `${tokenPct}%` }} />
              </div>
            </div>
          </div>
        </button>

        <div className="hb-arrow" aria-hidden="true">
          <svg viewBox="0 0 28 20" width="28" height="20">
            <path d="M2 10h21M18 5l6 5-6 5" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
        </div>

        {/* Stage 5: Stop Gates */}
        <button
          type="button"
          role="listitem"
          className={`hb-node ${activeStage === "gates" ? "is-active" : ""}`}
          data-blueprint-stage="gates"
          onClick={() => onSelectStage("gates")}
        >
          <div className="hb-node-head">
            <span className="hb-step">05</span>
            <span className="hb-node-title">Stop Gates</span>
          </div>
          <div className="hb-node-body">
            <div className="hb-kv">
              <span>Exit Criteria ({file.stop_conditions.length})</span>
              <PillList items={file.stop_conditions} empty="Manual stop" limit={4} />
            </div>
            <p className="hb-gate-note muted">
              Agent halts cleanly once all gates pass or budget ceiling is reached.
            </p>
          </div>
        </button>
      </div>

      {/* Feedback loop connector bar */}
      <div className="hb-loop-bar" aria-hidden="true">
        <svg viewBox="0 0 920 28" preserveAspectRatio="none" className="hb-loop-svg">
          <path
            d="M 850 4 L 850 18 Q 850 24 842 24 L 245 24 Q 237 24 237 18 L 237 6"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.5"
            strokeDasharray="5 4"
          />
          <path
            d="M 232 10 L 237 4 L 242 10"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.6"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
        <span className="hb-loop-label mono">
          Feedback loop: iterate up to {file.loop_budgets.max_iterations}× ·{" "}
          {formatTokenBudget(file.loop_budgets.max_tokens)} tokens until {file.stop_conditions.length || 1} stop{" "}
          {file.stop_conditions.length === 1 ? "gate passes" : "gates pass"}
        </span>
      </div>
    </div>
  );
}
