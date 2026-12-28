import assert from "node:assert/strict";
import { dirname } from "node:path";
import test from "node:test";
import {
    dependencies,
    directModule,
    importGraph,
    moduleImports,
    sidecarImports,
    ropey,
} from "./partition.mjs";

function graph() {
    const packages = [],
        nodes = [];
    function pkg(id, deps = [], kind = "lib") {
        packages.push({
            id,
            name: id.split("@")[0],
            version: id.split("@")[1],
            manifest_path: `/app/${id}/Cargo.toml`,
            dependencies: [],
            targets: [{ kind: [kind], src_path: `/app/${id}/src/lib.rs` }],
        });
        nodes.push({
            id,
            deps: deps.map(([pkg, kind = null]) => ({ pkg, name: "alias", dep_kinds: [{ kind }] })),
        });
    }
    pkg("editor", [["facade"], ["wasm-bindgen@1"], ["test", "dev"], ["builder", "build"], ["derive"]]);
    pkg("wasm-bindgen@1");
    packages.at(-1).source = "registry";
    pkg("facade", [["model@1"], ["model@1"]]);
    pkg("model@1");
    pkg("model@2");
    pkg("builder");
    pkg("test");
    pkg("derive", [["macro-helper"]], "proc-macro");
    pkg("macro-helper");
    return { packages, resolve: { root: "editor", nodes }, workspace_root: "/app" };
}

test("partitioning follows renamed target dependencies by package ID exactly once", () => {
    const plan = dependencies(graph());
    assert.deepEqual(
        plan.libraries.map(l => l.pkg.id),
        ["facade", "model@1"],
    );
    assert.equal(plan.version, "1");
});

test("custom build scripts and sources outside the workspace stay in Cargo", () => {
    const input = graph();
    input.packages.find(p => p.id === "facade").targets.push({ kind: ["custom-build"] });
    input.packages.find(p => p.id === "model@1").targets[0].src_path = "/app-sibling/src/lib.rs";
    assert.deepEqual(dependencies(input).libraries, []);
    input.resolve.root = null;
    assert.throws(() => dependencies(input), /package manifest/);
});

test("imports use Cargo extern names and exclude registry, build, dev and proc-macro edges", () => {
    const input = graph();
    for (const edge of input.resolve.nodes[0].deps) if (edge.pkg !== "facade") edge.name = edge.pkg;
    const links = importGraph(input);
    assert.deepEqual({ ...links["/app/editor/src/lib.rs"] }, { alias: "/app/facade/src/lib.rs" });
    assert.deepEqual({ ...links["/app/facade/src/lib.rs"] }, { alias: "/app/model@1/src/lib.rs" });
    assert(!("/app/derive/src/lib.rs" in links));
});

test("a sidecar is scoped to a locked registry package and exact features", () => {
    const input = graph();
    const pkg = input.packages.find(p => p.id === "model@1");
    pkg.source = "registry+https://github.com/rust-lang/crates.io-index";
    for (const node of input.resolve.nodes) node.features = node.id === pkg.id ? ["simd"] : [];
    const spec = { name: "model", version: "1", features: ["simd"], path: "/adapters/model.rs" };
    const [, edges, , paths] = sidecarImports(input, [spec]);
    assert.equal(JSON.parse(edges)["/app/facade/src/lib.rs"].alias, "/app/model@1/src/lib.rs");
    assert.deepEqual(JSON.parse(paths), { "/app/model@1/src/lib.rs": spec.path });
    assert.throws(() => sidecarImports(input, [spec, spec]), /Duplicate/);
    assert.throws(() => sidecarImports(input, [{ ...spec, features: [] }]), /features/);
    assert.throws(() => sidecarImports(input, [{ ...spec, version: "2" }]), /Missing locked/);
    assert.equal(importGraph(input)["/app/facade/src/lib.rs"].alias, undefined);
});

test("generated data follows the selected package's own dependency edge", () => {
    const input = graph();
    for (const pkg of input.packages.filter(p => p.name === "model" || p.name === "facade"))
        pkg.source = "registry+https://github.com/rust-lang/crates.io-index";
    for (const node of input.resolve.nodes) node.features = [];
    const dep = { name: "model", version: "1", features: [] };
    const spec = {
        name: "facade",
        version: undefined,
        features: [],
        path: "/adapters/facade.rs",
        dependencies: [dep],
    };
    const [, edges] = sidecarImports(input, [spec]);
    assert(!("/app/model@1/src/lib.rs" in JSON.parse(edges)));
    dep.version = "2";
    assert.throws(() => sidecarImports(input, [spec]), /Missing locked/);
    dep.version = "1";
    input.resolve.nodes.find(n => n.id === "model@1").features = ["different"];
    assert.throws(() => sidecarImports(input, [spec]), /Unexpected features/);
});

