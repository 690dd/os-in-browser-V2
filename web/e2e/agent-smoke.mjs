// End-to-end smoke test for the real agent, driven by headless Chrome.
//
// Requires only Node.js 22+ (global WebSocket + fetch), Chrome/Chromium and a
// running agent. No npm dependencies, so CI never installs a browser library.
//
//   node web/e2e/agent-smoke.mjs --url http://127.0.0.1:8080
//
// Exits non-zero unless the client reaches "Live", decodes advancing video,
// reports the decoded resolution back to the agent and produces stats.

import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { request } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";

const args = new Map();
for (let i = 2; i < process.argv.length; i += 2) {
  args.set(process.argv[i].replace(/^--/, ""), process.argv[i + 1]);
}

const BASE = args.get("url") ?? "http://127.0.0.1:8080";
// The Linux job boots Xvfb with a known root colour; other desktops have their
// own wallpaper, so they check that the frame carries real content instead.
const EXPECT_CENTRE = args.get("expect-centre") ?? null;
// When set, the test types Ctrl+A followed by "xyz" and expects those bytes in
// the file. The Linux job points this at a `cat` running in a full-screen
// xterm, which proves modifier state survives the browser -> WebRTC -> agent
// path instead of merely proving that a key arrived.
const KEYS_FILE = args.get("keys-file") ?? null;
// When set, read the host cursor after the click and require it to be where
// the click was mapped. This catches input backends that post a button at the
// pointer's *previous* position instead of the coordinates the agent passed.
const POINTER_CHECK = args.get("pointer-check") === "true";
const OUT = args.get("out") ?? "e2e-artifacts";
// Window size in CSS pixels. The agent matches the host display to the first
// viewer, so on platforms with several modes this decides the capture size.
const [VIEWPORT_WIDTH, VIEWPORT_HEIGHT] = (args.get("viewport") ?? "1600x1000")
  .split("x")
  .map(Number);
const CDP_PORT = Number(process.env.CDP_PORT ?? 9222);
const CHROME =
  process.env.CHROME_PATH ??
  ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser"].find(
    (name) => spawnSync(name, ["--version"], { stdio: "ignore" }).status === 0,
  );

if (!CHROME) {
  console.error("no Chrome/Chromium found (set CHROME_PATH)");
  process.exit(2);
}

// A set-but-stale CHROME_PATH (runner image moved the browser) used to surface
// only as a 20s "connect ECONNREFUSED" timeout with empty browser stderr.
// Verify the binary actually runs before spawning the long-lived instance.
{
  const probe = spawnSync(CHROME, ["--version"], { encoding: "utf8" });
  if (probe.error || probe.status !== 0) {
    console.error(
      `browser binary does not run: ${CHROME} ` +
        `(status=${probe.status}, error=${probe.error?.message ?? "none"})`,
    );
    process.exit(2);
  }
  console.log(`browser binary: ${CHROME} (${(probe.stdout || "").trim().split("\n")[0]})`);
}

mkdirSync(OUT, { recursive: true });

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/// Read the host cursor in the same top-left screen coordinates the agent uses.
function readCursor() {
  if (process.platform === "darwin") {
    const script = [
      "import ctypes, ctypes.util",
      'cg = ctypes.cdll.LoadLibrary(ctypes.util.find_library("CoreGraphics"))',
      "class P(ctypes.Structure):",
      '    _fields_ = [("x", ctypes.c_double), ("y", ctypes.c_double)]',
      "cg.CGEventCreate.restype = ctypes.c_void_p",
      "cg.CGEventCreate.argtypes = [ctypes.c_void_p]",
      "cg.CGEventGetLocation.restype = P",
      "cg.CGEventGetLocation.argtypes = [ctypes.c_void_p]",
      "p = cg.CGEventGetLocation(cg.CGEventCreate(None))",
      "print(round(p.x), round(p.y))",
    ].join("\n");
    const result = spawnSync("python3", ["-c", script], { encoding: "utf8" });
    if (result.status !== 0) {
      throw new Error(`could not read the cursor: ${result.stderr || result.error}`);
    }
    const [x, y] = result.stdout.trim().split(/\s+/).map(Number);
    return { x, y };
  }

  if (process.platform === "linux") {
    const result = spawnSync("xdotool", ["getmouselocation", "--shell"], {
      encoding: "utf8",
    });
    if (result.status !== 0) {
      throw new Error(`could not read the cursor: ${result.stderr || result.error}`);
    }
    const values = new Map(
      result.stdout
        .trim()
        .split(/\n/)
        .map((line) => line.split("=")),
    );
    return { x: Number(values.get("X")), y: Number(values.get("Y")) };
  }

  const result = spawnSync("powershell", [
    "-NoProfile",
    "-Command",
    "Add-Type -AssemblyName System.Windows.Forms; $p=[System.Windows.Forms.Cursor]::Position; Write-Output \"$($p.X) $($p.Y)\"",
  ], { encoding: "utf8" });
  if (result.status !== 0) {
    throw new Error(`could not read the cursor: ${result.stderr || result.error}`);
  }
  const [x, y] = result.stdout.trim().split(/\s+/).map(Number);
  return { x, y };
}

