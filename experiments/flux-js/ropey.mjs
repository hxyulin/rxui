// Compare the same Rust callers with stock Ropey and its automatically linked module tree.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { compileModule } from "./snapshot.mjs";

const direct = !!process.env.RXUI_FLUXC;
const defaults = process.argv.includes("--defaults");
if (defaults && !direct) throw new Error("--defaults requires RXUI_FLUXC");
const root = mkdtempSync(join(process.env.RAMTMP || tmpdir(), "flux-ropey-test-"));
const write = (name, source) => writeFileSync(join(root, name), source);
const cargo = process.env.RXUI_CARGO ?? "cargo";
try {
    write(
        "Cargo.toml",
        `[package]
name="rope_probe"
version="0.1.0"
edition="2024"
[workspace]
[lib]
path="lib.rs"
[[example]]
name="oracle"
path="main.rs"
[[example]]
name="layout"
path="layout.rs"
crate-type=["cdylib"]
[dependencies]
document={package="ropey",version="=1.6.1"${defaults ? "" : ',default-features=false,features=["simd"]'}}
${process.argv.includes("--union") ? 'smallvec={version="1",features=["union"]}' : ""}
[dev-dependencies]
serde_json="1"
`,
    );
    write(
        "lib.rs",
        `use document::{Rope,RopeBuilder,MAX_BYTES,MIN_BYTES,MAX_CHILDREN,MIN_CHILDREN};
use document::iter::Chars;
fn remaining(chars:Chars<'_>)->usize { chars.len() }
pub fn traits(s:&str)->(String,usize,bool){
    let mut b=RopeBuilder::default();
    b.append(s);
    let from_slice=Rope::from(b.finish().slice(..));
    let from_text=Rope::from(s);
    (from_slice.to_string(),remaining(from_text.chars()),from_slice==s)
}
pub fn dimensions()->Vec<usize>{
    vec![MAX_BYTES,MIN_BYTES,MAX_CHILDREN,MIN_CHILDREN]
}
pub fn create(s:&str)->Rope{Rope::from_str(s)}
pub fn snapshot(r:&Rope)->Rope{r.clone()}
pub fn apply(r:&mut Rope, start:usize, end:usize, text:&str, mode:usize){
    match mode {
        0=>r.insert(start,text),
        1=>r.remove(start..end),
        2=>{let rest=r.split_off(start);r.append(rest);}
        3=>{let mut b=RopeBuilder::new();b.append(text);b.append("\\r");b.append("\\n");r.append(b.finish());}
        4=>r.remove(..end),
        5=>r.remove(start..),
        6=>r.remove(start..=end),
        7=>r.insert_char(start,'𠮷'),
        _=>*r=Rope::from_str(text),
    }
}
pub fn inspect(r:&Rope, seed:usize)->Vec<usize>{
    let c=seed%(r.len_chars()+1);
    let b=seed%(r.len_bytes()+1);
    let u=seed%(r.len_utf16_cu()+1);
    let l=seed%(r.len_lines()+1);
    vec![r.len_chars(),r.len_bytes(),r.len_utf16_cu(),r.len_lines(),
        r.char_to_byte(c), r.char_to_line(c),r.char_to_utf16_cu(c),r.utf16_cu_to_char(u),
        r.byte_to_char(b),r.byte_to_line(b),r.line_to_byte(l),r.line_to_char(l)]
}
pub fn sample(r:&Rope,seed:usize)->(String, String, usize, usize){
    let at=seed%(r.len_chars()+1);
    let end=(at+1179).min(r.len_chars());
    let slice=r.slice(at..end);
    let mut part=String::new();
    for s in slice.chunks(){part.push_str(s);}
    let mut line=String::new();
    for s in r.line(r.char_to_line(at)).chunks(){line.push_str(s);}
    let bytes=r.byte_slice(r.char_to_byte(at)..r.char_to_byte(end));
    assert!(slice.to_string()==part);
    assert!(r.get_byte_slice(0..r.len_bytes()+1).is_none());
    assert!(r.get_slice(0..r.len_chars()+1).is_none());
    let head=slice.slice(..slice.len_chars().min(7));
    assert!(head.chars().collect::<String>()==head.to_string());
    assert!(head.bytes().collect::<Vec<u8>>()==head.to_string().as_bytes());
    assert!(r.chars_at(at).next()==head.chars().next());
    assert!(r.bytes_at(r.char_to_byte(at)).next()==head.bytes().next());
    assert!(r.chars_at(at).prev()==r.get_char(at.wrapping_sub(1)));
    assert!(bytes.len_bytes()==part.len() && bytes.len_chars()==end-at);
    (part,line,slice.len_utf16_cu(),slice.len_lines())
}
pub fn compact(r:&Rope)->(usize,usize){
    let mut compacted=r.clone();
    let before=compacted.capacity();
    compacted.shrink_to_fit();
    assert!(compacted.to_string()==r.to_string());
    (before,compacted.capacity())
}
pub fn line_info(r:&Rope,seed:usize)->(String,String,Vec<usize>){
    let i=seed%r.len_lines();
    let first=r.line_to_char(i);
    let last=r.line_to_char((i+2).min(r.len_lines()));
    let s=r.slice(first..last);
    let n=s.len_lines();
    let p=seed%(s.len_chars()+1);
    let mut sizes=Vec::new();
    for l in s.lines(){sizes.push(l.len_bytes());}
    sizes.push(s.char_to_byte(p));
    sizes.push(s.char_to_line(p));
    sizes.push(s.char_to_utf16_cu(p));
    sizes.push(s.line_to_char(n-1));
    let start=r.lines_at(i).next().unwrap().to_string();
    let end=s.lines_at(n).prev().unwrap().to_string();
    (start,end,sizes)
}
pub fn read(r:&Rope)->String{
    let mut s=String::new();
    for chunk in r.chunks(){s.push_str(chunk);}
    let mut end=s.len();
    for chunk in r.chunks_at_byte(end).0.reversed(){
        end-=chunk.len();
        assert!(&s[end..end+chunk.len()]==chunk);
    }
    assert!(end==0);
    s
}`,
    );
    write(
        "main.rs",
        `use rope_probe::*;
fn main(){
    println!("{:?}",dimensions());
    for s in ["", "é🙂中", &"abcd中".repeat(700)] {
        println!("{}",serde_json::to_string(&traits(s)).unwrap());
    }
    let cases:Vec<(usize,usize,usize,String,usize)>=serde_json::from_reader(std::io::stdin()).unwrap();
    let mut r=create("");
    for (start,end,mode,text,seed) in cases{
        let saved=snapshot(&r);
        apply(&mut r,start,end,&text,mode);
        assert_eq!(read(&r),r.to_string());
        println!("{}",serde_json::to_string(&(inspect(&r,seed),inspect(&saved,seed),r.to_string(),sample(&r,seed),line_info(&r,seed),if mode==8 {Some(compact(&r))}else{None})).unwrap());
    }
}`,
    );
    let seed = 805;
    function random(n) {
        seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
        return Math.floor((seed / 4294967296) * n);
    }
    const cases = [];
    let len = 0;
    function op(start, end, mode, text = "") {
        cases.push([start, end, mode, text, random(0x100000000)]);
        if (mode === 8) len = [...text].length;
        else if (mode === 0 || mode === 3) len += [...text].length + (mode === 3 ? 2 : 0);
        else if (mode === 7) len++;
        else if (mode !== 2) len -= end - start + Number(mode === 6);
    }
    const line = "中🙂𠮷ab\r\né\n" + (defaults ? "\r\v\f\u0085\u2028\u2029" : "");
    for (const size of [983, 984, 985, 29000, 130000]) {
        op(0, len, 8, "x".repeat(size) + "\r\n" + line.repeat(31));
        op(0, len, 1);
        op(0, 0, 0, "x".repeat(size) + "\r\n" + line);
        op(size + 1, size + 1, 2);
        op(size, size + 2, 1);
        op(size, size, 0, "\r");
        op(size + 1, size + 1, 0, "\n");
    }
    const fragments = ["", "a", "\n", "\r", "𠮷", "\r\n", line, line.repeat(80), line.repeat(480)];
    for (let i = 0; i < 1500; i++) {
        let start = random(len + 1),
            end = start + random(len - start + 1);
        const mode = len === 0 ? 0 : [0, 0, 0, 0, 1, 1, 2, 3, 4, 5, 6, 7][random(12)];
        if (mode === 4) start = 0;
        if (mode === 5) end = len;
        if (mode === 6) {
            start = Math.min(start, len - 1);
            end = Math.min(end, len - 1);
        }
        op(start, end, mode, fragments[random(fragments.length)]);
    }
    // Capacity depends on pointer width. Use the same locked crate sources
    // with Rust's 32-bit target solely for these layout-dependent assertions.
    const samples = cases.filter(c => c[2] === 8).map(c => c[3]);
    write(
        "layout.rs",
        `use rope_probe::*;
#[unsafe(no_mangle)]
pub extern "C" fn dimension(i:usize)->usize { dimensions()[i] }
#[unsafe(no_mangle)]
pub extern "C" fn capacity(i:usize)->u64 {
    let samples=[${samples.map(s => JSON.stringify(s).replaceAll("\\u000b", "\\x0b").replaceAll("\\f", "\\x0c")).join(",")}];
    let (a,b)=compact(&create(samples[i]));
    ((a as u64)<<32) | b as u64
}`,
    );
    const output = execFileSync(
        cargo,
        ["run", "--example", "oracle", "--release", "--offline", "--target-dir", join(root, "target")],
        {
            cwd: root,
            input: JSON.stringify(cases),
            encoding: "utf8",
            maxBuffer: 64 * 1024 * 1024,
        },
    )
        .trim()
        .split("\n");
    const dimensions = JSON.parse(output.shift());
    const traits = output.splice(0, 3).map(s => JSON.parse(s));
    assert.equal(output.length, cases.length);
    const file = join(root, "compiled.mjs");
    const route = compileModule(join(root, "lib.rs"), file, join(root, "Cargo.toml"));
    assert.equal(route, direct ? "cargo" : "linked");
    const capacities = [];
    if (direct) {
        const target = "wasm32-unknown-unknown";
        execFileSync(
            cargo,
            [
                "build",
                "--locked",
                "--offline",
                "--release",
                "--example",
                "layout",
                "--target",
                target,
                "--target-dir",
                join(root, "target"),
            ],
            { cwd: root },
        );
        const wasm = readFileSync(join(root, "target", target, "release", "examples", "layout.wasm"));
        const { instance } = await WebAssembly.instantiate(wasm);
        for (let i = 0; i < dimensions.length; i++) dimensions[i] = instance.exports.dimension(i);
        for (let i = 0; i < samples.length; i++) {
            const n = instance.exports.capacity(i);
            capacities.push([Number(n >> 32n), Number(n & 0xffffffffn)]);
        }
    }
    globalThis.WebAssembly = undefined;
    const js = await import(pathToFileURL(file));
    for (const [i, s] of ["", "é🙂中", "abcd中".repeat(700)].entries())
        assert.deepEqual(js.traits(s), traits[i], "automatic traits " + i);
    assert.deepEqual(js.dimensions(), dimensions, "Rust tree layout");
    console.log(
        direct ? "Direct Flux and Rust wasm32 layout" : "Linked JS and native Rust layout",
        dimensions,
    );
    const r = js.create("");
    let previous = "";
    for (const [i, [start, end, mode, text, at]] of cases.entries()) {
        const saved = js.snapshot(r);
        js.apply(r, start, end, text, mode);
        const [state, old, contents, slice, lines, sizes] = JSON.parse(output[i]);
        assert.deepEqual(js.inspect(r, at), state, "coordinates at " + i);
        assert.deepEqual(js.inspect(saved, at), old, "snapshot coordinates at " + i);
        assert.deepEqual(js.sample(r, at), slice, "slice at " + i);
        assert.deepEqual(js.line_info(r, at), lines, "lines at " + i);
        if (sizes) assert.deepEqual(js.compact(r), direct ? capacities.shift() : sizes, "capacity at " + i);
        assert.equal(js.read(r), contents, "edited text at " + i);
        assert.equal(js.read(saved), previous, "snapshot at " + i);
        previous = contents;
    }
    console.log(cases.length, "Ropey operations matched native Rust, including snapshots");
} finally {
    rmSync(root, { recursive: true, force: true });
}
