// Library operations that need more than one JavaScript expression. The
// compiler copies only the functions a module uses, found by name.
//
// An iterator has `n` for the next item and may have `b` for the last item
// and `l` for the number remaining. `undefined` ends it, because `null` can
// be a Rust `None`. Placeholder options are [flags, precision, width].

function fail(message) {
    throw new Error(message);
}
function bounds(message) {
    throw new RangeError(message);
}

// Mutable places.
// Share accessors across mutable borrows. Tuple writes still replace
// the tuple so that existing copies keep their old contents.
class FieldRef {
    constructor(object, key) { this.object = object; this.key = key; }
    get value() { return this.object[this.key]; }
    set value(x) { this.object[this.key] = x; }
}
function cell(o, k) {
    return new FieldRef(o, k);
}
class TupleRef {
    constructor(place, i) { this.place = place; this.i = i; }
    get value() { return this.place.value[this.i]; }
    set value(x) { this.place.value = this.place.value.with(this.i, x); }
}
function part(place, i) {
    return new TupleRef(place, i);
}
function replace(place, x) {
    const old = place.value;
    place.value = x;
    return old;
}
function exchange(a, b) {
    a.value = replace(b, a.value);
}
function overwrite(o, x) {
    const old = { ...o };
    Object.assign(o, x);
    return old;
}

// Numbers.
function within(x, lo, hi) {
    return x < lo || x > hi ? null : x;
}
function clamp(x, lo, hi) {
    if (lo > hi) fail("assertion failed: min <= max");
    return x < lo ? lo : x > hi ? hi : x;
}
function divisible(a, b, lo, rem) {
    if (b == 0) bounds(rem ? "attempt to calculate the remainder with a divisor of zero" : "attempt to divide by zero");
    if (a === lo && b == -1) bounds(rem ? "attempt to calculate the remainder with overflow" : "attempt to divide with overflow");
    return b;
}
function power(x, n, one, multiply) {
    let result = one;
    for (; n; n >>>= 1) {
        if (n & 1) result = multiply(result, x);
        x = multiply(x, x);
    }
    return result;
}
function bitCount(x) {
    let n = 0;
    for (; x; x &= x - 1) ++n;
    return n;
}
function toInteger(x, lo, hi) {
    return x !== x ? 0 : x <= lo ? lo : x >= hi ? hi : Math.trunc(x) + 0;
}
function toWide(x, lo, hi) {
    return x !== x ? 0n : x <= Number(lo) ? lo : x >= Number(hi) ? hi : BigInt(Math.trunc(x));
}
function roundAway(x) {
    const t = Math.trunc(x);
    return Math.abs(x - t) >= 0.5 ? t + Math.sign(x) : t;
}
function parseInteger(s, lo, hi, zero) {
    if (!s) return [1, "cannot parse integer from empty string"];
    const minus = s[0] === "-" && lo < 0;
    let x = zero, i = minus || s[0] === "+" ? 1 : 0;
    const invalid = [1, "invalid digit found in string"];
    if (i === s.length) return invalid;
    const convert = zero === 0 ? Number : BigInt;
    for (; i < s.length; ++i) {
        if (s[i] < "0" || s[i] > "9") return invalid;
        x = x * convert(10) + convert(s[i]);
        if (minus ? -x < lo : x > hi) return [1, `number too ${minus ? "small" : "large"} to fit in target type`];
    }
    return [0, minus && x ? -x : x];
}
function parseFloat64(s) {
    if (!s) return [1, "cannot parse float from empty string"];
    const word = /^([+-]?)(inf|infinity|nan)$/i.exec(s);
    if (word) return [0, (word[1] === "-" ? -1 : 1) * (/n$/i.test(s) && !/inf/i.test(s) ? NaN : Infinity)];
    return /^[+-]?(\d+\.?\d*|\.\d+)(e[+-]?\d+)?$/i.test(s) ? [0, Number(s)] : [1, "invalid float literal"];
}

// Equality and order.
function sameOption(a, b, f) {
    return a === null || b === null ? a === b : f(a, b);
}
function sameMap(a, b, f) {
    if (a.size !== b.size) return false;
    for (const [k, v] of a) if (!b.has(k) || !f(v, b.get(k))) return false;
    return true;
}
function sameList(a, b, f) {
    if (a.length !== b.length) return false;
    for (let i = 0; i < a.length; ++i) if (!f(a[i], b[i])) return false;
    return true;
}
function compare(a, b) {
    return a < b ? -1 : a > b ? 1 : 0;
}
function compareFloat(a, b) {
    return a < b ? -1 : a > b ? 1 : a === b ? 0 : null;
}
// By code point. JavaScript compares UTF-16 units, which puts U+E000 after U+10000.
function compareText(a, b) {
    let i = 0;
    while (i < a.length && a[i] === b[i]) ++i;
    return compare(a.codePointAt(i) ?? -1, b.codePointAt(i) ?? -1);
}
function compareOption(a, b, f) {
    return a === null || b === null ? compare(a !== null, b !== null) : f(a, b);
}
function compareList(a, b, f) {
    for (let i = 0; i < a.length && i < b.length; ++i) {
        const c = f(a[i], b[i]);
        if (c !== 0) return c;
    }
    return compare(a.length, b.length);
}
function compareTuple(a, b, items) {
    for (let i = 0; i < items.length; ++i) {
        const c = items[i](a[i], b[i]);
        if (c !== 0) return c;
    }
    return 0;
}

