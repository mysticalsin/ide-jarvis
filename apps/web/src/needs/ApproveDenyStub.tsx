import { useState } from "react";
import {
  CRITERIA,
  MOCK_EXITED_REQUEST,
  MOCK_REQUEST,
  US014_STORY,
  answerStub,
  type AnswerAction,
  type AnswerOutcome,
} from "./stub.ts";

function AnswerCard({
  cardId,
  request,
  agentExited,
}: {
  cardId: string;
  request: string;
  agentExited: boolean;
}) {
  const [reply, setReply] = useState("");
  const [outcome, setOutcome] = useState<AnswerOutcome | null>(null);

  function act(action: AnswerAction) {
    setOutcome(answerStub({ action, reply, agentExited }));
  }

  return (
    <article className="answer-card" data-mock-card={cardId} data-stub="MOCK" data-agent-exited={String(agentExited)}>
      <h2>{agentExited ? "Exited agent" : "Waiting"}</h2>
      <p className="ask" data-needs-request="">
        <span className="ask-label">MOCK</span>
        {request}
      </p>
      <div className="answer-actions">
        <button type="button" data-action="approve" onClick={() => act("approve")}>
          Approve
        </button>
        <button type="button" data-action="deny" onClick={() => act("deny")}>
          Deny
        </button>
        <button type="button" data-action="reply" onClick={() => act("reply")}>
          Reply
        </button>
      </div>
      <label className="answer-reply">
        Reply text
        <textarea data-reply-text="" value={reply} onChange={(event) => setReply(event.target.value)} />
      </label>
      {outcome ? (
        <p
          className="answer-result"
          data-action-result=""
          data-event-emitted={String(outcome.eventEmitted)}
          data-sidecar-called={String(outcome.sidecarCalled)}
          data-agent-resumed={String(outcome.agentResumed)}
          data-lane-changed={String(outcome.laneChanged)}
          data-story-passes={String(outcome.storyPasses)}
        >
          {outcome.message}
        </p>
      ) : (
        <p className="muted" data-action-result="idle">
          No answer sent.
        </p>
      )}
    </article>
  );
}

export function ApproveDenyStub() {
  return (
    <main className="answer-stub" data-story="US-014" data-stub="MOCK" data-stage={US014_STORY.stage} data-story-passes="false">
      <header className="answer-banner">
        <h1>Needs-you answer</h1>
        <p data-banner="stub">MOCK · US-014 BLOCKED · Stage 2 prep</p>
        <p data-blocked-reason="">{US014_STORY.blockedReason}</p>
        <p>
          Approve, Deny, and Reply stay on this screen. They do not call a sidecar, do not emit agent_resumed, and do
          not move a card. passes stays false.
        </p>
      </header>
      <AnswerCard cardId="waiting" request={MOCK_REQUEST} agentExited={false} />
      <AnswerCard cardId="exited" request={MOCK_EXITED_REQUEST} agentExited={true} />
      <section className="answer-criteria" aria-label="Acceptance criteria">
        <h2>Acceptance criteria</h2>
        <p className="muted">None of these mark US-014 passed. The live board is unchanged.</p>
        <ul>
          {CRITERIA.map((criterion) => (
            <li key={criterion.id} data-criterion={criterion.id} data-status={criterion.status}>
              <span className="answer-status">{criterion.status}</span>
              {criterion.text}
            </li>
          ))}
        </ul>
      </section>
      <p>
        <a href="/">Back to home</a>
      </p>
    </main>
  );
}