test("direct modules admit only reachable crates.io libraries with normal edges", () => {
    const g = graph();
    for (const edge of g.resolve.nodes[0].deps) if (edge.pkg !== "facade") edge.name = edge.pkg;
    const lib = g.packages.find(p => p.id === "model@1");
    lib.source = "registry+https://github.com/rust-lang/crates.io-index";
    const plan = () =>
        moduleImports(g)
            .filter((_, i) => i % 2)
            .map(s => JSON.parse(s));
    const [edges, files, , registry] = plan();
    const root = lib.targets[0].src_path;
    assert.deepEqual(edges["/app/editor/src/lib.rs"], { alias: "/app/facade/src/lib.rs" });
    assert.deepEqual(edges["/app/facade/src/lib.rs"], { alias: root });
    assert.equal(Object.keys(edges).length, 3);
    assert.deepEqual(registry, { [root]: null });
    assert.deepEqual(files, {});
    lib.targets.push({ kind: ["custom-build"] });
    assert.deepEqual(plan()[3], {});
    lib.targets.pop();
    lib.source = "git+file:///fixture";
    assert.deepEqual(plan()[3], {});
});

test("automatic adapters use exact features and reject incompatible imports lazily", () => {
    const g = graph();
    const pkg = g.packages.find(p => p.id === "model@1");
    pkg.source = "registry+https://github.com/rust-lang/crates.io-index";
    pkg.name = "ropey";
    pkg.version = "1.6.1";
    const node = g.resolve.nodes.find(n => n.id === pkg.id);
    node.features = ["simd"];
    const path = pkg.targets[0].src_path;
    const plan = () =>
        moduleImports(g)
            .filter((_, i) => i % 2)
            .map(s => JSON.parse(s));
    assert.deepEqual(plan()[1], {});
    assert.deepEqual(plan()[5], [path]);
    node.features.push("cr_lines");
    assert.deepEqual(plan()[5], []);
    assert.deepEqual(plan()[1], {});
    assert.match(plan()[3][path], /ropey@1.6.1.*cr_lines/);
    node.features = ["simd"];
    pkg.version = "2.0.0";
    assert.match(plan()[3][path], /ropey@2.0.0/);
});

test("automatic lexer dependencies select shipped Cargo sources with no sidecar files", () => {
    const g = graph();
    const pkg = g.packages.find(p => p.id === "model@1");
    pkg.source = "registry+https://github.com/rust-lang/crates.io-index";
    const node = g.resolve.nodes.find(n => n.id === pkg.id);
    const path = pkg.targets[0].src_path;
    for (const [name, version, features, reference] of [
        ["unicode-ident", "1.0.27", []],
        ["unicode-properties", "0.1.5", ["emoji"]],
        ["memchr", "2.8.3", ["std", "default", "alloc"], true],
        ["memchr", "2.8.4", ["std", "default", "alloc"], true],
    ]) {
        Object.assign(pkg, { name, version });
        node.features = features;
        const args = moduleImports(g);
        const option = key => JSON.parse(args[args.indexOf(key) + 1]);
        assert.deepEqual(option("--sidecars"), {});
        assert.deepEqual(option("--module-trees"), [path]);
        assert.deepEqual(option("--references"), reference ? { [path]: dirname(pkg.manifest_path) } : {});
        if (reference) {
            node.features = [];
            const denied = moduleImports(g);
            const value = key => JSON.parse(denied[denied.indexOf(key) + 1]);
            assert.deepEqual(value("--module-trees"), []);
            assert.deepEqual(value("--references"), {});
            assert.match(value("--registry")[path], /Unsupported version or features/);
        }
    }
});

