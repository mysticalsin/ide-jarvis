import type { ReactNode } from "react";

/**
 * An empty projection. The absence is real, so the block stays unlabeled.
 * Pass `mock` only when the copy stands in for data the daemon did not record.
 */
export function EmptyState({
  surface,
  title,
  detail,
  action,
  mock = false,
}: {
  surface: string;
  title: string;
  detail: string;
  action?: ReactNode;
  mock?: boolean;
}) {
  return (
    <div className="empty-state" data-empty={surface} data-mock={mock ? "MOCK" : "no"}>
      {mock ? (
        <p className="empty-mock" data-banner="stub">
          MOCK
        </p>
      ) : null}
      <h2>{title}</h2>
      <p>{detail}</p>
      {action}
    </div>
  );
}
