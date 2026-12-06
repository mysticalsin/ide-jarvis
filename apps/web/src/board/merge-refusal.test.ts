import { MERGE_REFUSED_STILL_WORKING, mergeRefusal } from "./format.ts";

let failed = 0;

function check(name: string, ok: boolean, detail = ""): void {
  if (!ok) {
    failed += 1;
    console.error(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
    return;
  }
  console.log(`PASS ${name}`);
}

const sentence = "Merge refused. This card is still Working.";
const fromApi = mergeRefusal(409, JSON.stringify({ lane: "working", error: sentence }));
check(
  "Given a card still in Working, when merge approval returns 409, the board says the card is still Working",
  fromApi.lane === "working" && fromApi.message === sentence,
  fromApi.message,
);
check(
  "A Working-lane 409 with only the lane field is still that sentence",
  mergeRefusal(409, '{"lane":"working"}').message === MERGE_REFUSED_STILL_WORKING,
);
check(
  "The Working refusal is not the raw JSON body",
  !fromApi.message.includes("{") && !fromApi.message.includes('"lane"'),
  fromApi.message,
);

const other = mergeRefusal(409, JSON.stringify({ error: "CiNotGreen" }));
check(
  "Other merge errors keep their error text",
  other.lane === null && other.message === "CiNotGreen",
  other.message,
);

if (failed > 0) {
  throw new Error(`${failed} merge refusal checks failed`);
}
