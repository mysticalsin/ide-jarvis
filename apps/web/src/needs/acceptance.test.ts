import { CRITERIA, EXITED_COPY, MOCK_REQUEST, US014_STORY, answerStub } from "./stub.ts";

let failed = 0;

function check(name: string, ok: boolean, detail = ""): void {
  if (!ok) {
    failed += 1;
    console.error(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
    return;
  }
  console.log(`holds ${name}`);
}

check(
  "US-014 stays blocked and passes stays false",
  US014_STORY.id === "US-014" &&
    US014_STORY.passes === false &&
    US014_STORY.label === "MOCK" &&
    US014_STORY.verdict === "not-pass" &&
    US014_STORY.blockedReason.includes("Claude Code"),
);

check(
  "Needs-you cards show the request text and Approve, Deny, Reply buttons — the stub keeps a MOCK request",
  MOCK_REQUEST.startsWith("MOCK") && MOCK_REQUEST.includes("not a Claude Code permission prompt"),
);

const waiting = answerStub({ action: "approve", reply: "", agentExited: false });
check(
  "Given Approve, When clicked, Then the approval is sent to the agent through the sidecar and agent_resumed is emitted — unmet on the stub",
  waiting.mock === true &&
    waiting.storyPasses === false &&
    waiting.sidecarCalled === false &&
    waiting.agentResumed === false &&
    waiting.eventEmitted === false &&
    waiting.laneChanged === false &&
    waiting.message === "MOCK. Approval was not sent. agent_resumed was not emitted.",
);

const exited = answerStub({ action: "approve", reply: "ignored", agentExited: true });
check(
  "Given the agent already exited, When Approve is clicked, Then the UI shows `agent no longer running` and no event is emitted",
  exited.message === EXITED_COPY &&
    EXITED_COPY === "agent no longer running" &&
    exited.eventEmitted === false &&
    exited.sidecarCalled === false &&
    exited.agentResumed === false &&
    exited.laneChanged === false &&
    exited.storyPasses === false,
);

const deny = answerStub({ action: "deny", reply: "", agentExited: false });
const reply = answerStub({ action: "reply", reply: "use the sandbox", agentExited: false });
const emptyReply = answerStub({ action: "reply", reply: "   ", agentExited: true });
check(
  "Deny and Reply stay on the stub and emit no event",
  deny.eventEmitted === false &&
    deny.sidecarCalled === false &&
    deny.message === "MOCK. Denial was not sent. No event was emitted." &&
    reply.eventEmitted === false &&
    reply.message === "MOCK. Reply was not sent. No event was emitted. Reply text stayed on this screen." &&
    !reply.message.includes("use the sandbox") &&
    emptyReply.eventEmitted === false &&
    emptyReply.message === "MOCK. Reply was not sent. No event was emitted. Reply text is empty.",
);

check(
  "pnpm typecheck && pnpm test pass — this file does not set passes",
  US014_STORY.passes === false && CRITERIA.every((criterion) => criterion.status === "stub" || criterion.status === "unmet" || criterion.status === "gate" || criterion.status === "blocked"),
);

check(
  "Verify in the browser: approve a real Claude Code permission prompt and see the card return to its previous lane — unmet",
  waiting.laneChanged === false &&
    CRITERIA.find((criterion) => criterion.id === "browser-claude")?.status === "blocked",
);

const statuses = CRITERIA.map((criterion) => criterion.status);
check(
  "criterion statuses stay stub, unmet, gate, or blocked",
  statuses.join(" ") === "stub unmet stub gate blocked",
);

if (failed > 0) {
  throw new Error(`${failed} approve/deny acceptance checks failed`);
}
