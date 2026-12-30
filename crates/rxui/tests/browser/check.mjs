// Runs the web host in headless Chromium and compares the state of the view.
//
//   npm test                     builds the pages and checks them
//   node check.mjs [--pictures <folder>] [case]
//   node check.mjs --tree <view>   prints what a screen reader gets
//
// It uses the new headless mode of Chromium, which has no window.
import { join } from "node:path";
import { chromium } from "playwright-core";
import { cases as accessCases } from "./access.mjs";
import { build, serve } from "./build.mjs";

const option = (name) => {
  const at = process.argv.indexOf(name);
  return at < 0 ? undefined : process.argv.splice(at, 2)[1];
};
const pictures = option("--pictures");
const tree = option("--tree");
const only = process.argv[2];

/** Runs in the page before its scripts and counts what the host does. */
function instrument({ adapter }) {
  const seen = { frames: 0, asked: 0, kept: null, devices: [], webgl: null, stretched: 0 };
  window.seen = seen;
  addEventListener("keydown", (event) => { seen.kept = event.defaultPrevented; });
  addEventListener("wheel", (event) => { seen.kept = event.defaultPrevented; });
  const request = window.requestAnimationFrame;
  window.requestAnimationFrame = (run) => {
    seen.asked++;
    return request.call(window, run);
  };
  const wrap = (type, name, make) => {
    if (type) type.prototype[name] = make(type.prototype[name]);
  };
  const counted = (original) => function (...args) {
    seen.frames++;
    return original.apply(this, args);
  };
  wrap(CanvasRenderingContext2D, "putImageData", counted);
  wrap(window.GPUQueue, "submit", counted);
  wrap(WebGL2RenderingContext, "drawArraysInstanced", counted);
  wrap(window.GPU, "requestAdapter", (original) => async function (...args) {
    return adapter ? original.apply(this, args) : null;
  });
  wrap(window.GPUAdapter, "requestDevice", (original) => async function (...args) {
    const device = await original.apply(this, args);
    seen.devices.push(device);
    return device;
  });
  wrap(HTMLCanvasElement, "getContext", (original) => function (kind, ...args) {
    const context = original.call(this, kind, ...args);
    // A lost context gives no extensions, so ask now.
    if (kind === "webgl2" && context) seen.webgl ??= context.getExtension("WEBGL_lose_context");
    return context;
  });
}

