// Compile eligible library boundaries in a disposable copy of the Cargo graph.
import { execFileSync } from "node:child_process";
import {
    copyFileSync,
    mkdirSync,
    mkdtempSync,
    readFileSync,
    readdirSync,
    rmSync,
    symlinkSync,
    writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join, relative, resolve } from "node:path";

const target = "wasm32-unknown-unknown";
const cargo = () => process.env.RXUI_CARGO ?? "cargo";

function metadata(root, manifest, args, locked) {
    const flags = [];
    for (let i = 0; i < args.length; i++) {
        const arg = args[i];
        if (arg === "--features" || arg === "-F") flags.push(arg, args[++i]);
        else if (["--all-features", "--no-default-features"].includes(arg) || arg.startsWith("--features="))
            flags.push(arg);
    }
    const result = execFileSync(
        cargo(),
        [
            "metadata",
            "--format-version=1",
            "--filter-platform",
            target,
            "--manifest-path",
            manifest,
            locked ? "--locked" : "--offline",
            ...flags,
        ],
        { cwd: root, maxBuffer: 64 * 1024 * 1024 },
    );
    return JSON.parse(result);
}

// Use package IDs throughout. A renamed import, an unrelated workspace member
// or a build dependency with the same name must not select the wrong library.
export function dependencies({ packages, resolve, workspace_root }) {
    const byId = new Map(packages.map(pkg => [pkg.id, pkg]));
    const nodes = new Map(resolve.nodes.map(node => [node.id, node]));
    const seen = new Set();
    const libraries = [];
    const visit = id => {
        if (seen.has(id)) return;
        seen.add(id);
        const pkg = byId.get(id);
        if (pkg.targets.some(t => t.kind.includes("proc-macro"))) return;
        const lib = pkg.targets.find(t => t.kind.includes("lib") || t.kind.includes("rlib"));
        if (
            id !== resolve.root &&
            !pkg.source &&
            lib &&
            pkg.manifest_path.startsWith(workspace_root + "/") &&
            lib.src_path.startsWith(dirname(pkg.manifest_path) + "/") &&
            !pkg.targets.some(t => t.kind.includes("custom-build")) &&
            !pkg.dependencies.some(d => d.name === "wasm-bindgen")
        )
            libraries.push({ pkg, file: lib.src_path });
        for (const dep of nodes.get(id).deps) {
            if (dep.dep_kinds.some(k => k.kind === null)) visit(dep.pkg);
        }
    };
    if (!resolve.root) throw new Error("Choose a package manifest for partitioning");
    visit(resolve.root);
    const bindgen = packages.filter(pkg => seen.has(pkg.id) && pkg.name === "wasm-bindgen");
    if (bindgen.length !== 1) throw new Error("Expected one wasm-bindgen version in the target graph");
    return { libraries, version: bindgen[0].version };
}

// Copy the lockfile and modified paths. Everything else is read from the
// original tree. Never open a link for writing, even for a nested module.
function mirror(src, dest, changes) {
    mkdirSync(dest);
    for (const entry of readdirSync(src)) {
        if ([".git", "target", "node_modules"].includes(entry)) continue;
        const file = join(src, entry);
        const out = join(dest, entry);
        if (changes.has(file)) writeFileSync(out, changes.get(file), { flag: "wx" });
        else if (entry === "Cargo.lock") copyFileSync(file, out);
        else if ([...changes.keys()].some(path => path.startsWith(file + "/"))) mirror(file, out, changes);
        else symlinkSync(file, out);
    }
}

// The remapping flag participates in Cargo's crate hashes. Keep it stable
// across serial builds. Concurrent builds must never reuse an occupied path.
function scratchDir() {
    const path = join(process.env.RAMTMP || tmpdir(), "rxui-partition");
    try {
        mkdirSync(path, { mode: 0o700 });
        return path;
    } catch (error) {
        if (error.code !== "EEXIST") throw error;
        return mkdtempSync(path + "-");
    }
}

