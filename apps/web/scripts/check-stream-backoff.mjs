import { spawn } from "node:child_process";
import crypto from "node:crypto";
import http from "node:http";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";
import {
  connectEventStream,
  reconnectDelayMs,
  STREAM_BACKOFF_INITIAL_MS,
  STREAM_BACKOFF_MAX_MS,
} from "../src/board/streamBackoff.ts";

// Acceptance criteria named in the assertions below:
// - Reconnect delay doubles from 250ms until the 8000ms cap
// - Given the board event stream closes unexpectedly, when the client is still mounted, then it reconnects
// - An error followed by close schedules one reconnect
// - A successful open resets the reconnect backoff to the first delay
// - Stopping the board stream does not schedule another reconnect
// - The board shows reconnecting and the next backoff while the retry is pending
// - The board refetches its projection when the stream opens again
// - A frame on the reconnected stream updates the board
// - The live event stream is not labeled MOCK
// - The distributed surface has no upstream editor branding

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const BRAND_NEEDLES = [
  ["T", "3", " Code"].join(""),
  ["T", "3", "'s"].join(""),
  ["t", "3", "code"].join(""),
  ["pingdotgg/", "t", "3", "code"].join(""),
];

function fail(message) {
  throw new Error(message);
}

function assert(condition, message) {
  if (!condition) fail(message);
}

class FakeSocket {
  constructor() {
    this.closed = false;
    this.onopen = null;
    this.onclose = null;
    this.onerror = null;
    this.onmessage = null;
  }

  open() {
    this.onopen?.();
  }

  close() {
    if (this.closed) return;
    this.closed = true;
    this.onclose?.();
  }

  fail() {
    this.onerror?.();
  }

  emit(data) {
    this.onmessage?.({ data });
  }
}

function harness(connect) {
  const timers = [];
  const sockets = [];
  const phases = [];
  const messages = [];
  let opened = 0;
  const clock = {
    set(delay, fn) {
      const timer = { delay, fn, cleared: false, ran: false };
      timers.push(timer);
      return timer;
    },
    clear(timer) {
      timer.cleared = true;
    },
  };
  const stop = connectEventStream({
    url: "ws://127.0.0.1/v1/events/stream",
    connect:
      connect ??
      (() => {
        const socket = new FakeSocket();
        sockets.push(socket);
        return socket;
      }),
    clock,
    onPhase(phase, detail) {
      phases.push({ phase, attempt: detail.attempt, backoffMs: detail.backoffMs });
    },
    onOpen() {
      opened += 1;
    },
    onMessage(data) {
      messages.push(data);
    },
  });
  return {
    timers,
    sockets,
    phases,
    messages,
    stop,
    opened: () => opened,
  };
}

function pending(timers) {
  return timers.filter((timer) => !timer.cleared && !timer.ran);
}

function fire(timers) {
  const timer = pending(timers)[0];
  if (!timer) fail("no pending reconnect timer");
  timer.ran = true;
  timer.fn();
  return timer;
}

function checkDelaySchedule() {
  assert(STREAM_BACKOFF_INITIAL_MS === 250, "Reconnect delay doubles from 250ms until the 8000ms cap");
  assert(STREAM_BACKOFF_MAX_MS === 8_000, "Reconnect delay doubles from 250ms until the 8000ms cap");
  const expected = [250, 500, 1000, 2000, 4000, 8000, 8000];
  const actual = expected.map((_, index) => reconnectDelayMs(index + 1));
  assert(
    actual.every((delay, index) => delay === expected[index]),
    `Reconnect delay doubles from 250ms until the 8000ms cap (${actual.join(",")})`,
  );
  let threw = false;
  try {
    reconnectDelayMs(0);
  } catch {
    threw = true;
  }
  assert(threw, "reconnect failures start at 1");
  console.log("Reconnect delay doubles from 250ms until the 8000ms cap");
}

