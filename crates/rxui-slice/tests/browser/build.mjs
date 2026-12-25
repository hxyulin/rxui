// Builds the pages of the slice and serves them on this computer only.
import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, readFileSync } from "node:fs";
import { createServer } from "node:http";
import { extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const root = resolve(here, "../../../..");
const cargo = process.env.RXUI_CARGO ?? "cargo";

/** Builds the pages into a new folder in `target` and returns it. */
export function build({ features = "webgl", release = false, name = "slice-web" } = {}) {
  const target = resolve(root, process.env.CARGO_TARGET_DIR ?? "target");
  const run = (command, ...args) =>
    execFileSync(command, args, { cwd: root, stdio: ["ignore", "inherit", "inherit"] });
  const examples = ["web_check", "web_dashboard", "web_hud"];
  run(cargo, "build", "-p", "rxui-slice", "--no-default-features", "--features", `web,${features}`,
    ...examples.flatMap((example) => ["--example", example]),
    "--target", "wasm32-unknown-unknown", "--locked", ...(release ? ["--release"] : []));
  // The tool must have the version of the crate.
  const version = readFileSync(join(root, "Cargo.lock"), "utf8")
    .match(/name = "wasm-bindgen"\nversion = "(.+)"/)[1];
  const tools = join(target, "web-tools");
  const fits = (tool) => {
    try {
      return execFileSync(tool, ["--version"], { encoding: "utf8" }).includes(` ${version}`);
    } catch {
      return false;
    }
  };
  let bindgen = ["wasm-bindgen", join(tools, "bin/wasm-bindgen")].find(fits);
  if (!bindgen) {
    run(cargo, "install", "wasm-bindgen-cli", "--version", version, "--locked", "--force",
      "--root", tools);
    bindgen = join(tools, "bin/wasm-bindgen");
  }
  const out = join(target, name);
  const profile = release ? "release" : "debug";
  for (const example of examples) {
    run(bindgen, "--target", "web", "--no-typescript", "--out-dir", out,
      join(target, "wasm32-unknown-unknown", profile, "examples", `${example}.wasm`));
  }
  copyFileSync(join(here, "index.html"), join(out, "index.html"));
  for (const page of ["web_dashboard.html", "web_hud.html"]) {
    copyFileSync(join(here, "../../examples", page), join(out, page));
  }
  return out;
}

/** Serves the files of a folder. Returns the address and a function that ends it. */
export async function serve(folder, port = 0) {
  const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" };
  const server = createServer((request, response) => {
    const name = new URL(request.url, "http://localhost").pathname.slice(1) || "index.html";
    const file = join(folder, name);
    if (!types[extname(name)] || name.includes("/") || !existsSync(file)) {
      response.writeHead(404).end();
      return;
    }
    response.writeHead(200, {
      "content-type": types[extname(name)],
      // Browsers then have an exact clock.
      "cross-origin-opener-policy": "same-origin",
      "cross-origin-embedder-policy": "require-corp",
    }).end(readFileSync(file));
  });
  await new Promise((listening) => server.listen(port, "127.0.0.1", listening));
  return { origin: `http://127.0.0.1:${server.address().port}`, close: () => server.close() };
}
