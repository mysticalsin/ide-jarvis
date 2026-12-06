import { useCallback, useEffect, useState } from "react";

interface DiffLine {
  kind: "add" | "del" | "context";
  text: string;
}

interface DiffHunk {
  header: string;
  lines: DiffLine[];
}

interface DiffFile {
  path: string;
  old_path?: string;
  status: "added" | "modified" | "deleted" | "binary";
  hunks: DiffHunk[];
}

interface PrReviewBody {
  card_id: string;
  read_only: boolean;
  mock_actions: boolean;
  label: string;
  pr: string | null;
  source: string;
  note?: string;
  base_commit?: string;
  head_sha?: string;
  files: DiffFile[];
  empty?: string;
  error?: string;
}

export function PrReview({ cardId, project }: { cardId: string; project: string }) {
  const [body, setBody] = useState<PrReviewBody | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    const response = await fetch(
      `/v1/cards/${encodeURIComponent(cardId)}/pr-review?project_id=${encodeURIComponent(project)}&t=${Date.now()}`,
      { cache: "no-store" },
    );
    const payload = (await response.json()) as PrReviewBody;
    if (!response.ok) {
      setBody(null);
      setError(payload.error ?? `pull request review failed (${response.status})`);
      return;
    }
    setError(null);
    setBody(payload);
  }, [cardId, project]);

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      const response = await fetch(
        `/v1/cards/${encodeURIComponent(cardId)}/pr-review?project_id=${encodeURIComponent(project)}&t=${Date.now()}`,
        { cache: "no-store" },
      );
      const payload = (await response.json()) as PrReviewBody;
      if (cancelled) return;
      if (!response.ok) {
        setError(payload.error ?? `pull request review failed (${response.status})`);
        setBody(null);
        return;
      }
      setError(null);
      setBody(payload);
    })();
    return () => {
      cancelled = true;
    };
  }, [cardId, project]);

  const actionsLive = body?.read_only === false && body.mock_actions === false;
  const label = body?.label ?? "MOCK";

  return (
    <section className="pr-review" data-pr-review={cardId} data-read-only="true" aria-label="Pull request diff">
      <p className="pr-mock" data-mock-label={label}>
        {label}
      </p>
      <p className="muted">Review actions are MOCK. This pane is read-only.</p>
      {error ? <p className="status" data-error="pr-review">{error}</p> : null}
      {body?.pr ? <PrLink url={body.pr} /> : null}
      {body?.note ? (
        <p className="muted" data-diff-note="" data-diff-source={body.source}>
          {body.note}
        </p>
      ) : null}
      {body?.head_sha ? (
        <p className="muted" data-head={body.head_sha} data-base={body.base_commit ?? ""}>
          {body.base_commit?.slice(0, 12)} … {body.head_sha.slice(0, 12)}
        </p>
      ) : null}
      {body?.empty ? <p data-empty="pr-review">{body.empty}</p> : null}
      {(body?.files ?? []).map((file) => (
        <article key={file.path} className="pr-file" data-diff-file={file.path} data-diff-status={file.status}>
          <header>
            {file.status} {file.path}
          </header>
          {file.status === "binary" ? <p className="muted">binary file</p> : null}
          {file.hunks.map((hunk, hunkIndex) => (
            <div key={`${file.path}-${hunkIndex}`} className="pr-hunk">
              <div className="pr-hunk-header">{hunk.header}</div>
              {hunk.lines.map((line, index) => (
                <div key={`${hunk.header}-${index}`} className={`pr-line pr-line-${line.kind}`} data-diff-line={line.kind}>
                  {sign(line.kind)}
                  {line.text}
                </div>
              ))}
            </div>
          ))}
        </article>
      ))}
      <div className="pr-actions" data-review-actions={body?.mock_actions === false ? "live" : "mock"}>
        <button type="button" onClick={() => void load()} data-action="refresh">
          Refresh
        </button>
        <button type="button" disabled={!actionsLive} data-action="accept" data-mock="true">
          Accept hunk MOCK
        </button>
        <button type="button" disabled={!actionsLive} data-action="reject" data-mock="true">
          Reject hunk MOCK
        </button>
        <button type="button" disabled={!actionsLive} data-action="comment" data-mock="true">
          Comment MOCK
        </button>
      </div>
    </section>
  );
}

function PrLink({ url }: { url: string }) {
  if (url.startsWith("https://") || url.startsWith("http://")) {
    return (
      <a data-pr-url={url} href={url}>
        {url}
      </a>
    );
  }
  return <p data-pr-url={url}>{url}</p>;
}

function sign(kind: DiffLine["kind"]): string {
  if (kind === "add") return "+";
  if (kind === "del") return "-";
  return " ";
}
