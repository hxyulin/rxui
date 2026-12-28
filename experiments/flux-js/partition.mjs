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

import { cargo, featureArgs, library, metadata, target } from "./cargo-module.mjs";

const cratesIO = "registry+https://github.com/rust-lang/crates.io-index";
const normal = edge => edge.dep_kinds.some(k => k.kind === null);

// Pass local libraries and explicitly selected sidecars to Flux. Cargo has already selected the
// target, feature set and extern name for each renamed dependency.
export function importGraph({ packages, resolve }, approved = new Set()) {
    const roots = new Map();
    for (const pkg of packages) {
        if (pkg.source && !approved.has(pkg.id)) continue;
        const lib = library(pkg);
        if (lib) roots.set(pkg.id, lib.src_path);
    }
    return edgesForRoots(resolve.nodes, roots);
}

function edgesForRoots(nodes, roots) {
    const graph = Object.create(null);
    for (const node of nodes) {
        if (!roots.has(node.id)) continue;
        const deps = Object.create(null);
        for (const edge of node.deps) {
            if (roots.has(edge.pkg) && normal(edge)) deps[edge.name] = roots.get(edge.pkg);
        }
        graph[roots.get(node.id)] = deps;
    }
    return graph;
}

export const ropey = {
    name: "ropey",
    version: "1.6.1",
    features: ["simd"],
    moduleTree: true,
    imports: ["str_indices", "smallvec"],
};

function patternEditions(graph, edges) {
    const editions = Object.create(null);
    for (const pkg of graph.packages) {
        const lib = library(pkg);
        if (!lib || !edges[lib.src_path]) continue;
        const edition = lib.edition ?? pkg.edition;
        if (edition && edition !== "2024") editions[lib.src_path] = edition;
    }
    return ["--editions", JSON.stringify(editions)];
}

// Only a locked crates.io package with the expected build configuration can
// opt in. Resolve aliases through the same Cargo edges as local libraries.
export function sidecarImports(graph, adapters) {
    const approved = new Set();
    const registry = Object.create(null);
    const trees = [];
    const references = Object.create(null);
    const files = Object.create(null),
        features = Object.create(null);
    const nodes = new Map(graph.resolve.nodes.map(n => [n.id, n]));
    function lockedPackage(adapter, parent) {
        const pkg = graph.packages.find(
            p =>
                p.name === adapter.name &&
                p.version === adapter.version &&
                p.source === cratesIO &&
                nodes.has(p.id) &&
                (!parent || parent.deps.some(edge => edge.pkg === p.id && normal(edge))),
        );
        if (!pkg) throw new Error("Missing locked crates.io package " + adapter.name + "@" + adapter.version);
        const flags = nodes.get(pkg.id).features.toSorted();
        if (JSON.stringify(flags) !== JSON.stringify(adapter.features.toSorted()))
            throw new Error("Unexpected features for " + pkg.name + ": " + flags.join(", "));
        return pkg;
    }
    for (const adapter of adapters) {
        const pkg = lockedPackage(adapter);
        // Generated tables must agree with the dependency used by this
        // package, even if a second version is present in the workspace.
        for (const dependency of adapter.dependencies ?? []) lockedPackage(dependency, nodes.get(pkg.id));
        for (const edge of nodes.get(pkg.id).deps) {
            if (!normal(edge) || !adapter.imports?.includes(edge.name)) continue;
            const dep = graph.packages.find(p => p.id === edge.pkg);
            if (dep?.source !== cratesIO || dep.targets.some(t => t.kind.includes("custom-build"))) continue;
            const lib = library(dep);
            if (!lib) continue;
            approved.add(dep.id);
            registry[lib.src_path] = null;
        }
        const root = library(pkg)?.src_path;
        if (!root) throw new Error("Missing library for " + pkg.name);
        if (files[root] || trees.includes(root)) throw new Error("Duplicate sidecar for " + pkg.name);
        approved.add(pkg.id);
        if (adapter.moduleTree) {
            if (adapter.path) throw new Error("Cannot combine a module tree and a sidecar for " + pkg.name);
            trees.push(root);
            if (adapter.discoverReference) references[root] = dirname(pkg.manifest_path);
            registry[root] = null;
        } else files[root] = resolve(adapter.path);
    }
    const edges = importGraph(graph, approved);
    for (const pkg of graph.packages) {
        const src = library(pkg)?.src_path;
        if (src && edges[src]) features[src] = nodes.get(pkg.id).features;
    }
    return [
        "--imports",
        JSON.stringify(edges),
        "--sidecars",
        JSON.stringify(files),
        "--features",
        JSON.stringify(features),
        "--registry",
        JSON.stringify(registry),
        ...patternEditions(graph, edges),
        "--module-trees",
        JSON.stringify(trees),
        "--references",
        JSON.stringify(references),
    ];
}

const unicodePolicies = [
    { name: "unicode-ident", version: "1.0.27", features: [], moduleTree: true },
    { name: "unicode-properties", version: "0.1.5", features: ["emoji"], moduleTree: true },
];

// Only the older source linker discovers reference functions from these versions.
const policies = [
    ropey,
    ...unicodePolicies,
    ...["2.8.3", "2.8.4"].map(version => ({
        name: "memchr",
        version,
        features: ["alloc", "default", "std"],
        moduleTree: true,
        discoverReference: true,
    })),
];

