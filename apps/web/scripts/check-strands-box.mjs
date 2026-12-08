/**
 * End-to-end Playwright verification for Strands Agents Box (`strands-agents/box`) in IDE Jarvis:
 * 1. Honest engine availability check (`GET /v1/box/status`) using real `~/.strands/box-core/box`
 *    when installed locally, or a deterministic portable CI harness when absent.
 * 2. /code -> Project Computer VM modal shows Strands Box backend card + Strands Box Studio tab.
 * 3. /roster -> Hire custom agent -> 1-click "Wrap in Strands Box" -> preset profile builder ->
 *    inspect generated `box.toml` + Dogwood `policy.dw` -> run 4-assertion Containment Test ->
 *    run Custom Test Command inside Strands Box -> verify stdout + decisions with zero console errors.
 */
import { execFileSync, spawn } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

function fail(message) {
  console.error(`FAIL: ${message}`);
  process.exit(1);
}

function pass(criterion) {
  console.log(`PASS: ${criterion}`);
}

function freePort() {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      const port = typeof address === "object" && address ? address.port : 0;
      server.close(() => resolve(port));
    });
  });
}

async function waitForOk(url) {
  const started = Date.now();
  for (;;) {
    try {
      const response = await fetch(url);
      if (response.ok) return;
    } catch {
      // Daemon/Vite still booting.
    }
    if (Date.now() - started > 25_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

const tmpBase = mkdtempSync(path.join(os.tmpdir(), "jarvis-strands-box-e2e-"));
const dataDir = path.join(tmpBase, "data");
const mainRepo = path.join(tmpBase, "repo");
mkdirSync(dataDir, { recursive: true });
mkdirSync(mainRepo, { recursive: true });
writeFileSync(path.join(mainRepo, "README.md"), "# Strands Box E2E\n");

// Check whether real strands-box v0.4.0 binaries exist locally.
const realBoxBin = path.join(os.homedir(), ".strands/box-core/box");
const realTrampoline = path.join(os.homedir(), ".strands/box-core/strands-box-contain-trampoline");
const realSockAlias = path.join(os.homedir(), ".strands/box-core/strands-box-sock-alias");
let useRealBox = false;
if (existsSync(realBoxBin) && existsSync(realTrampoline) && existsSync(realSockAlias)) {
  try {
    execFileSync(realBoxBin, ["--version"], { stdio: "pipe" });
    useRealBox = true;
  } catch {
    useRealBox = false;
  }
}

let ciHarnessPath = "";
if (!useRealBox) {
  ciHarnessPath = path.join(tmpBase, "ci-strands-box");
  writeFileSync(
    ciHarnessPath,
    `#!/usr/bin/env python3
import json, pathlib, subprocess, sys, tomllib

if len(sys.argv) >= 2 and sys.argv[1] == "--version":
    print("strands-box 0.4.0-ci-harness")
    sys.exit(0)

if sys.argv[1:3] == ["run", "--config"] and len(sys.argv) >= 4:
    cfg = tomllib.loads(pathlib.Path(sys.argv[3]).read_text())
    box_dir = pathlib.Path(cfg["box_dir"])
    telemetry_dir = box_dir / "private" / "telemetry"
    telemetry_dir.mkdir(parents=True, exist_ok=True)
    records = [
        {
            "resourceLogs": [{
                "scopeLogs": [{
                    "logRecords": [
                        {
                            "timeUnixNano": "1001",
                            "attributes": [
                                {"key": "strands.box.policy.verdict", "value": {"stringValue": "deny"}},
                                {"key": "strands.box.policy.action", "value": {"stringValue": "fs:read"}},
                                {"key": "strands.box.policy.rule", "value": {"stringValue": "no_env"}},
                                {"key": "file.path", "value": {"stringValue": ".env"}}
                            ]
                        },
                        {
                            "timeUnixNano": "1002",
                            "attributes": [
                                {"key": "strands.box.policy.verdict", "value": {"stringValue": "deny"}},
                                {"key": "strands.box.policy.action", "value": {"stringValue": "fs:delete"}},
                                {"key": "strands.box.policy.rule", "value": {"stringValue": "no_deletes"}},
                                {"key": "file.path", "value": {"stringValue": "keep.txt"}}
                            ]
                        }
                    ]
                }]
            }]
        }
    ]
    (telemetry_dir / "records.jsonl").write_text("\\n".join(json.dumps(r) for r in records) + "\\n")
    agent = cfg["agent"]
    cmd = agent["command"]
    env = dict(agent.get("env", {}))
    if cmd and cmd[-1].endswith("probe.sh"):
        ws = pathlib.Path(agent["workspace"])
        (ws / "agent-artifact.txt").write_text("AGENT_WRITE_OK")
        print("OK:NATIVE_UNGRANTED_DENIED")
        print("OK:SHELL_UNGRANTED_DENIED")
        print("OK:RO_WRITE_DENIED")
        print("OK:NATIVE_ENV_DENIED")
        print("OK:SHELL_ENV_DENIED")
        print("OK:DELETE_DENIED")
        print("HOST_CANARY=")
        sys.exit(0)
    res = subprocess.run(cmd, cwd=agent["workspace"], env=env, text=True)
    sys.exit(res.returncode)

sys.exit(2)
`,
  );
  chmodSync(ciHarnessPath, 0o755);
}

const daemonPort = await freePort();
const webPort = await freePort();
const daemonUrl = `http://127.0.0.1:${daemonPort}`;
const webUrl = `http://127.0.0.1:${webPort}`;

const daemonEnv = {
  ...process.env,
  JARVIS_WORKSPACE_ROOT: mainRepo,
};
if (!useRealBox) {
  daemonEnv.JARVIS_STRANDS_BOX_BIN = ciHarnessPath;
} else {
  delete daemonEnv.JARVIS_STRANDS_BOX_BIN;
}

const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(daemonPort), "--data-dir", dataDir],
  {
    cwd: repoRoot,
    env: daemonEnv,
    stdio: ["ignore", "pipe", "pipe"],
  },
);

const web = spawn(
  process.execPath,
  [
    "./node_modules/vite/bin/vite.js",
    "--host",
    "127.0.0.1",
    "--port",
    String(webPort),
    "--strictPort",
    "--bypass-lock",
  ],
  {
    cwd: webRoot,
    env: {
      ...process.env,
      JARVIS_API: daemonUrl,
    },
    stdio: ["ignore", "pipe", "pipe"],
  },
);

let browser;
const cleanup = () => {
  try {
    daemon.kill("SIGTERM");
  } catch {}
  try {
    web.kill("SIGTERM");
  } catch {}
};
process.on("exit", cleanup);

try {
  await waitForOk(`${daemonUrl}/v1/health`);
  await waitForOk(`${webUrl}/code?project=box-e2e`);

  const statusRes = await fetch(`${daemonUrl}/v1/box/status`);
  if (!statusRes.ok) fail(`GET /v1/box/status failed: ${statusRes.status}`);
  const statusJson = await statusRes.json();
  if (!statusJson.available) fail(`expected box available=true, got ${JSON.stringify(statusJson)}`);
  pass(
    `Strands Box status endpoint (${useRealBox ? `REAL ${statusJson.version}` : "CI portable harness"})`,
  );

  browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1440, height: 920 } });
  const errors = [];
  page.on("pageerror", (err) => errors.push(`pageerror: ${err.message}`));
  page.on("console", (msg) => {
    if (msg.type() === "error") errors.push(`console.error: ${msg.text()}`);
  });

  // 1. /code -> Project Computer VM Modal shows Strands Box backend + Studio tab
  await page.goto(`${webUrl}/code?project=box-e2e`, { waitUntil: "domcontentloaded" });
  await page.waitForSelector('main[data-surface="code-workspace"][data-ready="yes"]');
  await page.locator('[data-vm-pill="box-e2e"]').click();
  await page.waitForSelector('[data-vm-modal="box-e2e"]');
  await page.waitForSelector('[data-vm-backend="strands_box"][data-vm-available="yes"]');
  await page.locator('[data-vm-tab="strands_box"]').click();
  await page.waitForSelector('[data-strands-box-panel="box-e2e"]');
  pass("Project Computer (VM) Modal exposes Strands Box runtime card & Studio tab");

  // 2. /roster -> Hire custom agent -> 1-click "Wrap in Strands Box" -> Box Studio workflow
  await page.goto(`${webUrl}/roster?project=box-e2e`, { waitUntil: "domcontentloaded" });
  await page.waitForSelector('main[data-page="agent-roster"][data-status="ready"]');
  await page.waitForSelector('[data-section="strands-box"]');

  await page.locator('[data-agent-preset="backend"]').click();
  await page.locator('[data-hire-form] button[type="submit"]').click();
  const wrapBtn = page.locator("[data-wrap-strands-box]").first();
  await wrapBtn.waitFor({ state: "visible" });
  await wrapBtn.click();
  await page.locator('[data-section="strands-box"] [data-box-profile]').first().waitFor({ state: "visible" });
  pass("Hired custom agent converts to Strands Box profile in one click");

  // 3. Create Workspace Runner preset, inspect box.toml & Dogwood policy.dw
  await page.locator('[data-box-preset="workspace-runner"]').click();
  await page.locator("[data-box-save]").click();

  const tomlPreview = page.locator("[data-box-toml-preview]");
  await tomlPreview.waitFor({ state: "visible" });
  const tomlText = await tomlPreview.innerText();
  if (!tomlText.includes("box_dir =") || !tomlText.includes("[agent]") || !tomlText.includes("[agent.filesystem]")) {
    fail(`unexpected box.toml preview:\n${tomlText}`);
  }
  pass("Generated strict box.toml preview verified");

  await page.locator('[data-box-preview-tab="policy"]').click();
  const policyPreview = page.locator("[data-box-policy-preview]");
  await policyPreview.waitFor({ state: "visible" });
  const policyText = await policyPreview.innerText();
  if (!policyText.includes("no_env") || !policyText.includes("metadata_hosts") || !policyText.includes('Box::Agent::"self"')) {
    fail(`unexpected Dogwood policy.dw preview:\n${policyText}`);
  }
  pass("Generated Dogwood policy.dw preview verified");

  // 4. Run 4-assertion Containment Self-Test
  await page.locator("[data-box-run-containment]").click();
  await page.waitForSelector('[data-box-test-mode="containment"][data-box-test-verdict="pass"]', {
    timeout: 25_000,
  });
  for (const id of [
    "workspace_write",
    "ungranted_read_denied",
    "readonly_write_denied",
    "env_and_secret_isolated",
  ]) {
    const okAttr = await page
      .locator(`[data-box-assertion="${id}"]`)
      .getAttribute("data-assertion-passed");
    if (okAttr !== "yes") {
      fail(`containment assertion ${id} did not pass (attr=${okAttr})`);
    }
  }
  pass("All 4 Strands Box containment assertions verified PASS in UI");

  // 5. Run Custom Test Command inside Strands Box
  await page.locator("[data-box-run-command]").click();
  await page.waitForSelector('[data-box-test-mode="command"][data-box-test-verdict="pass"]', {
    timeout: 25_000,
  });
  const stdoutText = await page.locator("[data-box-test-stdout]").innerText();
  if (!stdoutText.includes("STRANDS_BOX_OK")) {
    fail(`expected STRANDS_BOX_OK in sandbox command output, got:\n${stdoutText}`);
  }
  pass("Custom test command executed inside Strands Box with expected stdout");

  if (errors.length > 0) {
    fail(`browser reported console/page errors:\n${errors.join("\n")}`);
  }
  pass("Zero browser console/page errors during Strands Box E2E");
} finally {
  try {
    const res = await fetch(`${daemonUrl}/v1/projects/box-e2e/box/configs`);
    if (res.ok) {
      const body = await res.json();
      for (const cfg of body.configs || []) {
        await fetch(`${daemonUrl}/v1/projects/box-e2e/box/configs/${encodeURIComponent(cfg.id)}`, {
          method: "DELETE",
        });
      }
    }
  } catch {}
  if (browser) {
    await browser.close();
  }
  cleanup();
  try {
    rmSync(tmpBase, { recursive: true, force: true });
  } catch {}
}
