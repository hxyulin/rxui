// Runs the browser host in headless Chromium and compares the state of the view.
//
//   npm test                    installs what is missing, builds the page and checks it
//   node check.mjs <directory>  checks a page that is already built there
//
// Browsers draw in software here, so the check needs no GPU and is the same everywhere.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { createServer } from "node:http";
import { extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";

const here = fileURLToPath(new URL(".", import.meta.url));

function build() {
  const root = resolve(here, "../../../..");
  const target = resolve(root, process.env.CARGO_TARGET_DIR ?? "target");
  const run = (command, ...args) =>
    execFileSync(command, args, { cwd: root, stdio: "inherit" });
  // One build covers both backends: WebGL2 is used only without a WebGPU adapter.
  run("cargo", "build", "-p", "rxui", "--example", "browser_check", "--features", "webgl",
    "--target", "wasm32-unknown-unknown", "--locked");
  // The tool must have the version of the crate.
  const version = readFileSync(join(root, "Cargo.lock"), "utf8")
    .match(/name = "wasm-bindgen"\nversion = "(.+)"/)[1];
  const tools = join(target, "web-tools");
  const bindgen = join(tools, "bin/wasm-bindgen");
  if (!existsSync(bindgen) || !execFileSync(bindgen, ["--version"]).includes(` ${version}`)) {
    run("cargo", "install", "wasm-bindgen-cli", "--version", version, "--locked", "--force",
      "--root", tools);
  }
  const out = join(target, "browser-check");
  run(bindgen, "--target", "web", "--out-dir", out,
    join(target, "wasm32-unknown-unknown/debug/examples/browser_check.wasm"));
  return out;
}

const built = process.argv[2] ? resolve(process.argv[2]) : build();
const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" };
const server = createServer((request, response) => {
  const name = new URL(request.url, "http://localhost").pathname.slice(1) || "index.html";
  const file = name === "index.html" ? join(here, name) : join(built, name);
  if (!types[extname(name)] || name.includes("/") || !existsSync(file)) {
    response.writeHead(404).end();
    return;
  }
  response.writeHead(200, { "content-type": types[extname(name)] }).end(readFileSync(file));
});
// Port 0 is any free port.
await new Promise((listening) => server.listen(0, "127.0.0.1", listening));
const origin = `http://127.0.0.1:${server.address().port}`;

/** Runs in the page before its scripts: counts what the host does and can make it fail. */
function instrument({ adapter }) {
  const seen = {
    frameTime: 0, draws: [], devices: [], deviceTime: 0, contexts: [], pastes: 0, kept: null,
    adapter, killNext: 0, loseInNextShader: false, webgl: null,
  };
  window.seen = seen;
  addEventListener("paste", () => seen.pastes++);
  // The host has seen the key before it gets here.
  addEventListener("keydown", (event) => { seen.kept = event.defaultPrevented; });
  const wrap = (type, name, make) => {
    if (type) type.prototype[name] = make(type.prototype[name]);
  };
  const frame = window.requestAnimationFrame;
  window.requestAnimationFrame = (callback) => {
    seen.frameTime = performance.now();
    return frame.call(window, callback);
  };
  wrap(window.GPU, "requestAdapter", (original) => async function (...args) {
    return seen.adapter ? original.apply(this, args) : null;
  });
  wrap(window.GPUAdapter, "requestDevice", (original) => async function (...args) {
    const device = await original.apply(this, args);
    seen.devices.push(device);
    seen.deviceTime = performance.now();
    if (seen.killNext > 0) {
      seen.killNext--;
      device.destroy();
    }
    return device;
  });
  wrap(window.GPUQueue, "submit", (original) => function (...args) {
    seen.draws.push(performance.now());
    return original.apply(this, args);
  });
  wrap(HTMLCanvasElement, "getContext", (original) => function (kind, ...args) {
    const context = original.call(this, kind, ...args);
    if (this.id === "rxui") {
      if (!seen.contexts.includes(kind)) seen.contexts.push(kind);
      // A lost context gives no extensions, so ask now.
      if (kind === "webgl2") seen.webgl ??= context.getExtension("WEBGL_lose_context");
    }
    return context;
  });
  for (const name of ["drawArrays", "drawElements", "drawArraysInstanced", "drawElementsInstanced"]) {
    wrap(WebGL2RenderingContext, name, (original) => function (...args) {
      if (!this.isContextLost()) seen.draws.push(performance.now());
      return original.apply(this, args);
    });
  }
  wrap(WebGL2RenderingContext, "createShader", (original) => function (...args) {
    if (seen.loseInNextShader) {
      seen.loseInNextShader = false;
      seen.webgl.loseContext();
    }
    return original.apply(this, args);
  });
}

const FIRST = 0, SECOND = 1, TASKS = 2, FOCUS_SECOND = 3, LEAVE = 4, LABEL = 5;

/** One page with a mounted view, and what the checks do with it. */
class Check {
  constructor(page) {
    this.page = page;
  }
  run(f, argument) {
    return this.page.evaluate(f, argument);
  }
  /** Clicks a row of the view. */
  async click(row) {
    const canvas = await this.page.locator("#rxui").boundingBox();
    await this.page.mouse.click(canvas.x + 60, canvas.y + 25 + 40 * row);
  }
  press(...keys) {
    return keys.reduce((before, key) => before.then(() => this.page.keyboard.press(key)),
      Promise.resolve());
  }
  async state() {
    const [first, second, keys, shared, local, theme] = await this.run(() => page.state());
    return { first, second, keys: +keys, shared: +shared, local: +local, theme };
  }
  /** Waits until the state of the view has these values. */
  async expect(values) {
    const end = Date.now() + 5000;
    for (;;) {
      const state = await this.state();
      if (Object.entries(values).every(([key, value]) => state[key] === value)) return state;
      if (Date.now() > end) {
        throw new Error(`expected ${JSON.stringify(values)}, got ${JSON.stringify(state)}`);
      }
      await this.pause(20);
    }
  }
  /** Holds a key for a press and three repeats. */
  async hold(key) {
    for (let i = 0; i < 4; i++) await this.page.keyboard.down(key);
    await this.page.keyboard.up(key);
  }
  /** Checks whether the view keeps a key from the browser. */
  async keeps(key, kept) {
    await this.press(key);
    equal(`${key} kept from the browser`, await this.run(() => seen.kept), kept);
  }
  async focusOn(id) {
    equal("focused element", await this.run(() => document.activeElement.id), id);
  }
  async focusInView() {
    const id = await this.run(() => document.activeElement.id);
    if (id === "outside" || id === "after") throw new Error(`the focus moved to "${id}"`);
  }
  /** Checks that nothing changes the state for a moment. */
  async stays(values) {
    await this.pause(200);
    await this.expect(values);
  }
  // Not the default polling, which would request the animation frames that `idle` counts.
  async until(what, f, argument) {
    await this.page.waitForFunction(f, argument, { polling: 20, timeout: 10_000 })
      .catch(() => { throw new Error(`waited in vain: ${what}`); });
  }
  pause(ms) {
    return this.page.waitForTimeout(ms);
  }
  now() {
    return this.run(() => performance.now());
  }
  drawnAfter(time) {
    return this.until("a new frame", (time) => seen.draws.some((draw) => draw > time), time);
  }
  /**
   * Checks that the view stops requesting frames, after a last animation. A caret that still
   * blinks requests one every 0.5 s.
   */
  idle() {
    return this.until("a page that requests no frames", () =>
      performance.now() - seen.frameTime > 700);
  }
  /** Checks that the view took no harm: it kept its text, takes input and draws. */
  async works(text) {
    await this.expect({ first: text });
    const time = await this.now();
    await this.click(FIRST);
    await this.press("End", "!");
    await this.expect({ first: `${text}!` });
    await this.drawnAfter(time);
  }
  async notBlank() {
    const picture = (await this.page.locator("#rxui").screenshot()).toString("base64");
    const colors = await this.run(async (picture) => {
      const image = new Image();
      image.src = `data:image/png;base64,${picture}`;
      await image.decode();
      const canvas = new OffscreenCanvas(image.width, image.height);
      const context = canvas.getContext("2d");
      context.drawImage(image, 0, 0);
      const { data } = context.getImageData(0, 0, image.width, image.height);
      return new Set(new Uint32Array(data.buffer)).size;
    }, picture);
    if (colors < 10) throw new Error(`the canvas has only ${colors} colors`);
  }
  loseContext() {
    return this.run(() => seen.webgl.loseContext());
  }
  async restoreContext() {
    const time = await this.now();
    await this.run(() => seen.webgl.restoreContext());
    return time;
  }
}
function equal(what, actual, expected) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw new Error(`${what}: expected ${JSON.stringify(expected)}, got ${JSON.stringify(actual)}`);
  }
}
const readClipboard = () => navigator.clipboard.readText();
const LOST_AGAIN = /^rxui: the graphics device was lost again/;
const WEBGL = { adapter: false };