const FIRST = 25, SECOND = 65, BUTTON = 105, LIST = 200;
class Check {
  constructor(page, backend) {
    this.page = page;
    this.backend = backend;
  }
  run(f, argument) {
    return this.page.evaluate(f, argument);
  }
  /**
   * The accessibility tree of the browser, as `role "name" = value [states]`. This is what it
   * gives to a screen reader.
   */
  async tree() {
    this.devtools ??= await this.page.context().newCDPSession(this.page);
    const { nodes } = await this.devtools.send("Accessibility.getFullAXTree");
    const states = ["checked", "pressed", "expanded", "disabled", "invalid", "level", "live",
      "selected", "modal", "multiline", "readonly", "valuemin", "valuemax", "sort", "focused"];
    const plain = ["none", "generic", "StaticText", "InlineTextBox", "LineBreak"];
    const known = new Map(nodes.map((node) => [node.nodeId, node]));
    // The browser lists them level by level; readers go from child to child.
    const inOrder = (node) => [node, ...(node.childIds ?? []).filter((id) => known.has(id))
      .flatMap((id) => inOrder(known.get(id)))];
    return inOrder(nodes[0]).filter((node) => !node.ignored).map((node) => {
      const properties = (node.properties ?? []).filter(({ name, value }) =>
        states.includes(name) && ![undefined, "false", false].includes(value.value));
      const { role, name, value, description } = node;
      return {
        role: role.value,
        name: name?.value ?? "",
        text: [role.value, JSON.stringify(name?.value ?? ""),
          ...(value ? [`= ${value.value}`] : []),
          ...(description?.value ? [`(${description.value})`] : []),
          ...properties.map(({ name, value }) => `${name}:${value.value}`),
        ].join(" "),
        plain: plain.includes(role.value),
      };
    });
  }
  async click(y, x = 40) {
    const canvas = await this.page.locator("#rxui").boundingBox();
    await this.page.mouse.click(canvas.x + x, canvas.y + y);
  }
  async move(y, x = 40) {
    const canvas = await this.page.locator("#rxui").boundingBox();
    await this.page.mouse.move(canvas.x + x, canvas.y + y);
  }
  async press(...keys) {
    for (const key of keys) await this.page.keyboard.press(key);
  }
  async expect(first, second, clicks) {
    const expected = JSON.stringify([first, second, String(clicks)]);
    const end = Date.now() + 3000;
    for (;;) {
      const state = JSON.stringify(await this.run(() => page.state()));
      if (state === expected) return;
      if (Date.now() > end) throw new Error(`expected ${expected}, got ${state}`);
      await this.pause(20);
    }
  }
  /** Collects what the view `native` hears until it heard `last`. */
  async hears(last) {
    const heard = [];
    const end = Date.now() + 3000;
    for (;;) {
      heard.push(...await this.run(() => page.log()));
      if (heard.includes(last)) return heard;
      if (Date.now() > end) throw new Error(`no ${last} in ${JSON.stringify(heard)}`);
      await this.pause(20);
    }
  }
  async focus(id) {
    const now = await this.run(() => document.activeElement.id);
    equal("focused element", now, id);
  }
  async holder(expected) {
    const now = await this.run(() => {
      const element = document.activeElement;
      return element.id || element.localName;
    });
    equal("focused element", now, expected);
  }
  pause(ms) {
    return this.page.waitForTimeout(ms);
  }
  frames() {
    return this.run(() => seen.frames);
  }
  async drawsAfter(what, action) {
    const before = await this.frames();
    await action();
    await this.page.waitForFunction((before) => seen.frames > before, before,
      { polling: 20, timeout: 3000 }).catch(() => { throw new Error(`no frame after ${what}`); });
  }
  /** Pixels of the canvas as they are on the page, in device pixels: a list of [x, y] to colors. */
  async colors(...places) {
    const picture = (await this.page.locator("#rxui").screenshot()).toString("base64");
    return this.run(async ([picture, places]) => {
      const image = new Image();
      image.src = `data:image/png;base64,${picture}`;
      await image.decode();
      const canvas = new OffscreenCanvas(image.width, image.height);
      const context = canvas.getContext("2d");
      context.drawImage(image, 0, 0);
      return places.map(([x, y]) => [...context.getImageData(x, y, 1, 1).data.slice(0, 3)]);
    }, [picture, places]);
  }
  /** A part of the canvas as a PNG in base64. */
  async picture(clip) {
    const box = await this.page.locator("#rxui").boundingBox();
    const picture = await this.page.screenshot({ clip: {
      x: box.x + clip.x, y: box.y + clip.y, width: clip.width, height: clip.height } });
    return picture.toString("base64");
  }
  /** How many colors a part of the canvas has. */
  async variety(clip) {
    const picture = await this.picture(clip);
    return this.run(async (picture) => {
      const image = new Image();
      image.src = `data:image/png;base64,${picture}`;
      await image.decode();
      const canvas = new OffscreenCanvas(image.width, image.height);
      const context = canvas.getContext("2d");
      context.drawImage(image, 0, 0);
      const { data } = context.getImageData(0, 0, image.width, image.height);
      return new Set(new Uint32Array(data.buffer)).size;
    }, picture);
  }
  async notBlank() {
    const colors = await this.variety({ x: 0, y: 0, width: 200, height: 100 });
    if (colors < 10) throw new Error(`the canvas has only ${colors} colors`);
  }
}
function equal(what, actual, expected) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw new Error(`${what}: expected ${JSON.stringify(expected)}, got ${JSON.stringify(actual)}`);
  }
}

