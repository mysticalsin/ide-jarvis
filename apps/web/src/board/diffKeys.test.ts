import { commandForDiffKey, moveFocus, type DiffFileRef, type DiffFocus } from "./diffKeys.ts";

let failed = 0;

function check(name: string, ok: boolean, detail = ""): void {
  if (!ok) {
    failed += 1;
    console.error(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
    return;
  }
  console.log(name);
}

const files: DiffFileRef[] = [
  { path: "src/a.ts", hunks: [{ id: "src/a.ts#1" }, { id: "src/a.ts#2" }] },
  { path: "src/b.ts", hunks: [{ id: "src/b.ts#1" }] },
];

function at(path: string, hunkId: string): DiffFocus {
  return { path, hunkId };
}

const first = at("src/a.ts", "src/a.ts#1");
const second = at("src/a.ts", "src/a.ts#2");
const otherFile = at("src/b.ts", "src/b.ts#1");

const down = moveFocus(files, first, "next-hunk");
const arrowDown = moveFocus(files, first, commandMove("ArrowDown"));
const across = moveFocus(files, second, "next-hunk");
check(
  "j and ArrowDown move focus to the next hunk across files",
  down?.hunkId === "src/a.ts#2" &&
    arrowDown?.hunkId === "src/a.ts#2" &&
    across?.path === "src/b.ts" &&
    across.hunkId === "src/b.ts#1" &&
    moveFocus(files, otherFile, "next-hunk")?.hunkId === "src/b.ts#1",
);

const up = moveFocus(files, otherFile, "prev-hunk");
const arrowUp = moveFocus(files, second, commandMove("ArrowUp"));
const stayed = moveFocus(files, first, "prev-hunk");
check(
  "k and ArrowUp move focus to the previous hunk and stop on the first",
  up?.hunkId === "src/a.ts#2" && arrowUp?.hunkId === "src/a.ts#1" && stayed?.hunkId === "src/a.ts#1",
);

const nextFile = moveFocus(files, second, "next-file");
const nextFileStays = moveFocus(files, otherFile, "next-file");
check(
  "] moves focus to the first hunk of the next file and stays on the last file",
  nextFile?.path === "src/b.ts" &&
    nextFile.hunkId === "src/b.ts#1" &&
    nextFileStays?.hunkId === "src/b.ts#1",
);

const prevFile = moveFocus(files, otherFile, "prev-file");
const prevFileStays = moveFocus(files, second, "prev-file");
check(
  "[ moves focus to the first hunk of the previous file and stays on the first file",
  prevFile?.path === "src/a.ts" && prevFile.hunkId === "src/a.ts#1" && prevFileStays?.hunkId === "src/a.ts#2",
);

check(
  "a r and c map to accept reject and comment when the comment field is not focused",
  commandForDiffKey("a", false) === "accept" &&
    commandForDiffKey("r", false) === "reject" &&
    commandForDiffKey("c", false) === "comment" &&
    commandForDiffKey("j", false) === "next-hunk" &&
    commandForDiffKey("k", false) === "prev-hunk" &&
    commandForDiffKey("]", false) === "next-file" &&
    commandForDiffKey("[", false) === "prev-file",
);

check(
  "keys do nothing while a comment is being typed",
  commandForDiffKey("j", true) === null &&
    commandForDiffKey("k", true) === null &&
    commandForDiffKey("a", true) === null &&
    commandForDiffKey("r", true) === null &&
    commandForDiffKey("c", true) === null &&
    commandForDiffKey("ArrowDown", true) === null &&
    commandForDiffKey("c", false, true) === null,
);

check(
  "navigation on an empty diff leaves focus unset",
  moveFocus([], null, "next-hunk") === null && moveFocus([], first, "next-file") === null,
);

function commandMove(key: string): "next-hunk" | "prev-hunk" {
  const command = commandForDiffKey(key, false);
  if (command !== "next-hunk" && command !== "prev-hunk") {
    throw new Error(`expected a hunk move for ${key}`);
  }
  return command;
}

if (failed > 0) {
  throw new Error(`${failed} diff key checks failed`);
}
