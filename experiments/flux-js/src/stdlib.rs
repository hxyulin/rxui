//! Safe library operations with a value-level JavaScript representation.
//! No layouts, allocator hooks or general trait dispatch cross this boundary.
use flux_mir::{Body, eval::Value};
use flux_ty::{IntTy, Mutability, Ty, TyKind};

pub fn string(ty: Ty) -> bool {
    matches!(ty.kind(), TyKind::Ref(Mutability::Not, Ty::STR))
}

pub fn scalar(ty: Ty) -> bool {
    ty == Ty::BOOL || ty.as_int().is_some_and(|t| t != IntTy::Isize)
}

pub fn named(ty: Ty, name: &str) -> bool {
    matches!(ty.kind(), TyKind::Adt(id, []) if id.name.as_str() == name)
}

fn atom(ty: Ty) -> bool {
    scalar(ty) || ty == Ty::CHAR || named(ty, "String")
}

pub fn iterator(ty: Ty) -> bool {
    match ty.kind() {
        TyKind::Adt(id, [item]) if id.name.as_str() == "Iter" => atom(*item),
        TyKind::Adt(id, [item, alloc]) if id.name.as_str() == "IntoIter" => {
            atom(*item) && named(*alloc, "Global")
        }
        _ => named(ty, "Chars"),
    }
}

fn vector(ty: Ty) -> bool {
    matches!(ty.kind(),TyKind::Adt(id,[item,alloc]) if id.name.as_str()=="Vec" && atom(*item) && named(*alloc,"Global"))
}

pub fn owned(ty: Ty) -> bool {
    atom(ty) || vector(ty)
}

pub fn slice(ty: Ty) -> bool {
    matches!(ty.kind(), TyKind::Ref(Mutability::Not,inner) if matches!(inner.kind(),TyKind::Slice(item) if atom(item)))
}

