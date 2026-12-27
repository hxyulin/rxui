// Probe each prepared Cargo boundary alone and together. Avoid an exponential
// search when a component has many modules.
export function nativeVariants(modules) {
    const entries = Object.entries(modules);
    const variants = entries.map(([name, source]) => ({ [name]: source }));
    if (entries.length > 1) variants.push({ ...modules });
    return variants;
}

// Compare the same operation in the same round. A burst of keystrokes counts
// once per round, so one long trace cannot swamp the rest of the rotation.
function median(samples) {
    const values = samples.toSorted((a, b) => a - b);
    const mid = values.length >> 1;
    return values.length % 2 ? values[mid] : (values[mid - 1] + values[mid]) / 2;
}

export function compareNative(baseline, candidate, rounds) {
    if (!Number.isInteger(rounds) || rounds < 1) throw new Error("Expected a positive round count");
    for (const result of [baseline, candidate])
        if (!Number.isSafeInteger(result.brotli) || result.brotli <= 0)
            throw new Error("Expected compressed bytes");
    const bytes = candidate.brotli - baseline.brotli;
    const faster = [],
        slower = [],
        tail = [];
    const metrics = Object.keys(baseline.samples);
    if (!metrics.length || metrics.length !== Object.keys(candidate.samples).length)
        throw new Error("Mismatched workloads");
    for (const key of metrics) {
        const a = baseline.samples[key],
            b = candidate.samples[key];
        if (
            !a.length ||
            a.length !== b?.length ||
            a.length % rounds ||
            ![a, b].every(times => times.every(t => Number.isFinite(t) && t >= 0))
        )
            throw new Error("Mismatched samples for " + key);
        // Count a large p95 regression as a cost even when the median wins.
        if (a.length >= 20) {
            const p95 = v => v.toSorted((x, y) => x - y)[Math.ceil(v.length * 0.95) - 1];
            if (p95(b) > p95(a) * 1.2) tail.push(key);
        }
        const width = a.length / rounds;
        const delta = [];
        for (let i = 0; i < a.length; i += width) {
            const at = values => median(values.slice(i, i + width));
            delta.push(at(b) - at(a));
        }
        // A descriptive consistency filter. Avoid calling a single fast run a win.
        if (rounds >= 8) {
            if (delta.filter(d => d < 0).length >= rounds * 0.75) faster.push(key);
            if (delta.filter(d => d > 0).length >= rounds * 0.75) slower.push(key);
        }
    }
    const wins = bytes < 0 || faster.length > 0;
    const costs = bytes > 0 || slower.length > 0 || tail.length > 0;
    const verdict = rounds < 8 ? "short run" : wins ? (costs ? "tradeoff" : "candidate") : "keep baseline";
    return { bytes, faster: faster.join(", "), slower: slower.join(", "), tail: tail.join(", "), verdict };
}
