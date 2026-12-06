import { runLayoutJob } from "./layout.ts";
import type { LayoutJob, LayoutReply } from "./types.ts";

/**
 * Stage 2 prep stub. The force-layout solver is not this worker.
 * It places the supplied stars and returns them. It does not read the network.
 */
interface LayoutWorkerScope {
  onmessage: ((event: MessageEvent<LayoutJob>) => void) | null;
  postMessage(message: LayoutReply): void;
}

const scope = self as unknown as LayoutWorkerScope;

scope.onmessage = (event: MessageEvent<LayoutJob>) => {
  const job = event.data;
  if (!job || typeof job.id !== "number" || !job.request) return;
  const reply: LayoutReply = { id: job.id, result: runLayoutJob(job.request) };
  scope.postMessage(reply);
};