async function waitFor(fn, timeoutMs, label, intervalMs = 250) {
  const deadline = Date.now() + timeoutMs;
  let last;
  while (Date.now() < deadline) {
    try {
      last = await fn();
      if (last) return last;
    } catch (error) {
      last = error;
      // A dead browser will never come up; surface its failure immediately
      // instead of burning the whole timeout on connection-refused retries.
      if (chromeFailure) throw last;
    }
    await sleep(intervalMs);
  }
  throw new Error(`${label} timed out (last: ${last?.message ?? last})`);
}

const profile = mkdtempSync(join(tmpdir(), "osib-chrome-"));
const chrome = spawn(
  CHROME,
  [
    "--headless=new",
    "--no-sandbox",
    "--disable-dev-shm-usage",
    "--disable-gpu",
    "--hide-scrollbars",
    "--autoplay-policy=no-user-gesture-required",
    // Chrome 158 obfuscates host candidates with an mDNS name. The runner has
    // no mDNS resolver, so libnice fails to resolve it and ICE never connects.
    "--disable-features=WebRtcHideLocalIpsWithMdns",
    "--remote-debugging-port=" + CDP_PORT,
    `--user-data-dir=${profile}`,
    "about:blank",
  ],
  { stdio: ["ignore", "ignore", "pipe"] },
);
let chromeStderr = "";
chrome.stderr.on("data", (chunk) => {
  chromeStderr += chunk.toString();
});

// Fail fast with the real reason when the browser dies before opening its
// DevTools port, instead of reporting a bare connection-refused timeout.
let chromeFailure = null;
let chromeKilled = false;
chrome.on("error", (error) => {
  chromeFailure = `could not launch ${CHROME}: ${error.message}`;
});
chrome.on("exit", (code, signal) => {
  if (!chromeKilled) {
    chromeFailure = `browser exited before DevTools came up (code=${code}, signal=${signal})`;
  }
});

class Cdp {
  constructor(url) {
    this.url = url;
    this.nextId = 1;
    this.pending = new Map();
    this.events = [];
  }

  async connect() {
    this.ws = new WebSocket(this.url);
    await new Promise((resolve, reject) => {
      this.ws.addEventListener("open", resolve, { once: true });
      this.ws.addEventListener("error", reject, { once: true });
    });
    this.ws.addEventListener("message", (event) => {
      const msg = JSON.parse(event.data);
      if (msg.id) {
        const entry = this.pending.get(msg.id);
        if (entry) {
          this.pending.delete(msg.id);
          if (msg.error) entry.reject(new Error(`${entry.method}: ${JSON.stringify(msg.error)}`));
          else entry.resolve(msg.result ?? {});
        }
      } else {
        this.events.push(msg);
      }
    });
  }

  send(method, params = {}) {
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject, method });
      this.ws.send(JSON.stringify({ id, method, params }));
      setTimeout(() => {
        if (this.pending.delete(id)) reject(new Error(`${method} timed out`));
      }, 20_000);
    });
  }

  async evaluate(expression) {
    const result = await this.send("Runtime.evaluate", {
      expression,
      returnByValue: true,
      awaitPromise: true,
    });
    if (result.exceptionDetails) {
      throw new Error(
        `evaluation failed: ${result.exceptionDetails.exception?.description ?? result.exceptionDetails.text}`,
      );
    }
    return result.result?.value;
  }

  async screenshot(name) {
    const shot = await this.send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(OUT, name), Buffer.from(shot.data, "base64"));
  }

  failures() {
    return this.events
      .map((event) => {
        if (event.method === "Runtime.exceptionThrown") {
          const details = event.params.exceptionDetails;
          return `exception: ${details.exception?.description ?? details.text}`;
        }
        if (event.method === "Log.entryAdded" && event.params.entry.level === "error") {
          const text = event.params.entry.text;
          // Subresource noise (favicon probes) is not a client failure.
          return /Failed to load resource/.test(text) ? null : `log: ${text}`;
        }
        return null;
      })
      .filter(Boolean);
  }
}

