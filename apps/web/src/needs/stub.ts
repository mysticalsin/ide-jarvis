/** MOCK stand-in for US-014. It does not talk to an agent or the event log. */

export const US014_STORY = {
  id: "US-014",
  title: "Answer a Needs-you card from the board",
  label: "MOCK",
  stage: "stage-2-prep",
  passes: false,
  verdict: "not-pass",
  blockedReason:
    "Claude Code is not installed and no login is available, so a real permission prompt cannot be approved from the board.",
} as const;

export const MOCK_REQUEST =
  "MOCK request. This is not a Claude Code permission prompt. The text only stands in for a command the operator might allow.";

export const MOCK_EXITED_REQUEST =
  "MOCK. This card stands in for an agent that already exited. It is not a live process.";

export const EXITED_COPY = "agent no longer running";

export const CRITERIA = [
  {
    id: "buttons",
    text: "Needs-you cards show the request text and Approve, Deny, Reply buttons",
    status: "stub",
  },
  {
    id: "approve-resumed",
    text: "Given Approve, When clicked, Then the approval is sent to the agent through the sidecar and agent_resumed is emitted",
    status: "unmet",
  },
  {
    id: "exited",
    text: "Given the agent already exited, When Approve is clicked, Then the UI shows `agent no longer running` and no event is emitted",
    status: "stub",
  },
  {
    id: "web-gate",
    text: "pnpm typecheck && pnpm test pass",
    status: "gate",
  },
  {
    id: "browser-claude",
    text: "Verify in the browser: approve a real Claude Code permission prompt and see the card return to its previous lane",
    status: "blocked",
  },
] as const;

export type CriterionStatus = (typeof CRITERIA)[number]["status"];

export type AnswerAction = "approve" | "deny" | "reply";

export interface AnswerInput {
  action: AnswerAction;
  reply: string;
  agentExited: boolean;
}

export interface AnswerOutcome {
  mock: true;
  storyPasses: false;
  eventEmitted: false;
  sidecarCalled: false;
  agentResumed: false;
  laneChanged: false;
  message: string;
}

const idle: Omit<AnswerOutcome, "message"> = {
  mock: true,
  storyPasses: false,
  eventEmitted: false,
  sidecarCalled: false,
  agentResumed: false,
  laneChanged: false,
};

/** Local-only result. Nothing here is appended to the event log. */
export function answerStub(input: AnswerInput): AnswerOutcome {
  if (input.agentExited && input.action === "approve") {
    return { ...idle, message: EXITED_COPY };
  }
  if (input.action === "approve") {
    return {
      ...idle,
      message: "MOCK. Approval was not sent. agent_resumed was not emitted.",
    };
  }
  if (input.action === "deny") {
    return { ...idle, message: "MOCK. Denial was not sent. No event was emitted." };
  }
  const reply = input.reply.trim();
  const tail = reply === "" ? "Reply text is empty." : "Reply text stayed on this screen.";
  return { ...idle, message: `MOCK. Reply was not sent. No event was emitted. ${tail}` };
}
