//! A fixed number of wasm32 words per value. Arguments are passed as
//! individual scalars. A batch of results crosses in one typed array.
use crate::types::{Kind, Program, Res, wide};
use flux_ty::{IntTy, Mutability, Ty, TyKind};

#[derive(Default)]
pub(super) struct Words {
    pub offset: usize,
    pub input: bool,
    /// Read the fields of a Rust value and its JS equivalent in the same order.
    pub rust: Vec<String>,
    pub js: Vec<String>,
}

pub(super) struct Value {
    pub ty: String,
    pub rust: String,
    pub js: String,
}

impl Words {
    // Only evaluate a payload when its variant is active. Unused words
    // have a deterministic zero value, even for nested tags.
    fn payload(&mut self, p: &Program, ty: Ty, rust: &str, js: &str, active: &str) -> Res<Value> {
        let start = self.rust.len();
        let value = self.layout(p, ty, "(*x)", js)?;
        for field in &mut self.rust[start..] {
            *field = format!("{rust}.map_or(0,|x|{field})");
        }
        for field in &mut self.js[start..] {
            *field = format!("({active}?{field}:0)");
        }
        Ok(value)
    }

    pub fn layout(&mut self, p: &Program, ty: Ty, rust: &str, js: &str) -> Res<Value> {
        let i = self.offset + self.rust.len();
        if i >= 32 {
            return Err("native JS value exceeds 32 words".into());
        }
        match p.kind(ty) {
            Kind::Ref(Mutability::Not, t) if self.input => {
                let mut value = self.layout(p, t, &format!("(*{rust})"), js)?;
                value.ty.insert(0, '&');
                Ok(value)
            }
            Kind::Option(t) => {
                self.rust.push(format!("{rust}.is_some() as u32"));
                self.js.push(format!("+({js}!==null)"));
                let item = self.payload(
                    p,
                    t,
                    &format!("{rust}.as_ref()"),
                    js,
                    &format!("{js}!==null"),
                )?;
                Ok(Value {
                    ty: format!("Option<{}>", item.ty),
                    rust: format!("if w[{i}]!=0{{Some({})}}else{{None}}", item.rust),
                    js: format!("(w[{i}]?{}:null)", item.js),
                })
            }
            Kind::Result(t, e) => {
                self.rust.push(format!("{rust}.is_err() as u32"));
                self.js.push(format!("{js}[0]"));
                let ok = self.payload(
                    p,
                    t,
                    &format!("{rust}.as_ref().ok()"),
                    &format!("{js}[1]"),
                    &format!("{js}[0]===0"),
                )?;
                let err = self.payload(
                    p,
                    e,
                    &format!("{rust}.as_ref().err()"),
                    &format!("{js}[1]"),
                    &format!("{js}[0]===1"),
                )?;
                Ok(Value {
                    ty: format!("Result<{},{}>", ok.ty, err.ty),
                    rust: format!("if w[{i}]==0{{Ok({})}}else{{Err({})}}", ok.rust, err.rust),
                    js: format!("(w[{i}]?[1,{}]:[0,{}])", err.js, ok.js),
                })
            }
            Kind::Tuple(fields) => {
                let mut tuple = Value {
                    ty: "(".into(),
                    rust: "(".into(),
                    js: "[".into(),
                };
                for (index, &item) in fields.iter().enumerate() {
                    let elem = self.layout(
                        p,
                        item,
                        &format!("{rust}.{index}"),
                        &format!("{js}[{index}]"),
                    )?;
                    tuple.ty += &format!("{},", elem.ty);
                    tuple.rust += &format!("{},", elem.rust);
                    tuple.js += &format!("{},", elem.js);
                }
                tuple.ty.push(')');
                tuple.rust.push(')');
                tuple.js.push(']');
                Ok(tuple)
            }
            Kind::Range("Range", Some(item)) => {
                let start =
                    self.layout(p, item, &format!("{rust}.start"), &format!("{js}.start"))?;
                let end = self.layout(p, item, &format!("{rust}.end"), &format!("{js}.end"))?;
                Ok(Value {
                    ty: format!("::core::ops::Range<{}>", start.ty),
                    rust: format!("{}..{}", start.rust, end.rust),
                    js: format!("{{start:{},end:{}}}", start.js, end.js),
                })
            }
            Kind::Bool => {
                self.rust.push(format!("{rust} as u32"));
                self.js.push(format!("+{js}"));
                Ok(Value {
                    ty: "bool".into(),
                    rust: format!("w[{i}]!=0"),
                    js: format!("!!w[{i}]"),
                })
            }
            Kind::Int(t @ (IntTy::I64 | IntTy::U64)) => {
                let hi = i + 1;
                if hi >= 32 {
                    return Err("native JS value exceeds 32 words".into());
                }
                self.rust
                    .extend([format!("{rust} as u32"), format!("({rust}>>32) as u32")]);
                self.js.extend([
                    format!("Number(BigInt.asUintN(32,{js}))"),
                    format!("Number({js}>>32n)"),
                ]);
                let bits = format!("BigInt(w[{i}]>>>0)|(BigInt(w[{hi}]>>>0)<<32n)");
                Ok(Value {
                    ty: ty.to_string(),
                    rust: format!("(w[{i}] as u64 | (w[{hi}] as u64)<<32) as {ty}"),
                    js: if t.is_signed() {
                        format!("BigInt.asIntN(64,{bits})")
                    } else {
                        format!("({bits})")
                    },
                })
            }
            Kind::Int(t) if !wide(ty) => {
                self.rust.push(format!("{rust} as u32"));
                self.js.push(js.into());
                Ok(Value {
                    ty: ty.to_string(),
                    rust: format!("w[{i}] as {ty}"),
                    js: if t.is_signed() {
                        format!("(w[{i}]|0)")
                    } else {
                        format!("(w[{i}]>>>0)")
                    },
                })
            }
            Kind::List(t) if t.as_int() == Some(IntTy::U8) => {
                let TyKind::Array(_, len) = ty.kind() else {
                    return Err(format!("unsupported native JS boundary type {ty}"));
                };
                let Some(n @ 1..=4) = len.as_usize() else {
                    return Err("expected one to four bytes".into());
                };
                let pack = |is_rust: bool| {
                    (0..n)
                        .map(|k| {
                            let shift = 8 * k;
                            if is_rust {
                                format!("(({rust}[{k}] as u32)<<{shift})")
                            } else {
                                format!("({js}[{k}]<<{shift})")
                            }
                        })
                        .collect::<Vec<_>>()
                        .join("|")
                };
                self.rust.push(pack(true));
                self.js.push(pack(false));
                let bytes = (0..n)
                    .map(|k| format!("((w[{i}]>>>{})&255)", 8 * k))
                    .collect::<Vec<_>>();
                Ok(Value {
                    ty: format!("[u8;{n}]"),
                    rust: format!("::core::array::from_fn(|i| w[{i}].to_le_bytes()[i])"),
                    js: format!("[{}]", bytes.join(",")),
                })
            }
            _ => Err(format!("unsupported native JS boundary type {ty}")),
        }
    }
}
