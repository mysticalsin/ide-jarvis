/** MOCK preview for the notification center. These rows are not events. */

export interface MockNotification {
  id: string;
  event_id: string;
  card_id: string;
  title: string;
  agent_id: string;
  kind: "needs_you";
  sentence: string;
  label: "MOCK";
}

export const mockNotifications: MockNotification[] = [
  {
    id: "mock-pty-pool",
    event_id: "mock-e84",
    card_id: "mock-pty-pool",
    title: "MOCK PTY pool",
    agent_id: "mock-devon",
    kind: "needs_you",
    sentence: "MOCK PTY pool needs you: mock-devon asks permission: run docker compose up.",
    label: "MOCK",
  },
];