// Text. Rust offsets count UTF-8 bytes.
const encoder = new TextEncoder();
function encode(s) {
    return encoder.encode(s);
}
// The returned &mut str aliases the initialized prefix of the destination.
function writeChar(c, dst) {
    let s = String.fromCodePoint(c);
    const bytes = encode(s);
    if (dst.length < bytes.length) bounds("encode_utf8 destination too short");
    for (let i = 0; i < bytes.length; i++) dst[i] = bytes[i];
    return {
        get value() { return s; },
        set value(text) {
            const next = encode(text);
            if (next.length !== bytes.length) bounds("cannot resize a str");
            for (let i = 0; i < next.length; i++) dst[i] = next[i];
            s = text;
        },
    };
}
function firstByte(s) {
    const c = s.codePointAt(0);
    return c === undefined ? null : c < 128 ? c : c < 2048 ? 192 | c >> 6 : c < 65536 ? 224 | c >> 12 : 240 | c >> 18;
}
function charCount(s) {
    if (s.length >= 32 && !/[\ud800-\udbff]/.test(s)) return s.length;
    let count = 0;
    for (let i = 0; i < s.length; ++count) i += s.codePointAt(i) > 65535 ? 2 : 1;
    return count;
}
// Pack one scalar with its leading UTF-8 byte in the low bits. A run
// can stop inside a multi-byte character, even when scanning backwards.
function utf8Word(c) {
    if (c < 128) return c;
    const last = 128 | (c & 63);
    if (c < 2048) return (192 | c >> 6) | last << 8;
    const tail = (128 | (c >> 6 & 63)) | last << 8;
    if (c < 65536) return (224 | c >> 12) | tail << 8;
    return (240 | c >> 18) | (128 | (c >> 12 & 63)) << 8 | tail << 16;
}
function byteRun(s, test, back, left) {
    let n = 0;
    for (let i = back ? s.length : 0; back ? i > 0 : i < s.length;) {
        if (back) i -= i > 1 && s.codePointAt(i - 2) > 65535 ? 2 : 1;
        const c = s.codePointAt(i);
        if (!back) i += c > 65535 ? 2 : 1;
        if (c < 128) {
            if (left) { --left; continue; }
            if (!test(c)) return n;
            ++n;
        } else {
            const word = utf8Word(c);
            const last = c < 2048 ? 8 : c < 65536 ? 16 : 24;
            for (let bit = 0; bit <= last; bit += 8) {
                if (left) { --left; continue; }
                if (!test(word >>> (back ? last - bit : bit) & 255)) return n;
                ++n;
            }
        }
    }
    return n;
}
function byteLength(s) {
    if (s.length >= 64 && !/[^\x00-\x7f]/.test(s)) return s.length;
    let n = 0;
    for (let i = 0; i < s.length;) {
        const c = s.codePointAt(i);
        n += c < 128 ? 1 : c < 2048 ? 2 : c < 65536 ? 3 : 4;
        i += c > 65535 ? 2 : 1;
    }
    return n;
}
// This last-value cache lives for one function invocation. Equality of
// UTF-8 and UTF-16 lengths implies every scalar is ASCII.
function cachedLength(s, cache) {
    if (cache.text !== s) {
        cache.text = s;
        cache.bytes = byteLength(s);
        cache.encoded = undefined;
    }
    return cache.bytes;
}
// If the same window also needs its bytes, count them while encoding.
function windowLength(s, cache) {
    if (cache.text === s) return cache.bytes;
    return s.length >= 4096 ? cachedBytes(s, cache).length : cachedLength(s, cache);
}
// Consecutive consumers of an immutable byte slice can keep a subarray
// when advancing through a large input. Never store the window globally.
function cachedBytes(s, cache) {
    if (cache.text === s && cache.encoded) return cache.encoded;
    const encoded = encode(s);
    cache.text = s;
    cache.bytes = encoded.length;
    cache.encoded = encoded;
    return encoded;
}
// Keep at most 32 short keys for the duration of a single exported call.
// A nested host callback gets its own scope. Never retain document strings
// after a return or a throw.
let measurements;
function beginMeasurements() {
    const outer = measurements;
    measurements = { rows: new Map(), misses: 0 };
    return outer;
}
function measureText(fn, s, cache) {
    if (!measurements || s.length < 128 || s.length > 4096 ||
        (cache.text === s && cache.encoded?.byteOffset)) return fn(s, cache);
    // Look up each input once even when several functions measure it.
    // Stop hashing when the caller is streaming distinct strings.
    if (measurements.misses >= 32) return fn(s, cache);
    if (cache.key !== s) {
        const rows = measurements.rows;
        let row = rows.get(s);
        if (!row) {
            ++measurements.misses;
            if (rows.size === 32) rows.clear();
            rows.set(s, row = new Map());
        } else measurements.misses = 0;
        cache.key = s;
        cache.row = row;
    }
    const row = cache.row;
    if (row.has(fn)) return row.get(fn);
    const value = fn(s, cache);
    row.set(fn, value);
    return value;
}
function cachedSuffix(s, from, cache) {
    const rest = cache.text === s && cache.bytes === s.length && from <= s.length
        ? s.slice(from) : sliceText(s, from);
    if (cache.text === s) {
        cache.text = rest;
        cache.bytes -= from;
        if (cache.encoded) cache.encoded = cache.encoded.subarray(from);
    }
    return rest;
}
function cachedSlice(s, range, cache) {
    const {start = 0, end} = range;
    if (cache.text === s && cache.bytes === s.length && start <= end && end <= s.length)
        return s.slice(start, end);
    return sliceText(s, start, end);
}
// A retained cursor can stop in the middle of a scalar at either end.
// Buffer just the remaining bytes of those two scalars, in UTF-8 order.
function textBytes(s) {
    let i = 0, j = s.length, front = 0, back = 0, used = 0, size;
    function read(reverse) {
        let word = reverse ? back : front;
        if (!word && i < j) {
            if (reverse) j -= j - i > 1 && s.codePointAt(j - 2) > 65535 ? 2 : 1;
            const c = s.codePointAt(reverse ? j : i);
            if (!reverse) i += c > 65535 ? 2 : 1;
            ++used;
            if (c < 128) return c;
            word = utf8Word(c);
        } else {
            // When the cursors meet, consume the other end's pending bytes.
            if (!word) {
                word = front || back;
                if (!word) return;
                front = back = 0;
            }
            ++used;
        }
        if (reverse) {
            const shift = (31 - Math.clz32(word)) & 24;
            back = word & ((1 << shift) - 1);
            return word >>> shift;
        }
        front = word >>> 8;
        return word & 255;
    }
    return { n: () => read(false), b: () => read(true), l: () => (size ??= byteLength(s)) - used };
}
function testBytes(s, test, until) {
    for (let i = 0; i < s.length;) {
        const c = s.codePointAt(i);
        i += c > 65535 ? 2 : 1;
        let bytes = utf8Word(c);
        do {
            if (test(bytes & 255) === until) return until;
            bytes >>>= 8;
        } while (bytes);
    }
    return !until;
}
function utf16(s) {
    let i = 0;
    return { n: () => i < s.length ? s.charCodeAt(i++) : undefined, l: () => s.length - i };
}
function units(s, bytes) {
    if (bytes >= 64 && bytes <= s.length && !/[^\x00-\x7f]/.test(s.slice(0, bytes))) return bytes;
    let i = 0, n = 0;
    while (n < bytes && i < s.length) {
        const c = s.codePointAt(i);
        n += c < 128 ? 1 : c < 2048 ? 2 : c < 65536 ? 3 : 4;
        i += c > 65535 ? 2 : 1;
    }
    return n === bytes ? i : -1;
}
function getText(s, from, to) {
    const a = units(s, from), b = to === undefined ? s.length : units(s, to);
    return a < 0 || b < a ? null : s.slice(a, b);
}
function sliceText(s, from, to) {
    return getText(s, from, to) ?? bounds("string index is out of bounds or not on a char boundary");
}
function boundary(s, i) {
    const at = units(s, i);
    return at < 0 ? bounds("string index is out of bounds or not on a char boundary") : at;
}
function splitAtText(s, i) {
    const at = boundary(s, i);
    return [s.slice(0, at), s.slice(at)];
}
function insertText(s, i, text) {
    const at = boundary(s, i);
    return s.slice(0, at) + text + s.slice(at);
}
function removeText(place, i) {
    const at = boundary(place.value, i);
    const c = place.value.codePointAt(at) ?? fail("cannot remove a char from the end of a string");
    place.value = place.value.slice(0, at) + place.value.slice(at + (c > 65535 ? 2 : 1));
    return c;
}
function popText(place) {
    const c = chars(place.value).b() ?? null;
    if (c !== null) place.value = place.value.slice(0, c > 65535 ? -2 : -1);
    return c;
}
function trimStart(s) {
    // JS trim removes U+FEFF and preserves U+0085. Rust does the reverse.
    let a = 0;
    while (a < s.length && /\p{White_Space}/u.test(s[a])) ++a;
    return s.slice(a);
}
function trimEnd(s) {
    let b = s.length;
    while (b && /\p{White_Space}/u.test(s[b - 1])) --b;
    return s.slice(0, b);
}
function asciiFold(s) {
    return s.replace(/[A-Z]/g, c => c.toLowerCase());
}
function splitOnce(s, p, i) {
    return i < 0 ? null : [s.slice(0, i), s.slice(i + p.length)];
}
function splitInclusive(s, p) {
    let i = 0, j = s.length;
    return {
        n() {
            if (i >= j) return;
            const start = i, at = s.indexOf(p, i);
            i = at < 0 || at >= j ? j : at + p.length;
            return s.slice(start, i);
        },
        b() {
            if (i >= j) return;
            const end = j, offset = j - p.length - 1;
            const at = offset < i ? -1 : s.lastIndexOf(p, offset);
            j = at < i ? i : at + p.length;
            return s.slice(j, end);
        },
    };
}
function splitCount(s, separator) {
    let i = 0, n = 1;
    while ((i = s.indexOf(separator, i)) !== -1) {
        i += separator.length;
        ++n;
    }
    return n;
}
function splitText(s, p) {
    return p ? s.split(p) : ["", ...s, ""];
}
function splitTest(s, f) {
    const parts = [""];
    for (const c of s) if (f(c.codePointAt(0))) parts.push(""); else parts[parts.length - 1] += c;
    return parts;
}
function splitLimit(parts, n, p) {
    return n && parts.length > n ? [...parts.slice(0, n - 1), parts.slice(n - 1).join(p)] : parts.slice(0, n);
}
function lines(s) {
    const parts = s.split("\n");
    const last = parts.pop();
    const list = parts.map(x => (x.endsWith("\r") ? x.slice(0, -1) : x));
    if (last) list.push(last);
    return list;
}
function words(s) {
    return s.split(/\p{White_Space}+/u).filter(x => x);
}
function findTest(s, f) {
    let i = 0;
    for (const c of s) {
        if (f(c.codePointAt(0))) return i;
        i += c.length;
    }
    return -1;
}
function byteOffset(s, i) {
    return i < 0 ? null : byteLength(s.slice(0, i));
}
function trimTest(s, f, start, end) {
    let i = 0, j = s.length;
    while (start && i < j) {
        const c = s.codePointAt(i);
        if (!f(c)) break;
        i += c > 65535 ? 2 : 1;
    }
    while (end && j > i) {
        const k = j - (j - i > 1 && s.codePointAt(j - 2) > 65535 ? 2 : 1);
        if (!f(s.codePointAt(k))) break;
        j = k;
    }
    return s.slice(i, j);
}
function trimText(s, p, start, end) {
    while (start && p && s.startsWith(p)) s = s.slice(p.length);
    while (end && p && s.endsWith(p)) s = s.slice(0, -p.length);
    return s;
}
function digit(c, radix) {
    const d = c >= 48 && c < 58 ? c - 48 : (c |= 32) >= 97 && c < 123 ? c - 87 : 36;
    return d < radix ? d : null;
}