// Name, steps and options. All run with each backend unless `only` names some. Those with
// `together` use nothing that other pages share.
const cases = [
  ["a click reaches the button, and the page is idle after it", async (t) => {
    await t.notBlank();
    await t.drawsAfter("a click", () => t.click(BUTTON));
    await t.expect("first", "second", 1);
    await t.pause(300);
    const before = await t.run(() => seen.asked);
    await t.pause(700);
    equal("frames of an idle page", await t.run(() => seen.asked) - before, 0);
  }],
  ["a required WebGPU backend never silently falls back", async (t) => {
    equal("actual canvas backend", await t.run(() => page.backend().toLowerCase()), t.backend);
    const probe = (above) => t.run(async (above) => {
      const canvas = document.createElement("canvas");
      canvas.id = "probe";
      document.body.append(canvas);
      try {
        return await page.strict_probe(above);
      } finally {
        canvas.remove();
      }
    }, above);
    equal("transparent canvas", await probe(true), "unavailable");
    equal("strict WebGPU", await probe(false), t.backend === "webgpu" ? "WebGpu" : "unavailable");
  }],
  ["external theme changes wake an idle canvas", async (t) => {
    await t.pause(300);
    const picture = () => t.run(() => document.getElementById("rxui").toDataURL());
    const dark = await picture();
    await t.drawsAfter("switching to light", () => t.run(() => page.set_light(true)));
    equal("light theme changed pixels", await picture() !== dark, true);
    const before = await t.run(() => seen.asked);
    await t.run(() => page.set_light(true));
    await t.pause(300);
    equal("unchanged theme stays idle", await t.run(() => seen.asked), before);
    await t.drawsAfter("switching back", () => t.run(() => page.set_light(false)));
    equal("dark theme restored", await picture() === dark, true);
  }, { only: "cpu", view: "parts", together: true }],
  ["typing and selecting", async (t) => {
    await t.click(FIRST);
    await t.holder("rxui-rxui-field");
    await t.press("End", "a", "B", "Space", "2");
    await t.expect("firstaB 2", "second", 0);
    await t.press("Backspace", "ArrowLeft", "Shift+Home", "x");
    await t.expect("x ", "second", 0);
    await t.press("ControlOrMeta+a", "y");
    await t.expect("y", "second", 0);
  }],
  ["copy, cut and paste", async (t) => {
    await t.click(FIRST);
    await t.press("ControlOrMeta+a", "ControlOrMeta+c");
    equal("copied text", await t.run(() => navigator.clipboard.readText()), "first");
    await t.click(SECOND);
    await t.press("End", "ControlOrMeta+v");
    await t.expect("first", "secondfirst", 0);
    await t.press("ControlOrMeta+a", "ControlOrMeta+x");
    await t.expect("first", "", 0);
    equal("cut text", await t.run(() => navigator.clipboard.readText()), "secondfirst");
  }],
  ["asynchronous cut waits for the clipboard", async (t) => {
    await t.click(FIRST);
    await t.press("ControlOrMeta+a");
    await t.run(() => {
      Object.defineProperty(navigator, "clipboard", { value: {
        writeText: (text) => new Promise((resolve, reject) => {
          window.pendingCut = { text, resolve, reject };
        }),
      } });
    });
    // A cut without clipboardData takes the asynchronous fallback.
    for (const ok of [false, true]) {
      const offered = await t.run(() => {
        document.activeElement.dispatchEvent(new ClipboardEvent("cut", {
          bubbles: true, cancelable: true,
        }));
        return pendingCut.text;
      });
      equal("text offered", offered, "first");
      await t.expect("first", "second", 0);
      await t.run((ok) => {
        if (ok) pendingCut.resolve();
        else pendingCut.reject(new DOMException("denied", "NotAllowedError"));
        delete window.pendingCut;
      }, ok);
      await t.expect(ok ? "" : "first", "second", 0);
    }
    await t.press("ControlOrMeta+z");
    await t.expect("first", "second", 0);
  }, { together: true }],
  ["an input method composes", async (t) => {
    const input = await t.page.context().newCDPSession(t.page);
    const compose = (text) => input.send("Input.imeSetComposition",
      { text, selectionStart: text.length, selectionEnd: text.length });
    await t.click(FIRST);
    await t.press("End");
    await t.drawsAfter("a composition", () => compose("かん"));
    await t.expect("first", "second", 0);
    await input.send("Input.insertText", { text: "漢" });
    await t.expect("first漢", "second", 0);
    // Without keys, as from a software keyboard.
    await t.page.keyboard.insertText("字");
    await t.press("!");
    await t.expect("first漢字!", "second", 0);
  }],
  ["an element keeps its text itself", async (t) => {
    const input = await t.page.context().newCDPSession(t.page);
    const compose = (text, rest = {}) => input.send("Input.imeSetComposition",
      { text, selectionStart: text.length, selectionEnd: text.length, ...rest });
    const code = async (expected) => {
      await t.pause(50);
      equal("text", await t.run(() => page.code()), expected);
    };
    // What an input method can read.
    const field = () => t.run(() => {
      const { value, selectionStart, selectionEnd } = document.activeElement;
      return [value, selectionStart, selectionEnd];
    });
    await t.click(9, 300);
    await t.holder("rxui-rxui-field");
    equal("field", await field(), ["let a = 1;", 10, 10]);
    await t.press("Enter", "b", "Tab", "e", "Backspace", "ArrowLeft");
    await code("let a = 1;\nb    \nend");
    equal("field", await field(), ["b    ", 4, 4]);
    // The text is only in the document at the end.
    await compose("か");
    await compose("かん");
    await code("let a = 1;\nb    \nend");
    await input.send("Input.insertText", { text: "漢" });
    await code("let a = 1;\nb   漢 \nend");
    // A corrected word, and one that is composed again.
    await t.press("Home");
    await t.pause(50);
    await t.run(() => {
      const field = document.activeElement;
      field.setRangeText("bee", 0, 1, "end");
      field.dispatchEvent(new InputEvent("input", { bubbles: true }));
    });
    await code("let a = 1;\nbee   漢 \nend");
    await compose("wasp", { replacementStart: 0, replacementEnd: 3 });
    await input.send("Input.insertText", { text: "wasp" });
    await code("let a = 1;\nwasp   漢 \nend");
    // Without keys, as from a software keyboard.
    await t.page.keyboard.insertText("字");
    await code("let a = 1;\nwasp字   漢 \nend");
    await t.press("Shift+Home", "ControlOrMeta+x", "ArrowDown", "ControlOrMeta+v");
    await code("let a = 1;\n   漢 \nwasp字end");
    await t.press("ControlOrMeta+z", "ControlOrMeta+z");
    await code("let a = 1;\nwasp字   漢 \nend");
    const [area] = (await t.tree()).filter((node) => node.role === "textbox");
    equal("name", area.name, "Code");
  }, { view: "code" }],
  ["a pinch leaves page zoom available unless the view claims it", async (t) => {
    const pinch = (y, deltaY) => t.run(([y, deltaY]) => {
      const canvas = document.querySelector("#rxui");
      const box = canvas.getBoundingClientRect();
      return canvas.dispatchEvent(new WheelEvent("wheel", {
        clientX: box.left + 40, clientY: box.top + y, deltaY,
        bubbles: true, cancelable: true, ctrlKey: true,
      }));
    }, [y, deltaY]);
    equal("zoom in over the list", await pinch(LIST, -10), false);
    equal("zoom out over the list", await pinch(LIST, 10), true);
    equal("zoom in above the list", await pinch(BUTTON, -10), true);
  }],
  ["the wheel scrolls the list, and then the page", async (t) => {
    await t.move(LIST);
    const list = { x: 10, y: 140, width: 300, height: 140 };
    const before = await t.picture(list);
    // The row under the pointer does not change its look.
    if (await t.picture(list) !== before) throw new Error("the list changes by itself");
    await t.drawsAfter("the wheel", () => t.page.mouse.wheel(0, 47));
    equal("wheel kept from the page", await t.run(() => seen.kept), true);
    equal("scroll of the page", await t.run(() => scrollY), 0);
    if (await t.picture(list) === before) throw new Error("the list did not move");
    // Back at the start, the picture has to be the same again.
    await t.drawsAfter("the wheel", () => t.page.mouse.wheel(0, -47));
    if (await t.picture(list) !== before) throw new Error("the list came back with other pixels");
    // Above the button, nothing scrolls.
    await t.move(BUTTON);
    await t.page.mouse.wheel(0, 50);
    await t.page.waitForFunction(() => scrollY > 0, null, { timeout: 3000 });
    equal("wheel kept from the page", await t.run(() => seen.kept), false);
  }],
  ["a finger scrolls the list and does not click", async (t) => {
    const input = await t.page.context().newCDPSession(t.page);
    const box = await t.page.locator("#rxui").boundingBox();
    const touch = (type, y) => input.send("Input.dispatchTouchEvent", { type,
      touchPoints: type === "touchEnd" ? [] : [{ x: box.x + 40, y: box.y + y }] });
    await touch("touchStart", LIST);
    await t.drawsAfter("a finger", async () => {
      await touch("touchMove", LIST - 20);
      await touch("touchMove", LIST - 60);
    });
    await touch("touchEnd");
    // It starts on the button and leaves it.
    await touch("touchStart", BUTTON);
    await touch("touchMove", BUTTON + 30);
    await touch("touchMove", BUTTON);
    await touch("touchEnd");
    await t.expect("first", "second", 0);
    await touch("touchStart", BUTTON);
    await touch("touchEnd");
    await t.expect("first", "second", 1);
  }, { touch: true }],
  ["a new size is drawn before the page shows it", async (t) => {
    // The picture must have the new size when the browser paints, not one frame later.
    const sizes = await t.run(async () => {
      const canvas = document.getElementById("rxui");
      const sizes = [];
      for (const width of [410, 333, 520]) {
        canvas.style.width = `${width}px`;
        // Observers run after these frames, and before the paint. So the next task sees it.
        await new Promise((next) => requestAnimationFrame(() => {
          const channel = new MessageChannel();
          channel.port1.onmessage = next;
          channel.port2.postMessage(null);
        }));
        sizes.push(canvas.width / devicePixelRatio);
      }
      return sizes;
    });
    equal("widths after one frame", sizes, [410, 333, 520]);
    await t.notBlank();
    await t.click(BUTTON);
    await t.expect("first", "second", 1);
    // Nothing is drawn without a size.
    await t.run(() => { document.getElementById("rxui").style.display = "none"; });
    await t.pause(100);
    const before = await t.frames();
    await t.run(() => page.set_first("hidden"));
    await t.pause(100);
    equal("frames without a size", await t.frames() - before, 0);
    await t.drawsAfter("the canvas is back", () =>
      t.run(() => { document.getElementById("rxui").style.display = "block"; }));
    await t.expect("hidden", "second", 1);
  }],
  ["Tab enters and leaves at both ends", async (t) => {
    await t.run(() => document.getElementById("before").focus());
    await t.press("Tab", "End", "1");
    await t.expect("first1", "second", 0);
    await t.press("Tab", "End", "2");
    await t.press("Tab", "Enter");
    await t.expect("first1", "second2", 1);
    await t.press("Tab");
    await t.focus("after");
    await t.press("Shift+Tab", "Space");
    await t.expect("first1", "second2", 2);
    await t.press("Shift+Tab", "Shift+Tab", "End", "3");
    await t.expect("first13", "second2", 2);
    await t.press("Shift+Tab");
    await t.focus("before");
    // A key that is held does not leave.
    await t.press("Tab");
    for (let i = 0; i < 9; i++) await t.page.keyboard.down("Tab");
    await t.page.keyboard.up("Tab");
    equal("focus after a held Tab", await t.run(() =>
      ["before", "after"].includes(document.activeElement.id)), false);
  }],
  ["a frame without a difference keeps the picture", async (t) => {
    await t.pause(200);
    const all = { x: 0, y: 0, width: 400, height: 300 };
    const before = await t.picture(all);
    // The window has something to do, and then everything looks as before.
    await t.run(() => { page.set_first("other"); page.set_first("first"); });
    await t.pause(200);
    if (await t.picture(all) !== before) throw new Error("the picture is another one");
    await t.notBlank();
  }],
  ["code of the page changes a value", async (t) => {
    await t.pause(200);
    await t.drawsAfter("a value", () => t.run(() => page.set_first("outside")));
    await t.expect("outside", "second", 0);
  }],
  ["dropping the view removes the listeners", async (t) => {
    await t.click(FIRST);
    await t.run(() => page.unmount());
    equal("hidden fields", await t.run(() => document.querySelectorAll("input").length), 0);
    equal("tabindex", await t.run(() =>
      document.getElementById("rxui").hasAttribute("tabindex")), false);
    await t.click(BUTTON);
    await t.press("a");
    await t.expect("first", "second", 0);
  }],
  ["messages arrive, also without frames", async (t) => {
    await t.run(() => page.send(1));
    await t.expect("first", "second", 1);
    // A hidden page gets no frames.
    await t.run(() => { window.requestAnimationFrame = () => 1; });
    await t.run(() => page.send(60_000));
    await t.expect("first", "second", 60_001);
    await t.run(() => page.send(2));
    await t.expect("first", "second", 60_003);
  }],
  ["native painter clips both mesh triangles and picks only visible pixels", async (t) => {
    const places = [[35, 60], [85, 60], [14, 14], [190, 60], [215, 60], [239, 10],
      [100, 200], [60, 240], [20, 200], [60, 160]];
    const sample = async () => {
      const colors = await t.colors(...places.map(([x, y]) => [x * 2, y * 2]));
      return colors.map((rgb) => rgb.map((v) => v > 220 ? "1" : "0").join(""));
    };
    const fixed = ["010", "010", "000", "100", "010", "001"];
    const initial = [...fixed, ...Array(4).fill("100")];
    equal("clip, gradient stops and dense outline", await sample(), initial);
    await t.click(14, 14);
    equal("clipped corner", await sample(), initial);
    await t.drawsAfter("press inside the mask", () => t.click(60, 35));
    equal("recolored outline", await sample(), [...fixed, ...Array(4).fill("001")]);
  }, { view: "artwork" }],
  ["a canvas shows its shapes", async (t) => {
    // The canvas starts 10 pixels below the top, and a screenshot has 2 pixels for each.
    const inCanvas = (places) => places.map(([x, y]) => [x * 2, (y + 10) * 2]);
    // In pixels: rectangle, line, arc, polygon, polyline and series.
    const places = [[40, 40], [140, 40], [240, 60], [50, 130], [140, 130], [250, 130]];
    const drawn = (await t.colors(...inCanvas(places))).map(([red]) => red > 200);
    equal("shapes", drawn, places.map(() => true));
    // Its end goes down, and the rest stays.
    await t.drawsAfter("a sample", () => t.run(() => page.push_samples()));
    const series = [[210, 130], [280, 130], [280, 154]];
    equal("series", (await t.colors(...inCanvas(series))).map(([red]) => red > 200),
      [true, false, true]);
  }, { view: "shapes" }],
  ["a gradient goes from its first color to its second", async (t) => {
    // Near the start, in the middle and near the end: to the right, and then down.
    const colors = await t.colors([4, 10], [100, 10], [196, 10], [210, 0], [210, 10], [210, 19]);
    // Colors mix in linear light, so half of each is 188.
    const name = ([red, green, blue]) => green > 8 ? "other"
      : Math.abs(red - 188) < 12 && Math.abs(blue - 188) < 12 ? "mixed"
        : red > 235 && blue < 90 ? "red" : blue > 235 && red < 90 ? "blue" : `${red} ${blue}`;
    equal("colors", colors.map(name), ["red", "mixed", "blue", "red", "mixed", "blue"]);
  }, { view: "shapes" }],
  ["an image has its colors", async (t) => {
    // The four corners of the image, where its colors are not mixed.
    const colors = await t.colors([221, 1], [238, 1], [221, 18], [238, 18]);
    equal("corners", colors.map((color) => color.slice(0, 3).map((v) => v > 127)),
      [[true, false, false], [false, true, false], [false, false, true], [true, true, true]]);
  }, { view: "shapes" }],
  ["keys and buttons are released when the page loses the focus", async (t) => {
    await t.click(LIST);
    equal("events", await t.hears("up Primary"), ["Focus(true)", "down Primary", "up Primary"]);
    await t.page.keyboard.down("a");
    await t.page.keyboard.down("ShiftLeft");
    await t.page.mouse.down();
    await t.hears("down Primary");
    await t.run(() => document.getElementById("after").focus());
    equal("events", await t.hears("Focus(false)"),
      ["key ShiftLeft false", "key Char('A') false", "up Primary", "Focus(false)"]);
    await t.page.keyboard.up("ShiftLeft");
    await t.page.keyboard.up("a");
    await t.move(LIST + 10);
    await t.page.mouse.up();
    await t.pause(100);
    equal("later events", await t.run(() => page.log()), []);
    await t.click(LIST);
    equal("events", await t.hears("up Primary"), ["Focus(true)", "down Primary", "up Primary"]);
  }, { view: "native" }],
  ["the pointer lock", async (t) => {
    await t.click(LIST);
    await t.hears("up Primary");
    await t.press("l");
    await t.hears("Lock(Locked)");
    equal("pointer", await t.run(() => document.getElementById("rxui").style.cursor), "none");
    await t.move(LIST + 7, 45);
    await t.hears("motion [5.0, 7.0]");
    await t.press("u");
    await t.hears("Lock(Off)");
    equal("pointer", await t.run(() => document.getElementById("rxui").style.cursor), "");
    equal("lock", await t.run(() => document.pointerLockElement), null);
    // The browser or the user ends it.
    await t.press("l");
    await t.hears("Lock(Locked)");
    await t.page.keyboard.down("a");
    await t.run(() => document.exitPointerLock());
    const heard = await t.hears("Lock(Off)");
    equal("last events", heard.slice(-2), ["key Char('A') false", "Lock(Off)"]);
    await t.page.keyboard.up("a");
  }, { view: "native" }],
  ["fullscreen", async (t) => {
    await t.click(LIST);
    await t.press("f");
    await t.hears("Fullscreen(true)");
    equal("element", await t.run(() => document.fullscreenElement?.id), "rxui");
    await t.press("f");
    await t.hears("Fullscreen(false)");
    await t.press("f");
    await t.hears("Fullscreen(true)");
    await t.run(() => document.exitFullscreen());
    await t.hears("Fullscreen(false)");
  }, { view: "native" }],
  ["a sleeping task wakes an idle canvas", async (t) => {
    await t.click(LIST);
    await t.press("t");
    await t.hears("awake");
  }, { view: "native", only: "cpu", together: true }],
  ["clipboard completion waits for browser success or rejection", async (t) => {
    await t.run(() => {
      Object.defineProperty(navigator, "clipboard", { value: {
        writeText: (text) => new Promise((resolve, reject) => {
          window.pendingCopy = { text, resolve, reject };
        }),
      } });
    });
    await t.click(LIST);
    for (const ok of [false, true]) {
      await t.press("w");
      equal("text offered", await t.run(() => pendingCopy.text), "mine");
      await t.pause(100);
      equal("no early completion", await t.run(() => page.log().some((s) => s.startsWith("written"))), false);
      await t.run((ok) => {
        if (ok) pendingCopy.resolve();
        else pendingCopy.reject(new DOMException("denied", "NotAllowedError"));
        delete window.pendingCopy;
      }, ok);
      await t.hears(`written ${ok}`);
    }
  }, { view: "native", only: "cpu", together: true }],
  ["listeners use the clipboard", async (t) => {
    await t.click(LIST);
    await t.press("c");
    await t.hears("copy true");
    await t.pause(100);
    equal("copied text", await t.run(() => navigator.clipboard.readText()), "mine");
    await t.run(() => navigator.clipboard.writeText("from outside"));
    await t.press("v");
    await t.hears('paste Some("from outside")');
  }, { view: "native" }],
  ["settings of the system are values", async (t) => {
    await t.click(LIST);
    await t.press("s");
    await t.hears("scheme Some(Light)");
    await t.page.emulateMedia({ colorScheme: "dark" });
    await t.hears("scheme Some(Dark)");
    await t.page.emulateMedia({ reducedMotion: "reduce" });
    await t.hears("less motion true");
  }, { view: "native" }],
  ["a view can ask before the page goes", async (t) => {
    const asked = [];
    t.page.on("dialog", (dialog) => { asked.push(dialog.type()); dialog.dismiss(); });
    await t.click(LIST);
    await t.press("d");
    // The user wants to stay, so the page is still there.
    await t.page.close({ runBeforeUnload: true });
    await t.hears("close true");
    await t.pause(100);
    equal("questions", asked, ["beforeunload"]);
  }, { view: "native" }],
  ["a lost device comes back", async (t) => {
    await t.drawsAfter("the loss", () => t.run(() => seen.devices[0].destroy()));
    await t.pause(300);
    await t.notBlank();
    await t.click(BUTTON);
    await t.expect("first", "second", 1);
  }, { only: "webgpu" }],
  ["a lost context comes back", async (t) => {
    await t.run(() => seen.webgl.loseContext());
    await t.pause(100);
    await t.drawsAfter("the context is back", () => t.run(() => seen.webgl.restoreContext()));
    await t.pause(300);
    await t.notBlank();
    await t.click(BUTTON);
    await t.expect("first", "second", 1);
  }, { only: "webgl2" }],
  ["the page shows through where nothing is", async (t) => {
    // The body is green, and the canvas has text inputs and nothing below the button.
    const [free] = await t.colors([390, 5]);
    equal("color where nothing is", free, [0, 128, 0]);
    await t.notBlank();
  }, { only: "cpu", query: "&above" }],
  ...accessCases(equal),
];

