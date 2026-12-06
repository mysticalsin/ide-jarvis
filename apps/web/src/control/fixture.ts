export interface MockSession {
  id: string;
  project: string;
  card: string;
  agent: string;
  owner: "human" | "agent";
  state: "running" | "waiting" | "idle";
  scrollback: string;
}

/** Fixture sessions. The Control Room does not attach a PTY. */
export const MOCK_SESSIONS: MockSession[] = [
  {
    id: "pty-auth",
    project: "jarvis",
    card: "auth-fix",
    agent: "devon-2",
    owner: "agent",
    state: "waiting",
    scrollback: "MOCK\nDeploy to production? [y/n]",
  },
  {
    id: "pty-pool",
    project: "jarvis",
    card: "pty-pool",
    agent: "devon-2",
    owner: "agent",
    state: "running",
    scrollback: "MOCK\nbuilding portable-pty",
  },
  {
    id: "pty-notes",
    project: "notes",
    card: "index",
    agent: "ada",
    owner: "human",
    state: "idle",
    scrollback: "MOCK\n$ ",
  },
];

export function sessionStateLabel(state: MockSession["state"]): string {
  if (state === "waiting") return "Waiting for input";
  if (state === "running") return "Running";
  return "Idle";
}

export function filterSessions(sessions: MockSession[], query: string, waitingOnly: boolean): MockSession[] {
  const needle = query.trim().toLowerCase();
  return sessions.filter((session) => {
    if (waitingOnly && session.state !== "waiting") return false;
    if (!needle) return true;
    const haystack = [
      session.project,
      session.card,
      session.agent,
      session.owner,
      session.scrollback,
      sessionStateLabel(session.state),
    ]
      .join("\n")
      .toLowerCase();
    return haystack.includes(needle);
  });
}