// Lists.
function at(v, i) {
    if (i >= v.length) bounds(`index out of bounds: the len is ${v.length} but the index is ${i}`);
    return v[i];
}
function sliceOffset(len, i, n, limit) {
    if (!Number.isInteger(n) || n < 0 || n > limit || n > len - i) bounds("slice pointer add out of bounds");
    return i + n;
}
function sliceRead(v, i, len) {
    if (i >= len) bounds("slice pointer read out of bounds");
    return at(v, i);
}
function cellAt(v, i) {
    at(v, i);
    return cell(v, i);
}
function getRange(v, a, b) {
    return a > b || b > v.length ? null : v.slice(a, b);
}
function slice(v, a, b) {
    return getRange(v, a, b) ?? bounds(`range ${a}..${b} is out of bounds for a slice of length ${v.length}`);
}
// Fixed-length view. Keep Array methods such as reverse, sort and copyWithin,
// and route their indexed writes through the original (possibly reactive) array.
function sliceMut(v, a, b, checked = false) {
    if (a > b || b > v.length) {
        if (checked) return null;
        bounds(`range ${a}..${b} is out of bounds for a slice of length ${v.length}`);
    }
    if (!a && b === v.length) return v;
    const index = k => typeof k === "string" && +k >= 0 && +k < b - a;
    return new Proxy(new Array(b - a), {
        get(t, k) { return index(k) ? v[a + +k] : t[k]; },
        has(t, k) { return index(k) || k in t; },
        set(_, k, x) {
            if (!index(k)) return false;
            v[a + +k] = x;
            return true;
        },
    });
}
function insert(v, i, x) {
    if (i > v.length) bounds(`insertion index (is ${i}) should be <= len (is ${v.length})`);
    v.splice(i, 0, x);
}
function splice(v, a, b, items) {
    // Copy the tail once. Spreading an entire large document can overflow the stack.
    const removed = slice(v, a, b);
    const end = v.length + items.length - (b - a);
    if (end > v.length) v.length = end;
    v.copyWithin(a + items.length, b);
    v.length = end;
    for (let i = 0; i < items.length; i++) v[a + i] = items[i];
    return iter(removed);
}
function drain(v, a, b) {
    slice(v, a, b);
    return iter(v.splice(a, b - a));
}
function swap(v, i, j) {
    const x = at(v, i);
    v[i] = at(v, j);
    v[j] = x;
}
function swapRemove(v, i) {
    const x = at(v, i), last = v.pop();
    if (i < v.length) v[i] = last;
    return x;
}
function rotate(v, n) {
    if (n < 0 || n > v.length) bounds("rotation exceeds slice length");
    if (!n || n === v.length) return;
    const start = v.slice(0, n);
    v.copyWithin(0, n);
    for (let i = 0; i < n; ++i) v[v.length - n + i] = start[i];
}
function retain(v, f) {
    let n = 0;
    for (let i = 0; i < v.length; ++i) {
        if (f(v[i], i)) v[n++] = v[i];
    }
    v.length = n;
}
function dedup(v, same) {
    let n = 0;
    for (let i = 0; i < v.length; ++i) {
        const x = v[i];
        if (!n || !same(x, v[n - 1])) v[n++] = x;
    }
    v.length = n;
}
function resize(v, n, copy) {
    if (n < v.length) v.length = n;
    while (v.length < n) v.push(copy());
}
function repeat(n, copy) {
    return Array.from({ length: n }, copy);
}
function windows(v, n) {
    if (!n) fail("window size must be non-zero");
    const list = [];
    for (let i = 0; i + n <= v.length; ++i) list.push(v.subarray ? v.subarray(i, i + n) : v.slice(i, i + n));
    return list;
}
// Preserve the offset from the start of the byte allocation through subslices.
function byteRange(v, a, b, checked = false) {
    if (a > b || b > v.length) {
        if (checked) return null;
        bounds("byte slice out of bounds");
    }
    return (v instanceof Uint8Array ? v : Uint8Array.from(v)).subarray(a, b);
}
// Word order follows the little-endian target even on a big-endian JS host.
const littleEndian = new Uint8Array(new Uint16Array([1]).buffer)[0] === 1;
function alignBytes(v, width, signed) {
    const bytes = v instanceof Uint8Array ? v : Uint8Array.from(v);
    const start = Math.min(-bytes.byteOffset & (width - 1), bytes.length);
    const end = bytes.length - (bytes.length - start) % width;
    const type = (width === 8 ? "Big" : "") + (signed ? "Int" : "Uint") + width * 8;
    let words;
    if (end === start) {
        words = [];
    } else if (littleEndian) {
        const Word = globalThis[type + "Array"];
        words = new Word(bytes.buffer, bytes.byteOffset + start, (end - start) / width);
    } else {
        words = [];
        const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.length);
        const read = "get" + type;
        for (let i = start; i < end; i += width) words.push(view[read](i, true));
    }
    return [start ? bytes.subarray(0, start) : [], words, end < bytes.length ? bytes.subarray(end) : []];
}
function chunkTail(v, n) {
    const end = v.length - v.length % n;
    return v.subarray ? v.subarray(end) : v.slice(end);
}
function chunksExact(v, n) {
    if (!n) fail("chunk size must be non-zero");
    const end = v.length - v.length % n;
    const part = a => v.subarray ? v.subarray(a, a + n) : v.slice(a, a + n);
    let i = 0, j = end;
    return {
        n() {
            if (i >= j) return;
            i += n;
            return part(i - n);
        },
        b() {
            if (i >= j) return;
            j -= n;
            return part(j);
        },
        l: () => (j - i) / n,
        remainder: () => v.subarray ? v.subarray(end) : v.slice(end),
    };
}
function chunks(v, n) {
    if (!n) fail("chunk size must be non-zero");
    const list = [];
    for (let i = 0; i < v.length; i += n) list.push(v.subarray ? v.subarray(i, i + n) : v.slice(i, i + n));
    return list;
}
function byteTable(hex) {
    const data = new Array(hex.length / 2);
    for (let i = 0; i < hex.length; i += 2) data[i / 2] = parseInt(hex.slice(i, i + 2), 16);
    return data;
}
function rangeTable(data) {
    const rows = [];
    for (let i = 0, next = 0; i < data.length; i += 3) {
        const start = next + data[i], end = start + data[i + 1];
        rows.push([start, end, data[i + 2]]);
        next = end + 1;
    }
    return rows;
}
// The steps of the standard library, which decide between equal items.
function search(v, f) {
    let a = 0, c = -1;
    for (let n = v.length; n > 1; ) {
        const half = n >> 1;
        if (f(v[a + half]) <= 0) a += half;
        n -= half;
    }
    if (v.length) c = f(v[a]);
    return c === 0 ? [0, a] : [1, v.length && c < 0 ? a + 1 : a];
}