export function buildPartition({ root, args, stage, input, env, manifest }) {
    const manifestPath = resolve(root, manifest);
    const graph = metadata(root, manifestPath, args, true);
    const workspace = graph.workspace_root;
    if (!manifestPath.startsWith(workspace + "/")) throw new Error("Expected a workspace package manifest");
    const build = [...args];
    const dir = build.indexOf("--target-dir");
    const targetDir = dir === -1 ? graph.target_directory : resolve(root, build.splice(dir, 2)[1]);
    const artifact = relative(targetDir, resolve(root, input));
    if (!artifact.startsWith(target + "/") || !artifact.endsWith(".wasm"))
        throw new Error("Expected a wasm32 artifact in the Cargo target directory");
    if (build.some(arg => arg.startsWith("--manifest-path") || arg.startsWith("--target-dir")))
        throw new Error("Pass the manifest through partition and use a separate --target-dir argument");
    const { libraries, version } = dependencies(graph);
    const changes = new Map();
    const selected = [];
    const rejected = {};
    if (!libraries.length) return { selected, rejected };
    const probe = execFileSync(
        cargo(),
        [
            "run",
            "--release",
            "--locked",
            "--quiet",
            "--manifest-path",
            join(import.meta.dirname, "Cargo.toml"),
            "--",
            "--partition",
            ...libraries.map(l => l.file),
        ],
        { maxBuffer: 32 * 1024 * 1024 },
    );
    for (const [file, { bindings, reason }] of Object.entries(JSON.parse(probe))) {
        const key = relative(workspace, file);
        if (!bindings) {
            rejected[key] = reason;
            continue;
        }
        const { pkg } = libraries.find(l => dirname(l.file) === dirname(file));
        changes.set(file, bindings);
        changes.set(
            pkg.manifest_path,
            readFileSync(pkg.manifest_path, "utf8") +
                `\n[dependencies.wasm-bindgen]\nversion = "=${version}"\n`,
        );
        selected.push(key);
    }
    if (!selected.length) return { selected, rejected };
    const scratch = scratchDir();
    try {
        const copy = join(scratch, basename(workspace));
        mirror(workspace, copy, changes);
        // Preserve sibling path dependencies such as ../rxui without copying
        // the surrounding checkout or any of its build outputs.
        const siblings = new Set();
        for (const pkg of graph.packages) {
            if (!pkg.manifest_path.startsWith(workspace + "/")) continue;
            for (const dep of pkg.dependencies) {
                if (!dep.path) continue;
                const [up, name] = relative(workspace, dep.path).split("/");
                if (up === ".." && name && name !== "..") siblings.add(name);
            }
        }
        for (const name of siblings) symlinkSync(join(dirname(workspace), name), join(scratch, name));
        const stagedManifest = join(copy, relative(workspace, manifestPath));
        const staged = metadata(copy, stagedManifest, args, false);
        const sources = new Set(graph.packages.map(p => p.id));
        if (staged.packages.some(p => p.source && !sources.has(p.id)))
            throw new Error("Partition changed a locked dependency");
        const output = join(scratch, "artifacts");
        // Rust panic locations in sibling dependencies can embed the random
        // build directory in the final JS data segment.
        const flags = "CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS";
        env = { ...env, [flags]: env[flags] + " --remap-path-prefix=" + scratch + "=.." };
        if (!build.includes("--locked")) build.push("--locked");
        execFileSync(
            cargo(),
            [...build, "--manifest-path", stagedManifest, "--offline", "--target-dir", output],
            { cwd: copy, env, stdio: "inherit" },
        );
        const wasm = join(stage, "partition.wasm");
        copyFileSync(join(output, artifact), wasm);
        return { selected, rejected, wasm };
    } finally {
        rmSync(scratch, { recursive: true, force: true });
    }
}
