// Measures pages in headless Chromium on the GPU of this computer.
//
//   node measure.mjs [--start] [--frames] [--access] [--scale 2] <name>=<folder>:<backend>[,<backend>] ...
//
// A folder comes from `build` in build.mjs. A backend is cpu, webgl2 or webgpu. Start is the time
// from the request of the page to the end of the first frame. Frames are measured with 60 changes
// per second: `script` is the time in the program per frame, and `all` the CPU time of all
// processes of the browser, with its GPU process. Access changes labels of 1,000 without the
// invisible elements, with them, and with a browser that gives its tree to a screen reader. `most`
// is then the longest script of a frame.
import { readFileSync } from "node:fs";
import { brotliCompressSync, gzipSync } from "node:zlib";
import { join } from "node:path";
import { chromium } from "playwright-core";
import { serve } from "./build.mjs";

const args = process.argv.slice(2);
const flag = (name) => {
  const at = args.indexOf(name);
  return at >= 0 && args.splice(at, 1).length > 0;
};
const value = (name, other) => {
  const at = args.indexOf(name);
  return at < 0 ? other : args.splice(at, 2)[1];
};
const wants = { start: flag("--start"), frames: flag("--frames"), access: flag("--access") };
const scale = Number(value("--scale", 2));
const WARM = 60, FRAMES = 180, STARTS = 9;
const LOADS = [
  ["one label", "labels", "1100x520", 1],
  ["400 labels", "labels", "1100x520", 400],
  ["list", "list", "1100x520", 0],
  ["large list", "list", "1920x1080", 0],
];

const ACCESS = ["silent", "elements", "read"].flatMap((access) => [
  [`${access}: 1 of 1,000`, "many", "1100x620", 1, access],
  [`${access}: 1,000 of 1,000`, "many", "1100x620", 1000, access],
]);

function instrument({ adapter }) {
  const seen = { first: 0, work: 0, most: 0, ends: 0 };
  window.seen = seen;
  const wrap = (type, name, make) => {
    if (type) type.prototype[name] = make(type.prototype[name]);
  };
  const drawn = (original) => function (...args) {
    const result = original.apply(this, args);
    seen.first ||= performance.now();
    return result;
  };
  wrap(CanvasRenderingContext2D, "putImageData", drawn);
  wrap(window.GPUQueue, "submit", drawn);
  wrap(WebGL2RenderingContext, "drawArraysInstanced", drawn);
  wrap(window.GPU, "requestAdapter", (original) => async function (...args) {
    return adapter ? original.apply(this, args) : null;
  });
  const request = window.requestAnimationFrame;
  window.requestAnimationFrame = (run) => request.call(window, (time) => {
    const start = performance.now();
    run(time);
    const took = performance.now() - start;
    seen.work += took;
    seen.most = Math.max(seen.most, took);
    seen.ends++;
  });
}
const median = (list) => list.sort((a, b) => a - b)[Math.floor(list.length / 2)];

for (const arg of args) {
  const [, name, folder, backends] = arg.match(/^(.+?)=(.+):([a-z0-9,]+)$/);
  const wasm = readFileSync(join(folder, "web_check_bg.wasm"));
  const js = readFileSync(join(folder, "web_check.js"));
  const kb = (compress) => ((compress(wasm).length + compress(js).length) / 1000).toFixed(0);
  console.log(`${name}: ${kb((v) => v)} KB, gzip ${kb((v) => gzipSync(v, { level: 9 }))} KB, `
    + `brotli ${kb((v) => brotliCompressSync(v))} KB`);
  const { origin, close } = await serve(folder);
  const browser = await chromium.launch({ channel: "chromium" });
  try {
    const devtools = await browser.newBrowserCDPSession();
    const cpu = async () => {
      const { processInfo } = await devtools.send("SystemInfo.getProcessInfo");
      return processInfo.reduce((sum, process) => sum + process.cpuTime, 0) * 1e3;
    };
    for (const backend of backends.split(",")) {
      // A new context has no cached code.
      const open = async (view, size, access) => {
        const [width, height] = size.split("x").map(Number);
        const context = await browser.newContext(
          { viewport: { width: width + 40, height: height + 80 }, deviceScaleFactor: scale });
        const page = await context.newPage();
        page.on("pageerror", (error) => console.log(String(error)));
        await page.addInitScript(instrument, { adapter: backend === "webgpu" });
        const gpu = backend === "cpu" ? "" : "&gpu";
        await page.goto(`${origin}/?view=${view}&size=${size}${gpu}`
          + (access === "silent" ? "&silent" : ""));
        await page.waitForFunction(() => window.page && seen.first, null, { timeout: 20_000 });
        if (access === "read") {
          const reader = await context.newCDPSession(page);
          await reader.send("Accessibility.enable");
          await reader.send("Accessibility.getFullAXTree");
        }
        return page;
      };
      const row = [];
      if (wants.start) {
        const starts = [];
        for (let i = 0; i <= STARTS; i++) {
          const page = await open("labels", "1100x520");
          // The first one starts processes of the browser too.
          if (i) starts.push(await page.evaluate(() => seen.first));
          await page.context().close();
        }
        row.push(`start ${median(starts).toFixed(0)} ms`);
      }
      const loads = [...wants.frames ? LOADS : [], ...wants.access ? ACCESS : []];
      for (const [title, view, size, count, access] of loads) {
        const page = await open(view, size, access);
        // One change in each frame. The host draws it in the next one.
        const run = (from, frames) => page.evaluate(([count, from, frames]) =>
          new Promise((done) => {
            const canvas = document.getElementById("rxui");
            const box = canvas.getBoundingClientRect();
            let t = from;
            Object.assign(seen, { work: 0, most: 0, ends: 0 });
            const start = performance.now();
            const step = () => {
              if (t === from + frames) {
                return done([seen.work / frames, (performance.now() - start) / frames, seen.most]);
              }
              t++;
              if (count) {
                page.change(t, count);
              } else {
                canvas.dispatchEvent(new WheelEvent("wheel", { deltaY: 8, bubbles: true,
                  cancelable: true, clientX: box.x + 100, clientY: box.y + 100 }));
              }
              requestAnimationFrame(step);
            };
            requestAnimationFrame(step);
          }), [count, from, frames]);
        await run(0, WARM);
        const before = await cpu();
        const [work, interval, most] = await run(WARM, FRAMES);
        const all = (await cpu() - before) / FRAMES;
        row.push(`${title} ${work.toFixed(2)} + ${all.toFixed(2)}`
          + (access ? `, most ${most.toFixed(1)}` : "")
          + (interval > 17.5 ? ` (${interval.toFixed(1)} ms apart)` : ""));
        await page.context().close();
      }
      if (row.length) console.log(`  ${backend}: ${row.join(" | ")}`);
    }
  } finally {
    await browser.close();
    close();
  }
}
