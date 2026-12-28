//! Safe library operations on JavaScript values, found by the path and
//! types that Flux resolved. No layouts, allocator hooks or pointers cross
//! this boundary, and a function without a case here stops the compiler.
use crate::types::{Kind, Program, Res, convert, integer, limits, wide};
use flux_hir::{FunctionId, Owner};
use flux_mir::fn_method_kind;
use flux_ty::{FloatTy, GenericArgs, IntTy, Mutability, Ty, TyKind};

pub fn string(ty: Ty) -> bool {
    matches!(ty.kind(), TyKind::Ref(Mutability::Not, Ty::STR))
}

pub fn named(ty: Ty, name: &str) -> bool {
    matches!(ty.kind(), TyKind::Adt(id, []) if id.name.as_str() == name)
}

const HELPERS: &str = include_str!("helpers.js");

/// The source of the helpers in use and of those they call.
pub fn helpers(used: &[&'static str]) -> String {
    let mut chunks: Vec<(&str, String)> = Vec::new();
    let mut lead = String::new();
    let mut open = false;
    for source in HELPERS.lines() {
        if let Some(rest) = source.strip_prefix("function ") {
            let name = rest.split('(').next().unwrap();
            chunks.push((name, std::mem::take(&mut lead)));
            open = true;
        }
        let line = source.trim_start();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        let text = if open {
            &mut chunks.last_mut().unwrap().1
        } else {
            &mut lead
        };
        text.push_str(line);
        text.push('\n');
        // A function ends at a brace in the first column.
        open &= source != "}";
    }
    let mut wanted: Vec<&str> = used.to_vec();
    let mut i = 0;
    while i < wanted.len() {
        let (_, text) = chunks
            .iter()
            .find(|(n, _)| *n == wanted[i])
            .expect("a helper");
        for (name, _) in &chunks {
            if !wanted.contains(name) && mentions(text, name) {
                wanted.push(name);
            }
        }
        i += 1;
    }
    let chosen = chunks.iter().filter(|(name, _)| wanted.contains(name));
    chosen.map(|(_, text)| text.as_str()).collect()
}

/// Whether a helper's source uses the name, rather than a property or a
/// word in a message.
fn mentions(text: &str, name: &str) -> bool {
    text.match_indices(name).any(|(i, _)| {
        let (before, after) = (&text[..i], &text[i + name.len()..]);
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let property = before.ends_with('.') && !before.ends_with("...");
        let prose = after
            .strip_prefix(' ')
            .is_some_and(|t| t.starts_with(char::is_alphabetic));
        !(before.ends_with(word) || after.starts_with(word) || property || prose)
    })
}

/// What a string method searches for.
enum Pattern {
    Text(String),
    /// A function from a `char` to `bool`.
    Test(String),
}

fn pattern(p: &Program, expr: &str, ty: Ty) -> Res<Pattern> {
    let (x, ty) = p.view(expr.into(), ty);
    match p.kind(ty) {
        Kind::Text => Ok(Pattern::Text(x)),
        Kind::Char => Ok(Pattern::Text(format!("String.fromCodePoint({x})"))),
        Kind::Function => Ok(Pattern::Test(x)),
        Kind::List(Ty::CHAR) => Ok(Pattern::Test(format!("c=>{x}.includes(c)"))),
        _ => Err(format!("unsupported pattern {ty}")),
    }
}

pub(crate) fn path(p: &Program, function: FunctionId) -> String {
    let data = &p.hir.items.functions[function];
    let path = p.hir.items.function_path(data);
    if data.owner.is_none() && data.ctor.is_none() {
        format!("{}::{path}", p.hir.items.module_path(data.loc.module))
    } else {
        path
    }
}

/// The JavaScript expression for a call.
pub fn call(
    p: &Program,
    function: FunctionId,
    generics: GenericArgs,
    args: &[(String, Ty)],
    ret: Ty,
    pass_cache: bool,
) -> Res {
    if ret != Ty::NEVER && !p.supported(ret) {
        return Err(format!("unsupported type {ret}"));
    }
    let items = &p.hir.items;
    if fn_method_kind(items, function).is_some() {
        let [callee, (tuple, tuple_ty)] = args else {
            return Err("unsupported call operator".into());
        };
        let (callee, ty) = p.view(callee.0.clone(), callee.1);
        if p.kind(ty) != Kind::Function {
            return Err(format!("unsupported call of {ty}"));
        }
        return Ok(match p.kind(*tuple_ty) {
            Kind::Unit => format!("{callee}()"),
            _ => format!("{callee}(...{tuple})"),
        });
    }
    let values = || args.iter().map(|(x, _)| x.clone()).collect::<Vec<_>>();
    let found = p.resolve(function, generics);
    if let Some((_, variant)) = items.functions[found.function].ctor {
        return p.aggregate(ret, variant, &values());
    }
    if p.tag_equality(found.function)
        && let [a, b] = args
    {
        return Ok(format!("({}==={})", a.0, b.0));
    }
    if p.hir.is_program(found.function) {
        let mut args = values();
        if pass_cache {
            if p.align
                && !p.app
                && args.len() == 1
                && ret == Ty::int(IntTy::Usize)
                && crate::measure::reusable(p, found)
            {
                return Ok(format!(
                    "{}({},{},textCache)",
                    p.need("measureText"),
                    p.name(found),
                    args[0]
                ));
            }
            args.push("textCache".into());
        }
        return Ok(format!("{}({})", p.name(found), args.join(",")));
    }
    // JavaScript property escapes follow the engine's Unicode version.
    // Compile these predicates and their immutable tables from Flux core
    // so they agree with char::UNICODE_VERSION in this program.
    let name = path(p, function);
    if matches!(
        name.as_str(),
        "char::is_alphabetic"
            | "char::is_alphanumeric"
            | "char::is_numeric"
            | "char::is_uppercase"
            | "char::is_lowercase"
            | "core::char_properties::has_property"
            | "core::char_properties::has_case_property"
    ) {
        return Ok(format!("{}({})", p.name(found), values().join(",")));
    }
    library(p, &name, generics, args, ret).map_err(|e| {
        if e.is_empty() {
            unsupported(p, function, generics)
        } else {
            e
        }
    })
}

fn unsupported(p: &Program, function: FunctionId, generics: GenericArgs) -> String {
    let types: Vec<_> = generics.iter().map(|t| t.to_string()).collect();
    let owner = match p.hir.items.functions[function].owner {
        Some(Owner::Trait(_)) => "trait call",
        _ => "library call",
    };
    format!(
        "unsupported {owner} {} with [{}]",
        path(p, function),
        types.join(", ")
    )
}

/// The bounds of a range value over a list of length `len`.
fn ends(p: &Program, x: &str, ty: Ty, len: &str) -> Res<(String, String)> {
    let start = format!("{x}.start");
    let end = format!("{x}.end");
    match p.kind(ty) {
        Kind::Range("Range", _) => Ok((start, end)),
        Kind::Range("RangeInclusive", _) => Ok((start, format!("{end}+1"))),
        Kind::Range("RangeFrom", _) => Ok((start, len.into())),
        Kind::Range("RangeTo", _) => Ok(("0".into(), end)),
        Kind::Range("RangeToInclusive", _) => Ok(("0".into(), format!("{end}+1"))),
        Kind::Range("RangeFull", _) => Ok(("0".into(), len.into())),
        _ => Err(format!("unsupported index {ty}")),
    }
}

/// `a op b` on numbers, with Rust's checks for division.
fn arithmetic(p: &Program, op: &str, ty: Ty, a: &str, b: &str) -> Res {
    if let Some(int) = ty.as_int()
        && matches!(op, "/" | "%")
    {
        let low = if int.is_signed() {
            limits(int).0
        } else {
            "null".into()
        };
        let rem = op == "%";
        return convert(
            format!("{a}{op}{}({a},{b},{low},{rem})", p.need("divisible")),
            ty,
        );
    }
    match op {
        "<<" | ">>" => Err(format!("unsupported shift by reference of {ty}")),
        "*" if ty.as_int().is_some() && !wide(ty) => convert(format!("Math.imul({a},{b})"), ty),
        _ if matches!(p.kind(ty), Kind::Int(_) | Kind::Float(_) | Kind::Bool) => {
            convert(format!("{a}{op}{b}"), ty)
        }
        _ => Err(String::new()),
    }
}

fn integer_method(p: &Program, ty: Ty, method: &str, x: &[&str], ret: Ty) -> Res {
    let int = ty.as_int().unwrap();
    let (low, high) = limits(int);
    let big = wide(ty);
    let one = if big { "1n" } else { "1" };
    let zero = if big { "0n" } else { "0" };
    // Products of 32-bit values may round, but never across a limit.
    let raw = |op: &str| match x {
        [a, b] if op == "*" && !big => Ok(format!("({a}*{b}||0)")),
        [a, b] => Ok(format!("{a}{op}{b}")),
        _ => Err(String::new()),
    };
    let sign = |op: &str| match op {
        "add" => "+",
        "sub" => "-",
        "mul" => "*",
        "div" => "/",
        _ => "%",
    };
    Ok(match (method, x) {
        ("wrapping_shr" | "wrapping_shl", [a, b]) => {
            crate::types::shift(ty, a, b, Ty::int(IntTy::U32), method == "wrapping_shl")?
        }
        ("wrapping_add" | "wrapping_sub" | "wrapping_mul", [a, b]) => {
            arithmetic(p, sign(&method[9..]), ty, a, b)?
        }
        ("checked_add" | "checked_sub" | "checked_mul", [_, _]) => {
            format!(
                "{}({},{low},{high})",
                p.need("within"),
                raw(sign(&method[8..]))?
            )
        }
        ("saturating_add" | "saturating_sub" | "saturating_mul", [_, _]) => {
            format!(
                "{}({},{low},{high})",
                p.need("clamp"),
                raw(sign(&method[11..]))?
            )
        }
        ("checked_div" | "checked_rem", [a, b]) => {
            let value = convert(raw(sign(&method[8..]))?, ty)?;
            let overflow = match int.is_signed() {
                true => format!("||{a}==={low}&&{b}==-1"),
                false => String::new(),
            };
            format!("({b}=={zero}{overflow}?null:{value})")
        }
        ("rem_euclid", [a, b]) => {
            let rem = arithmetic(p, "%", ty, a, b)?;
            if !int.is_signed() {
                return Ok(rem);
            }
            format!("(r=>r<{zero}?({b}<{zero}?r-{b}:r+{b}):r)({rem})")
        }
        ("abs", [a]) => convert(format!("{a}<{zero}?-{a}:{a}"), ty)?,
        ("unsigned_abs", [a]) => convert(format!("{a}<{zero}?-{a}:{a}"), ret)?,
        ("abs_diff", [a, b]) => convert(format!("{a}<{b}?{b}-{a}:{a}-{b}"), ret)?,
        ("signum", [a]) => format!("({a}>{zero}?{one}:{a}<{zero}?-{one}:{zero})"),
        ("is_positive", [a]) => format!("({a}>{zero})"),
        ("is_negative", [a]) => format!("({a}<{zero})"),
        ("pow" | "wrapping_pow", [a, b]) => {
            let product = arithmetic(p, "*", ty, "a", "b")?;
            format!("{}({a},{b},{one},(a,b)=>{product})", p.need("power"))
        }
        ("count_ones", [a]) if !big => format!("{}({a})", p.need("bitCount")),
        ("rotate_left", [a, n]) if int == IntTy::U32 => format!("({a}<<{n}|{a}>>>32-{n})>>>0"),
        ("rotate_right", [a, n]) if int == IntTy::U32 => format!("({a}>>>{n}|{a}<<32-{n})>>>0"),
        ("is_power_of_two", [a]) if !big => format!("({a}>0&&({a}&{a}-1)===0)"),
        ("leading_zeros", [a]) if matches!(int, IntTy::U32 | IntTy::I32 | IntTy::Usize) => {
            format!("Math.clz32({a})")
        }
        ("min_value", []) => low,
        ("max_value", []) => high,
        (name, [c])
            if int == IntTy::U8
                && (name.starts_with("is_ascii") || name.starts_with("to_ascii_")) =>
        {
            return char_method(p, name, &[c]);
        }
        _ => return Err(String::new()),
    })
}

fn float_method(p: &Program, ty: Ty, method: &str, x: &[&str]) -> Res {
    let single = ty.as_float() == Some(FloatTy::F32);
    Ok(match (method, x) {
        ("floor" | "ceil" | "trunc" | "abs", [a]) => format!("Math.{method}({a})"),
        ("sqrt", [a]) if single => format!("Math.fround(Math.sqrt({a}))"),
        ("sqrt", [a]) => format!("Math.sqrt({a})"),
        ("round", [a]) => format!("{}({a})", p.need("roundAway")),
        ("is_nan", [a]) => format!("({a}!=={a})"),
        ("is_finite", [a]) => format!("Number.isFinite({a})"),
        ("is_infinite", [a]) => format!("(Math.abs({a})===Infinity)"),
        // Rust ignores a NaN operand.
        ("min" | "max", [a, b]) => {
            format!("({a}!=={a}?{b}:{b}!=={b}?{a}:Math.{method}({a},{b}))")
        }
        _ => return Err(String::new()),
    })
}

fn char_method(p: &Program, method: &str, x: &[&str]) -> Res {
    let test = |class: &str, c: &str| format!("/{class}/u.test(String.fromCodePoint({c}))");
    Ok(match (method, x) {
        ("is_ascii_digit", [c]) => format!("({c}>=48&&{c}<=57)"),
        ("is_ascii", [c]) => format!("({c}<128)"),
        ("is_ascii_control", [c]) => format!("({c}<32||{c}===127)"),
        ("is_ascii_alphabetic", [c]) => format!("((({c}|32)-97>>>0)<26)"),
        ("is_ascii_alphanumeric", [c]) => format!("((({c}|32)-97>>>0)<26||({c}-48>>>0)<10)"),
        ("is_ascii_uppercase", [c]) => format!("({c}>=65&&{c}<=90)"),
        ("is_ascii_lowercase", [c]) => format!("({c}>=97&&{c}<=122)"),
        ("is_ascii_hexdigit", [c]) => test("[0-9A-Fa-f]", c),
        ("is_ascii_punctuation", [c]) => test("[!-\\/:-@[-`{-~]", c),
        ("is_ascii_whitespace", [c]) => format!("({c}===32||({c}-9>>>0)<5&&{c}!==11)"),
        ("is_whitespace", [c]) => test("\\p{White_Space}", c),
        ("is_control", [c]) => test("\\p{Cc}", c),
        ("to_ascii_lowercase", [c]) => format!("({c}>=65&&{c}<=90?{c}+32:{c})"),
        ("to_ascii_uppercase", [c]) => format!("({c}>=97&&{c}<=122?{c}-32:{c})"),
        ("eq_ignore_ascii_case", [a, b]) => {
            let fold = |c: &str| format!("({c}>=65&&{c}<=90?{c}+32:{c})");
            format!("({}==={})", fold(a), fold(b))
        }
        ("len_utf16", [c]) => format!("({c}<65536?1:2)"),
        ("encode_utf8", [c, dst]) => format!("{}({c},{dst})", p.need("writeChar")),
        ("len_utf8", [c]) => format!("({c}<128?1:{c}<2048?2:{c}<65536?3:4)"),
        ("to_digit", [c, radix]) => format!("{}({c},{radix})", p.need("digit")),
        ("is_digit", [c, radix]) => format!("({}({c},{radix})!==null)", p.need("digit")),
        ("from_u32", [c]) => format!("({c}>1114111||{c}>>>11===27?null:{c})"),
        ("from_digit", [d, radix]) => format!("({d}<{radix}?{d}<10?{d}+48:{d}+87:null)"),
        _ => return Err(String::new()),
    })
}

fn text_method(
    p: &Program,
    method: &str,
    x: &[&str],
    args: &[(String, Ty)],
    generics: GenericArgs,
    ret: Ty,
) -> Res {
    let s = x.first().copied().unwrap_or_default();
    let find = |test: &str, i: usize| -> Res {
        Ok(match pattern(p, &args[i].0, args[i].1)? {
            Pattern::Text(t) => format!("{s}.{test}({t})"),
            Pattern::Test(f) if test == "indexOf" => format!("{}({s},{f})", p.need("findTest")),
            Pattern::Test(_) => return Err(String::new()),
        })
    };
    let list = |items: String| format!("{}({items})", p.need("iter"));
    let split = |i: usize| -> Res {
        Ok(match pattern(p, &args[i].0, args[i].1)? {
            Pattern::Text(t) => format!("{}({s},{t})", p.need("splitText")),
            Pattern::Test(f) => format!("{}({s},{f})", p.need("splitTest")),
        })
    };
    let trim = |start: bool, end: bool| -> Res {
        Ok(match pattern(p, &args[1].0, args[1].1)? {
            Pattern::Text(t) => format!("{}({s},{t},{start},{end})", p.need("trimText")),
            Pattern::Test(f) => format!("{}({s},{f},{start},{end})", p.need("trimTest")),
        })
    };
    let end = |x: &str| {
        x.strip_prefix("END")
            .map_or(x.to_owned(), |_| "undefined".into())
    };
    Ok(match (method, x) {
        ("as_str" | "to_owned" | "into_string" | "to_string" | "into_boxed_str", [_])
        | ("as_ref", [_]) => s.into(),
        ("len", [_]) => format!("{}({s})", p.need("byteLength")),
        ("as_bytes", [_]) => format!("{}({s})", p.need("encode")),
        ("into_bytes", [_]) => format!("Array.from({}({s}))", p.need("encode")),
        ("is_empty", [_]) => format!("({s}.length===0)"),
        ("encode_utf16", [_]) => format!("{}({s})", p.need("utf16")),
        ("chars", [_]) => format!("{}({s})", p.need("chars")),
        ("char_indices", [_]) => format!("{}({s})", p.need("charIndices")),
        ("bytes", [_]) => format!("{}({s})", p.need("textBytes")),
        ("is_ascii", [_]) => format!(r"!/[^\x00-\x7f]/.test({s})"),
        ("to_ascii_lowercase", [_]) => format!("{}({s})", p.need("asciiFold")),
        ("to_ascii_uppercase", [_]) => format!("{s}.replace(/[a-z]/g,c=>c.toUpperCase())"),
        ("to_lowercase", [_]) => format!("{s}.toLowerCase()"),
        ("to_uppercase", [_]) => format!("{s}.toUpperCase()"),
        ("eq_ignore_ascii_case", [a, b]) => {
            let fold = p.need("asciiFold");
            format!("({fold}({a})==={fold}({b}))")
        }
        ("repeat", [_, n]) => format!("{s}.repeat({n})"),
        ("trim", [_]) => format!("{}({}({s}))", p.need("trimEnd"), p.need("trimStart")),
        ("trim_start", [_]) => format!("{}({s})", p.need("trimStart")),
        ("trim_end", [_]) => format!("{}({s})", p.need("trimEnd")),
        ("trim_matches", [_, _]) => trim(true, true)?,
        ("trim_start_matches", [_, _]) => trim(true, false)?,
        ("trim_end_matches", [_, _]) => trim(false, true)?,
        ("contains", [_, _]) => match pattern(p, &args[1].0, args[1].1)? {
            Pattern::Text(t) => format!("{s}.includes({t})"),
            Pattern::Test(f) => format!("({}({s},{f})>=0)", p.need("findTest")),
        },
        ("starts_with", [_, _]) => match pattern(p, &args[1].0, args[1].1)? {
            Pattern::Text(t) => format!("{s}.startsWith({t})"),
            Pattern::Test(f) => format!("({s}.length>0&&({f})({s}.codePointAt(0)))"),
        },
        ("ends_with", [_, _]) => find("endsWith", 1)?,
        ("strip_prefix", [_, _]) => match pattern(p, &args[1].0, args[1].1)? {
            Pattern::Text(t) => format!("({s}.startsWith({t})?{s}.slice({t}.length):null)"),
            Pattern::Test(_) => return Err(String::new()),
        },
        ("strip_suffix", [_, _]) => match pattern(p, &args[1].0, args[1].1)? {
            Pattern::Text(t) => {
                format!("({s}.endsWith({t})?{s}.slice(0,{s}.length-{t}.length):null)")
            }
            Pattern::Test(_) => return Err(String::new()),
        },
        ("find", [_, _]) => format!("{}({s},{})", p.need("byteOffset"), find("indexOf", 1)?),
        ("rfind", [_, _]) => format!("{}({s},{})", p.need("byteOffset"), find("lastIndexOf", 1)?),
        ("split_once" | "rsplit_once", [_, _]) => {
            let Pattern::Text(t) = pattern(p, &args[1].0, args[1].1)? else {
                return Err(String::new());
            };
            let find = if method == "split_once" {
                "indexOf"
            } else {
                "lastIndexOf"
            };
            format!("{}({s},{t},{s}.{find}({t}))", p.need("splitOnce"))
        }
        ("split_inclusive", [_, c]) if args[1].1 == Ty::CHAR => format!(
            "{}({s},String.fromCodePoint({c}))",
            p.need("splitInclusive")
        ),
        ("split", [_, _]) => list(split(1)?),
        ("splitn", [_, n, _]) => {
            let Pattern::Text(t) = pattern(p, &args[2].0, args[2].1)? else {
                return Err(String::new());
            };
            list(format!("{}({},{n},{t})", p.need("splitLimit"), split(2)?))
        }
        ("split_whitespace", [_]) => list(format!("{}({s})", p.need("words"))),
        ("lines", [_]) => list(format!("{}({s})", p.need("lines"))),
        ("replace", [_, _, to]) => match pattern(p, &args[1].0, args[1].1)? {
            Pattern::Text(t) => format!("{}({s},{t}).join({to})", p.need("splitText")),
            Pattern::Test(f) => format!("{}({s},{f}).join({to})", p.need("splitTest")),
        },
        ("is_char_boundary", [_, i]) => format!("({}({s},{i})>=0)", p.need("units")),
        ("split_at", [_, i]) => {
            format!("{}({s},{i})", p.need("splitAtText"))
        }
        ("get", [_, _]) => {
            let (r, ty) = p.view(args[1].0.clone(), args[1].1);
            let (a, b) = ends(p, &r, ty, "END")?;
            format!("{}({s},{a},{})", p.need("getText"), end(&b))
        }
        ("parse", [_]) => return parse(p, s, generics[0], ret),
        // Changes of a string held in a cell.
        ("push_str", [_, t]) => format!("{s}+={t}"),
        ("push", [_, c]) => format!("{s}+=String.fromCodePoint({c})"),
        ("clear", [_]) => format!("{s}=''"),
        ("reserve", [_, _]) => "undefined".into(),
        ("insert", [_, i, c]) => {
            format!(
                "{s}={}({s},{i},String.fromCodePoint({c}))",
                p.need("insertText")
            )
        }
        ("insert_str", [_, i, t]) => format!("{s}={}({s},{i},{t})", p.need("insertText")),
        ("remove", [_, i]) => format!("{}({},{i})", p.need("removeText"), args[0].0),
        ("pop", [_]) => format!("{}({})", p.need("popText"), args[0].0),
        ("truncate", [_, n]) => {
            let encode = p.need("encode");
            format!(
                "{s}={n}<{encode}({s}).length?{}({s},0,{n}):{s}",
                p.need("sliceText")
            )
        }
        ("retain", [_, f]) => {
            format!("{s}=[...{s}].filter(c=>{f}(c.codePointAt(0))).join('')")
        }
        _ => return Err(String::new()),
    })
}

fn parse(p: &Program, s: &str, ty: Ty, ret: Ty) -> Res {
    if !p.supported(ret) {
        return Err(String::new());
    }
    match p.kind(ty) {
        Kind::Int(int) => {
            let (low, high) = limits(int);
            Ok(format!(
                "{}({s},{low},{high},{})",
                p.need("parseInteger"),
                integer(0, int)
            ))
        }
        Kind::Float(FloatTy::F64) => Ok(format!("{}({s})", p.need("parseFloat64"))),
        Kind::Record(_) | Kind::Enum(_) => Ok(format!(
            "{}({s})",
            p.implementation("core::str::FromStr", "from_str", &[ty])?
        )),
        _ => Err(String::new()),
    }
}

fn option_method(p: &Program, method: &str, x: &[&str], args: &[(String, Ty)], ret: Ty) -> Res {
    let v = x.first().copied().unwrap_or_default();
    let Kind::Option(item) = p.kind(p.view(args[0].0.clone(), args[0].1).1) else {
        return Err(String::new());
    };
    let some = |then: String| format!("({v}===null?null:{then})");
    let raw = |i: usize| args[i].0.as_str();
    Ok(match (method, x) {
        ("is_some", [_]) => format!("({v}!==null)"),
        ("is_none", [_]) => format!("({v}===null)"),
        ("as_deref", [_]) if matches!(p.kind(item), Kind::Shared(_)) => some(format!("{v}.value")),
        ("as_ref" | "as_deref", [_]) => v.into(),
        ("copied" | "cloned", [_]) => {
            let Kind::Ref(mode, t) = p.kind(item) else {
                return Err(String::new());
            };
            let value = if mode == Mutability::Mut && !p.identity(t) {
                format!("{v}.value")
            } else {
                v.to_owned()
            };
            some(if method == "copied" {
                p.copy(&value, t)?
            } else {
                p.clone(&value, t)?
            })
        }
        // The payload's place is the option's own.
        ("as_mut", [_]) if p.identity(item) => v.into(),
        ("as_mut", [_]) => some(raw(0).into()),
        ("unwrap", [_]) => {
            format!(
                "({v}??{}(\"called `Option::unwrap()` on a `None` value\"))",
                p.need("fail")
            )
        }
        ("expect", [_, m]) => format!("({v}??{}({m}))", p.need("fail")),
        ("unwrap_or", [_, _]) => format!("({v}??{})", raw(1)),
        ("unwrap_or_default", [_]) => format!("({v}??{})", p.default(ret)?),
        ("unwrap_or_else", [_, f]) => format!("({v}??{f}())"),
        ("map" | "and_then", [_, f]) => some(format!("{f}({v})")),
        ("inspect", [_, f]) => some(format!("({f}({v}),{v})")),
        ("map_or", [_, _, f]) => format!("({v}===null?{}:{f}({v}))", raw(1)),
        ("map_or_else", [_, d, f]) => format!("({v}===null?{d}():{f}({v}))"),
        ("is_some_and", [_, f]) => format!("({v}!==null&&{f}({v}))"),
        ("is_none_or", [_, f]) => format!("({v}===null||{f}({v}))"),
        ("filter", [_, f]) => format!("({v}!==null&&{f}({v})?{v}:null)"),
        ("ok_or", [_, _]) => format!("({v}===null?[1,{}]:[0,{v}])", raw(1)),
        ("ok_or_else", [_, f]) => format!("({v}===null?[1,{f}()]:[0,{v}])"),
        ("or", [_, _]) => format!("({v}??{})", raw(1)),
        ("or_else", [_, f]) => format!("({v}??{f}())"),
        ("and", [_, _]) => some(raw(1).into()),
        ("xor", [_, _]) => {
            format!("({v}===null?{0}:{0}===null?{v}:null)", raw(1))
        }
        ("zip", [_, _]) => format!("({v}===null||{0}===null?null:[{v},{0}])", raw(1)),
        ("unzip", [_]) => format!("({v}??[null,null])"),
        ("take_if", [_, f]) => {
            let place = if p.identity(item) { v } else { raw(0) };
            format!(
                "({v}!==null&&{f}({place})?{}({},null):null)",
                p.need("replace"),
                raw(0)
            )
        }
        ("get_or_insert_default", [_]) => {
            let default = p.default(item)?;
            if p.identity(item) {
                format!("({v}??={default})")
            } else {
                format!("({v}??={default},{})", raw(0))
            }
        }
        ("take", [_]) => format!("{}({},null)", p.need("replace"), raw(0)),
        ("replace", [_, _]) => format!("{}({},{})", p.need("replace"), raw(0), raw(1)),
        ("insert", [_, _]) if !p.identity(item) => format!("({v}={},{})", raw(1), raw(0)),
        ("get_or_insert", [_, _]) if !p.identity(item) => format!("({v}??={},{})", raw(1), raw(0)),
        ("insert", [_, _]) => format!("({v}={})", raw(1)),
        ("get_or_insert", [_, _]) => format!("({v}??={})", raw(1)),
        ("get_or_insert_with", [_, f]) if p.identity(item) => format!("({v}??={f}())"),
        ("get_or_insert_with", [_, f]) => format!("({v}??={f}(),{})", raw(0)),
        ("iter" | "into_iter", [_]) => format!("{}({v}===null?[]:[{v}])", p.need("iter")),
        _ => return Err(String::new()),
    })
}

fn result_method(p: &Program, method: &str, x: &[&str], args: &[(String, Ty)], ret: Ty) -> Res {
    let v = x.first().copied().unwrap_or_default();
    let ty = p.view(args[0].0.clone(), args[0].1).1;
    let Kind::Result(ok, err) = p.kind(ty) else {
        return Err(String::new());
    };
    let raw = |i: usize| args[i].0.as_str();
    let payload = format!("{v}[1]");
    let shown = |ty: Ty| p.text("Debug", &payload, ty, "");
    let fail = |message: String| format!("{}({message})", p.need("fail"));
    Ok(match (method, x) {
        ("is_ok", [_]) => format!("({v}[0]===0)"),
        ("is_err", [_]) => format!("({v}[0]===1)"),
        ("ok", [_]) => format!("({v}[0]?null:{payload})"),
        ("err", [_]) => format!("({v}[0]?{payload}:null)"),
        ("as_ref", [_]) => v.into(),
        ("unwrap", [_]) => {
            let message = format!(
                "\"called `Result::unwrap()` on an `Err` value: \"+{}",
                shown(err)?
            );
            format!("({v}[0]?{}:{payload})", fail(message))
        }
        ("expect", [_, m]) => {
            format!(
                "({v}[0]?{}:{payload})",
                fail(format!("{m}+\": \"+{}", shown(err)?))
            )
        }
        ("unwrap_err", [_]) => {
            let message = format!(
                "\"called `Result::unwrap_err()` on an `Ok` value: \"+{}",
                shown(ok)?
            );
            format!("({v}[0]?{payload}:{})", fail(message))
        }
        ("unwrap_or", [_, _]) => format!("({v}[0]?{}:{payload})", raw(1)),
        ("unwrap_or_default", [_]) => format!("({v}[0]?{}:{payload})", p.default(ret)?),
        ("unwrap_or_else", [_, f]) => format!("({v}[0]?{f}({payload}):{payload})"),
        ("map", [_, f]) => format!("({v}[0]?{v}:[0,{f}({payload})])"),
        ("map_err", [_, f]) => format!("({v}[0]?[1,{f}({payload})]:{v})"),
        ("map_or", [_, _, f]) => format!("({v}[0]?{}:{f}({payload}))", raw(1)),
        ("map_or_else", [_, d, f]) => format!("({v}[0]?{d}({payload}):{f}({payload}))"),
        ("and_then", [_, f]) => format!("({v}[0]?{v}:{f}({payload}))"),
        ("or_else", [_, f]) => format!("({v}[0]?{f}({payload}):{v})"),
        ("inspect", [_, f]) => format!("({v}[0]||{f}({payload}),{v})"),
        ("inspect_err", [_, f]) => format!("({v}[0]&&{f}({payload}),{v})"),
        ("and", [_, _]) => format!("({v}[0]?{v}:{})", raw(1)),
        ("or", [_, _]) => format!("({v}[0]?{}:{v})", raw(1)),
        ("is_ok_and", [_, f]) => format!("({v}[0]===0&&{f}({payload}))"),
        ("is_err_and", [_, f]) => format!("({v}[0]===1&&{f}({payload}))"),
        _ => return Err(String::new()),
    })
}

fn list_method(p: &Program, method: &str, x: &[&str], args: &[(String, Ty)]) -> Res {
    let v = x.first().copied().unwrap_or_default();
    let ty = p.view(args[0].0.clone(), args[0].1).1;
    let Kind::List(item) = p.kind(ty) else {
        return Err(String::new());
    };
    let byte_view = p.align && item.as_int() == Some(IntTy::U8);
    let raw = |i: usize| args[i].0.as_str();
    let order = || p.compare(("a", item), ("b", item), true);
    let index = |i: usize| p.kind(args[i].1) == Kind::Int(IntTy::Usize);
    // String bytes and aligned words may be typed arrays. Owned vectors must be resizable.
    let owned = |list: String| match item.as_int() {
        Some(t) if t == IntTy::U8 || p.align => format!("Array.from({list})"),
        _ => list,
    };
    let cells = |get: String| match p.identity(item) {
        true => format!("({v}[{get}]??null)"),
        false => format!(
            "({get}<{v}.length&&{get}>=0?{}({v},{get}):null)",
            p.need("cell")
        ),
    };
    Ok(match (method, x) {
        ("len", [_]) => format!("{v}.length"),
        ("is_empty", [_]) => format!("({v}.length===0)"),
        ("as_slice" | "as_mut_slice" | "into_boxed_slice" | "into_vec" | "as_ref", [_]) => v.into(),
        ("iter", [_]) => format!("{}({v})", p.need("iter")),
        ("iter_mut", [_]) => p.iter_mut(v, ty)?,
        ("to_vec" | "to_owned", [_]) => owned(p.clone(v, ty)?),
        ("contains", [_, _]) => {
            let same = p.equal(("x", item), (raw(1), args[1].1))?;
            match same.strip_prefix("(x===").and_then(|s| s.strip_suffix(')')) {
                Some(wanted) if item.as_float().is_none() => format!("{v}.includes({wanted})"),
                _ => format!("{v}.some(x=>{same})"),
            }
        }
        ("first", [_]) if p.nonnull(item) => format!("({v}[0]??null)"),
        ("last", [_]) if p.nonnull(item) => format!("({v}.at(-1)??null)"),
        ("first_mut", [_]) => cells("0".into()),
        ("last_mut", [_]) => cells(format!("({v}.length-1)")),
        ("get_unchecked", [_, k]) if index(1) => format!("{}({v},{k})", p.need("at")),
        ("get", [_, k]) if index(1) => format!("({v}[{k}]??null)"),
        ("get_mut", [_, k]) if index(1) => cells((*k).into()),
        ("get" | "get_mut", [_, _]) => {
            let (r, ty) = p.view(args[1].0.clone(), args[1].1);
            let (a, b) = ends(p, &r, ty, &format!("{v}.length"))?;
            if method == "get_mut" {
                format!("{}({v},{a},{b},true)", p.need("sliceMut"))
            } else if byte_view {
                format!("{}({v},{a},{b},true)", p.need("byteRange"))
            } else {
                format!("{}({v},{a},{b})", p.need("getRange"))
            }
        }
        ("split_at" | "split_at_mut", [_, i]) => {
            let slice = p.need(if method == "split_at_mut" {
                "sliceMut"
            } else if byte_view {
                "byteRange"
            } else {
                "slice"
            });
            format!("[{slice}({v},0,{i}),{slice}({v},{i},{v}.length)]")
        }
        ("split_first", [_]) if byte_view => {
            format!(
                "({v}.length?[{v}[0],{}({v},1,{v}.length)]:null)",
                p.need("byteRange")
            )
        }
        ("split_last", [_]) if byte_view => {
            format!(
                "({v}.length?[{v}.at(-1),{}({v},0,{v}.length-1)]:null)",
                p.need("byteRange")
            )
        }
        ("split_first", [_]) => format!("({v}.length?[{v}[0],{v}.slice(1)]:null)"),
        ("split_last", [_]) => format!("({v}.length?[{v}.at(-1),{v}.slice(0,-1)]:null)"),
        ("starts_with" | "ends_with", [_, w]) => {
            let same = p.equal(("x", item), ("y", item))?;
            let part = match method {
                "starts_with" => format!("{v}.slice(0,{w}.length)"),
                _ => format!("{v}.slice(Math.max(0,{v}.length-{w}.length))"),
            };
            format!("{}({part},{w},(x,y)=>{same})", p.need("sameList"))
        }
        ("concat", [_]) => match p.kind(p.view(String::new(), item).1) {
            Kind::Text => format!("{v}.join('')"),
            _ => return Err(String::new()),
        },
        ("join", [_, s]) => match (
            p.kind(p.view(String::new(), item).1),
            p.kind(p.view(String::new(), args[1].1).1),
        ) {
            (Kind::Text, Kind::Text) => format!("{v}.join({s})"),
            _ => return Err(String::new()),
        },
        ("windows" | "chunks" | "chunks_exact", [_, n]) => {
            let view = if byte_view {
                format!("{}({v},0,{v}.length)", p.need("byteRange"))
            } else {
                v.to_owned()
            };
            if method == "chunks_exact" {
                format!("{}({view},{n})", p.need("chunksExact"))
            } else {
                let helper = if method == "windows" {
                    "windows"
                } else {
                    "chunks"
                };
                format!("{}({}({view},{n}))", p.need("iter"), p.need(helper))
            }
        }
        ("binary_search", [_, _]) => {
            let order = p.compare(("x", item), (raw(1), args[1].1), true)?;
            format!("{}({v},x=>{order})", p.need("search"))
        }
        ("binary_search_by", [_, f]) => format!("{}({v},{f})", p.need("search")),
        ("binary_search_by_key", [_, _, f]) => {
            let key = callback_result(p, args[2].1)?;
            let order = p.compare((&format!("{f}(x)"), key), (raw(1), args[1].1), true)?;
            format!("{}({v},x=>{order})", p.need("search"))
        }
        ("partition_point", [_, f]) => format!("{}({v},x=>{f}(x)?-1:1)[1]", p.need("search")),
        // Changes of elements.
        ("reverse", [_]) => format!("{v}.reverse()"),
        ("rotate_left", [_, n]) => format!("{}({v},{n})", p.need("rotate")),
        ("rotate_right", [_, n]) => format!("{}({v},{v}.length-{n})", p.need("rotate")),
        ("swap", [_, i, j]) => format!("{}({v},{i},{j})", p.need("swap")),
        ("sort" | "sort_unstable", [_]) => format!("{v}.sort((a,b)=>{})", order()?),
        ("sort_by" | "sort_unstable_by", [_, f]) => format!("{v}.sort({f})"),
        ("sort_by_key" | "sort_unstable_by_key" | "sort_by_cached_key", [_, f]) => {
            let TyKind::Ref(..) = args[0].1.kind() else {
                return Err(String::new());
            };
            let key = callback_result(p, args[1].1)?;
            let order = p.compare((&format!("{f}(a)"), key), (&format!("{f}(b)"), key), true)?;
            format!("{v}.sort((a,b)=>{order})")
        }
        ("fill", [_, _]) if p.immutable(item) => format!("{v}.fill({})", raw(1)),
        // Changes of length.
        ("push", [_, _]) => format!("{v}.push({})", raw(1)),
        ("pop", [_]) if p.nonnull(item) => format!("({v}.pop()??null)"),
        ("clear", [_]) => format!("{v}.length=0"),
        ("reserve" | "shrink_to_fit", [_, ..]) => "undefined".into(),
        ("truncate", [_, n]) => format!("{n}<{v}.length&&({v}.length={n})"),
        ("insert", [_, i, _]) => format!("{}({v},{i},{})", p.need("insert"), raw(2)),
        ("remove", [_, i]) => format!("({}({v},{i}),{v}.splice({i},1)[0])", p.need("at")),
        ("swap_remove", [_, i]) => format!("{}({v},{i})", p.need("swapRemove")),
        ("append", [_, w]) => format!("{w}.splice(0).forEach(x=>{v}.push(x))"),
        ("extend_from_slice", [_, _]) => {
            let (w, ty) = p.view(args[1].0.clone(), args[1].1);
            format!("{}.forEach(x=>{v}.push(x))", p.clone(&w, ty)?)
        }
        ("retain", [_, f]) => format!("{}({v},{f})", p.need("retain")),
        ("retain_mut", [_, f]) if p.identity(item) => format!("{}({v},{f})", p.need("retain")),
        ("retain_mut", [_, f]) => format!(
            "{}({v},(_,i)=>{f}({}({v},i)))",
            p.need("retain"),
            p.need("cell")
        ),
        ("dedup", [_]) => {
            let same = p.equal(("x", item), ("y", item))?;
            format!("{}({v},(x,y)=>{same})", p.need("dedup"))
        }
        // An owned list has no observable iterator effects to defer until drop.
        ("splice", [_, _, items]) if p.kind(args[2].1) == Kind::List(item) => {
            let (r, ty) = p.view(args[1].0.clone(), args[1].1);
            let (a, b) = ends(p, &r, ty, &format!("{v}.length"))?;
            format!("{}({v},{a},{b},{items})", p.need("splice"))
        }
        ("drain", [_, _]) => {
            let (r, ty) = p.view(args[1].0.clone(), args[1].1);
            let (a, b) = ends(p, &r, ty, &format!("{v}.length"))?;
            format!("{}({v},{a},{b})", p.need("drain"))
        }
        ("resize_with", [_, n, f]) => format!("{}({v},{n},{f})", p.need("resize")),
        ("resize", [_, n, _]) => {
            format!(
                "{}({v},{n},()=>{})",
                p.need("resize"),
                p.clone(raw(2), item)?
            )
        }
        ("split_off", [_, i]) => {
            format!("({}({v},{i},{v}.length),{v}.splice({i}))", p.need("slice"))
        }
        _ => return Err(String::new()),
    })
}

/// What a callback of type `ty` returns.
fn callback_result(p: &Program, ty: Ty) -> Res<Ty> {
    match p.view(String::new(), ty).1.kind() {
        TyKind::Closure(_, args) => Ok(p.normalize(flux_ty::ClosureArgs::split(args).ret())),
        TyKind::FnDef(f) => Ok(p.normalize(f.sig.ret())),
        TyKind::FnPtr(f) => Ok(p.normalize(f.ret())),
        _ => Err(format!("unsupported callback {ty}")),
    }
}

fn collect(p: &Program, t: &str, item: Ty, into: Ty) -> Res {
    let text = |ty: Ty| p.kind(p.view(String::new(), ty).1);
    match (p.kind(into), p.kind(item)) {
        (Kind::List(want), _)
            if matches!(p.tag(into), Some("Vec" | "VecDeque")) && want == item =>
        {
            Ok(format!("{}({t})", p.need("toList")))
        }
        (Kind::Map(k, v), Kind::Tuple([key, value])) if *key == k && *value == v => {
            Ok(format!("new Map({}({t}))", p.need("toList")))
        }
        (Kind::Set(k), _) if k == item => Ok(format!("new Set({}({t}))", p.need("toList"))),
        (Kind::Text, _) if text(item) == Kind::Char => Ok(format!("{}({t})", p.need("joinChars"))),
        (Kind::Text, _) if text(item) == Kind::Text => {
            Ok(format!("{}({t}).join('')", p.need("toList")))
        }
        (Kind::Option(want), Kind::Option(item)) => {
            let list = format!("{}({t})", p.need("tryOptions"));
            match collected(p, item, want, "x")? {
                same if same == "x" => Ok(list),
                then => Ok(format!("(x=>x===null?x:{then})({list})")),
            }
        }
        (Kind::Result(want, _), Kind::Result(item, _)) => {
            let list = format!("{}({t})", p.need("tryList"));
            match collected(p, item, want, "x[1]")? {
                same if same == "x[1]" => Ok(list),
                then => Ok(format!("(x=>x[0]?x:[0,{then}])({list})")),
            }
        }
        _ => Err(format!("unsupported collection of {item} into {into}")),
    }
}

/// A list of items as the collection a fallible `collect` asks for.
fn collected(p: &Program, item: Ty, want: Ty, list: &str) -> Res {
    match p.kind(want) {
        Kind::List(t) if t == item && matches!(p.tag(want), Some("Vec" | "VecDeque")) => {
            Ok(list.into())
        }
        Kind::Unit if p.kind(item) == Kind::Unit => Ok("undefined".into()),
        Kind::Text if p.kind(p.view(String::new(), item).1) == Kind::Text => {
            Ok(format!("{list}.join('')"))
        }
        Kind::Text if item == Ty::CHAR => {
            Ok(format!("{list}.map(c=>String.fromCodePoint(c)).join('')"))
        }
        _ => Err(format!("unsupported collection of {item} into {want}")),
    }
}

fn iterator_method(p: &Program, method: &str, args: &[(String, Ty)], x: &[&str], ret: Ty) -> Res {
    let ty = args[0].1;
    // A vector takes its items, or copies of them from references.
    let holds = |list: Ty, item: Ty| match (p.kind(list), p.kind(item)) {
        (Kind::List(t), _) if t == item => true,
        (Kind::List(t), Kind::Ref(Mutability::Not, u)) => t == u && p.immutable(t),
        _ => false,
    };
    // One step of a loop over a range needs no iterator object.
    let (r, inner) = p.view(args[0].0.clone(), ty);
    if method == "len" {
        if p.exact(inner) {
            return Ok(format!("{}.l()", p.iterator(&r, inner)?));
        }
        // Overrides were dispatched in call(). The default
        // ExactSizeIterator::len checks both bounds of size_hint().
        if matches!(p.kind(inner), Kind::Record(_) | Kind::Enum(_)) {
            let hint = p.implementation("core::iter::Iterator", "size_hint", &[inner])?;
            return Ok(format!("{}({hint}({r}))", p.need("exactLength")));
        }
    }
    if method == "next" {
        match p.kind(inner) {
            Kind::Range("Range", _) => return Ok(format!("{}({r})", p.need("next"))),
            Kind::Range("RangeInclusive", _) => {
                return Ok(format!("{}({r})", p.need("nextInclusive")));
            }
            _ => {}
        }
    }
    if method == "by_ref" {
        return Ok(args[0].0.clone());
    }
    if matches!(method, "fmt") {
        return Err(String::new());
    }
    let t = p.iterator(&args[0].0, ty)?;
    let item = p.item(p.view(String::new(), ty).1)?;
    let raw = |i: usize| args[i].0.as_str();
    let with = |helper: &'static str, rest: &[&str]| {
        let mut all = vec![t.as_str()];
        all.extend(rest);
        format!("{}({})", p.need(helper), all.join(","))
    };
    let order = |a: &str, b: &str, ty: Ty| p.compare((a, ty), (b, ty), true);
    let through = |i: usize| -> Res<String> {
        let (value, ty) = p.iterate(raw(i), args[i].1)?;
        p.iterator(&value, ty)
    };
    let back = || match p.double_ended(ty) {
        true => Ok(()),
        false => Err(format!("unsupported iteration of {ty} from its end")),
    };
    // An adapter whose items would end the iteration early.
    if let Kind::Iter(..) = p.kind(ret)
        && !p.present(p.item(ret)?)
    {
        return Err(format!("unsupported iterator of {}", p.item(ret)?));
    }
    Ok(match (method, x) {
        ("next", [_]) => format!("({t}.n()??null)"),
        ("next_back", [_]) => {
            back()?;
            format!("({t}.b()??null)")
        }
        ("map", [_, f]) => with("map", &[f]),
        ("filter", [_, f]) => with("filter", &[f]),
        ("filter_map", [_, f]) => with("filterMap", &[f]),
        ("inspect", [_, f]) => with("map", &[&format!("(f=>x=>(f(x),x))({f})")]),
        ("copied" | "cloned", [_]) => {
            let Kind::Ref(_, inner) = p.kind(item) else {
                return Err(String::new());
            };
            let copy = match method {
                "copied" => p.copy("x", inner)?,
                _ => p.clone("x", inner)?,
            };
            if copy == "x" {
                t.clone()
            } else {
                with("map", &[&format!("x=>{copy}")])
            }
        }
        ("enumerate", [_]) => with("enumerate", &[]),
        ("rev", [_]) => {
            back()?;
            with("rev", &[])
        }
        ("zip", [_, _]) => with("zip", &[&through(1)?]),
        ("chain", [_, _]) => with("chain", &[&through(1)?]),
        ("take", [_, n]) => with("take", &[n]),
        ("skip", [_, n]) => with("skip", &[n]),
        ("take_while", [_, f]) => with("takeWhile", &[f]),
        ("skip_while", [_, f]) => with("skipWhile", &[f]),
        ("map_while", [_, f]) => with("mapWhile", &[f]),
        ("step_by", [_, n]) => with("stepBy", &[n]),
        ("fuse", [_]) => with("fuse", &[]),
        ("peekable", [_]) => with("peekable", &[]),
        ("flatten", [_]) => {
            let (value, inner) = p.iterate("x", item)?;
            with("flatten", &[&format!("x=>{}", p.iterator(&value, inner)?)])
        }
        ("flat_map", [_, f]) => {
            let (value, inner) = p.iterate("x", callback_result(p, args[1].1)?)?;
            let into = format!("x=>{}", p.iterator(&value, inner)?);
            format!("{}({},{into})", p.need("flatten"), with("map", &[f]))
        }
        ("scan", [_, _, f]) => {
            let state = args[1].1;
            let place = match p.identity(state) {
                true => raw(1).into(),
                false => format!("{{value:{}}}", raw(1)),
            };
            with("scan", &[&place, f])
        }
        ("collect", [_]) => collect(p, &t, item, ret)?,
        ("count", [_]) if p.tag(ty) == Some("EncodeUtf16") => format!("{t}.l()"),
        ("count", [_]) => with("fold", &["0", "n=>n+1"]),
        ("sum" | "product", [_]) => {
            let (_, item) = p.view(String::new(), item);
            if item != ret || !p.supported(ret) {
                return Err(String::new());
            }
            let (start, op) = match (method, p.kind(ret)) {
                ("sum", Kind::Float(_)) => ("(-0)".into(), "+"),
                ("sum", Kind::Int(int)) => (integer(0, int), "+"),
                (_, Kind::Float(_)) => ("1".into(), "*"),
                (_, Kind::Int(int)) => (integer(1, int), "*"),
                _ => return Err(String::new()),
            };
            with(
                "fold",
                &[
                    &start,
                    &format!("(a,b)=>{}", arithmetic(p, op, ret, "a", "b")?),
                ],
            )
        }
        ("fold", [_, _, f]) => with("fold", &[raw(1), f]),
        ("reduce", [_, f]) => with("reduce", &[f]),
        ("for_each", [_, f]) => with("fold", &["0", &format!("(f=>(_,x)=>f(x))({f})")]),
        ("any", [_, f]) => with("some", &[f]),
        ("all", [_, f]) => format!("!{}", with("some", &[&format!("(f=>x=>!f(x))({f})")])),
        ("find", [_, f]) => with("find", &[f]),
        ("find_map", [_, f]) => format!("({}.n()??null)", with("filterMap", &[f])),
        ("position", [_, f]) => with("position", &[f]),
        ("rposition", [_, f]) if p.exact(ty) => {
            back()?;
            with("rposition", &[f])
        }
        ("last", [_]) => with("reduce", &["(a,b)=>b"]),
        ("nth", [_, n]) => with("nth", &[n]),
        ("min", [_]) => with("best", &[&format!("(a,b)=>{}", order("a", "b", item)?)]),
        ("max", [_]) => with("best", &[&format!("(a,b)=>-{}||1", order("a", "b", item)?)]),
        ("min_by", [_, f]) => with("best", &[f]),
        ("max_by", [_, f]) => with("best", &[&format!("(f=>(a,b)=>-f(a,b)||1)({f})")]),
        ("min_by_key" | "max_by_key", [_, f]) => {
            let key = callback_result(p, args[1].1)?;
            let compare = order("a", "b", key)?;
            let by = if method == "min_by_key" {
                compare
            } else {
                format!("-{compare}||1")
            };
            with("bestBy", &[f, &format!("(a,b)=>{by}")])
        }
        ("partition", [_, f]) => match p.kind(ret) {
            Kind::Tuple([a, b]) if a == b && holds(*a, item) => with("partition", &[f]),
            _ => return Err(String::new()),
        },
        ("unzip", [_]) => match (p.kind(ret), p.kind(item)) {
            (Kind::Tuple([a, b]), Kind::Tuple([x, y])) if holds(*a, *x) && holds(*b, *y) => {
                with("unzip", &[])
            }
            _ => return Err(String::new()),
        },
        ("eq", [_, _]) => {
            let other = through(1)?;
            let theirs = p.item(p.iterate(raw(1), args[1].1)?.1)?;
            let same = p.equal(("x", item), ("y", theirs))?;
            let list = p.need("toList");
            format!(
                "{}({list}({t}),{list}({other}),(x,y)=>{same})",
                p.need("sameList")
            )
        }
        _ => return Err(String::new()),
    })
}