// Iterators.
function exactLength([lower, upper]) {
    if (lower !== upper) throw new Error("inexact iterator size hint");
    return lower;
}
function iter(v, get) {
    let i = 0, j = v.length;
    const item = i => (get ? get(v, i) : v[i]);
    return {
        n() { if (i < j) return item(i++); },
        b() { if (i < j) return item(--j); },
        l: () => j - i,
    };
}
function chars(s, i = 0, j = s.length, remaining) {
    return {
        copy: () => chars(s, i, j, remaining),
        remainingBytes: () => remaining ??= byteLength(s.slice(i, j)),
        asString: () => s.slice(i, j),
        n() {
            if (i >= j) return;
            const c = s.codePointAt(i);
            i += c > 65535 ? 2 : 1;
            if (remaining !== undefined) remaining -= c < 128 ? 1 : c < 2048 ? 2 : c < 65536 ? 3 : 4;
            return c;
        },
        b() {
            if (i >= j) return;
            const c = s.codePointAt(j - 2);
            j -= j - i > 1 && c > 65535 ? 2 : 1;
            const last = s.codePointAt(j);
            if (remaining !== undefined) remaining -= last < 128 ? 1 : last < 2048 ? 2 : last < 65536 ? 3 : 4;
            return last;
        },
    };
}
function charIndices(s) {
    let i = 0, j = s.length, front = 0, back;
    return {
        n() {
            if (i >= j) return;
            const c = s.codePointAt(i), at = front;
            i += c > 65535 ? 2 : 1;
            front += c < 128 ? 1 : c < 2048 ? 2 : c < 65536 ? 3 : 4;
            return [at, c];
        },
        b() {
            if (i >= j) return;
            back ??= byteLength(s);
            j -= j - i > 1 && s.codePointAt(j - 2) > 65535 ? 2 : 1;
            const c = s.codePointAt(j);
            back -= c < 128 ? 1 : c < 2048 ? 2 : c < 65536 ? 3 : 4;
            return [back, c];
        },
    };
}
function next(r) {
    return r.start < r.end ? r.start++ : null;
}
function range(r) {
    return {
        n: () => next(r) ?? undefined,
        b() { if (r.start < r.end) return --r.end; },
        l: () => Math.max(0, Number(r.end) - Number(r.start)),
    };
}
function nextInclusive(r) {
    if (r.exhausted || r.start > r.end) return null;
    if (r.start < r.end) return r.start++;
    r.exhausted = true;
    return r.start;
}
function rangeInclusive(r) {
    return {
        n: () => nextInclusive(r) ?? undefined,
        b() {
            if (r.exhausted || r.start > r.end) return;
            if (r.start < r.end) return r.end--;
            r.exhausted = true;
            return r.end;
        },
    };
}
function rangeFrom(r, step) {
    return { n: () => step(r) };
}
function custom(o, next, back) {
    return { n: () => next(o) ?? undefined, b: () => back(o) ?? undefined };
}
function map(t, f) {
    const item = x => (x === undefined ? x : f(x));
    return { n: () => item(t.n()), b: () => item(t.b()), l: t.l };
}
function filter(t, f) {
    const find = k => () => {
        let x;
        while ((x = t[k]()) !== undefined && !f(x));
        return x;
    };
    return { n: find("n"), b: find("b") };
}
function filterMap(t, f) {
    const find = k => () => {
        let x;
        while ((x = t[k]()) !== undefined) if ((x = f(x)) !== null) return x;
    };
    return { n: find("n"), b: find("b") };
}
function enumerate(t) {
    let i = 0;
    return {
        n() {
            const x = t.n();
            if (x !== undefined) return [i++, x];
        },
        b() {
            const x = t.b();
            if (x !== undefined) return [i + t.l(), x];
        },
        l: t.l,
    };
}
function rev(t) {
    return { n: t.b, b: t.n, l: t.l };
}
function zip(a, b) {
    return {
        n() {
            const x = a.n(), y = x === undefined ? x : b.n();
            if (y !== undefined) return [x, y];
        },
    };
}
function chain(a, b) {
    return {
        n() {
            if (a) {
                const x = a.n();
                if (x !== undefined) return x;
                a = 0;
            }
            if (b) return b.n();
        },
        b() {
            if (b) {
                const x = b.b();
                if (x !== undefined) return x;
                b = 0;
            }
            if (a) return a.b();
        },
    };
}
function take(t, n) {
    return { n() { if (n) return --n, t.n(); } };
}
function skip(t, n) {
    return {
        n() {
            for (; n; --n) if (t.n() === undefined) return void (n = 0);
            return t.n();
        },
    };
}
function takeWhile(t, f) {
    let on = true;
    return {
        n() {
            if (!on) return;
            const x = t.n();
            if (x !== undefined && (on = f(x))) return x;
        },
    };
}
function skipWhile(t, f) {
    let on = true;
    return {
        n() {
            let x = t.n();
            while (on && x !== undefined && (on = f(x))) x = t.n();
            return x;
        },
    };
}
function mapWhile(t, f) {
    return {
        n() {
            const x = t.n();
            if (x !== undefined) return f(x) ?? undefined;
        },
    };
}
function stepBy(t, step) {
    if (!step) fail("assertion failed: step != 0");
    let first = true;
    return {
        n() {
            for (let i = first ? 1 : step; i > 1; --i) if (t.n() === undefined) return;
            first = false;
            return t.n();
        },
    };
}
function fuse(t) {
    let on = true;
    return {
        n() {
            const x = on ? t.n() : undefined;
            on = x !== undefined;
            return x;
        },
    };
}
function peekable(t) {
    let held = false, x;
    const n = () => (held ? ((held = false), x) : t.n());
    return {
        n,
        k() {
            if (!held) (x = t.n()), (held = true);
            return x ?? null;
        },
        // Takes the next item only if the test accepts it.
        i(f) {
            const y = n();
            if (y !== undefined && f(y)) return y;
            (x = y), (held = true);
            return null;
        },
    };
}
function flatten(t, into) {
    let inner;
    return {
        n() {
            for (;;) {
                const x = inner?.n();
                if (x !== undefined) return x;
                const y = t.n();
                if (y === undefined) return void (inner = undefined);
                inner = into(y);
            }
        },
    };
}
function scan(t, state, f) {
    return mapWhile(t, x => f(state, x));
}
function fromFn(f) {
    return { n: () => f() ?? undefined };
}
function successors(x, f) {
    return {
        n() {
            if (x === null) return;
            const y = x;
            x = f(y);
            return y;
        },
    };
}
function toList(t) {
    const list = [];
    for (let x; (x = t.n()) !== undefined; ) list.push(x);
    return list;
}
// Stops at the first error, which the result then holds.
function tryList(t) {
    const list = [];
    for (let x; (x = t.n()) !== undefined; list.push(x[1])) if (x[0]) return x;
    return [0, list];
}
function tryOptions(t) {
    const list = [];
    for (let x; (x = t.n()) !== undefined; list.push(x)) if (x === null) return x;
    return list;
}
function joinChars(t) {
    let s = "";
    for (let c; (c = t.n()) !== undefined; ) s += String.fromCodePoint(c);
    return s;
}
function fold(t, x, f) {
    for (let y; (y = t.n()) !== undefined; ) x = f(x, y);
    return x;
}
function reduce(t, f) {
    const x = t.n();
    return x === undefined ? null : fold(t, x, f);
}
function find(t, f) {
    for (let x; (x = t.n()) !== undefined; ) if (f(x)) return x;
    return null;
}
function some(t, f) {
    for (let x; (x = t.n()) !== undefined; ) if (f(x)) return true;
    return false;
}
function position(t, f) {
    for (let x, i = 0; (x = t.n()) !== undefined; ++i) if (f(x)) return i;
    return null;
}
function rposition(t, f) {
    for (let x; (x = t.b()) !== undefined;) if (f(x)) return t.l();
    return null;
}
function nth(t, n) {
    for (; n; --n) if (t.n() === undefined) return null;
    return t.n() ?? null;
}
// Rust keeps the first of equal minimums and the last of equal maximums.
function best(t, order) {
    return reduce(t, (a, b) => (order(a, b) > 0 ? b : a));
}
function bestBy(t, key, order) {
    return best(map(t, x => [key(x), x]), (a, b) => order(a[0], b[0]))?.[1] ?? null;
}
function partition(t, f) {
    const sides = [[], []];
    for (let x; (x = t.n()) !== undefined; ) sides[f(x) ? 0 : 1].push(x);
    return sides;
}
function unzip(t) {
    const a = [], b = [];
    for (let x; (x = t.n()) !== undefined; ) a.push(x[0]), b.push(x[1]);
    return [a, b];
}

