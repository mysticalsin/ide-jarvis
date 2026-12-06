import type { ReactNode } from "react";

export type SurfaceKind = "loading" | "empty" | "error";

/**
 * Finished loading, empty, and error frames.
 * The title is the only text inside `.surface-title`, so selectors that
 * require an exact phrase (for example "no workspace yet") can target it.
 */
export function SurfaceState({
  kind,
  kicker,
  title,
  detail,
  onRetry,
  retryLabel = "Retry",
  empty,
  layoutError = false,
  errorMarker = false,
  children,
}: {
  kind: SurfaceKind;
  kicker?: string;
  title: string;
  detail?: string;
  onRetry?: () => void;
  retryLabel?: string;
  empty?: string;
  layoutError?: boolean;
  errorMarker?: boolean;
  children?: ReactNode;
}) {
  return (
    <div
      className={`surface surface-${kind}${kind === "loading" ? " loading" : ""}`}
      data-surface-state={kind}
      role={kind === "error" ? "alert" : "status"}
      aria-live={kind === "error" ? "assertive" : "polite"}
      aria-busy={kind === "loading" ? true : undefined}
    >
      {kicker ? <p className="surface-kicker">{kicker}</p> : null}
      <p
        className="surface-title"
        data-empty={empty}
        data-layout-error={layoutError ? "" : undefined}
        data-error={errorMarker ? "" : undefined}
      >
        {title}
      </p>
      {detail ? <p className="surface-detail">{detail}</p> : null}
      {children}
      {onRetry ? (
        <button type="button" onClick={onRetry}>
          {retryLabel}
        </button>
      ) : null}
    </div>
  );
}