/// `From::from`.
fn from(p: &Program, x: &str, ty: Ty, source: Ty) -> Res {
    if ty == source {
        return Ok(x.into());
    }
    let (v, inner) = p.view(x.into(), source);
    Ok(match (p.kind(ty), p.kind(inner)) {
        (Kind::Text, Kind::Text) => v,
        (Kind::Text, Kind::Char) => format!("String.fromCodePoint({v})"),
        (Kind::Int(_), Kind::Int(_) | Kind::Bool | Kind::Char) => cast(&v, inner, ty, p)?,
        (Kind::Float(_), Kind::Int(_) | Kind::Float(_)) => cast(&v, inner, ty, p)?,
        (Kind::Char, Kind::Int(IntTy::U8)) => v,
        (Kind::List(a), Kind::List(b)) if a == b => match p.kind(source) {
            Kind::Ref(..) => list_method(p, "to_vec", &[&v], &[(v.clone(), inner)])?,
            _ => v,
        },
        (Kind::Option(t) | Kind::Same(t), _) if t == source => x.into(),
        (Kind::Shared(t), _) if t == source => format!("({{value:{x}}})"),
        (Kind::Shared(Ty::STR), Kind::Text) => format!("({{value:{v}}})"),
        (Kind::Shared(t), Kind::List(_)) if matches!(t.kind(), TyKind::Slice(_)) => {
            let data = from(p, x, t, source)?;
            format!("({{value:{data}}})")
        }
        (Kind::Map(k, t), Kind::List(pair)) if matches!(p.kind(pair), Kind::Tuple([a, b]) if *a == k && *b == t) =>
        {
            format!("new Map({v})")
        }
        (Kind::Set(k), Kind::List(t)) if k == t => format!("new Set({v})"),
        _ => return Err(String::new()),
    })
}

