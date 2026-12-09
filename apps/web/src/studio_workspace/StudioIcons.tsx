/**
 * Precision 1.5px-stroke vector glyphs for the Jarvis studio design system.
 * Zero runtime icon library bloat; every glyph aligns on a 16x16 pixel grid.
 */
import type { ProjectTone } from "./types";

export function BrandMark() {
  return (
    <span className="craft-brand-mark" aria-hidden="true">
      <svg viewBox="0 0 20 20" width="20" height="20" fill="none">
        <rect x="0.5" y="0.5" width="19" height="19" rx="5.5" className="craft-brand-bg" />
        <path
          d="M11.6 5.4v6.2a2.6 2.6 0 0 1-5.2 0v-.55"
          className="craft-brand-stroke"
          strokeWidth="1.75"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
        <circle cx="13.9" cy="6.1" r="1.35" className="craft-brand-dot" />
      </svg>
    </span>
  );
}

export function ProjectGlyph({ tone, size = 13 }: { tone: ProjectTone; size?: number }) {
  return (
    <svg
      viewBox="0 0 16 16"
      width={size}
      height={size}
      fill="none"
      stroke="currentColor"
      strokeWidth="1.45"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {tone === "blue" ? (
        <>
          <circle cx="8" cy="8" r="5.5" />
          <path d="M2.6 8h10.8M8 2.5a8.5 8.5 0 0 1 0 11M8 2.5a8.5 8.5 0 0 0 0 11" />
        </>
      ) : tone === "cyan" ? (
        <>
          <path d="M8 2.4 13.5 5.4 8 8.4 2.5 5.4 8 2.4Z" />
          <path d="m2.5 8.2 5.5 3 5.5-3" />
          <path d="m2.5 11 5.5 3 5.5-3" />
        </>
      ) : tone === "emerald" ? (
        <>
          <path d="M8 2.2 13 4.3v3.5c0 3.1-2.1 5.3-5 6.1-2.9-.8-5-3-5-6.1V4.3L8 2.2Z" />
          <path d="m5.8 8.1 1.5 1.5 3-3.2" />
        </>
      ) : tone === "rose" ? (
        <>
          <rect x="2.3" y="3" width="11.4" height="10" rx="2" />
          <path d="m5 6.5 2 1.7-2 1.7M8.5 9.9h2.5" />
        </>
      ) : tone === "amber" ? (
        <>
          <rect x="4.5" y="2.2" width="7" height="11.6" rx="1.6" />
          <path d="M7.2 11.4h1.6" />
        </>
      ) : (
        <>
          <rect x="2.5" y="3" width="11" height="10" rx="2" />
          <path d="M2.5 6.4h11" />
        </>
      )}
    </svg>
  );
}

export function SubviewGlyph({ view }: { view: string }) {
  return (
    <svg
      className="rail-subview-icon"
      viewBox="0 0 16 16"
      width="13"
      height="13"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.4"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {view === "overview" ? (
        <>
          <rect x="2.4" y="2.4" width="4.6" height="4.6" rx="1" />
          <rect x="9" y="2.4" width="4.6" height="4.6" rx="1" />
          <rect x="2.4" y="9" width="4.6" height="4.6" rx="1" />
          <rect x="9" y="9" width="4.6" height="4.6" rx="1" />
        </>
      ) : view === "board" ? (
        <>
          <rect x="2.2" y="2.6" width="3.1" height="10.8" rx="0.8" />
          <rect x="6.5" y="2.6" width="3.1" height="7.2" rx="0.8" />
          <rect x="10.8" y="2.6" width="3.1" height="9.2" rx="0.8" />
        </>
      ) : view === "list" ? (
        <path d="M5.5 4.2h8M5.5 8h8M5.5 11.8h8M2.5 4.2h.5M2.5 8h.5M2.5 11.8h.5" />
      ) : view === "table" ? (
        <>
          <rect x="2.2" y="2.8" width="11.6" height="10.4" rx="1.4" />
          <path d="M2.2 6.4h11.6M2.2 9.8h11.6M6.5 6.4v6.8" />
        </>
      ) : view === "timeline" ? (
        <>
          <path d="M2.5 4.2h5.5M5.5 8h7M3.5 11.8h6" strokeWidth="1.8" />
        </>
      ) : (
        <>
          <path d="M2.4 4.2a1.4 1.4 0 0 1 1.4-1.4h3l1.3 1.5h4.1a1.4 1.4 0 0 1 1.4 1.4v6a1.4 1.4 0 0 1-1.4 1.4H3.8a1.4 1.4 0 0 1-1.4-1.4V4.2Z" />
        </>
      )}
    </svg>
  );
}