function checkSession() {
  const dropped = harness();
  assert(dropped.phases[0]?.phase === "connecting", "the board starts connecting");
  dropped.sockets[0].close();
  const seen = [];
  for (let step = 0; step < 7; step += 1) {
    const timer = pending(dropped.timers)[0];
    assert(timer, "Given the board event stream closes unexpectedly, when the client is still mounted, then it reconnects");
    seen.push(timer.delay);
    if (step === 6) break;
    fire(dropped.timers);
    dropped.sockets.at(-1).close();
  }
  assert(
    seen.join(",") === "250,500,1000,2000,4000,8000,8000",
    `Given the board event stream closes unexpectedly, when the client is still mounted, then it reconnects (${seen.join(",")})`,
  );
  console.log("Given the board event stream closes unexpectedly, when the client is still mounted, then it reconnects");

  const errored = harness();
  errored.sockets[0].open();
  errored.sockets[0].fail();
  const once = pending(errored.timers);
  assert(once.length === 1 && once[0].delay === 250, "An error followed by close schedules one reconnect");
  assert(errored.sockets.length === 1, "An error followed by close schedules one reconnect");
  console.log("An error followed by close schedules one reconnect");

  const reset = harness();
  reset.sockets[0].open();
  reset.sockets[0].close();
  fire(reset.timers);
  reset.sockets[1].open();
  assert(reset.opened() === 2, "The board refetches its projection when the stream opens again");
  reset.sockets[1].emit('{"card_id":"c1"}');
  assert(reset.messages[0] === '{"card_id":"c1"}', "A frame on the reconnected stream updates the board");
  reset.sockets[1].close();
  const again = pending(reset.timers).at(-1);
  assert(again?.delay === 250, "A successful open resets the reconnect backoff to the first delay");
  console.log("A successful open resets the reconnect backoff to the first delay");

  const stopped = harness();
  stopped.sockets[0].open();
  stopped.sockets[0].close();
  assert(pending(stopped.timers).length === 1, "a drop arms one timer");
  stopped.stop();
  assert(pending(stopped.timers).length === 0, "Stopping the board stream does not schedule another reconnect");
  assert(stopped.sockets.length === 1, "Stopping the board stream does not schedule another reconnect");
  console.log("Stopping the board stream does not schedule another reconnect");

  let dials = 0;
  const thrownSockets = [];
  const thrown = harness(() => {
    dials += 1;
    if (dials === 1) throw new Error("down");
    const socket = new FakeSocket();
    thrownSockets.push(socket);
    return socket;
  });
  assert(pending(thrown.timers)[0]?.delay === 250, "A dial that throws schedules one reconnect");
  fire(thrown.timers);
  assert(dials === 2 && thrownSockets.length === 1, "A dial that throws schedules one reconnect");
  thrown.stop();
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

function waitForOk(url) {
  const started = Date.now();
  return new Promise((resolve, reject) => {
    const tick = () => {
      fetch(url)
        .then((response) => {
          if (response.ok) resolve();
          else if (Date.now() - started > 20_000) reject(new Error(`timed out waiting for ${url}`));
          else setTimeout(tick, 100);
        })
        .catch(() => {
          if (Date.now() - started > 20_000) reject(new Error(`timed out waiting for ${url}`));
          else setTimeout(tick, 100);
        });
    };
    tick();
  });
}

function startDropServer() {
  const sockets = new Set();
  let rejectNext = 0;
  const server = http.createServer();
  server.on("upgrade", (request, socket) => {
    socket.on("error", () => {});
    if (rejectNext > 0) {
      rejectNext -= 1;
      socket.destroy();
      return;
    }
    const key = request.headers["sec-websocket-key"];
    if (typeof key !== "string" || key.length === 0) {
      socket.destroy();
      return;
    }
    const accept = crypto.createHash("sha1").update(key + GUID).digest("base64");
    socket.write(
      `HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`,
    );
    sockets.add(socket);
    socket.on("close", () => sockets.delete(socket));
  });
  return {
    server,
    setRejectNext(count) {
      rejectNext = count;
    },
    closeLatest() {
      const socket = [...sockets].at(-1);
      if (!socket) return false;
      sockets.delete(socket);
      socket.write(Buffer.from([0x88, 0x00]));
      socket.end();
      return true;
    },
    sendLatest(text) {
      const payload = Buffer.from(text);
      if (payload.length > 125) fail("test frame is too long");
      const socket = [...sockets].at(-1);
      if (!socket) return false;
      socket.write(Buffer.concat([Buffer.from([0x81, payload.length]), payload]));
      return true;
    },
  };
}

async function checkBrowser() {
  const drop = startDropServer();
  await new Promise((resolve) => {
    drop.server.listen(0, "127.0.0.1", resolve);
  });
  const address = drop.server.address();
  const wsPort = typeof address === "object" && address ? address.port : 0;
  const webPort = await freePort();
  const web = spawn(
    "pnpm",
    ["exec", "vite", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort", "--bypass-lock"],
    { cwd: webRoot, stdio: ["ignore", "pipe", "pipe"] },
  );
  let webLog = "";
  web.stdout?.on("data", (chunk) => {
    webLog += chunk;
  });
  web.stderr?.on("data", (chunk) => {
    webLog += chunk;
  });
  let browser;
  try {
    await waitForOk(`http://127.0.0.1:${webPort}/board`);
    browser = await chromium.launch();
    const page = await browser.newPage();
    let boardHits = 0;
    await page.route(/\/v1\/projects\/jarvis\/board/, async (route) => {
      boardHits += 1;
      await route.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({ project_id: "jarvis", lanes: [], rejected: [] }),
      });
    });
    await page.route(/\/v1\/agents/, async (route) => {
      await route.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({ agents: [] }),
      });
    });
    const stream = `ws://127.0.0.1:${wsPort}`;
    await page.goto(`http://127.0.0.1:${webPort}/board?project=jarvis&stream=${encodeURIComponent(stream)}`);
    await page.waitForSelector('[data-stream="open"]');
    await page.waitForTimeout(400);
    await page.waitForSelector('[data-stream="open"]');
    const label = (await page.locator("[data-stream]").innerText()) ?? "";
    assert(!label.includes("MOCK"), "The live event stream is not labeled MOCK");
    console.log("The live event stream is not labeled MOCK");
    const body = (await page.locator("body").innerText()) ?? "";
    assert(!BRAND_NEEDLES.some((needle) => body.includes(needle)), "upstream editor branding on the board");
    console.log("The distributed surface has no upstream editor branding");

    drop.setRejectNext(1);
    assert(drop.closeLatest(), "the board socket is open");
    await page.waitForSelector('[data-stream="reconnecting"][data-stream-backoff-ms="250"]');
    const retry = (await page.locator("[data-stream]").innerText()) ?? "";
    assert(
      retry.includes("reconnecting") && retry.includes("retry 250ms"),
      `The board shows reconnecting and the next backoff while the retry is pending (${retry})`,
    );
    console.log("The board shows reconnecting and the next backoff while the retry is pending");
    const hitsWhileDown = boardHits;
    await page.waitForSelector('[data-stream="reconnecting"][data-stream-backoff-ms="500"]');
    await page.waitForSelector('[data-stream="open"]', { timeout: 5_000 });
    assert(boardHits > hitsWhileDown, "The board refetches its projection when the stream opens again");
    console.log("The board refetches its projection when the stream opens again");

    assert(drop.closeLatest(), "the reconnected socket is open");
    await page.waitForSelector('[data-stream="reconnecting"][data-stream-backoff-ms="250"]');
    console.log("A successful open resets the reconnect backoff to the first delay");
    await page.waitForSelector('[data-stream="open"]', { timeout: 5_000 });
    const before = Number(await page.locator("[data-stream]").getAttribute("data-stream-count"));
    assert(
      drop.sendLatest(JSON.stringify({ card_id: "auth-fix", kind: { type: "note", reason: "still here" } })),
      "the reconnected socket can take a frame",
    );
    await page.waitForFunction(
      (start) => Number(document.querySelector("[data-stream]")?.getAttribute("data-stream-count")) > start,
      before,
    );
    console.log("A frame on the reconnected stream updates the board");
  } catch (error) {
    const detail = error instanceof Error ? error.message : String(error);
    fail(`${detail}\n${webLog}`);
  } finally {
    await browser?.close();
    web.kill();
    drop.server.close();
  }
}

checkDelaySchedule();
checkSession();
await checkBrowser();
console.log("board websocket reconnect/backoff passed");