/// `x as T` for scalars.
pub fn cast(x: &str, from: Ty, to: Ty, p: &Program) -> Res {
    match (p.kind(from), p.kind(to)) {
        (Kind::Int(IntTy::U8), Kind::Char) => Ok(x.into()),
        (Kind::Float(_), Kind::Int(int)) => {
            let (low, high) = limits(int);
            let helper = p.need(if wide(to) { "toWide" } else { "toInteger" });
            Ok(format!("{helper}({x},{low},{high})"))
        }
        // Narrowing an exact BigInt in two steps could round twice.
        (Kind::Int(_), Kind::Float(FloatTy::F32)) if wide(from) => {
            Err(format!("unsupported cast from {from} to {to}"))
        }
        (Kind::Int(_), Kind::Float(_)) => convert(format!("Number({x})"), to),
        (Kind::Float(_), Kind::Float(_)) => convert(x.into(), to),
        (Kind::Int(_) | Kind::Bool | Kind::Char, Kind::Int(_)) => match (wide(from), wide(to)) {
            (true, false) => convert(format!("Number(BigInt.asUintN(32,{x}))"), to),
            (false, true) => convert(format!("BigInt({x})"), to),
            _ => convert(x.into(), to),
        },
        _ => Err(format!("unsupported cast from {from} to {to}")),
    }
}

