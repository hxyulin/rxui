// The browser owns the file chooser. Pass only the file name and text back to Rust.
export function pick(accept, done) {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = accept;
    input.oncancel = () => done("", "", false);
    input.onchange = async () => {
        const file = input.files[0];
        if (!file) return done("", "", false);
        let text;
        try {
            text = new TextDecoder("utf-8", { fatal: true }).decode(await file.arrayBuffer());
        } catch {
            return done("", "", true);
        }
        done(file.name, text, false);
    };
    input.click();
}

export function download(name, text) {
    const link = document.createElement("a");
    link.download = name;
    link.href = URL.createObjectURL(new Blob([text], { type: "text/plain;charset=utf-8" }));
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 1000);
}

export function utf8_reader(text) {
    return { text, at: 0, encoder: new TextEncoder(), pending: null };
}

export function read_utf8(reader, dest) {
    if (!dest.length) return 0;
    if (reader.pending) {
        const n = Math.min(dest.length, reader.pending.length);
        dest.set(reader.pending.subarray(0, n));
        reader.pending = n < reader.pending.length ? reader.pending.subarray(n) : null;
        return n;
    }
    if (reader.at === reader.text.length) return 0;
    // One extra code unit prevents splitting a pair that could fit in dest.
    // Never keep a view of linear memory across calls.
    const part = reader.text.slice(reader.at, reader.at + dest.length + 1);
    const { read, written } = reader.encoder.encodeInto(part, dest);
    reader.at += read;
    if (written) return written;
    // Read permits even a one-byte destination. encodeInto emits whole scalars.
    const scalar = String.fromCodePoint(reader.text.codePointAt(reader.at));
    reader.at += scalar.length;
    const bytes = reader.encoder.encode(scalar);
    dest.set(bytes.subarray(0, dest.length));
    reader.pending = bytes.subarray(dest.length);
    return dest.length;
}