fn text(ty: Ty) -> bool {
    ty == Ty::STR || string(ty) || named(ty, "String")
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Nullable {
    Option,
    Pair,
    Parsed,
}

pub fn nullable(ty: Ty) -> Option<Nullable> {
    let TyKind::Adt(id, args) = ty.kind() else {
        return None;
    };
    match (id.name.as_str(), args) {
        ("Option", [t])
            if string(*t)
                || atom(*t)
                || matches!(t.kind(), TyKind::Ref(Mutability::Not, inner) if atom(inner)) =>
        {
            Some(Nullable::Option)
        }
        ("Option", [t]) if matches!(t.kind(), TyKind::Tuple([a,b]) if string(*a) && string(*b)) => {
            Some(Nullable::Pair)
        }
        ("Result", [ok, err])
            if ok.as_int() == Some(IntTy::U32)
                && matches!(err.kind(), TyKind::Adt(error, _) if error.name.as_str() == "ParseIntError") =>
        {
            Some(Nullable::Parsed)
        }
        _ => None,
    }
}

pub fn literal(body: &Body, index: u32) -> Result<String, String> {
    let Some(Value::Aggregate(bytes)) = body.promoted.get(index as usize) else {
        return Err("expected a promoted string".into());
    };
    let bytes = bytes
        .iter()
        .map(|v| match v {
            Value::Int {
                bits,
                ty: IntTy::U8,
            } => Ok(*bits as u8),
            _ => Err("expected a string byte"),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let s = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
    Ok(serde_json::to_string(s).unwrap().replace('<', "\\u003c"))
}

#[derive(Default)]
pub struct Helpers {
    trim: bool,
    split: bool,
    parse: bool,
    ascii: bool,
    count: bool,
    checked_index: bool,
}

impl Helpers {
    // Only called for Flux-resolved library functions. A user function with
    // the same name still calls its own MIR body.
    pub fn call(
        &mut self,
        path: &str,
        generics: &[Ty],
        args: &[String],
        result: Ty,
    ) -> Result<String, String> {
        if let (Some(ty), Some((owner, method)), [], [a, b]) =
            (result.as_int(), path.split_once("::"), generics, args)
            && owner == ty.name().as_str()
            && scalar(result)
        {
            let value = match method {
                "wrapping_add" => format!("{a}+{b}"),
                "wrapping_sub" => format!("{a}-{b}"),
                "wrapping_mul" if crate::js::wide(result) => format!("{a}*{b}"),
                "wrapping_mul" => format!("Math.imul({a},{b})"),
                _ => return Err(format!("unsupported library call {path}")),
            };
            return crate::js::convert(value, result);
        }
        match (path, generics, args) {
            ("String::new", [], []) => Ok("''".into()),
            ("From::from", [ty, src], [s]) if named(*ty, "String") && string(*src) => Ok(s.clone()),
            ("Deref::deref", [ty], [s]) if named(*ty, "String") || vector(*ty) => Ok(s.clone()),
            ("String::as_str", [], [s]) => Ok(s.clone()),
            ("ToString::to_string", [Ty::CHAR], [v]) => Ok(format!("String.fromCodePoint({v})")),
            ("ToString::to_string", [ty], [v]) if scalar(*ty) || text(*ty) => {
                Ok(format!("String({v})"))
            }
            ("Clone::clone", [ty], [v]) if atom(*ty) => Ok(v.clone()),
            ("Clone::clone", [ty], [v]) if vector(*ty) => Ok(format!("{v}.slice()")),
            ("PartialEq::eq" | "PartialEq::ne", [l, r], [a, b]) if text(*l) && text(*r) => {
                let op = if path == "PartialEq::eq" {
                    "==="
                } else {
                    "!=="
                };
                Ok(format!("({a}{op}{b})"))
            }
            ("String::push_str", [], [s, v]) => Ok(format!("{s}.value+={v}")),
            ("String::push", [], [s, v]) => Ok(format!("{s}.value+=String.fromCodePoint({v})")),
            ("String::clear", [], [s]) => Ok(format!("{s}.value=''")),
            ("str::len" | "String::len", [], [s]) => {
                Ok(format!("new TextEncoder().encode({s}).length"))
            }
            ("str::as_bytes" | "String::as_bytes", [], [s]) => {
                Ok(format!("new TextEncoder().encode({s})"))
            }
            ("str::chars", [], [s]) => Ok(format!("{s}[Symbol.iterator]()")),
            ("slice::iter", [_], [v]) => Ok(format!("{v}.values()")),
            ("IntoIterator::into_iter", [ty], [v]) if iterator(*ty) => Ok(v.clone()),
            ("IntoIterator::into_iter", [ty], [v])
                if vector(*ty)
                    || slice(*ty)
                    || matches!(ty.kind(), TyKind::Ref(Mutability::Not, t) if vector(t)) =>
            {
                Ok(format!("{v}.values()"))
            }
            ("Iterator::next", [ty], [v]) if named(*ty, "Chars") => {
                Ok(format!("({v}.value.next().value?.codePointAt(0)??null)"))
            }
            ("Iterator::next", [ty], [v]) if iterator(*ty) => {
                Ok(format!("({v}.value.next().value??null)"))
            }
            ("Iterator::count", [ty], [s]) if iterator(*ty) => {
                self.count = true;
                Ok(format!("countItems({s})"))
            }
            ("str::is_ascii", [], [s]) => Ok(format!(r"!/[^\x00-\x7f]/.test({s})")),
            ("str::to_ascii_lowercase", [], [s]) => {
                self.ascii = true;
                Ok(format!("asciiFold({s})"))
            }
            ("str::to_ascii_uppercase", [], [s]) => {
                Ok(format!("{s}.replace(/[a-z]/g,c=>c.toUpperCase())"))
            }
            ("str::eq_ignore_ascii_case", [], [a, b]) => {
                self.ascii = true;
                Ok(format!("asciiFold({a})===asciiFold({b})"))
            }
            ("Vec::new", [item], []) if atom(*item) => Ok("[]".into()),
            ("Vec::push", [_, _], [v, x]) => Ok(format!("{v}.value.push({x})")),
            ("Vec::pop", [_, _], [v]) => Ok(format!("({v}.value.pop()??null)")),
            ("Vec::clear", [_, _], [v]) => Ok(format!("{v}.value.length=0")),
            ("Vec::remove", [_, _], [v, i]) => {
                self.checked_index = true;
                Ok(format!("checked({v}.value,{i}).splice({i},1)[0]"))
            }
            ("Index::index", [ty, i], [v, k])
                if vector(*ty) && i.as_int() == Some(IntTy::Usize) =>
            {
                self.checked_index = true;
                Ok(format!("checked({v},{k})[{k}]"))
            }
            ("Vec::len", [_, _], [v]) | ("slice::len", [_], [v]) => Ok(format!("{v}.length")),
            ("Vec::is_empty", [_, _], [v]) | ("slice::is_empty", [_], [v]) => {
                Ok(format!("({v}.length===0)"))
            }
            ("slice::contains", [ty], [v, x]) if atom(*ty) => Ok(format!("{v}.includes({x})")),
            ("slice::last", [ty], [v]) if atom(*ty) => Ok(format!("({v}.at(-1)??null)")),
            ("slice::get", [ty, i], [v, k]) if atom(*ty) && i.as_int() == Some(IntTy::Usize) => {
                Ok(format!("({v}[{k}]??null)"))
            }
            ("Option::cloned", [ty], [v]) if atom(*ty) => Ok(v.clone()),
            ("Option::unwrap_or", [_], [v, d]) | ("Result::unwrap_or", [_, _], [v, d]) => {
                Ok(format!("({v}??{d})"))
            }
            ("Option::is_some", [_], [v]) => Ok(format!("({v}!==null)")),
            ("Option::is_none", [_], [v]) => Ok(format!("({v}===null)")),
            ("str::trim", [], [s]) => {
                self.trim = true;
                Ok(format!("trimText({s})"))
            }
            ("str::is_empty" | "String::is_empty", [], [s]) => Ok(format!("({s}.length===0)")),
            ("bool::then_some", [t], [cond, value]) if string(*t) || atom(*t) => {
                Ok(format!("{cond}?{value}:null"))
            }
            ("char::is_ascii_digit", [], [c]) => Ok(format!("({c}>=48&&{c}<=57)")),
            ("char::is_ascii", [], [c]) => Ok(format!("({c}<128)")),
            ("char::is_ascii_control", [], [c]) => Ok(format!("({c}<32||{c}===127)")),
            ("char::is_ascii_alphabetic", [], [c]) => {
                Ok(format!("/[A-Za-z]/.test(String.fromCodePoint({c}))"))
            }
            ("char::is_ascii_alphanumeric", [], [c]) => {
                Ok(format!("/[A-Za-z0-9]/.test(String.fromCodePoint({c}))"))
            }
            ("char::is_whitespace", [], [c]) => Ok(format!(
                r"/\p{{White_Space}}/u.test(String.fromCodePoint({c}))"
            )),
            (
                "str::contains" | "str::starts_with" | "str::ends_with" | "str::split_once",
                [ty],
                [s, c],
            ) => {
                let pat = if *ty == Ty::CHAR {
                    format!("String.fromCodePoint({c})")
                } else if string(*ty) {
                    c.clone()
                } else {
                    return Err(format!("unsupported pattern {ty}"));
                };
                match path {
                    "str::contains" => Ok(format!("{s}.includes({pat})")),
                    "str::starts_with" => Ok(format!("{s}.startsWith({pat})")),
                    "str::ends_with" => Ok(format!("{s}.endsWith({pat})")),
                    _ => {
                        self.split = true;
                        Ok(format!("splitOnce({s},{pat})"))
                    }
                }
            }
            ("str::parse", [_], [s]) if nullable(result) == Some(Nullable::Parsed) => {
                self.parse = true;
                Ok(format!("parseU32({s})"))
            }
            _ => Err(format!("unsupported library call {path} with {generics:?}")),
        }
    }

    pub fn emit(self, js: &mut String) {
        if self.checked_index {
            js.push_str("function checked(v,i){if(i>=v.length)throw new RangeError('index out of bounds');return v}\n");
        }
        if self.ascii {
            js.push_str("function asciiFold(s){return s.replace(/[A-Z]/g,c=>c.toLowerCase())}\n");
        }
        if self.count {
            js.push_str("function countItems(s){let n=0;for(const c of s)++n;return n}\n");
        }
        if self.trim {
            // JS trim removes U+FEFF and preserves U+0085. Rust does the reverse.
            js.push_str(
                r"function trimText(s){
                const ws=/\p{White_Space}/u;
                let a=0,b=s.length;
                while(a<b && ws.test(s[a])) ++a;
                while(b>a && ws.test(s[b-1])) --b;
                return s.slice(a,b);
            }
",
            );
        }
        if self.split {
            js.push_str("function splitOnce(s,c){let i=s.indexOf(c);return i<0?null:[s.slice(0,i),s.slice(i+c.length)]}\n");
        }
        if self.parse {
            js.push_str(
                r"function parseU32(s){return /^\+?[0-9]+$/.test(s) && +s<=4294967295 ? +s : null}
",
            );
        }
    }
}