fn library(p: &Program, path: &str, generics: GenericArgs, args: &[(String, Ty)], ret: Ty) -> Res {
    // The arguments behind their references.
    let views: Vec<_> = args.iter().map(|(x, ty)| p.view(x.clone(), *ty)).collect();
    let x: Vec<&str> = views.iter().map(|(x, _)| x.as_str()).collect();
    let raw = |i: usize| args[i].0.as_str();
    let (owner, method) = path.rsplit_once("::").unwrap_or(("", path));
    let first = views.first().map(|(_, ty)| *ty);
    let kind = first.map(|ty| p.kind(ty));
    let done = |write: String| format!("({write},[0])");
    match owner {
        "Iterator" | "DoubleEndedIterator" | "ExactSizeIterator" => {
            return iterator_method(p, method, args, &x, ret);
        }
        "str" | "String" => {
            match (method, x.as_slice()) {
                ("new" | "with_capacity", _) if owner == "String" => return Ok("''".into()),
                _ if kind != Some(Kind::Text) => return Err(String::new()),
                _ => return text_method(p, method, &x, args, generics, ret),
            };
        }
        "ChunksExact"
            if method == "remainder"
                && matches!(kind, Some(Kind::Iter("slice::ChunksExact", _))) =>
        {
            return Ok(format!("{}.remainder()", x[0]));
        }
        "Chars" if method == "as_str" && matches!(kind, Some(Kind::Iter("Chars", _))) => {
            return Ok(format!("{}.asString()", x[0]));
        }
        "char" => return char_method(p, method, &x),
        "f32" | "f64" => {
            let ty = first.ok_or("")?;
            return float_method(p, ty, method, &x);
        }
        "Option" if !args.is_empty() => return option_method(p, method, &x, args, ret),
        "Result" if !args.is_empty() => return result_method(p, method, &x, args, ret),
        "VecDeque" if matches!(kind, Some(Kind::List(_))) && method != "with_capacity" => {
            let name = match method {
                "push_back" => "push",
                "pop_back" => "pop",
                "front" => "first",
                "front_mut" => "first_mut",
                "back" => "last",
                "back_mut" => "last_mut",
                "make_contiguous" => "as_mut_slice",
                "push_front" => return Ok(format!("{}.unshift({})", x[0], raw(1))),
                "pop_front" => return Ok(format!("({}.shift()??null)", x[0])),
                "remove" => return Ok(format!("({}.splice({},1)[0]??null)", x[0], x[1])),
                _ => method,
            };
            return list_method(p, name, &x, args);
        }
        "Entry" => {
            let Some(Kind::Entry(t)) = kind else {
                return Err(String::new());
            };
            // Hold the collection and key together so mutation through the
            // returned reference still writes through to the original map.
            let entry = x[0];
            let map = format!("{entry}[0]");
            let key = format!("{entry}[1]");
            let slot = if p.identity(t) {
                format!("{map}.get({key})")
            } else {
                format!("{}({map},{key})", p.need("mapCell"))
            };
            let default = match (method, x.as_slice()) {
                ("key", [_]) => return Ok(key),
                ("and_modify", [_, f]) => {
                    return Ok(format!("({map}.has({key})&&{f}({slot}),{entry})"));
                }
                ("or_default", [_]) => p.default(t)?,
                ("or_insert", [_, _]) => raw(1).to_owned(),
                ("or_insert_with", [_, f]) => format!("{f}()"),
                ("or_insert_with_key", [_, f]) => format!("{f}({key})"),
                _ => return Err(String::new()),
            };
            return Ok(format!(
                "({map}.has({key})||{map}.set({key},{default}),{slot})"
            ));
        }
        "HashMap" | "BTreeMap" | "HashSet" | "BTreeSet" => {
            let constructor = match p.kind(ret) {
                Kind::Map(..) => "Map",
                Kind::Set(_) => "Set",
                _ => "",
            };
            if !constructor.is_empty() && matches!(method, "new" | "with_capacity") {
                return Ok(format!("new {constructor}()"));
            }
            let [map, ..] = x.as_slice() else {
                return Err(String::new());
            };
            if matches!(
                method,
                "iter" | "keys" | "values" | "iter_mut" | "values_mut"
            ) {
                return p.map_iter(map, views[0].1, method);
            }
            return Ok(match (kind, method, x.as_slice()) {
                (Some(Kind::Map(..) | Kind::Set(_)), "len", [_]) => format!("{map}.size"),
                (Some(Kind::Map(..) | Kind::Set(_)), "is_empty", [_]) => {
                    format!("({map}.size===0)")
                }
                (Some(Kind::Map(..) | Kind::Set(_)), "clear", [_]) => format!("{map}.clear()"),
                (Some(Kind::Map(..) | Kind::Set(_)), "contains_key" | "contains", [_, k]) => {
                    format!("{map}.has({k})")
                }
                (Some(Kind::Map(..)), "entry", [_, k]) => format!("[{map},{k}]"),
                (Some(Kind::Map(..)), "insert", [_, k, _]) => {
                    format!("{}({map},{k},{})", p.need("mapInsert"), raw(2))
                }
                (Some(Kind::Map(..)), "remove", [_, k]) => {
                    format!("{}({map},{k})", p.need("mapRemove"))
                }
                (Some(Kind::Map(..)), "get", [_, k]) => format!("({map}.get({k})??null)"),
                (Some(Kind::Map(_, v)), "get_mut", [_, k]) if p.identity(v) => {
                    format!("({map}.get({k})??null)")
                }
                (Some(Kind::Map(..)), "get_mut", [_, k]) => {
                    format!("{}({map},{k})", p.need("mapCell"))
                }
                (Some(Kind::Set(_)), "insert", [_, k]) => {
                    format!("(!{map}.has({k})&&!!{map}.add({k}))")
                }
                (Some(Kind::Set(_)), "remove", [_, k]) => format!("{map}.delete({k})"),
                _ => return Err(String::new()),
            });
        }
        "slice" if method == "align_to" && p.align => {
            let [byte, word] = generics else {
                return Err("expected an alignment type".into());
            };
            if byte.as_int() != Some(IntTy::U8) {
                return Err(format!("unsupported alignment source {byte}"));
            }
            let int = word
                .as_int()
                .ok_or_else(|| format!("unsupported alignment type {word}"))?;
            let size = crate::types::width(int) / 8;
            if size > 8 {
                return Err(format!("unsupported alignment width {size}"));
            }
            return Ok(format!(
                "{}({},{size},{})",
                p.need("alignBytes"),
                x[0],
                int.is_signed()
            ));
        }
        "slice" | "Vec" | "array" if kind.is_some_and(|k| matches!(k, Kind::List(_))) => {
            if method != "__from_array" && (owner, method) != ("array", "map") {
                return list_method(p, method, &x, args);
            }
        }
        "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "i8" | "i16" | "i32" | "i64" | "i128"
        | "isize" => {
            let ty = match first {
                Some(ty) if ty.to_string() == owner => ty,
                None if ret.to_string() == owner => ret,
                _ => return Err(String::new()),
            };
            return integer_method(p, ty, method, &x, ret);
        }
        _ => {}
    }
    Ok(match (path, x.as_slice()) {
        // Values and references.
        ("Clone::clone", [_]) => p.clone(raw(0), generics[0])?,
        ("Default::default", []) => p.default(generics[0])?,
        ("ToOwned::to_owned", [_]) if matches!(p.kind(generics[0]), Kind::Shared(_)) => {
            raw(0).into()
        }
        ("ToOwned::to_owned", [v]) => match kind {
            Some(Kind::Text) => (*v).into(),
            Some(Kind::List(_)) => list_method(p, "to_vec", &x, args)?,
            _ => p.clone(raw(0), generics[0])?,
        },
        ("Deref::deref" | "AsRef::as_ref" | "Borrow::borrow", [_])
            if matches!(p.kind(generics[0]), Kind::Shared(_)) =>
        {
            format!("{}.value", raw(0))
        }
        ("Deref::deref", [_]) => raw(0).into(),
        ("AsRef::as_ref" | "Borrow::borrow", [v])
            if matches!(kind, Some(Kind::Text | Kind::List(_)))
                && Some(p.kind(p.view(String::new(), ret).1)) == kind =>
        {
            (*v).into()
        }
        ("DerefMut::deref_mut", [v]) => match p.kind(generics[0]) {
            Kind::List(_) => (*v).into(),
            Kind::Library("RefMut") if p.app => raw(0).into(),
            Kind::Same(_) if p.tag(generics[0]) == Some("Box") => raw(0).into(),
            _ => return Err(String::new()),
        },
        ("From::from", [_]) => from(p, raw(0), generics[0], generics[1])?,
        ("Into::into", [_]) => {
            let (ty, source) = (generics[1], generics[0]);
            match p.implementation("core::convert::From", "from", &[ty, source]) {
                Ok(name) => format!("{name}({})", raw(0)),
                Err(_) => from(p, raw(0), ty, source)?,
            }
        }
        ("TryFrom::try_from" | "TryInto::try_into", [v]) => {
            let (ty, source) = match path {
                "TryFrom::try_from" => (generics[0], generics[1]),
                _ => (generics[1], generics[0]),
            };
            let (Some(int), Some(_)) = (ty.as_int(), source.as_int()) else {
                return Err(String::new());
            };
            // Compare in the wider representation, then convert.
            let (low, high) = limits(int);
            let (low, high) = match (wide(source), wide(ty)) {
                (true, false) => (format!("{low}n"), format!("{high}n")),
                _ => (low, high),
            };
            let low = low.replace(")n", "n)");
            let value = cast(v, source, ty, p)?;
            format!(
                "({v}<{low}||{v}>{high}?[1,\"out of range integral type conversion attempted\"]:[0,{value}])"
            )
        }
        ("FromStr::from_str", [s]) => parse(p, s, generics[0], ret)?,
        ("Rc::make_mut" | "Arc::make_mut", [_]) => {
            let Kind::Ref(Mutability::Mut, t) = p.kind(ret) else {
                return Err(String::new());
            };
            if !p.detachable(t) {
                return Err("shared mutation requires an effect-free Clone".into());
            }
            let copy = p.clone(&format!("{}.value.value", raw(0)), t)?;
            let access = if p.identity(t) { ".value" } else { "" };
            format!("({}.value={{value:{copy}}}){access}", raw(0))
        }
        ("Rc::unwrap_or_clone" | "Arc::unwrap_or_clone", [_]) if p.detachable(ret) => {
            p.clone(&format!("{}.value", raw(0)), ret)?
        }
        ("Rc::new" | "Arc::new", [_]) => format!("({{value:{}}})", raw(0)),
        ("Rc::ptr_eq" | "Arc::ptr_eq", [_, _]) if p.app => {
            format!("(observe({})===observe({}))", raw(0), raw(1))
        }
        ("Rc::ptr_eq" | "Arc::ptr_eq", [_, _]) => format!("({}==={})", raw(0), raw(1)),
        ("Box::new" | "core::convert::identity" | "core::hint::black_box", [_]) => raw(0).into(),
        // A disabled optional capture plan may contain a RefCell. No
        // constructor is exposed to this target, so this path is unreachable.
        ("RefCell::borrow_mut", [_]) if p.app => {
            format!("{}(\"RefCell requires WebDom\")", p.need("fail"))
        }
        ("Cell::new", [_]) => format!("({{value:{}}})", raw(0)),
        ("Cell::get", [c]) => {
            let Some(Kind::Cell(t)) = kind else {
                return Err(String::new());
            };
            p.copy(&format!("{c}.value"), t)?
        }
        ("Cell::set", [c, _]) => format!("{c}.value={}", raw(1)),
        ("Cell::replace", [c, _]) => format!("{}({c},{})", p.need("replace"), raw(1)),
        ("Cell::take", [c]) => {
            format!("{}({c},{})", p.need("replace"), p.default(generics[0])?)
        }
        ("Cell::into_inner", [c]) => format!("{c}.value"),
        ("core::mem::drop", [_]) => "undefined".into(),
        ("core::mem::replace" | "core::mem::take" | "core::mem::swap", _) => {
            let ty = generics[0];
            let new = match args {
                [_, (new, _)] => new.clone(),
                _ => p.default(ty)?,
            };
            match (p.identity(ty), method, p.kind(ty)) {
                (true, _, Kind::Record(_) | Kind::Range(..)) if method == "swap" => {
                    format!(
                        "Object.assign({new},{}({},{new}))",
                        p.need("overwrite"),
                        raw(0)
                    )
                }
                (true, _, Kind::Record(_) | Kind::Range(..)) => {
                    format!("{}({},{new})", p.need("overwrite"), raw(0))
                }
                (true, ..) => return Err(String::new()),
                (false, "swap", _) => format!("{}({},{new})", p.need("exchange"), raw(0)),
                (false, ..) => format!("{}({},{new})", p.need("replace"), raw(0)),
            }
        }
        ("core::intrinsics::discriminant_value", [v]) => {
            convert(format!("BigInt({})", discriminant(p, v, generics[0])?), ret)?
        }

        // Comparison.
        ("PartialEq::eq", [_, _]) => p.equal((raw(0), args[0].1), (raw(1), args[1].1))?,
        ("PartialEq::ne", [_, _]) => {
            let same = p.equal((raw(0), args[0].1), (raw(1), args[1].1))?;
            format!("!{same}").replacen("!!", "", usize::from(same.starts_with('!')))
        }
        ("Eq::assert_receiver_is_total_eq", [_]) => "undefined".into(),
        ("PartialOrd::partial_cmp" | "Ord::cmp", [_, _]) => {
            p.compare((raw(0), args[0].1), (raw(1), args[1].1), path == "Ord::cmp")?
        }
        ("PartialOrd::lt" | "PartialOrd::le" | "PartialOrd::gt" | "PartialOrd::ge", [a, b]) => {
            let op = match method {
                "lt" => "<",
                "le" => "<=",
                "gt" => ">",
                _ => ">=",
            };
            match kind {
                Some(Kind::Int(_) | Kind::Char | Kind::Bool | Kind::Float(_)) => {
                    format!("({a}{op}{b})")
                }
                _ => {
                    let order = p.compare((raw(0), args[0].1), (raw(1), args[1].1), false)?;
                    // Unordered values satisfy none of the operators.
                    match op {
                        "<" => format!("({order}<0)"),
                        ">" => format!("({order}>0)"),
                        "<=" => format!("(({order}??1)<=0)"),
                        _ => format!("(({order}??-1)>=0)"),
                    }
                }
            }
        }
        ("Ord::max" | "core::cmp::max", [_, _]) => {
            let order = p.compare((raw(0), args[0].1), (raw(1), args[1].1), true)?;
            format!("({order}>0?{}:{})", raw(0), raw(1))
        }
        ("Ord::min" | "core::cmp::min", [_, _]) => {
            let order = p.compare((raw(0), args[0].1), (raw(1), args[1].1), true)?;
            format!("({order}>0?{}:{})", raw(1), raw(0))
        }
        ("Ord::clamp", [a, b, c]) if matches!(kind, Some(Kind::Int(_) | Kind::Char)) => {
            format!("{}({a},{b},{c})", p.need("clamp"))
        }
        ("Ordering::reverse", [a]) => format!("(-{a}||0)"),
        ("Ordering::then", [a, b]) => format!("({a}||{b})"),
        ("Ordering::then_with", [a, f]) => format!("({a}||{f}())"),
        ("Ordering::is_lt", [a]) => format!("({a}<0)"),
        ("Ordering::is_le", [a]) => format!("({a}<=0)"),
        ("Ordering::is_gt", [a]) => format!("({a}>0)"),
        ("Ordering::is_ge", [a]) => format!("({a}>=0)"),
        ("Ordering::is_eq", [a]) => format!("({a}===0)"),
        ("Ordering::is_ne", [a]) => format!("({a}!==0)"),

        // Operators on references and strings.
        ("Add::add", [a, b]) if kind == Some(Kind::Text) => format!("({a}+{b})"),
        ("AddAssign::add_assign", [a, b]) if kind == Some(Kind::Text) => format!("{a}+={b}"),
        (
            "Add::add"
            | "Sub::sub"
            | "Mul::mul"
            | "Div::div"
            | "Rem::rem"
            | "BitAnd::bitand"
            | "BitOr::bitor"
            | "BitXor::bitxor"
            | "AddAssign::add_assign"
            | "SubAssign::sub_assign"
            | "MulAssign::mul_assign"
            | "DivAssign::div_assign"
            | "RemAssign::rem_assign",
            [a, b],
        ) if views[0].1 == views[1].1 => {
            let op = match &owner[..3] {
                "Add" => "+",
                "Sub" => "-",
                "Mul" => "*",
                "Div" => "/",
                "Rem" => "%",
                _ => match owner {
                    "BitAnd" => "&",
                    "BitOr" => "|",
                    _ => "^",
                },
            };
            let value = arithmetic(p, op, views[0].1, a, b)?;
            if owner.ends_with("Assign") {
                format!("{a}={value}")
            } else {
                value
            }
        }
        ("Neg::neg", [a]) if matches!(kind, Some(Kind::Int(_) | Kind::Float(_))) => {
            convert(format!("-{a}"), views[0].1)?
        }
        ("Not::not", [a]) if kind == Some(Kind::Bool) => format!("!{a}"),
        ("Not::not", [a]) if matches!(kind, Some(Kind::Int(_))) => {
            convert(format!("~{a}"), views[0].1)?
        }
        ("bool::then_some", [c, _]) => format!("({c}?{}:null)", raw(1)),
        ("bool::then", [c, f]) => format!("({c}?{f}():null)"),

        // Lists.
        ("Vec::new" | "VecDeque::new", [])
        | ("Vec::with_capacity" | "VecDeque::with_capacity", [_])
            if p.supported(ret) =>
        {
            "[]".into()
        }
        ("Vec::__from_array", [v]) => (*v).into(),
        ("alloc::vec::from_elem", [_, n]) => {
            format!(
                "{}({n},()=>{})",
                p.need("repeat"),
                p.clone(raw(0), args[0].1)?
            )
        }
        ("array::map", [v, f]) => format!("{v}.map(x=>{f}(x))"),
        ("IntoIterator::into_iter", [_]) => p.iterate(raw(0), args[0].1)?.0,
        ("FromIterator::from_iter", [_]) => {
            let (value, ty) = p.iterate(raw(0), args[0].1)?;
            collect(p, &p.iterator(&value, ty)?, p.item(ty)?, generics[0])?
        }
        ("Extend::extend", [v, _]) => {
            let (value, ty) = p.iterate(raw(1), args[1].1)?;
            let (value, item) = (p.iterator(&value, ty)?, p.item(ty)?);
            match kind {
                Some(Kind::Text) => format!("{v}+={}", collect(p, &value, item, views[0].1)?),
                Some(Kind::List(t)) => {
                    let value = match p.kind(item) {
                        _ if item == t => value,
                        Kind::Ref(Mutability::Not, u) if u == t => match p.copy("x", t)?.as_str() {
                            "x" => value,
                            copy => format!("{}({value},x=>{copy})", p.need("map")),
                        },
                        _ => return Err(String::new()),
                    };
                    format!("{}({value},0,(f=>(_,x)=>f.push(x))({v}))", p.need("fold"))
                }
                _ => return Err(String::new()),
            }
        }
        ("Index::index", [v, r]) => match (kind, p.kind(views[1].1)) {
            (Some(Kind::Map(..)), _) => format!(
                "({v}.has({r})?{v}.get({r}):{}('missing key'))",
                p.need("fail")
            ),
            (Some(Kind::List(_)), Kind::Int(_)) => format!("{}({v},{r})", p.need("at")),
            (Some(Kind::List(item)), _) => {
                let (a, b) = ends(p, r, views[1].1, &format!("{v}.length"))?;
                let helper = if p.align && item.as_int() == Some(IntTy::U8) {
                    "byteRange"
                } else {
                    "slice"
                };
                format!("{}({v},{a},{b})", p.need(helper))
            }
            (Some(Kind::Text), _) => {
                let (a, b) = ends(p, r, views[1].1, "")?;
                let end = if b.is_empty() { b } else { format!(",{b}") };
                format!("{}({v},{a}{end})", p.need("sliceText"))
            }
            _ => return Err(String::new()),
        },
        ("IndexMut::index_mut", [v, i]) => match (kind, p.kind(views[1].1)) {
            (Some(Kind::List(t)), Kind::Int(_)) => {
                let helper = if p.identity(t) { "at" } else { "cellAt" };
                format!("{}({v},{i})", p.need(helper))
            }
            (Some(Kind::List(_)), Kind::Range(..)) => {
                let (a, b) = ends(p, i, views[1].1, &format!("{v}.length"))?;
                format!("{}({v},{a},{b})", p.need("sliceMut"))
            }
            _ => return Err(String::new()),
        },

        // Iterator sources.
        ("RangeBounds::start_bound" | "RangeBounds::end_bound", [r]) => {
            let Some(Kind::Range(range, _)) = kind else {
                return Err(String::new());
            };
            match (method, range) {
                ("start_bound", "Range" | "RangeFrom" | "RangeInclusive") => {
                    format!("[0,{r}.start]")
                }
                ("end_bound", "RangeInclusive") => format!("[{r}.exhausted?1:0,{r}.end]"),
                ("end_bound", "RangeToInclusive") => format!("[0,{r}.end]"),
                ("end_bound", "Range" | "RangeTo") => format!("[1,{r}.end]"),
                _ => "[2]".into(),
            }
        }
        ("RangeInclusive::new", [a, b]) => {
            format!("({{start:{a},end:{b},exhausted:false}})")
        }
        ("RangeInclusive::start" | "RangeInclusive::end", [r]) => format!("{r}.{method}"),
        ("Range::contains", [r, i]) => format!("({r}.start<={i}&&{i}<{r}.end)"),
        ("RangeInclusive::contains", [r, i]) => {
            format!("({r}.start<={i}&&({r}.exhausted?{i}<{r}.end:{i}<={r}.end))")
        }
        ("Range::is_empty", [r]) => format!("!({r}.start<{r}.end)"),
        ("Peekable::peek", [t]) => format!("{t}.k()"),
        ("Peekable::next_if", [t, f]) => format!("{t}.i({f})"),
        ("Peekable::next_if_eq", [t, _]) => {
            let item = p.item(views[0].1)?;
            let same = p.equal(("x", item), (raw(1), args[1].1))?;
            format!("{t}.i(x=>{same})")
        }
        ("core::iter::once", [_]) if p.present(args[0].1) => {
            format!("{}([{}])", p.need("iter"), raw(0))
        }
        ("core::iter::empty", []) => format!("{}([])", p.need("iter")),
        ("core::iter::from_fn", [f]) => format!("{}({f})", p.need("fromFn")),
        ("core::iter::successors", [_, f]) => {
            format!("{}({},{f})", p.need("successors"), raw(0))
        }
        ("core::array::from_fn", [f]) => {
            let TyKind::Array(_, len) = ret.kind() else {
                return Err(String::new());
            };
            let len = len.as_usize().ok_or("array without a length")?;
            format!("Array.from({{length:{len}}},(_,i)=>{f}(i))")
        }

        // Formatting.
        ("ToString::to_string", [_]) => p.text("Display", raw(0), args[0].1, "")?,
        (
            "Argument::new_display"
            | "Argument::new_debug"
            | "Argument::new_lower_hex"
            | "Argument::new_upper_hex"
            | "Argument::new_binary"
            | "Argument::new_octal",
            [_],
        ) => {
            let style = match &method[4..] {
                "display" => "Display",
                "debug" => "Debug",
                "lower_hex" => "LowerHex",
                "upper_hex" => "UpperHex",
                "binary" => "Binary",
                _ => "Octal",
            };
            // Without options in this function, the text itself is enough.
            match p.options.get() {
                true => format!("o=>{}", p.text(style, raw(0), args[0].1, "o")?),
                false => p.text(style, raw(0), args[0].1, "")?,
            }
        }
        ("Argument::from_usize", [n]) => (*n).into(),
        ("Placeholder::new", [a, b, c, d]) => format!("[{a},{b},{c},{d}]"),
        ("Arguments::new_const", [v]) => format!("{v}.join('')"),
        ("Arguments::new_v1", [v, w]) if p.options.get() => {
            format!("{}({v},{w}.map(a=>a()))", p.need("format"))
        }
        ("Arguments::new_v1", [v, w]) => format!("{}({v},{w})", p.need("format")),
        ("Arguments::new_v1_formatted", [v, w, h]) => {
            format!("{}({v},{w},{h})", p.need("formatWith"))
        }
        ("alloc::fmt::format", [v]) => (*v).into(),
        ("Write::write_str" | "Write::write_fmt", [s, v]) if kind == Some(Kind::Text) => {
            done(format!("{s}+={v}"))
        }
        ("Write::write_char", [s, c]) if kind == Some(Kind::Text) => {
            done(format!("{s}+=String.fromCodePoint({c})"))
        }
        (
            "Write::write_str"
            | "Write::write_fmt"
            | "Formatter::write_str"
            | "Formatter::write_fmt",
            [f, v],
        ) if kind == Some(Kind::Library("Formatter")) => done(format!("{f}.s+={v}")),
        ("Write::write_char", [f, c]) if kind == Some(Kind::Library("Formatter")) => {
            done(format!("{f}.s+=String.fromCodePoint({c})"))
        }
        ("Formatter::pad", [f, v]) => done(format!("{f}.s+={}({v},{f}.o)", p.need("padText"))),
        ("Formatter::alternate", [f]) => format!("!!({f}.o?.[0]&(1<<23))"),
        ("Formatter::sign_plus", [f]) => format!("!!({f}.o?.[0]&(1<<21))"),
        ("Formatter::precision", [f]) => format!("({f}.o?.[1]??null)"),
        ("Formatter::width", [f]) => format!("({f}.o?.[2]??null)"),
        ("Formatter::debug_struct" | "Formatter::debug_tuple", [f, name]) => {
            format!("({{f:{f},s:{name},p:[]}})")
        }
        ("DebugStruct::field", [b, name, v]) => {
            format!("{}({b},{name}+': '+{v}({b}.f.o))", p.need("field"))
        }
        ("DebugTuple::field", [b, v]) => format!("{}({b},{v}({b}.f.o))", p.need("field")),
        ("DebugStruct::finish", [b]) => done(format!(
            "{b}.f.s+={}({b}.s+' {{',{b}.p,'}}',{b}.f.o)",
            p.need("group")
        )),
        ("DebugTuple::finish", [b]) => done(format!(
            "{b}.f.s+={}({b}.s+'(',{b}.p,')',{b}.f.o)",
            p.need("group")
        )),
        (
            "Display::fmt" | "Debug::fmt" | "LowerHex::fmt" | "UpperHex::fmt" | "Binary::fmt"
            | "Octal::fmt",
            [_, f],
        ) => {
            let text = p.text(owner, raw(0), args[0].1, "o")?;
            done(format!("{f}.s+=(o=>{text})({f}.o)"))
        }
        ("core::io::_print", [v]) => format!("{}({v})", p.need("print")),

        // Panics.
        ("core::panicking::panic" | "core::panicking::panic_fmt", [m]) => {
            format!("{}({m})", p.need("fail"))
        }
        ("core::panicking::assert_failed", [kind, _, _, _]) => {
            let left = p.text("Debug", raw(1), args[1].1, "")?;
            let right = p.text("Debug", raw(2), args[2].1, "")?;
            let message = raw(3);
            format!(
                "{}(`assertion \\`left ${{['==','!=','matches'][{kind}]}} right\\` failed${{{message}===null?'':': '+{message}}}\\n  left: ${{{left}}}\\n right: ${{{right}}}`)",
                p.need("fail")
            )
        }
        _ => return Err(String::new()),
    })
}