export function KpiGlyph({ kind }: { kind: "projects" | "tasks" | "completed" | "needs" | "progress" }) {
  return (
    <svg
      className="studio-kpi-icon"
      viewBox="0 0 16 16"
      width="14"
      height="14"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.45"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {kind === "projects" ? (
        <>
          <rect x="2.2" y="2.8" width="11.6" height="10.4" rx="1.8" />
          <path d="M5.5 6v4.5M8 6v3M10.5 6v3.8" />
        </>
      ) : kind === "tasks" ? (
        <>
          <circle cx="8" cy="8" r="5.5" strokeDasharray="2.5 2.5" />
          <circle cx="8" cy="8" r="2" />
        </>
      ) : kind === "completed" ? (
        <>
          <circle cx="8" cy="8" r="5.6" />
          <path d="m5.5 8.1 1.7 1.7 3.4-3.6" />
        </>
      ) : kind === "progress" ? (
        <>
          <path d="M2.5 11.5 6 7.8l2.5 2.2 5-5.5" />
          <path d="M10.5 4.5h3v3" />
        </>
      ) : (
        <>
          <circle cx="8" cy="8" r="5.6" />
          <path d="M8 5v3.2l2 1.2" />
        </>
      )}
    </svg>
  );
}

export function ActionGlyph({
  kind,
}: {
  kind: "agent" | "project" | "plus" | "code" | "threads" | "star" | "star-filled" | "check";
}) {
  return (
    <svg
      className="studio-btn-icon"
      viewBox="0 0 16 16"
      width="14"
      height="14"
      fill={kind === "star-filled" ? "currentColor" : "none"}
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {kind === "agent" ? (
        <>
          <circle cx="6.2" cy="5.5" r="2.3" />
          <path d="M2.2 13.2c.4-2.3 1.9-3.5 4-3.5s3.6 1.2 4 3.5" />
          <path d="M12.2 5.2v4M10.2 7.2h4" />
        </>
      ) : kind === "project" ? (
        <>
          <path d="M2.2 4.4a1.4 1.4 0 0 1 1.4-1.4h3l1.3 1.5h4.5a1.4 1.4 0 0 1 1.4 1.4v5.7a1.4 1.4 0 0 1-1.4 1.4H3.6a1.4 1.4 0 0 1-1.4-1.4V4.4Z" />
          <path d="M8 7v3.6M6.2 8.8h3.6" />
        </>
      ) : kind === "plus" ? (
        <path d="M8 3.2v9.6M3.2 8h9.6" />
      ) : kind === "code" ? (
        <>
          <path d="M5.4 4.8 2.2 8l3.2 3.2M10.6 4.8 13.8 8l-3.2 3.2M9.2 3.2 6.8 12.8" />
        </>
      ) : kind === "threads" ? (
        <>
          <path d="M2.6 4.2A1.6 1.6 0 0 1 4.2 2.6h7.6a1.6 1.6 0 0 1 1.6 1.6v5.4a1.6 1.6 0 0 1-1.6 1.6H6.5L3.4 13.8v-2.6h-.8A1.6 1.6 0 0 1 1 9.6" />
          <path d="M5.4 6.2h5.2M5.4 8.5h3.2" />
        </>
      ) : kind === "check" ? (
        <path d="m3.5 8.2 3 3 6-6.4" />
      ) : (
        <path d="m8 2.2 1.75 3.55 3.92.57-2.83 2.76.67 3.9L8 11.14l-3.51 1.84.67-3.9-2.83-2.76 3.92-.57L8 2.2Z" />
      )}
    </svg>
  );
}

/** Deterministic subtle warm avatar tone so team/agent chips feel human and distinct. */
export function avatarColorClass(label: string): string {
  const tones = ["indigo", "emerald", "amber", "rose", "sky"] as const;
  let hash = 0;
  for (let i = 0; i < label.length; i += 1) {
    hash = (hash * 31 + label.charCodeAt(i)) >>> 0;
  }
  return `studio-avatar-${tones[hash % tones.length]}`;
}
