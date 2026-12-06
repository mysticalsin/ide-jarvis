import { loadSeen, saveSeen, seenKey, unreadCount } from "../src/notifications/unread.ts";

function fail(message: string): never {
  console.error(message);
  process.exit(1);
}

function memory() {
  const data = new Map<string, string>();
  return {
    getItem(key: string) {
      return data.get(key) ?? null;
    },
    setItem(key: string, value: string) {
      data.set(key, value);
    },
  };
}

const storage = memory();
if (unreadCount(["n-gate", "n-needs"], new Set()) !== 2) {
  fail("unread count is the ids missing from the seen set");
}
if (unreadCount(["n-gate", "n-needs"], new Set(["n-needs"])) !== 1) {
  fail("marking one id drops the unread count by one");
}
saveSeen("jarvis", new Set(["n-gate", "n-needs"]), storage);
const loaded = loadSeen("jarvis", storage);
if (loaded.size !== 2 || !loaded.has("n-gate") || !loaded.has("n-needs")) {
  fail("seen ids round-trip in browser storage");
}
if (seenKey("jarvis") === seenKey("other")) fail("seen storage is not per project");
saveSeen("other", new Set(["o-needs"]), storage);
if (loadSeen("jarvis", storage).has("o-needs")) fail("projects share a seen set");
storage.setItem(seenKey("jarvis"), "not-json");
if (loadSeen("jarvis", storage).size !== 0) fail("bad seen storage is not an empty set");
console.log("unread count is the ids missing from the browser seen set");