test("adapters can import selected registry libraries through their own Cargo edges", () => {
    const g = graph();
    const pkg = g.packages.find(p => p.id === "facade");
    const dep = g.packages.find(p => p.id === "model@1");
    for (const node of g.resolve.nodes) node.features = [];
    for (const p of [pkg, dep, g.packages.find(p => p.id === "model@2")])
        p.source = "registry+https://github.com/rust-lang/crates.io-index";
    pkg.name = "ropey";
    pkg.version = "1.6.1";
    const node = g.resolve.nodes.find(n => n.id === pkg.id);
    node.features = ["simd"];
    node.deps[0].name = "str_indices";
    node.deps[1].pkg = "model@2";
    const root = pkg.targets[0].src_path;
    const child = dep.targets[0].src_path;
    pkg.edition = "2015";
    dep.edition = "2024";
    assert.throws(() => sidecarImports(g, [{ ...ropey, path: "/adapter.rs" }]), /Cannot combine/);
    const automatic = sidecarImports(g, [ropey]);
    assert.deepEqual(JSON.parse(automatic[3]), {});
    assert.deepEqual(JSON.parse(automatic[11]), [root]);
    assert.equal(JSON.parse(automatic[7])[root], null);
    const spec = {
        name: pkg.name,
        version: pkg.version,
        features: ["simd"],
        path: "/adapter.rs",
        imports: ["str_indices"],
    };
    for (const args of [moduleImports(g), sidecarImports(g, [spec])]) {
        const edges = JSON.parse(args[1]);
        assert.deepEqual(edges[root], { str_indices: child });
        assert.equal(JSON.parse(args[7])[child], null);
        assert.deepEqual(JSON.parse(args[9]), { [root]: "2015" });
    }
    dep.targets.push({ kind: ["custom-build"] });
    for (const args of [moduleImports(g), sidecarImports(g, [spec])])
        assert.deepEqual(JSON.parse(args[1])[root], {});
});

test("Flux links complete library graphs without selected source rewrites", () => {
    const g = graph();
    const source = g.packages[0].targets[0].src_path;
    const root = g.resolve.nodes[0];
    root.deps = root.deps.filter(e => e.pkg !== "wasm-bindgen@1");
    assert.equal(directModule(g, source), false); // Procedural macro.
    root.deps = root.deps.filter(e => e.pkg !== "derive");
    const leaf = g.packages.find(p => p.id === "model@1");
    leaf.source = "registry+https://github.com/rust-lang/crates.io-index";
    g.packages.find(p => p.id === "test").targets.push({ kind: ["custom-build"] });
    assert.equal(directModule(g, source), true); // Dev dependency is irrelevant.
    assert.equal(directModule(g, "/app/fragment.rs"), false);
    leaf.targets.push({ kind: ["custom-build"] });
    assert.equal(directModule(g, source), false);
    leaf.targets.pop();
    leaf.name = "ropey";
    leaf.version = ropey.version;
    const resolved = g.resolve.nodes.find(n => n.id === leaf.id);
    resolved.features = ["simd"];
    assert.equal(directModule(g, source), true);
    resolved.features = ["simd", "default", "cr_lines", "unicode_lines"];
    assert.equal(directModule(g, source), true);
    resolved.features = ["simd", "small_chunks"];
    for (const name of ["ropey", "unicode-ident"]) {
        leaf.name = name;
        assert.equal(directModule(g, source), false);
    }
});

test("Direct Cargo builds apply Unicode policies independently of the reference linker", () => {
    const g = graph();
    const source = g.packages[0].targets[0].src_path;
    const root = g.resolve.nodes[0];
    root.deps = root.deps.filter(d => d.pkg === "wasm-bindgen@1");
    const pkg = g.packages.find(p => p.id === root.deps[0].pkg);
    const node = g.resolve.nodes.find(n => n.id === pkg.id);
    pkg.source = "registry+https://github.com/rust-lang/crates.io-index";
    for (const name of ["memchr", "smallvec"]) {
        Object.assign(pkg, { name, version: "0.0.1" });
        node.features = ["extra"];
        assert.equal(directModule(g, source), true);
    }
    for (const [name, version, features] of [
        ["unicode-ident", "1.0.27", []],
        ["unicode-properties", "0.1.5", ["emoji"]],
    ]) {
        Object.assign(pkg, { name, version });
        node.features = features;
        assert.equal(directModule(g, source), true);
        node.features = [...features, "extra"];
        assert.equal(directModule(g, source), false);
        node.features = features;
        pkg.version = "0.0.1";
        assert.equal(directModule(g, source), false);
    }
});
