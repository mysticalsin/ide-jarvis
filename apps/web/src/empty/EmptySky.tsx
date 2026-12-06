/**
 * Still sky for an empty board, inspector, or control room.
 * Stars and a spiral arm use the AstroCortex token roles. Nothing here is a
 * live agent, a repo, or a sample fleet, and nothing moves.
 */

export type EmptySurface = "board" | "terminal" | "diff" | "control-room";

interface EmptyCopy {
  title: string;
  body: string;
  /** Contract line. Terminal and Diff must stay exactly this phrase. */
  status?: string;
}

const COPY: Record<EmptySurface, EmptyCopy> = {
  board: {
    title: "The board is a quiet sky",
    body: "No cards are in any lane. Capture an idea with New idea or the N key. Empty lanes stay folded until a card arrives.",
  },
  terminal: {
    title: "This card has no terminal",
    body: "The inspector attaches a PTY only after the card has a workspace.",
    status: "no workspace yet",
  },
  diff: {
    title: "This card has no diff",
    body: "The diff compares the worktree with the base commit. There is no worktree yet.",
    status: "no workspace yet",
  },
  "control-room": {
    title: "The wall has no terminals",
    body: "jarvisd owns every session. This project has none. Start an agent on a Ready card and that terminal appears here. This wall does not invent a session.",
  },
};

/** Spiral arm of the empty sky. Coordinates are fixed so the drawing does not jitter. */
const ARM: ReadonlyArray<readonly [number, number, string, string]> = [
  [118, 89, "0.28", "1.15"],
  [121, 89, "0.31", "1.15"],
  [125, 91, "0.34", "1.15"],
  [128, 94, "0.37", "1.15"],
  [129, 97, "0.40", "1.15"],
  [127, 101, "0.43", "1.15"],
  [122, 105, "0.46", "1.15"],
  [115, 107, "0.49", "1.15"],
  [106, 109, "0.52", "1.15"],
  [96, 108, "0.55", "1.15"],
  [86, 105, "0.58", "1.15"],
  [78, 101, "0.60", "1.15"],
  [72, 94, "0.63", "1.15"],
  [71, 86, "0.66", "1.15"],
  [74, 78, "0.69", "1.15"],
  [82, 70, "0.72", "1.15"],
  [94, 65, "0.75", "1.15"],
  [110, 61, "0.78", "1.15"],
  [127, 61, "0.81", "1.70"],
  [145, 64, "0.84", "1.70"],
  [161, 70, "0.87", "1.70"],
  [173, 80, "0.90", "1.70"],
];

const STARS: ReadonlyArray<readonly [number, number, number]> = [
  [36, 30, 1.3],
  [168, 26, 1.2],
  [214, 40, 2.3],
  [262, 58, 1.4],
  [292, 96, 1.6],
  [248, 138, 1.2],
  [40, 132, 1.5],
  [188, 148, 1.8],
];

function QuietSky() {
  return (
    <svg
      className="quiet-sky"
      data-illustration="quiet-sky"
      viewBox="0 0 320 168"
      role="img"
      aria-hidden="true"
      focusable="false"
    >
      <ellipse
        data-sky-disk=""
        cx="112"
        cy="92"
        rx="74"
        ry="42"
        fill="none"
        stroke="var(--line)"
      />
      <circle data-sky-core="" cx="112" cy="92" r="2.5" fill="var(--accent)" />
      <g data-sky-arm="">
        {ARM.map(([cx, cy, opacity, radius]) => (
          <circle key={`${cx}-${cy}`} cx={cx} cy={cy} r={radius} fill="var(--muted)" opacity={opacity} />
        ))}
      </g>
      <g data-sky-stars="">
        {STARS.map(([cx, cy, radius]) => (
          <circle key={`${cx}-${cy}`} cx={cx} cy={cy} r={radius} fill="var(--star)" />
        ))}
      </g>
    </svg>
  );
}

export function EmptySky({ surface }: { surface: EmptySurface }) {
  const copy = COPY[surface];
  return (
    <figure className="empty-sky" data-empty-sky={surface} data-motion="still">
      <QuietSky />
      <figcaption>
        <h3>{copy.title}</h3>
        <p className="empty-copy">{copy.body}</p>
        {copy.status ? <p data-empty={surface}>{copy.status}</p> : null}
      </figcaption>
    </figure>
  );
}
