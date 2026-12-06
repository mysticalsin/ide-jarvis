export interface RosterSession {
  terminal_id: string;
  card_id: string | null;
  project_id: string | null;
  agent_id: string | null;
  family: string | null;
  owner: string;
  running: boolean;
  needs_input: boolean;
}

export interface RosterAgent {
  id: string;
  family: string;
  active: boolean;
  sessions: RosterSession[];
}

export interface Roster {
  source: string;
  agents: RosterAgent[];
  sessions: RosterSession[];
}

const MOCK_SESSION: RosterSession = {
  terminal_id: "mock-1",
  card_id: "mock-card",
  project_id: "mock-project",
  agent_id: "mock-agent",
  family: "mock",
  owner: "agent",
  running: true,
  needs_input: true,
};

/** Sample rows for `?fixture=mock` only. The page must label this MOCK. */
export const MOCK_ROSTER: Roster = {
  source: "mock",
  agents: [
    {
      id: "mock-agent",
      family: "mock",
      active: true,
      sessions: [MOCK_SESSION],
    },
  ],
  sessions: [MOCK_SESSION],
};

export function isMockRoster(roster: Roster): boolean {
  return roster.source !== "live";
}

export function parseRoster(value: unknown): Roster | null {
  if (!value || typeof value !== "object") return null;
  const body = value as Record<string, unknown>;
  if (typeof body.source !== "string") return null;
  if (!Array.isArray(body.agents) || !Array.isArray(body.sessions)) return null;
  const sessions = body.sessions.map(parseSession);
  const agents = body.agents.map(parseAgent);
  if (sessions.some((row) => row === null) || agents.some((row) => row === null)) return null;
  return {
    source: body.source,
    agents: agents as RosterAgent[],
    sessions: sessions as RosterSession[],
  };
}

function parseAgent(value: unknown): RosterAgent | null {
  if (!value || typeof value !== "object") return null;
  const row = value as Record<string, unknown>;
  if (typeof row.id !== "string" || typeof row.family !== "string" || typeof row.active !== "boolean") {
    return null;
  }
  if (!Array.isArray(row.sessions)) return null;
  const sessions = row.sessions.map(parseSession);
  if (sessions.some((session) => session === null)) return null;
  return {
    id: row.id,
    family: row.family,
    active: row.active,
    sessions: sessions as RosterSession[],
  };
}

function parseSession(value: unknown): RosterSession | null {
  if (!value || typeof value !== "object") return null;
  const row = value as Record<string, unknown>;
  if (typeof row.terminal_id !== "string" || typeof row.owner !== "string") return null;
  if (typeof row.running !== "boolean" || typeof row.needs_input !== "boolean") return null;
  const card_id = optionalString(row.card_id);
  const project_id = optionalString(row.project_id);
  const agent_id = optionalString(row.agent_id);
  const family = optionalString(row.family);
  if (card_id === undefined || project_id === undefined || agent_id === undefined || family === undefined) {
    return null;
  }
  return {
    terminal_id: row.terminal_id,
    card_id,
    project_id,
    agent_id,
    family,
    owner: row.owner,
    running: row.running,
    needs_input: row.needs_input,
  };
}

function optionalString(value: unknown): string | null | undefined {
  if (value === null) return null;
  if (typeof value === "string") return value;
  return undefined;
}
