// Compile a Cargo library directly. This path never preprocesses Rust source.
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";

export const target = "wasm32-unknown-unknown";
export const library = pkg => pkg.targets.find(t => t.kind.includes("lib") || t.kind.includes("rlib"));
export const cargo = () => process.env.RXUI_CARGO ?? "cargo";

export function featureArgs(args) {
    const flags = [];
    for (let i = 0; i < args.length; i++) {
        const arg = args[i];
        if (arg === "--features" || arg === "-F") flags.push(arg, args[++i]);
        else if (["--all-features", "--no-default-features"].includes(arg) || arg.startsWith("--features="))
            flags.push(arg);
    }
    return flags;
}

export function metadata(root, manifest, args, locked) {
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
            ...featureArgs(args),
        ],
        { cwd: root, maxBuffer: 64 * 1024 * 1024 },
    );
    return JSON.parse(result);
}

export function emitCargoModule(source, output, graph) {
    const compiler = process.env.RXUI_FLUXC ?? "fluxc";
    try {
        execFileSync(
            compiler,
            [
                "build",
                "--emit",
                "js",
                "--crate-type",
                "lib",
                "--cargo-metadata",
                "-",
                "-o",
                resolve(output),
                resolve(source),
            ],
            { input: JSON.stringify(graph), stdio: ["pipe", "inherit", "inherit"] },
        );
    } catch (error) {
        if (error.code !== "ENOENT") throw error;
        throw new Error(
            `Could not start ${compiler}. Set RXUI_FLUXC to a fluxc build with JavaScript support.`,
            { cause: error },
        );
    }
}

// A dedicated engine manifest needs no linker policies or fallback.
export function compileCargoModule(manifest, output, args = []) {
    const path = resolve(manifest);
    const graph = metadata(dirname(path), path, args, true);
    const root = graph.packages.find(p => p.id === graph.resolve.root);
    const lib = root && library(root);
    if (!lib) throw new Error("Expected a Cargo library in " + path);
    emitCargoModule(lib.src_path, output, graph);
}
