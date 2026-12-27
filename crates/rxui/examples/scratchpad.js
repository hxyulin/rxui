// The browser owns the file chooser. Pass only the file name and text back to Rust.
export function pick(done) {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = "text/*,.txt,.md,.rs,.toml";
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