const { origin, close } = await serve(build());
// Linux CI has no physical GPU. Exercise real WebGPU commands on Chromium's
// SwiftShader adapter instead of silently falling back to WebGL.
const browser = await chromium.launch({
  channel: "chromium",
  args: process.platform === "linux" ? [
    // Use the same software implementation for shared canvas images and Dawn.
    // https://issues.chromium.org/issues/575926500
    "--enable-unsafe-webgpu", "--use-angle=swiftshader", "--enable-unsafe-swiftshader",
    "--use-vulkan=swiftshader", "--enable-features=Vulkan",
  ] : [],
});
let failed = 0;
try {
  for (const backend of ["cpu", "webgl2", "webgpu"]) {
    const gpu = backend === "cpu" ? "" : "&gpu";
    const run = async ([name, steps, options = {}]) => {
      if (options.only && options.only !== backend || only && !name.includes(only)) return;
      const [width, height] = options.viewport ?? [700, 500];
      const context = await browser.newContext({
        viewport: { width, height }, deviceScaleFactor: 2, hasTouch: options.touch,
        permissions: ["clipboard-read", "clipboard-write"],
      });
      const errors = [];
      try {
        const page = await context.newPage();
        page.on("pageerror", (error) => errors.push(String(error)));
        page.on("console", (message) => {
          if (message.type() === "error") errors.push(message.text());
        });
        await page.addInitScript(instrument, { adapter: backend === "webgpu" });
        await page.goto(`${origin}/?view=${options.view ?? "form"}${gpu}${options.query ?? ""}`);
        await page.waitForFunction(() => window.page && seen.frames > 0, null,
          { polling: 20, timeout: 10_000 });
        equal("backend", await page.evaluate(() => page.drawn), gpu ? "gpu" : "cpu");
        if (backend === "webgpu") {
          equal("WebGPU device", await page.evaluate(() => seen.devices.length > 0), true);
          // A submit is not a present. Let the compositor see the first image
          // before a test captures pixels or starts changing the canvas size.
          await page.evaluate(async () => {
            await seen.devices.at(-1).queue.onSubmittedWorkDone();
            await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
          });
        }
        await steps(new Check(page, backend));
        if (errors.length) throw new Error("errors in the console");
        console.log(`ok    ${backend}: ${name}`);
      } catch (error) {
        failed++;
        if (errors.length) console.log(errors.join("\n"));
        console.log(`FAIL  ${backend}: ${name}\n      ${error.message}`);
      } finally {
        await context.close();
      }
    };
    if (tree) {
      // Shows what a view is for a screen reader, and checks nothing.
      if (backend !== "cpu") break;
      const page = await browser.newPage({ viewport: { width: 1100, height: 900 } });
      page.on("console", (message) => console.log(message.text()));
      await page.goto(`${origin}/?view=${tree}&size=1000x800`);
      await page.waitForTimeout(700);
      const all = await new Check(page, backend).tree();
      console.log(all.filter((node) => node.role !== "InlineTextBox")
        .map((node) => node.text).join("\n"));
      break;
    }
    // The clipboard is one for all pages, so only cases that say so run at the same time.
    for (const one of cases) if (!one[2]?.together) await run(one);
    const rest = cases.filter((one) => one[2]?.together);
    await Promise.all(Array.from({ length: 4 }, async () => {
      while (rest.length) await run(rest.shift());
    }));
  }
  if (!only && !tree) {
    // The same page from each backend. Nothing moves in it.
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
    const all = [];
    for (const gpu of ["", "&gpu"]) {
      await page.goto(`${origin}/?view=dashboard&size=1260x760${gpu}`);
      await page.waitForFunction(() => window.page, null, { timeout: 15_000 });
      equal("dashboard backend", await page.evaluate(() => page.drawn), gpu ? "gpu" : "cpu");
      await page.waitForTimeout(1000);
      all.push((await page.screenshot()).toString("base64"));
    }
    const [most, many] = await page.evaluate(async (all) => {
      const [a, b] = await Promise.all(all.map(async (picture) => {
        const image = new Image();
        image.src = `data:image/png;base64,${picture}`;
        await image.decode();
        const canvas = new OffscreenCanvas(image.width, image.height);
        const context = canvas.getContext("2d");
        context.drawImage(image, 0, 0);
        return context.getImageData(0, 0, image.width, image.height).data;
      }));
      const apart = a.map((v, i) => Math.abs(v - b[i]));
      return [apart.reduce((x, y) => Math.max(x, y)), apart.filter((v) => v > 2).length];
    }, all);
    const agree = many < 100;
    console.log(`${agree ? "ok   " : "FAIL "} cpu and gpu differ by at most ${most} of 255, `
      + `and ${many} values by more than 2`);
    if (!agree) failed++;
    await page.close();
  }
  if (pictures) {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
    for (const name of ["web_dashboard.html", "web_dashboard.html?gpu", "web_hud.html"]) {
      await page.goto(`${origin}/${name}`);
      await page.waitForTimeout(1500);
      await page.screenshot({ path: join(pictures, `${name.replace(/\.html\??/, "-")}.png`) });
    }
  }
} finally {
  await browser.close();
  close();
}
if (failed) process.exit(1);
