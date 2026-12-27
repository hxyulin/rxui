// Turn a build-time Flux result into an expression that constructs a fresh
// graph on each mount. The host supplies the live values in the same order.
export function materialize(root, live = []) {
    const nodes = new Map();
    const fields = [];
    function reference(value) {
        const input = live.indexOf(value);
        if (input >= 0) return "live[" + input + "]";
        if (typeof value === "bigint") return value + "n";
        if (typeof value === "number") return Object.is(value, -0) ? "-0" : String(value);
        if (value === undefined) return "void 0";
        if (value === null || typeof value === "boolean" || typeof value === "string")
            return JSON.stringify(value);
        if (nodes.has(value)) return nodes.get(value);
        if (typeof value !== "object") throw new Error("Unbound host value in Flux initializer");
        const proto = Object.getPrototypeOf(value);
        const array = Array.isArray(value);
        const map = proto === Map.prototype;
        const set = proto === Set.prototype;
        if (
            (!map && !set && proto !== (array ? Array.prototype : Object.prototype)) ||
            !Object.isExtensible(value)
        )
            throw new Error("Expected a plain mutable Flux record or array");
        const name = "v" + nodes.size;
        nodes.set(value, name);
        if (map || set) {
            if (Reflect.ownKeys(value).length) throw new Error("Unsupported property on Flux collection");
            if (map)
                for (const [k, v] of value)
                    fields.push(name + ".set(" + reference(k) + "," + reference(v) + ");");
            else for (const v of value) fields.push(name + ".add(" + reference(v) + ");");
            return name;
        }
        for (const key of Reflect.ownKeys(value)) {
            const d = Object.getOwnPropertyDescriptor(value, key);
            if (array && key === "length" && d.writable) continue;
            if (
                typeof key !== "string" ||
                key === "__proto__" ||
                !d.enumerable ||
                !d.writable ||
                !d.configurable
            )
                throw new Error("Unsupported property in Flux initializer");
            fields.push(name + "[" + JSON.stringify(key) + "]=" + reference(d.value) + ";");
        }
        return name;
    }
    const result = reference(root);
    const declarations = Array.from(nodes, ([value, name]) => {
        const init =
            value instanceof Map
                ? "new Map()"
                : value instanceof Set
                  ? "new Set()"
                  : Array.isArray(value)
                    ? "new Array(" + value.length + ")"
                    : "{}";
        return "const " + name + "=" + init + ";";
    });
    return "(live=>{" + declarations.join("") + fields.join("") + "return " + result + ";})";
}