// Name, steps and options. `errors` are the console errors that belong to the case.
const cases = [
  ["tasks and sleep redraw without input", async (t) => {
    const clicked = await t.now();
    await t.click(TASKS);
    // Asking for the state could draw a frame too, so only look at the frames.
    await t.drawnAfter(clicked + 600);
    await t.expect({ shared: 1, local: 1 });
    await t.idle();
  }],
  ["copy, cut, paste and undo", async (t) => {
    await t.click(FIRST);
    await t.press("ControlOrMeta+a", "ControlOrMeta+c");
    equal("copied text", await t.run(readClipboard), "first text");
    await t.click(SECOND);
    await t.press("End", "ControlOrMeta+v");
    await t.expect({ second: "secondfirst text" });
    await t.press("ControlOrMeta+z");
    await t.expect({ second: "second" });
    await t.press("ControlOrMeta+a", "ControlOrMeta+x");
    await t.expect({ second: "" });
    equal("cut text", await t.run(readClipboard), "second");
    await t.press("ControlOrMeta+v");
    const state = await t.expect({ first: "first text", second: "second" });
    if (state.keys === 0) throw new Error("the key listener of the root saw no key");
  }, { clipboard: true }],
  ["paste without text changes nothing", async (t) => {
    await t.run(async () => {
      const canvas = new OffscreenCanvas(4, 4);
      canvas.getContext("2d").fillRect(0, 0, 4, 4);
      const image = await canvas.convertToBlob();
      await navigator.clipboard.write([new ClipboardItem({ "image/png": image })]);
    });
    await t.click(FIRST);
    await t.press("ControlOrMeta+a", "ControlOrMeta+v");
    await t.until("the paste event", () => seen.pastes === 1);
    await t.stays({ first: "first text" });
    await t.press("x");
    await t.expect({ first: "x" });
  }, { clipboard: true }],
  ["composition", async (t) => {
    const input = await t.page.context().newCDPSession(t.page);
    const compose = (text) => input.send("Input.imeSetComposition",
      { text, selectionStart: text.length, selectionEnd: text.length });
    await t.click(FIRST);
    await t.press("End");
    await compose("か");
    await compose("かん");
    await t.stays({ first: "first text" });
    await input.send("Input.insertText", { text: "漢" });
    await t.expect({ first: "first text漢" });
    await t.press("!");
    await t.click(SECOND);
    await t.press("End", "?");
    await t.expect({ first: "first text漢!", second: "second?" });
  }],
  ["focus moved by the page", async (t) => {
    await t.click(FIRST);
    await t.press("End", "a");
    await t.expect({ first: "first texta" });
    await t.run(() => document.getElementById("outside").focus());
    await t.press("b");
    await t.stays({ first: "first texta" });
    await t.idle();
    await t.run(() => document.getElementById("rxui").focus());
    await t.press("c");
    await t.expect({ first: "first textac" });
  }],
  ["canvas focused before the mount", async (t) => {
    await t.click(FIRST);
    await t.press("End");
    // Unlike a key press, this needs the host's text field to have the focus.
    await t.page.keyboard.insertText("漢");
    await t.expect({ first: "first text漢" });
  }, { hash: "#focused" }],
  ["focus moved by the application", async (t) => {
    await t.click(FOCUS_SECOND);
    await t.press("End", "a");
    await t.expect({ second: "seconda" });
    for (const [leave, text] of [
      [() => t.click(LEAVE), "first text"],
      [() => t.run(() => page.leave_in_update()), "first text!"],
    ]) {
      await t.click(FIRST);
      await leave();
      equal("focused element", await t.run(() => document.activeElement.id), "outside");
      await t.press("b");
      await t.stays({ first: text, second: "seconda" });
      await t.idle();
      await t.works(text);
    }
  }],
  ["held Tab and Space stay in the view", async (t) => {
    await t.click(FIRST);
    await t.hold("Tab");
    await t.focusInView();
    await t.click(TASKS);
    await t.expect({ shared: 1 });
    await t.hold("Space");
    await t.expect({ shared: 2 });
    await t.stays({ shared: 2 });
    equal("scroll position", await t.run(() => scrollY), 0);
  }],
  ["Tab enters and leaves the view at both ends", async (t) => {
    // Two inputs and three buttons.
    await t.run(() => document.getElementById("outside").focus());
    for (const [key, start, first, end] of [
      ["Tab", "a", "first texta", "after"],
      ["Shift+Tab", "", "first texta", "outside"],
      ["Tab", "b", "first textab", "after"],
    ]) {
      for (let stop = 0; stop < 5; stop++) {
        await t.press(key);
        await t.focusInView();
        if (stop === 0 && start) await t.press("End", start);
      }
      await t.expect({ first });
      await t.press(key);
      await t.focusOn(end);
      await t.idle();
    }
  }],
  ["Tab passes a view with one control", async (t) => {
    await t.click(FIRST);
    for (const [key, end] of [["Tab", "after"], ["Shift+Tab", "outside"]]) {
      await t.press(key);
      await t.focusOn(end);
      await t.press(key === "Tab" ? "Shift+Tab" : "Tab");
      await t.focusInView();
    }
    await t.press("End", "?");
    await t.works("first text?");
  }, { hash: "#single" }],
  ["read-only text leaves the page its keys", async (t) => {
    await t.click(LABEL);
    for (const key of ["Escape", "Backspace", "Enter", "x"]) await t.keeps(key, false);
    await t.keeps("ControlOrMeta+a", true);
    // Chromium ignores keys that scroll until a new page has settled.
    await t.pause(500);
    for (const key of ["Space", "PageDown"]) {
      await t.run(() => scrollTo(0, 0));
      // Clicks on another row in between, or two fast clicks would select a word.
      await t.click(FIRST);
      await t.click(LABEL);
      await t.press(key);
      await t.until(`${key} scrolls the page`, () => scrollY > 0);
    }
  }],
  ["cancelled clipboard request", async (t) => {
    await t.run(() => {
      navigator.clipboard.readText = () => Promise.reject(new Error("refused by the check"));
      page.cancel_paste();
    });
    // The browser reports an unhandled rejection a little later.
    await t.pause(200);
  }],
  ["theme", async (t) => {
    await t.expect({ theme: "light" });
    const time = await t.now();
    await t.page.emulateMedia({ colorScheme: "dark" });
    await t.drawnAfter(time);
    await t.expect({ theme: "dark" });
    await t.run(() => page.choose_light());
    await t.expect({ theme: "light" });
    await t.page.emulateMedia({ colorScheme: "light" });
    await t.page.emulateMedia({ colorScheme: "dark" });
    await t.stays({ theme: "light" });
  }],
  ["WebGPU: draws, and again after a lost device", async (t) => {
    await t.notBlank();
    const time = await t.now();
    await t.run(() => seen.devices[0].destroy());
    await t.drawnAfter(time);
    await t.works("first text");
    equal("devices", await t.run(() => seen.devices.length), 2);
    equal("contexts", await t.run(() => seen.contexts), ["webgpu"]);
  }],
  ["WebGPU: second loss during recovery", async (t) => {
    await t.run(() => {
      seen.killNext = 1;
      seen.devices[0].destroy();
    });
    await t.until("a third device", () => seen.devices.length === 3);
    await t.drawnAfter(await t.run(() => seen.deviceTime));
    await t.works("first text");
    equal("devices", await t.run(() => seen.devices.length), 3);
  }, { errors: [LOST_AGAIN] }],
  ["WebGPU: no adapter for a while", async (t) => {
    await t.run(() => {
      seen.adapter = false;
      seen.devices[0].destroy();
    });
    await t.click(FIRST);
    await t.press("End", "a");
    await t.expect({ first: "first texta" });
    await t.run(() => document.getElementById("outside").focus());
    await t.idle();
    const time = await t.now();
    await t.run(() => { seen.adapter = true; });
    await t.drawnAfter(time);
    await t.works("first texta");
    equal("contexts", await t.run(() => seen.contexts), ["webgpu"]);
  }, { errors: [/^rxui: graphics setup failed: could not request a GPU adapter/] }],
  ["WebGL2: draws without an adapter, and again after a lost context", async (t) => {
    await t.notBlank();
    await t.loseContext();
    await t.pause(100);
    // An adapter that comes later must not change the backend.
    await t.run(() => { seen.adapter = true; });
    await t.drawnAfter(await t.restoreContext());
    await t.works("first text");
    equal("devices", await t.run(() => seen.devices.length), 0);
    equal("contexts", await t.run(() => seen.contexts), ["webgl2"]);
  }, WEBGL],
  ["WebGL2: second loss while recovery waits", async (t) => {
    await t.loseContext();
    await t.pause(50);
    await t.drawnAfter(await t.restoreContext());
    // This recovery waits for 0.5 s, so the next loss comes before its end.
    await t.loseContext();
    await t.pause(50);
    await t.restoreContext();
    await t.pause(50);
    await t.loseContext();
    await t.idle();
    await t.drawnAfter(await t.restoreContext());
    await t.works("first text");
  }, { ...WEBGL, errors: [LOST_AGAIN] }],
  ["WebGL2: second loss while the new device starts", async (t) => {
    await t.loseContext();
    await t.pause(50);
    await t.run(() => { seen.loseInNextShader = true; });
    await t.restoreContext();
    await t.until("the second loss", () => !seen.loseInNextShader);
    await t.pause(50);
    await t.drawnAfter(await t.restoreContext());
    await t.works("first text");
  }, { ...WEBGL, errors: [LOST_AGAIN] }],
];