// Formatting.
function format(pieces, args) {
    return pieces.map((s, i) => s + (args[i] ?? "")).join("");
}
function formatWith(pieces, args, holes) {
    const count = x => (Array.isArray(x) ? args[x[0]] : x);
    return pieces.map((s, i) => {
        const h = holes[i];
        return h ? s + args[h[0]]([h[1], count(h[2]), count(h[3])]) : s;
    }).join("");
}
function pad(s, o, right) {
    const n = (o?.[2] ?? 0) - [...s].length;
    if (n <= 0) return s;
    const c = String.fromCodePoint(o[0] & 0x1fffff), side = o[0] >>> 29;
    const a = side > 2 ? (right ? n : 0) : [0, n, n >> 1][side];
    return c.repeat(a) + s + c.repeat(n - a);
}
function padText(s, o) {
    return pad(o?.[1] == null ? s : [...s].slice(0, o[1]).join(""), o);
}
function padNumber(minus, prefix, s, o) {
    const sign = (minus ? "-" : o && o[0] & (1 << 21) ? "+" : "") + prefix;
    return o && o[0] & (1 << 24) ? sign + s.padStart((o[2] ?? 0) - sign.length, "0") : pad(sign + s, o, true);
}
function showInteger(x, o) {
    return padNumber(x < 0, "", String(x).replace("-", ""), o);
}
function showRadix(x, radix, upper, o) {
    const s = x.toString(radix);
    return padNumber(false, o && o[0] & (1 << 23) ? { 2: "0b", 8: "0o", 16: "0x" }[radix] : "", upper ? s.toUpperCase() : s, o);
}
// Exact decimal digits. A tie rounds to the even digit, as in Rust.
function fixed(x, digits) {
    let scale = 0n;
    for (; !Number.isInteger(x); x *= 2) ++scale;
    const n = BigInt(x) * 10n ** BigInt(digits), one = 1n << scale;
    let q = n >> scale;
    const twice = (n - q * one) * 2n;
    if (twice > one || (twice === one && q & 1n)) ++q;
    const s = String(q).padStart(digits + 1, "0");
    return digits ? s.slice(0, -digits) + "." + s.slice(-digits) : s;
}
function showFloat(x, debug, o) {
    if (x !== x) return pad("NaN", o, true);
    const minus = x < 0 || Object.is(x, -0);
    x = Math.abs(x);
    let s;
    if (x === Infinity) return pad((minus ? "-" : o && o[0] & (1 << 21) ? "+" : "") + "inf", o, true);
    if (o?.[1] != null) s = fixed(x, o[1]);
    else if (debug && x && (x < 1e-4 || x >= 1e16)) s = x.toExponential().replace("+", "");
    else {
        s = String(x);
        const e = /^(\d)(?:\.(\d+))?e([+-]\d+)$/.exec(s);
        if (e) {
            const digits = e[1] + (e[2] ?? ""), n = +e[3];
            s = n < 0 ? "0." + "0".repeat(-n - 1) + digits : digits.padEnd(n + 1, "0");
        }
        if (debug && !s.includes(".")) s += ".0";
    }
    return padNumber(minus, "", s, o);
}
function escapeText(s, quote) {
    const names = { "\0": "0", "\t": "t", "\n": "n", "\r": "r", "\\": "\\" };
    return quote + s.replace(/[\\"']|(?! )[\p{C}\p{Z}\p{Grapheme_Extend}]/gu, c =>
        c in names ? "\\" + names[c]
        : c === '"' || c === "'" ? (c === quote ? "\\" + c : c)
        : `\\u{${c.codePointAt(0).toString(16)}}`) + quote;
}
function showParseError(s, o) {
    const kind = { c: "Empty", i: "InvalidDigit" }[s[0]] ?? (s.includes("large") ? "PosOverflow" : "NegOverflow");
    return group("ParseIntError {", ["kind: " + kind], "}", o);
}
// `Name(a, b)`, `Name { a: 1 }` or `[a, b]`, or one part per line for `{:#?}`.
function group(open, parts, close, o) {
    const braces = close === "}", name = open.slice(0, -1).trimEnd();
    if (!parts.length) return name || open + close;
    if (o && o[0] & (1 << 23)) {
        const body = parts.map(p => (p + ",").split("\n").map(l => "    " + l + "\n").join("")).join("");
        return open + "\n" + body + close;
    }
    const comma = open === "(" && parts.length === 1 ? "," : "";
    return open + (braces ? " " : "") + parts.join(", ") + comma + (braces ? " " : "") + close;
}
function show(format, x, o) {
    const f = { s: "", o };
    format(x, f);
    return f.s;
}
function write(f, s) {
    f.s += s;
    return [0];
}
function append(place, s) {
    place.value += s;
    return [0];
}
function field(b, s) {
    b.p.push(s);
    return b;
}
let printed = "";
function print(s) {
    printed += s;
    const i = printed.lastIndexOf("\n");
    if (i >= 0) {
        console.log(printed.slice(0, i));
        printed = printed.slice(i + 1);
    }
}

function mapCell(map, key) {
    if (!map.has(key)) return null;
    return { get value() { return map.get(key); }, set value(x) { map.set(key, x); } };
}
function mapInsert(map, key, value) {
    const old = map.get(key);
    map.set(key, value);
    return old ?? null;
}
function mapRemove(map, key) {
    const old = map.get(key);
    map.delete(key);
    return old ?? null;
}
// One flag per byte. At most 63 words keep every partial sum below
// 256, including the horizontal sum in the most significant byte.
function countBytes(v, mask, byte, invert, cut) {
    const end = Math.max(0, v.length - cut);
    let i = 0, n = 0;
    if (v instanceof Uint8Array && end >= 16) {
        const view = new DataView(v.buffer, v.byteOffset, end);
        const m = Math.imul(mask, 0x01010101), b = Math.imul(byte, 0x01010101);
        while (i + 4 <= end) {
            const stop = Math.min(end - end % 4, i + 252);
            let packed = 0;
            for (; i < stop; i += 4) {
                const x = (view.getUint32(i, true) & m) ^ b;
                packed += (~(((x & 0x7f7f7f7f) + 0x7f7f7f7f) | x) & 0x80808080) >>> 7;
            }
            n += Math.imul(packed, 0x01010101) >>> 24;
        }
    }
    for (; i < end; ++i) n += (v[i] & mask) === byte;
    return invert ? end - n : n;
}
