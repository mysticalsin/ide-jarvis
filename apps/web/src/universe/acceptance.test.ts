import { lessonBrightness, stage2BrainFold } from "./brain.ts";
import { brightnessFromMillis, foldSourceLabel, liveFoldTarget, lobeLabel, parseDaemonFold } from "./daemonFold.ts";
import { codeGraphFilament } from "./filaments.ts";
import { universeBrainEnabled, universePrepHref } from "./flags.ts";
import { stubFoldRequest, stubLayoutRequest } from "./fixture.ts";
import { layoutStars, starBrightness, starSize } from "./layout.ts";
import {
  STUB_SKY_ALERTS,
  brainTokensCovered,
  countSkyAlerts,
  plotPercents,
  repositoryArms,
  universeTokensCovered,
} from "./paint.ts";

let failed = 0;

function check(name: string, ok: boolean, detail = ""): void {
  if (!ok) {
    failed += 1;
    console.error(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
    return;
  }
  console.log(`PASS ${name}`);
}

check("feature flag defaults off", universeBrainEnabled("", undefined) === false);
check("feature flag defaults off for other values", universeBrainEnabled("?universe=0", "true") === false);
check("feature flag query enables the prep", universeBrainEnabled("?universe=1", undefined) === true);
check("feature flag env enables the prep", universeBrainEnabled("", "1") === true);
check(
  "feature flag hides the home link while off",
  universePrepHref("", undefined) === null && universePrepHref("?universe=1", undefined) === "/universe?universe=1",
);
check("feature flag env link omits the query", universePrepHref("", "1") === "/universe");

const request = stubLayoutRequest(false);
const once = layoutStars(request);
const twice = layoutStars(request);
check(
  "star layout worker stub is deterministic",
  JSON.stringify(once) === JSON.stringify(twice) && once.stub === true && once.stage === "stage-2-prep",
);
check(
  "star layout worker stub does not animate or invent a solver",
  once.solver === "stub" && once.animated === false && once.stars.every((star) => star.z === 0),
);
check(
  "star layout worker stub keeps the supplied stars",
  once.stars.map((star) => star.id).join(" ") === "file-app file-board file-events",
);
const board = once.stars.find((star) => star.id === "file-board");
const events = once.stars.find((star) => star.id === "file-events");
const app = once.stars.find((star) => star.id === "file-app");
check("star size follows line count", starSize(800) === 2 && starSize(280) === 0.7 && starSize(60) === 0.4);
check(
  "star brightness clamps churn",
  starBrightness(0.9) === 0.9 && starBrightness(0.2) === 0.2 && starBrightness(1.4) === 1 && starBrightness(Number.NaN) === 0,
);
check(
  "placed stars use that size and brightness",
  board?.size === 2 && events?.size === 0.7 && app?.size === 0.4 && app?.brightness === 1,
);
check(
  "galaxies and arms separate folders",
  app?.x === 92 && app?.y === 0 && board?.x === 90 && board?.y === 6 && events?.x === 96 && events?.y === 9,
);

const call = codeGraphFilament({ fromStarId: "file-events", toStarId: "file-board", kind: "call", symbol: "apply" });
const imported = codeGraphFilament({ fromStarId: "a", toStarId: "b", kind: "import", symbol: "lib" });
const refused = codeGraphFilament({ fromStarId: "a", toStarId: "b", kind: "owns" });
const loop = codeGraphFilament({ fromStarId: "a", toStarId: "a", kind: "import" });
check(
  "CodeGraph filament types keep import and call edges",
  call?.kind === "call" && call.symbol === "apply" && imported?.kind === "import" && refused === null && loop === null,
);
check(
  "CodeGraph filament types drop edges the stars do not share",
  once.filaments.length === 1 &&
    once.filaments[0]?.kind === "call" &&
    once.filaments[0]?.fromStarId === "file-events" &&
    once.filaments[0]?.toStarId === "file-board" &&
    once.droppedFilaments === 1,
);

const quiet = layoutStars({ ...request, activity: [] });
check("no comet without an activity event", quiet.comets.length === 0 && once.comets.length === 1);
check(
  "a comet sits on the star named by its activity event",
  once.comets[0]?.eventId === "evt-1" &&
    once.comets[0]?.action === "write" &&
    once.comets[0]?.starId === "file-board" &&
    once.comets[0]?.x === board?.x &&
    once.droppedActivity === 1,
);

const folder = stage2BrainFold;
const folded = folder.fold(stubFoldRequest(once.stars, false));
const held = folder.fold(stubFoldRequest(once.stars, true));
check("Brain fold interface over memory banks and lessons marks the prep stub", folded.stub === true && folded.stage === "stage-2-prep");
check(
  "Brain fold interface regroups stars onto their lesson",
  folded.lobes.map((lobe) => lobe.scope).join(" ") === "user project" &&
    folded.neurons.find((neuron) => neuron.id === "lesson-log")?.starIds.join(" ") === "file-events" &&
    !folded.neurons.some((neuron) => neuron.id === "lesson-missing-bank"),
);
check(
  "lesson brightness follows measured effect and dims retiring lessons",
  lessonBrightness(0.8, false) === 0.8 &&
    lessonBrightness(0.4, true) === 0.1 &&
    lessonBrightness(-0.5, false) === 0.5 &&
    folded.neurons.find((neuron) => neuron.id === "lesson-log")?.brightness === 0.8 &&
    folded.neurons.find((neuron) => neuron.id === "lesson-old")?.brightness === 0.1,
);
check(
  "a recall without an event id adds no synapse",
  folded.synapses.filter((synapse) => synapse.kind === "recall").length === 1 &&
    folded.synapses.find((synapse) => synapse.kind === "recall")?.eventId === "evt-recall-1",
);
check(
  "unlinked stars stay in the fold result",
  folded.unlinkedStarIds.join(" ") === "file-app file-board",
);
check(
  "reduced motion holds the fold still",
  folded.animated === false && held.animated === false && folded.durationMs === 900 && held.durationMs === 0,
);
check(
  "Universe paint covers star, filament, comet read, comet write, needs-you, gate failure, and overlap tokens",
  universeTokensCovered(),
);
check(
  "Brain paint covers lobe, neuron, lesson, dim lesson, synapse, spark, and the fold token",
  brainTokensCovered(),
);
const stubAlerts = countSkyAlerts(STUB_SKY_ALERTS);
check(
  "stub sky alerts stay empty without a needs-you, gate-failure, or overlap event",
  stubAlerts.needsYou === 0 && stubAlerts.gateFail === 0 && stubAlerts.overlap === 0,
);
const counted = countSkyAlerts({
  needsYou: ["evt-a", " evt-a ", ""],
  gateFail: ["file-board", "file-app"],
  overlap: ["file-board", "file-board"],
});
check(
  "sky alert counts keep distinct event ids and drop blanks",
  counted.needsYou === 1 && counted.gateFail === 2 && counted.overlap === 1,
);
const plotted = plotPercents(once.stars);
const plotAt = Object.fromEntries(once.stars.map((star, index) => [star.id, plotted[index]]));
check(
  "MOCK plot places stub stars from layout coordinates",
  plotAt["file-board"]?.left === 8 &&
    plotAt["file-board"]?.top === 36 &&
    plotAt["file-events"]?.left === 92 &&
    plotAt["file-events"]?.top === 8 &&
    plotAt["file-app"]?.left === 36 &&
    plotAt["file-app"]?.top === 92 &&
    plotPercents([]).length === 0,
);
check(
  "MOCK plot keeps a single star centered",
  plotPercents([{ x: 3, y: 4 }])[0]?.left === 50 && plotPercents([{ x: 3, y: 4 }])[0]?.top === 50,
);
check(
  "repository rail lists folders from the placed stars",
  repositoryArms(once.stars)
    .map((arm) => `${arm.repoId}/${arm.folder}`)
    .join(" ") === "ide-jarvis/apps ide-jarvis/crates" && repositoryArms([]).length === 0,
);

check(
  "Brain fold UI does not open a daemon fold without an org and a project",
  liveFoldTarget("") === null && liveFoldTarget("?project=jarvis") === null && liveFoldTarget("?org=%20&project=jarvis") === null,
);
const target = liveFoldTarget("?universe=1&org=amaris&project=jarvis");
check("Brain fold UI reads an org and a project from the query", target?.org === "amaris" && target?.project === "jarvis");

const emptyFold = parseDaemonFold({
  org_id: "amaris",
  project_id: "empty",
  source: "local_stub",
  lobes: [],
  neurons: [],
  synapses: [],
  sparks: [],
});
check(
  "Brain fold UI keeps an empty daemon fold empty",
  emptyFold?.lobes.length === 0 && emptyFold.neurons.length === 0 && emptyFold.synapses.length === 0 && emptyFold.sparks.length === 0,
);
const served = {
  org_id: "amaris",
  project_id: "jarvis",
  source: "local_stub",
  lobes: [
    { id: "user:amaris:tony", scope: { type: "user", user_id: "tony" } },
    { id: "project:amaris:jarvis", scope: { type: "project", project_id: "jarvis" } },
  ],
  neurons: [
    {
      id: "bright-lesson",
      lobe_id: "project:amaris:jarvis",
      kind: "lesson",
      title: "bright cause",
      card_id: null,
      brightness_millis: 1000,
      measured: true,
      dim: false,
      retired: false,
    },
    {
      id: "mem:1",
      lobe_id: "project:amaris:jarvis",
      kind: "memory",
      title: "compile failed on the import",
      card_id: null,
      brightness_millis: 1000,
      measured: true,
      dim: false,
      retired: false,
    },
  ],
  synapses: [{ from_id: "mem:1", to_id: "event:e1", kind: "event" }],
  sparks: [{ id: "recall:1", agent_id: "devon", bank_id: "project:amaris:jarvis", memory_ids: ["mem:1"] }],
};
const parsed = parseDaemonFold(served);
check(
  "Brain fold UI reads lobes, memory neurons, lesson neurons, synapses, and sparks",
  parsed?.lobes.length === 2 &&
    parsed.neurons.map((neuron) => neuron.kind).join(" ") === "lesson memory" &&
    parsed.synapses[0]?.kind === "event" &&
    parsed.sparks[0]?.memory_ids.join(" ") === "mem:1",
);
check(
  "Brain fold UI lights a lesson by measured effect",
  brightnessFromMillis(1000) === 1 &&
    brightnessFromMillis(0) === 0 &&
    brightnessFromMillis(250) === 0.25 &&
    brightnessFromMillis(4000) === 1 &&
    parsed?.neurons.find((neuron) => neuron.id === "bright-lesson")?.brightness_millis === 1000,
);
check(
  "Brain fold UI labels the local stub MOCK and does not name it a memory service",
  foldSourceLabel("local_stub").mock === true &&
    foldSourceLabel("local_stub").text.includes("MOCK") &&
    !foldSourceLabel("local_stub").text.toLowerCase().includes("connected") &&
    foldSourceLabel("remote").mock === false,
);
check(
  "Brain fold UI names a lobe from its scope",
  lobeLabel({ type: "user", user_id: "tony" }) === "User tony" &&
    lobeLabel({ type: "project", project_id: "jarvis" }) === "Project jarvis" &&
    lobeLabel({ type: "agent_role", role: "builder" }) === "Role builder",
);
check("Brain fold UI rejects an incomplete daemon fold", parseDaemonFold({ source: "local_stub" }) === null);

if (failed > 0) {
  throw new Error(`${failed} universe acceptance checks failed`);
}