// Chrome's DevTools HTTP endpoint closes idle keep-alive sockets, which makes
// undici's `fetch` fail with "fetch failed" between two quick requests. Use a
// one-shot connection per call so the e2e driver never races the browser.
function cdpRequest(path, method = "GET") {
  return new Promise((resolve, reject) => {
    const req = request(
      {
        host: "127.0.0.1",
        port: CDP_PORT,
        path,
        method,
        agent: false,
        headers: { "content-length": 0 },
      },
      (res) => {
        let body = "";
        res.setEncoding("utf8");
        res.on("data", (chunk) => {
          body += chunk;
        });
        res.on("end", () => {
          if (res.statusCode !== 200) {
            reject(new Error(`CDP ${path}: ${res.statusCode} ${body.slice(0, 200)}`));
            return;
          }
          resolve(body);
        });
      },
    );
    req.on("error", reject);
    req.end();
  });
}

async function cdpJson(path, method = "GET") {
  const body = await cdpRequest(path, method);
  try {
    return JSON.parse(body);
  } catch {
    throw new Error(`CDP ${path}: expected JSON, got ${body.slice(0, 200)}`);
  }
}

const report = (name, value) => console.log(`${name}: ${JSON.stringify(value)}`);

async function main() {
  const version = await waitFor(
    () => {
      if (chromeFailure) {
        throw new Error(
          `${chromeFailure}; browser stderr: ${chromeStderr.slice(-1000) || "(empty)"}`,
        );
      }
      return cdpJson("/json/version");
    },
    20_000,
    "Chrome DevTools endpoint",
  );
  report("browser", version.Browser);

  // Start on about:blank so the viewport override is in place before the
  // client loads. Otherwise the first window report can describe the default
  // headless window (780x499) instead of the requested size, which burns the
  // one-shot display claim with a size the caller never intended.
  const target = await waitFor(
    () => cdpJson("/json/new?about:blank", "PUT"),
    20_000,
    "new tab",
  );
  for (const other of await waitFor(() => cdpJson("/json/list"), 10_000, "tab list")) {
    if (other.type === "page" && other.id !== target.id && other.url === "about:blank") {
      // This endpoint answers with plain text, not JSON.
      await cdpRequest(`/json/close/${other.id}`).catch(() => {});
    }
  }
  const page = new Cdp(target.webSocketDebuggerUrl);
  await page.connect();
  for (const domain of ["Runtime", "Log", "Page", "Network"]) {
    await page.send(`${domain}.enable`);
  }
  await page.send("Page.bringToFront");
  await page.send("Emulation.setFocusEmulationEnabled", { enabled: true });
  await page.send("Emulation.setDeviceMetricsOverride", {
    width: VIEWPORT_WIDTH,
    height: VIEWPORT_HEIGHT,
    deviceScaleFactor: 1,
    mobile: false,
  });
  await page.send("Page.navigate", { url: `${BASE}/` });

  const info = await (await fetch(`${BASE}/api/info`)).json();
  report("agent", {
    gstreamer: info.gstreamer,
    os: info.os,
    input_enabled: info.input_enabled,
    video: info.video,
  });
  if (!/1\.28\./.test(info.gstreamer)) {
    throw new Error(`expected GStreamer 1.28.x, got ${info.gstreamer}`);
  }

  // Wait for the client to negotiate a real WebRTC stream from webrtcsink.
  const live = await waitFor(
    async () => {
      const state = await page.evaluate(`(() => {
        const v = document.querySelector("video.screen");
        return {
          status: document.querySelector(".status-label")?.textContent ?? null,
          width: v?.videoWidth ?? 0,
          height: v?.videoHeight ?? 0,
          readyState: v?.readyState ?? -1,
          currentTime: v?.currentTime ?? 0,
          error: document.querySelector(".error-banner")?.textContent ?? null,
        };
      })()`);
      if (state.error) throw new Error(`client error: ${state.error}`);
      return state.status === "Live" && state.width > 0 && state.readyState >= 2
        ? state
        : null;
    },
    40_000,
    "client stream",
  );
  report("stream", live);

  // A first-viewer display switch reconfigures the capture source mid-stream.
  // Wait for the agent to record its decision before sampling the frame, so an
  // in-progress switch is not mistaken for a capture/decode mismatch.
  await waitFor(
    async () => {
      try {
        const display = await (await fetch(`${BASE}/api/display`)).json();
        return display.last_change ? display : null;
      } catch {
        return { last_change: null };
      }
    },
    10_000,
    "display decision",
  ).catch(() => {});
  await sleep(1500);
  const decoded = await page.evaluate(`(() => {
    const v = document.querySelector("video.screen");
    const rect = v.getBoundingClientRect();
    return {
      currentTime: v.currentTime,
      width: v.videoWidth,
      height: v.videoHeight,
      paused: v.paused,
      objectFit: getComputedStyle(v).objectFit,
      rect: { x: rect.x, y: rect.y, width: rect.width, height: rect.height },
      viewport: { width: innerWidth, height: innerHeight },
      scroll: {
        width: document.documentElement.scrollWidth,
        height: document.documentElement.scrollHeight,
      },
      background: getComputedStyle(document.body).backgroundColor,
    };
  })()`);
  report("decoded", decoded);

  if (!(decoded.currentTime > live.currentTime)) {
    throw new Error("video currentTime did not advance; frames are not decoded");
  }
  if (decoded.objectFit !== "contain") {
    throw new Error(`expected object-fit: contain, got ${decoded.objectFit}`);
  }
  if (decoded.scroll.width !== decoded.viewport.width || decoded.scroll.height !== decoded.viewport.height) {
    throw new Error("page overflows the viewport");
  }
  if (decoded.width <= 0 || decoded.height <= 0) {
    throw new Error("decoded video has no dimensions");
  }
  // A viewer-driven display-mode switch restarts the capture source on macOS,
  // so the new resolution arrives through WebRTC renegotiation a moment after
  // the decision is recorded. Wait for the decoded size to follow the capture
  // instead of sampling once and racing the switch.
  const settled = await waitFor(
    async () => {
      const info = await (await fetch(`${BASE}/api/info`)).json();
      if (!(info.video.capture_width > 0)) {
        return null;
      }
      const size = await page.evaluate(`(() => {
        const v = document.querySelector("video.screen");
        return { width: v.videoWidth, height: v.videoHeight };
      })()`);
      const ratio = info.video.capture_width / info.video.capture_height;
      if (size.width > 0 && Math.abs(size.width / size.height - ratio) <= 0.01) {
        return size;
      }
      return null;
    },
    20_000,
    "decoded resolution to follow the capture",
  ).catch(() => null);
  if (settled) {
    decoded.width = settled.width;
    decoded.height = settled.height;
  }

  // Re-read the geometry: a viewer-driven display-mode switch or congestion
  // downscale can change the capture size after the first /api/info call.
  const geometry = await (await fetch(`${BASE}/api/info`)).json();
  const captureRatio = geometry.video.capture_width / geometry.video.capture_height;
  const decodedRatio = decoded.width / decoded.height;
  if (geometry.video.capture_width > 0 && Math.abs(captureRatio - decodedRatio) > 0.01) {
    throw new Error(
      `decoded aspect ${decodedRatio.toFixed(3)} does not match capture ${captureRatio.toFixed(3)}`,
    );
  }

  // The client must report the decoded resolution back so pointer mapping is exact.
  await waitFor(
    async () => {
      const current = await (await fetch(`${BASE}/api/info`)).json();
      return current.video.reported_width === decoded.width &&
        current.video.reported_height === decoded.height
        ? current
        : null;
    },
    10_000,
    "viewport report",
  );

  // Report the display decision taken for this first viewer. Platforms with a
  // single display mode log "no ... mode fits" instead of switching.
  await sleep(1500);
  try {
    const display = await (await fetch(`${BASE}/api/display`)).json();
    report("display", {
      supported: display.supported,
      current: display.current,
      desired: display.desired,
      last_change: display.last_change,
    });
  } catch {
    // /api/display is optional; older agents do not expose it.
  }

  // Open the stats panel and confirm live WebRTC statistics are populated.
  await page.evaluate(`document.querySelector('[title="Connection statistics"]').click()`);
  await sleep(2500);
  const stats = await page.evaluate(`document.querySelector(".stats")?.innerText ?? null`);
  report("stats", stats);
  if (!stats || !/\d+\s*[×x]\s*\d+/.test(stats) || !/kbit\/s/.test(stats)) {
    throw new Error("stats panel did not fill in from getStats()");
  }

  // Click the middle of the video: the workflow checks where Xvfb's pointer ends up.
  const click = {
    x: Math.round(decoded.rect.width / 2),
    y: Math.round(decoded.rect.height / 2),
  };
  await page.evaluate(`document.querySelector("video.screen").focus()`);
  await page.send("Input.dispatchMouseEvent", {
    type: "mouseMoved",
    x: click.x,
    y: click.y,
    button: "none",
  });
  await sleep(150);
  await page.send("Input.dispatchMouseEvent", {
    type: "mousePressed",
    x: click.x,
    y: click.y,
    button: "left",
    clickCount: 1,
  });
  await page.send("Input.dispatchMouseEvent", {
    type: "mouseReleased",
    x: click.x,
    y: click.y,
    button: "left",
    clickCount: 1,
  });
  await sleep(500);
  const pointer = {
    expectedX: Math.round(click.x * (decoded.width / decoded.rect.width)),
    expectedY: Math.round(click.y * (decoded.height / decoded.rect.height)),
  };

  if (POINTER_CHECK) {
    const actual = readCursor();
    // Re-read the geometry: the first /api/info call may predate the client's
    // viewport report, and the display switch may have changed the screen size.
    const current = await (await fetch(`${BASE}/api/info`)).json();
    if (current.video.reported_width <= 0 || current.video.reported_height <= 0) {
      throw new Error("agent has no reported decoded size for the pointer check");
    }
    const expectedScreenX = Math.round(
      (pointer.expectedX * current.video.screen_width) / current.video.reported_width,
    );
    const expectedScreenY = Math.round(
      (pointer.expectedY * current.video.screen_height) / current.video.reported_height,
    );
    report("pointer", {
      ...pointer,
      expectedScreenX,
      expectedScreenY,
      actualX: actual.x,
      actualY: actual.y,
    });

    // The move and the button use the same mapped point, so a press must not
    // relocate the pointer. More than a few pixels means the backend posted
    // the button somewhere else (the enigo 0.6 macOS display-height bug).
    if (
      Math.abs(actual.x - expectedScreenX) > 4 ||
      Math.abs(actual.y - expectedScreenY) > 4
    ) {
      throw new Error(
        `click landed at ${actual.x},${actual.y}; expected ${expectedScreenX},${expectedScreenY}`,
      );
    }
  } else {
    report("pointer", pointer);
  }

  if (KEYS_FILE) {
    // The click above focuses the recording window. Ctrl+A must reach the host
    // as byte 0x01, and the following plain keys must arrive unmodified.
    const key = (type, params) => page.send("Input.dispatchKeyEvent", { type, ...params });
    await page.evaluate(`document.querySelector("video.screen").focus()`);

    await key("keyDown", {
      key: "Control",
      code: "ControlLeft",
      windowsVirtualKeyCode: 17,
      nativeVirtualKeyCode: 17,
      modifiers: 2,
    });
    await key("keyDown", {
      key: "a",
      code: "KeyA",
      windowsVirtualKeyCode: 65,
      nativeVirtualKeyCode: 65,
      modifiers: 2,
    });
    await key("keyUp", {
      key: "a",
      code: "KeyA",
      windowsVirtualKeyCode: 65,
      nativeVirtualKeyCode: 65,
      modifiers: 2,
    });
    await key("keyUp", {
      key: "Control",
      code: "ControlLeft",
      windowsVirtualKeyCode: 17,
      nativeVirtualKeyCode: 17,
      modifiers: 0,
    });

    for (const [letter, code, vk] of [
      ["x", "KeyX", 88],
      ["y", "KeyY", 89],
      ["z", "KeyZ", 90],
    ]) {
      await key("keyDown", {
        key: letter,
        code,
        windowsVirtualKeyCode: vk,
        nativeVirtualKeyCode: vk,
      });
      await key("keyUp", {
        key: letter,
        code,
        windowsVirtualKeyCode: vk,
        nativeVirtualKeyCode: vk,
      });
    }

    const typed = await waitFor(
      () => {
        const content = readFileSync(KEYS_FILE, "latin1");
        return content.includes("\x01xyz") ? content : null;
      },
      8_000,
      "keyboard modifier round trip",
      100,
    );
    report("keyboard", typed.replace(/\x01/g, "^A"));
    if (typed !== "\x01xyz") {
      throw new Error(
        `unexpected keyboard bytes: ${JSON.stringify(typed)}; expected Ctrl+A then xyz`,
      );
    }
  }

  await page.screenshot("agent-live.png");
  await page.screenshot("agent-stats.png");

  // Prove the decoded pixels carry the captured screen, not a black surface.
  // Sampling both the composited <video> and, via WebCodecs, the decoder's own
  // output separates a rendering problem from a capture/encode problem.
  const surface = await page.evaluate(`(async () => {
    const v = document.querySelector("video.screen");
    const out = {
      readyState: v.readyState,
      currentTime: v.currentTime,
      videoWidth: v.videoWidth,
      videoHeight: v.videoHeight,
    };
    const quality = v.getVideoPlaybackQuality?.();
    if (quality) {
      out.playbackQuality = {
        total: quality.totalVideoFrames,
        dropped: quality.droppedVideoFrames,
      };
    }
    const canvas = document.createElement("canvas");
    canvas.width = v.videoWidth;
    canvas.height = v.videoHeight;
    const ctx = canvas.getContext("2d");
    ctx.drawImage(v, 0, 0);
    const sample = (x, y) => {
      const d = ctx.getImageData(x, y, 1, 1).data;
      return [d[0], d[1], d[2]];
    };
    out.centre = sample(Math.floor(canvas.width / 2), Math.floor(canvas.height / 2));
    const grid = new Map();
    for (let gy = 0; gy < 9; gy++) {
      for (let gx = 0; gx < 9; gx++) {
        const key = sample(
          Math.floor((canvas.width * (gx + 0.5)) / 9),
          Math.floor((canvas.height * (gy + 0.5)) / 9),
        ).join(",");
        grid.set(key, (grid.get(key) ?? 0) + 1);
      }
    }
    out.grid = [...grid.entries()].sort((a, b) => b[1] - a[1]).slice(0, 6);
    try {
      const track = v.srcObject.getVideoTracks()[0];
      const processor = new MediaStreamTrackProcessor({ track });
      const reader = processor.readable.getReader();
      const { value: frame } = await Promise.race([
        reader.read(),
        new Promise((_, reject) =>
          setTimeout(() => reject(new Error("no decoded frame within 3s")), 3000),
        ),
      ]);
      const fc = document.createElement("canvas");
      fc.width = frame.displayWidth;
      fc.height = frame.displayHeight;
      const fctx = fc.getContext("2d");
      fctx.drawImage(frame, 0, 0);
      const d = fctx.getImageData(Math.floor(fc.width / 2), Math.floor(fc.height / 2), 1, 1).data;
      out.decoderFrame = {
        width: frame.displayWidth,
        height: frame.displayHeight,
        timestamp: frame.timestamp,
        centre: [d[0], d[1], d[2]],
      };
      frame.close();
      reader.releaseLock();
    } catch (err) {
      out.decoderFrameError = String(err);
    }
    return out;
  })()`);
  report("surface", surface);
  const pixel = surface.centre;
  report("centre_pixel", pixel);
  const [red, green, blue] = pixel;
  if (EXPECT_CENTRE) {
    const [wantRed, wantGreen, wantBlue] = EXPECT_CENTRE.split(",").map(Number);
    const close = (a, b) => Math.abs(a - b) <= 24;
    if (!close(red, wantRed) || !close(green, wantGreen) || !close(blue, wantBlue)) {
      throw new Error(
        `centre pixel rgb(${pixel}) is not the expected rgb(${wantRed},${wantGreen},${wantBlue})`,
      );
    }
  } else if (surface.grid.length < 2) {
    // A uniform frame means capture produced a blank surface; a real desktop has
    // at least a title bar, a menu bar or a wallpaper gradient.
    throw new Error(`decoded frame is uniform (${surface.grid[0]?.[0] ?? "empty"}); capture is blank`);
  }

  const failures = page.failures();
  if (failures.length) {
    throw new Error(`browser errors:\n${failures.join("\n")}`);
  }

  writeFileSync(
    join(OUT, "report.json"),
    JSON.stringify({ browser: version.Browser, info, live, decoded, stats }, null, 2),
  );
  console.log("e2e: ok");
}

main()
  .catch((error) => {
    console.error("e2e: FAILED:", error.message);
    if (chromeStderr) console.error(chromeStderr.slice(-4000));
    process.exitCode = 1;
  })
  .finally(() => {
    chromeKilled = true;
    chrome.kill("SIGKILL");
  });
