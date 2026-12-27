//! The string operations used by field predicates. Strings are immutable JS
//! strings and a Rust char is a Unicode scalar number. The only nullable
//! payloads we support are strings, string pairs and the result of parsing u32.
use flux_mir::{Body, eval::Value};
use flux_ty::{IntTy, Mutability, Ty, TyKind};

pub fn string(ty: Ty) -> bool {
    matches!(ty.kind(), TyKind::Ref(Mutability::Not, Ty::STR))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Nullable {
    Text,
    Pair,
    Number,
}

pub fn nullable(ty: Ty) -> Option<Nullable> {
    let TyKind::Adt(id, args) = ty.kind() else {
        return None;
    };
    match (id.name.as_str(), args) {
        ("Option", [t]) if string(*t) => Some(Nullable::Text),
        ("Option", [t]) if matches!(t.kind(), TyKind::Tuple([a,b]) if string(*a) && string(*b)) => {
            Some(Nullable::Pair)
        }
        ("Result", [ok, err])
            if ok.as_int() == Some(IntTy::U32)
                && matches!(err.kind(), TyKind::Adt(error, _) if error.name.as_str() == "ParseIntError") =>
        {
            Some(Nullable::Number)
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
        match (path, generics, args) {
            ("str::trim", [], [s]) => {
                self.trim = true;
                Ok(format!("trimText({s})"))
            }
            ("str::is_empty", [], [s]) => Ok(format!("({s}.length===0)")),
            ("bool::then_some", [t], [cond, value]) if string(*t) => {
                Ok(format!("{cond}?{value}:null"))
            }
            ("char::is_ascii_digit", [], [c]) => Ok(format!("({c}>=48&&{c}<=57)")),
            ("str::contains", [Ty::CHAR], [s, c]) => {
                Ok(format!("{s}.includes(String.fromCodePoint({c}))"))
            }
            ("str::split_once", [Ty::CHAR], [s, c]) => {
                self.split = true;
                Ok(format!("splitOnce({s},String.fromCodePoint({c}))"))
            }
            ("str::parse", [_], [s]) if nullable(result) == Some(Nullable::Number) => {
                self.parse = true;
                Ok(format!("parseU32({s})"))
            }
            _ => Err(format!("unsupported library call {path} with {generics:?}")),
        }
    }

    pub fn emit(self, js: &mut String) {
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
