/** Stage 2 module switches. The page stays hidden until this prep flag is set. */
export const STAGE2_QUERY = "stage2";

/** Shown on the stub. A switch does not launch the epic. */
export const STUB_NOTE = "This flag does not start the module.";

export const MOCK_LABEL = "MOCK";

/**
 * Epics E2 through E11. Keep this list identical to `crates/jarvis-flags`.
 * The fixture is off. Module switches are read from the daemon, not from this page.
 */
export const STAGE2_MODULES = [
  {
    id: "factory-canvas",
    epic: "E2",
    title: "Factory canvas",
    env: "JARVIS_STAGE2_FACTORY_CANVAS",
  },
  {
    id: "merge-intelligence",
    epic: "E3",
    title: "Merge intelligence",
    env: "JARVIS_STAGE2_MERGE_INTELLIGENCE",
  },
  {
    id: "workspaces",
    epic: "E4",
    title: "Workspaces",
    env: "JARVIS_STAGE2_WORKSPACES",
  },
  {
    id: "memory-harness",
    epic: "E5",
    title: "Memory and harness",
    env: "JARVIS_STAGE2_MEMORY_HARNESS",
  },
  {
    id: "voice",
    epic: "E6",
    title: "Voice",
    env: "JARVIS_STAGE2_VOICE",
  },
  {
    id: "control-room",
    epic: "E7",
    title: "Control Room",
    env: "JARVIS_STAGE2_CONTROL_ROOM",
  },
  {
    id: "plugins",
    epic: "E8",
    title: "Plugins and skills",
    env: "JARVIS_STAGE2_PLUGINS",
  },
  {
    id: "enterprise",
    epic: "E9",
    title: "Enterprise",
    env: "JARVIS_STAGE2_ENTERPRISE",
  },
  {
    id: "mobile",
    epic: "E10",
    title: "Mobile",
    env: "JARVIS_STAGE2_MOBILE",
  },
  {
    id: "universe-brain",
    epic: "E11",
    title: "Universe and Brain",
    env: "JARVIS_STAGE2_UNIVERSE_BRAIN",
  },
] as const;

export type Stage2ModuleId = (typeof STAGE2_MODULES)[number]["id"];

export type Stage2Flag = {
  id: string;
  epic: string;
  title: string;
  env: string;
  enabled: boolean;
  stub: true;
  label: typeof MOCK_LABEL;
};

function params(search: string): URLSearchParams {
  const raw = search.startsWith("?") ? search.slice(1) : search;
  return new URLSearchParams(raw);
}

/** The prep page is off unless the query or `VITE_JARVIS_STAGE2` is `1`. */
export function stage2PageEnabled(search: string, envValue?: string | null): boolean {
  if (params(search).get(STAGE2_QUERY) === "1") return true;
  return envValue === "1";
}

/** Home-page link. Null while the page flag is off. */
export function stage2PrepHref(search: string, envValue?: string | null): string | null {
  if (!stage2PageEnabled(search, envValue)) return null;
  if (params(search).get(STAGE2_QUERY) === "1") return "/stage2?stage2=1";
  return "/stage2";
}

/** Local catalog used when the daemon is not connected. Every switch is off. */
export function fixtureCatalog(): Stage2Flag[] {
  return STAGE2_MODULES.map((module) => ({
    id: module.id,
    epic: module.epic,
    title: module.title,
    env: module.env,
    enabled: false,
    stub: true,
    label: MOCK_LABEL,
  }));
}

export function isStubFlag(value: unknown): value is Stage2Flag {
  if (!value || typeof value !== "object") return false;
  const flag = value as Partial<Stage2Flag>;
  return (
    typeof flag.id === "string" &&
    typeof flag.epic === "string" &&
    typeof flag.title === "string" &&
    typeof flag.env === "string" &&
    typeof flag.enabled === "boolean" &&
    flag.stub === true &&
    flag.label === MOCK_LABEL
  );
}