// Follow normal library edges from this manifest. The linker opens a file only
// when a live Rust import needs it. Adapters declare the imports they retain.
export function moduleImports(graph) {
    const packages = new Map(graph.packages.map(p => [p.id, p]));
    const nodes = new Map(graph.resolve.nodes.map(n => [n.id, n]));
    const roots = new Map();
    const registry = Object.create(null);
    const trees = [];
    const references = Object.create(null);
    const features = Object.create(null);
    function visit(id) {
        if (roots.has(id)) return;
        const pkg = packages.get(id),
            node = nodes.get(id);
        if (!pkg || !node) return;
        const lib =
            library(pkg) ?? (id === graph.resolve.root && pkg.targets.find(t => t.kind.includes("bin")));
        if (!lib) return;
        const src = lib.src_path;
        const flags = node.features ?? [];
        let imports;
        if (pkg.source) {
            if (pkg.source !== cratesIO || pkg.targets.some(t => t.kind.includes("custom-build"))) return;
            registry[src] = null;
            const choices = policies.filter(a => a.name === pkg.name);
            if (choices.length) {
                const adapter = choices.find(
                    a =>
                        a.version === pkg.version &&
                        JSON.stringify(flags.toSorted()) === JSON.stringify(a.features.toSorted()),
                );
                if (adapter) {
                    imports = adapter.imports ?? [];
                    trees.push(src);
                    if (adapter.discoverReference) references[src] = dirname(pkg.manifest_path);
                } else {
                    registry[src] =
                        `Unsupported version or features for ${pkg.name}@${pkg.version} [${flags.join(", ")}]`;
                }
            }
        }
        roots.set(id, src);
        features[src] = flags;
        if (registry[src]) return;
        for (const edge of node.deps)
            if (normal(edge) && (!imports || imports.includes(edge.name))) visit(edge.pkg);
    }
    if (!graph.resolve.root) throw new Error("Choose a package manifest for module imports");
    visit(graph.resolve.root);
    const edges = edgesForRoots(graph.resolve.nodes, roots);
    return [
        "--imports",
        JSON.stringify(edges),
        "--sidecars",
        "{}",
        "--features",
        JSON.stringify(features),
        "--registry",
        JSON.stringify(registry),
        ...patternEditions(graph, edges),
        "--module-trees",
        JSON.stringify(trees),
        "--references",
        JSON.stringify(references),
    ];
}

// A real library target can use Flux's crate graph directly. Continue to
// preprocess partial source trees and dependencies with a storage policy.
export function directModule(graph, source) {
    const root = graph.packages.find(p => p.id === graph.resolve.root);
    if (!root || library(root)?.src_path !== source) return false;
    const packages = new Map(graph.packages.map(p => [p.id, p]));
    const nodes = new Map(graph.resolve.nodes.map(n => [n.id, n]));
    const pending = new Set([root.id]);
    for (const id of pending) {
        const pkg = packages.get(id),
            node = nodes.get(id);
        if (
            !node ||
            !pkg ||
            !library(pkg) ||
            pkg.targets.some(t => t.kind.includes("custom-build") || t.kind.includes("proc-macro"))
        )
            return false;
        if (pkg.source) {
            if (pkg.source !== cratesIO) return false;
            if (pkg.name === ropey.name) {
                const features = (node.features ?? []).toSorted().join(",");
                if (
                    pkg.version !== ropey.version ||
                    !["simd", "cr_lines,default,simd,unicode_lines"].includes(features)
                )
                    return false;
            } else {
                const choices = unicodePolicies.filter(p => p.name === pkg.name);
                if (
                    choices.length &&
                    !choices.some(
                        p =>
                            p.version === pkg.version &&
                            p.features.join(",") === (node.features ?? []).toSorted().join(","),
                    )
                )
                    return false;
            }
        }
        for (const edge of node.deps) if (normal(edge)) pending.add(edge.pkg);
    }
    return true;
}

export function modulePlan(source, manifest, args = [], adapters = []) {
    if (!manifest || adapters.length) return { args: cargoImports(manifest, args, adapters) };
    const graph = metadata(dirname(manifest), resolve(manifest), args, true);
    if (process.env.RXUI_FLUXC && directModule(graph, resolve(source))) return { metadata: graph };
    return { args: moduleImports(graph) };
}

export function cargoImports(manifest, args = [], adapters = []) {
    if (!manifest) {
        if (adapters.length) throw new Error("Sidecars require a package manifest");
        return [];
    }
    const graph = metadata(dirname(manifest), resolve(manifest), args, true);
    if (adapters.length || featureArgs(args).length) return sidecarImports(graph, adapters);
    const edges = importGraph(graph);
    return ["--imports", JSON.stringify(edges), ...patternEditions(graph, edges)];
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
        const lib = library(pkg);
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
    const linked = {};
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
            "--imports",
            JSON.stringify(importGraph(graph)),
            "--partition",
            ...libraries.map(l => l.file),
        ],
        { maxBuffer: 32 * 1024 * 1024 },
    );
    for (const [file, { bindings, reason, imports, owner }] of Object.entries(JSON.parse(probe))) {
        const key = relative(workspace, file);
        if (!bindings) {
            rejected[key] = reason;
            continue;
        }
        const { pkg } = libraries.find(l => l.file === owner);
        changes.set(file, bindings);
        changes.set(
            pkg.manifest_path,
            readFileSync(pkg.manifest_path, "utf8") +
                `\n[dependencies.wasm-bindgen]\nversion = "=${version}"\n`,
        );
        if (imports?.length) linked[key] = imports.map(file => relative(workspace, file));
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
        if (!build.includes("--offline")) build.push("--offline");
        execFileSync(cargo(), [...build, "--manifest-path", stagedManifest, "--target-dir", output], {
            cwd: copy,
            env,
            stdio: "inherit",
        });
        const wasm = join(stage, "partition.wasm");
        copyFileSync(join(output, artifact), wasm);
        return { selected, rejected, linked, wasm };
    } finally {
        rmSync(scratch, { recursive: true, force: true });
    }
}