const browser = await chromium.launch({
  // The full browser in headless mode. The smaller headless shell has no WebGPU.
  channel: "chromium",
  args: [
    "--enable-unsafe-webgpu", "--use-webgpu-adapter=swiftshader",
    "--use-angle=swiftshader", "--enable-unsafe-swiftshader",
    // Without these, Chromium on Linux gives a WebGPU canvas no texture to draw to.
    "--enable-features=Vulkan", "--use-vulkan=swiftshader",
  ],
});
let failed = 0;
async function check([name, steps, { adapter = true, clipboard, errors = [], hash = "" } = {}]) {
  const started = Date.now();
  const context = await browser.newContext({
    viewport: { width: 500, height: 400 },
    colorScheme: "light",
    permissions: clipboard ? ["clipboard-read", "clipboard-write"] : [],
  });
  const problems = [];
  try {
    await context.addInitScript(instrument, { adapter });
    const page = await context.newPage();
    const error = (text) => {
      if (!errors.some((expected) => expected.test(text))) problems.push(`console: ${text}`);
    };
    page.on("console", (message) => message.type() === "error" && error(message.text()));
    page.on("pageerror", (thrown) => error(String(thrown)));
    const t = new Check(page);
    await page.goto(`${origin}/${hash}`);
    await t.until("the view to mount", () => window.page && seen.draws.length > 0);
    await steps(t);
  } catch (error) {
    problems.unshift(error.message);
  } finally {
    await context.close();
  }
  if (problems.length > 0) failed++;
  console.log(`${problems.length > 0 ? "FAILED" : "ok    "} ${name} (${Date.now() - started} ms)`);
  for (const problem of problems) console.log(`       ${problem}`);
}
// The clipboard belongs to the whole browser, so its cases run in turn.
const shared = cases.filter(([, , options]) => options?.clipboard);
const others = cases.filter(([, , options]) => !options?.clipboard);
const worker = async (queue) => {
  while (queue.length > 0) await check(queue.shift());
};
await Promise.all([worker(shared), worker(others), worker(others)]);
await browser.close();
server.close();
console.log(failed > 0 ? `${failed} of ${cases.length} failed` : `all ${cases.length} passed`);
process.exitCode = failed > 0 ? 1 : 0;
