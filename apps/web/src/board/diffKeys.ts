export interface DiffHunkRef {
  id: string;
}

export interface DiffFileRef {
  path: string;
  hunks: DiffHunkRef[];
}

export interface DiffFocus {
  path: string;
  hunkId: string;
}

export type DiffMove = "next-hunk" | "prev-hunk" | "next-file" | "prev-file";

export type DiffCommand = DiffMove | "accept" | "reject" | "comment";

/**
 * Keys for the multi-file diff.
 * Letter keys are ignored while a comment field is focused and while a modifier is held.
 */
export function commandForDiffKey(key: string, typing: boolean, modified = false): DiffCommand | null {
  if (typing || modified) return null;
  switch (key) {
    case "j":
    case "ArrowDown":
      return "next-hunk";
    case "k":
    case "ArrowUp":
      return "prev-hunk";
    case "]":
      return "next-file";
    case "[":
      return "prev-file";
    case "a":
      return "accept";
    case "r":
      return "reject";
    case "c":
      return "comment";
    default:
      return null;
  }
}

function flat(files: DiffFileRef[]): DiffFocus[] {
  const out: DiffFocus[] = [];
  for (const file of files) {
    for (const hunk of file.hunks) {
      out.push({ path: file.path, hunkId: hunk.id });
    }
  }
  return out;
}

/**
 * Move the hunk cursor. The first and last positions stay put.
 * `[` and `]` land on the first hunk of the neighbouring file.
 */
export function moveFocus(files: DiffFileRef[], current: DiffFocus | null, command: DiffMove): DiffFocus | null {
  const list = flat(files);
  if (list.length === 0) return null;
  if (!current) return list[0];
  const index = list.findIndex((item) => item.path === current.path && item.hunkId === current.hunkId);
  if (index === -1) return list[0];
  if (command === "next-hunk") return list[Math.min(index + 1, list.length - 1)];
  if (command === "prev-hunk") return list[Math.max(index - 1, 0)];
  const fileIndex = files.findIndex((file) => file.path === current.path);
  if (fileIndex === -1) return list[0];
  if (command === "next-file") {
    if (fileIndex >= files.length - 1) return list[index];
    const next = files[fileIndex + 1];
    const hunk = next.hunks[0];
    return hunk ? { path: next.path, hunkId: hunk.id } : list[index];
  }
  if (fileIndex <= 0) return list[index];
  const prev = files[fileIndex - 1];
  const hunk = prev.hunks[0];
  return hunk ? { path: prev.path, hunkId: hunk.id } : list[index];
}