/// The value of an enum's discriminant as a Number.
pub fn discriminant(p: &Program, x: &str, ty: Ty) -> Res {
    match p.kind(ty) {
        Kind::Option(_) => Ok(format!("+({x}!==null)")),
        Kind::Result(..) => Ok(format!("{x}[0]")),
        Kind::Ordering => Ok(x.into()),
        Kind::Enum(id) => {
            let tag = if p.plain_enum(id) {
                x.into()
            } else {
                format!("{x}[0]")
            };
            let int = flux_ty::discriminant_ty(&p.hir.items, id);
            let count = p.hir.items.structs[id]
                .variants
                .as_ref()
                .map_or(0, |v| v.len());
            let values: Vec<_> = (0..count as u32)
                .map(|v| flux_mir::discriminant_bits(&p.hir.items, &p.mir.discriminants, id, v))
                .collect::<Option<_>>()
                .ok_or("enum without known discriminants")?;
            if values.iter().enumerate().all(|(i, v)| i as u128 == *v) && !wide(Ty::int(int)) {
                return Ok(tag);
            }
            let values: Vec<_> = values.iter().map(|&v| integer(v, int)).collect();
            Ok(format!("[{}][{tag}]", values.join(",")))
        }
        _ => Err(format!("unsupported discriminant of {ty}")),
    }
}
