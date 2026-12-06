import { useEffect, useState } from "react";
import { effectStub, logLine, type EffectStub, type LessonLogEntry, type LessonRecord } from "./effect.ts";
import { mockCounts, mockLesson, mockLog } from "./fixture.ts";

interface LessonListBody {
  lessons?: LessonRecord[];
  error?: string;
}

interface LessonLogBody {
  entries?: LessonLogEntry[];
  error?: string;
}

interface EffectBody extends Partial<EffectStub> {
  error?: string;
}

export function LessonStudio({ search }: { search: string }) {
  const params = new URLSearchParams(search);
  const project = params.get("project") || "jarvis";
  const org = params.get("org") || "local";
  const fixture = params.get("fixture") === "mock";
  const [lesson, setLesson] = useState<LessonRecord | null>(fixture ? mockLesson : null);
  const [log, setLog] = useState<LessonLogEntry[]>(fixture ? mockLog : []);
  const [effect, setEffect] = useState<EffectStub | null>(
    fixture
      ? effectStub(
          mockLesson.id,
          mockCounts.beforeObservations,
          mockCounts.beforeFailures,
          mockCounts.afterObservations,
          mockCounts.afterFailures,
        )
      : null,
  );
  const [note, setNote] = useState(fixture ? "" : "Loading lesson records…");

  useEffect(() => {
    if (fixture) return;
    let cancelled = false;
    const base = `/v1/orgs/${encodeURIComponent(org)}/projects/${encodeURIComponent(project)}/lessons`;
    void (async () => {
      try {
        const response = await fetch(`${base}?t=${Date.now()}`, { cache: "no-store" });
        const body = (await response.json()) as LessonListBody;
        if (cancelled) return;
        if (!response.ok) {
          setNote(body.error || "lesson store not connected");
          return;
        }
        const records = body.lessons ?? [];
        if (records.length === 0) {
          setNote("No lesson records for this project.");
          setEffect(effectStub(project, 0, 0, 0, 0));
          return;
        }
        const current = records[0];
        if (!current) return;
        setLesson(current);
        const [logResponse, effectResponse] = await Promise.all([
          fetch(`${base}/${encodeURIComponent(current.id)}/log?t=${Date.now()}`, { cache: "no-store" }),
          fetch(`${base}/${encodeURIComponent(current.id)}/effect?t=${Date.now()}`, { cache: "no-store" }),
        ]);
        const logBody = (await logResponse.json()) as LessonLogBody;
        const effectBody = (await effectResponse.json()) as EffectBody;
        if (cancelled) return;
        setLog(logBody.entries ?? []);
        if (
          effectBody.stub === true &&
          effectBody.label === "MOCK" &&
          typeof effectBody.before_observations === "number" &&
          typeof effectBody.before_failures === "number" &&
          typeof effectBody.after_observations === "number" &&
          typeof effectBody.after_failures === "number"
        ) {
          setEffect(
            effectStub(
              current.id,
              effectBody.before_observations,
              effectBody.before_failures,
              effectBody.after_observations,
              effectBody.after_failures,
            ),
          );
        } else {
          setEffect(effectStub(current.id, 0, 0, 0, 0));
          setNote("effect stub unavailable");
        }
        setNote("");
      } catch {
        if (!cancelled) setNote("lesson store not connected");
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [fixture, org, project]);

  const shown = effect ?? effectStub(lesson?.id ?? project, 0, 0, 0, 0);

  return (
    <main className="lesson-studio">
      <header className="topbar" data-topbar="">
        <h1>Lessons</h1>
      </header>
      <div className="lesson-body">
        {fixture ? (
          <p data-banner="stub" data-fixture="MOCK">
            MOCK fixture · not a stored lesson
          </p>
        ) : null}
        {note ? (
          <p className="status" data-lesson-note="">
            {note}
          </p>
        ) : null}
        {lesson ? (
          <div className="lesson-grid">
            <article className="lesson-card" data-lesson-id={lesson.id}>
              <h2>{lesson.id}</h2>
              <p data-root-cause="">{lesson.root_cause}</p>
              <dl>
                <div>
                  <dt>Source run</dt>
                  <dd>{lesson.source_run}</dd>
                </div>
                <div>
                  <dt>Scope</dt>
                  <dd>
                    {[lesson.scope.project, lesson.scope.repo, lesson.scope.language, lesson.scope.path]
                      .filter(Boolean)
                      .join(" · ")}
                  </dd>
                </div>
                <div>
                  <dt>Evidence</dt>
                  <dd>{lesson.evidence}</dd>
                </div>
                <div>
                  <dt>Corrective action</dt>
                  <dd>{lesson.corrective_action}</dd>
                </div>
                <div>
                  <dt>Status</dt>
                  <dd>
                    {lesson.status} · v{lesson.version} · {lesson.date}
                  </dd>
                </div>
                <div>
                  <dt>Confidence</dt>
                  <dd>{lesson.confidence_millis}</dd>
                </div>
              </dl>
            </article>
            <section className="lesson-log" data-lesson-log="">
              <h2>Log</h2>
              <ol>
                {log.map((entry) => (
                  <li key={entry.seq} data-log-seq={entry.seq}>
                    <span>{entry.seq}</span> {logLine(entry)}
                  </li>
                ))}
              </ol>
            </section>
          </div>
        ) : null}
        <section className="lesson-effect" data-effect-stub="MOCK">
          <p className="stub-mark">MOCK</p>
          <p data-effect-note="">
            Effect stub. Baseline failure rate minus the in-prompt failure rate. Not a live fleet measurement.
          </p>
          <p data-before-failure="">{shown.before_failure_millis ?? "none"}</p>
          <p data-after-failure="">{shown.after_failure_millis ?? "none"}</p>
          <p data-effect-delta="">{shown.delta_millis ?? "none"}</p>
        </section>
      </div>
    </main>
  );
}
