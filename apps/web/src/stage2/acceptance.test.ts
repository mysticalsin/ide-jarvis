import { fixtureCatalog, stage2PageEnabled, stage2PrepHref, STAGE2_MODULES, STUB_NOTE } from "./flags.ts";

let failed = 0;

function check(name: string, ok: boolean, detail = ""): void {
  if (!ok) {
    failed += 1;
    console.error(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
    return;
  }
  console.log(`PASS ${name}`);
}

check("feature flag defaults off", stage2PageEnabled("", undefined) === false);
check("feature flag defaults off for other values", stage2PageEnabled("?stage2=0", "true") === false);
check("feature flag query enables the prep page", stage2PageEnabled("?stage2=1", undefined) === true);
check("feature flag env enables the prep page", stage2PageEnabled("", "1") === true);
check(
  "feature flag hides the home link while off",
  stage2PrepHref("", undefined) === null && stage2PrepHref("?stage2=1", undefined) === "/stage2?stage2=1",
);
check("feature flag env link omits the query", stage2PrepHref("", "1") === "/stage2");

const fixture = fixtureCatalog();
check(
  "fixture catalog lists every stage-2 module off and MOCK",
  fixture.length === STAGE2_MODULES.length &&
    fixture.every(
      (flag, index) =>
        flag.id === STAGE2_MODULES[index]?.id &&
        flag.epic === STAGE2_MODULES[index]?.epic &&
        flag.enabled === false &&
        flag.stub === true &&
        flag.label === "MOCK",
    ),
);
check(
  "fixture catalog does not start a module when the page flag is on",
  stage2PageEnabled("?stage2=1", undefined) && fixture.every((flag) => flag.enabled === false) && STUB_NOTE.includes("does not start"),
);

if (failed > 0) {
  throw new Error(`${failed} stage 2 flag acceptance checks failed`);
}
