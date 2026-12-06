import { daemonWebSocketBase, resolveDaemonTarget } from "./daemon.ts";

let failed = 0;

function check(name: string, ok: boolean, detail = ""): void {
  if (!ok) {
    failed += 1;
    console.error(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
    return;
  }
  console.log(`PASS ${name}`);
}

const desktop = "http://127.0.0.1:7000";
const env = "http://127.0.0.1:7341/";

check(
  "jarvisd URL query overrides desktop and env",
  resolveDaemonTarget("?daemon=http://127.0.0.1:9999", desktop, env).source === "query" &&
    resolveDaemonTarget("?daemon=http://127.0.0.1:9999", desktop, env).base === "http://127.0.0.1:9999",
);
check(
  "jarvisd URL desktop overrides env",
  resolveDaemonTarget("", desktop, env).source === "desktop" &&
    resolveDaemonTarget("", desktop, env).base === desktop,
);
check(
  "jarvisd URL falls back to VITE_JARVISD_URL",
  resolveDaemonTarget("", undefined, env).source === "env" &&
    resolveDaemonTarget("", "  ", env).base === "http://127.0.0.1:7341",
);
check(
  "jarvisd URL falls back to same-origin",
  resolveDaemonTarget("", undefined, undefined).source === "same-origin" &&
    resolveDaemonTarget("?daemon=", "", "notaurl").base === "",
);
check(
  "jarvisd URL keeps an http path and drops one trailing slash",
  resolveDaemonTarget("?daemon=https://jarvis.example/d/", undefined, undefined).base ===
    "https://jarvis.example/d",
);
check(
  "jarvisd URL rejects a non-http scheme and uses the next source",
  resolveDaemonTarget("?daemon=ftp://files.example", desktop, env).source === "desktop",
);
check(
  "jarvisd websocket base upgrades https to wss",
  daemonWebSocketBase("https://jarvis.example") === "wss://jarvis.example" &&
    daemonWebSocketBase("http://127.0.0.1:7341") === "ws://127.0.0.1:7341",
);

if (failed > 0) {
  throw new Error(`${failed} jarvisd URL checks failed`);
}
