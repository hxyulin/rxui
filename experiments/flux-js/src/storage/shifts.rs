//! Prove that the moves between the bounds checks and the edit shift
//! every column's initialized suffix exactly once. Track offsets in elements.
//! Never reassociate arbitrary usize expressions: intermediate results matter.
use super::{Layout, local};
use std::collections::{BTreeMap, BTreeSet};
use syn::{Expr, Ident, Stmt, parse_quote};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Offset {
    Zero,
    One,
    At,
    Next,
    End,
    Tail,
    After,
    Last,
}

#[derive(Clone, Copy)]
enum Value {
    Count(Offset),
    Pointer(usize, Offset),
}

struct Moves<'a> {
    layout: &'a Layout<'a>,
    growing: bool,
    vars: BTreeMap<Ident, Value>,
    unused: BTreeSet<Ident>,
    borrowed: BTreeSet<usize>,
    moved: BTreeSet<usize>,
    reserved: &'a Ident,
}

impl Layout<'_> {
    pub(super) fn shifts(
        &self,
        stmts: &[Stmt],
        index: &Ident,
        reserved: &Ident,
        growing: bool,
    ) -> Option<()> {
        let mut moves = Moves {
            layout: self,
            growing,
            reserved,
            vars: BTreeMap::from([(index.clone(), Value::Count(Offset::At))]),
            unused: BTreeSet::new(),
            borrowed: BTreeSet::new(),
            moved: BTreeSet::new(),
        };
        moves.block(stmts, false)?;
        (moves.unused.is_empty() && moves.moved.len() == self.columns.len()).then_some(())
    }
}

impl Moves<'_> {
    fn column(&self, expr: &Expr) -> Option<usize> {
        self.layout.columns.iter().position(|c| {
            let field = c.name;
            *expr == parse_quote!(self.#field)
        })
    }

    fn number(&mut self, e: &Expr) -> Option<Offset> {
        let Value::Count(n) = self.value(e)? else {
            return None;
        };
        Some(n)
    }

    fn value(&mut self, e: &Expr) -> Option<Value> {
        use Offset::*;
        let getter = self.layout.len;
        let n = match e {
            Expr::Path(path) if path.qself.is_none() && path.attrs.is_empty() => {
                let name = path.path.get_ident()?;
                self.unused.remove(name);
                return self.vars.get(name).copied();
            }
            Expr::Lit(_) if *e == parse_quote!(0) => Zero,
            Expr::Lit(_) if *e == parse_quote!(1) => One,
            Expr::Binary(b) if b.attrs.is_empty() => {
                use syn::BinOp::{Add, Sub};
                match (&b.op, self.number(&b.left)?, self.number(&b.right)?) {
                    (Add(_), At, One) | (Add(_), One, At) => Next,
                    (Sub(_), End, At) => Tail,
                    (Sub(_), End, One) if !self.growing => Last,
                    (Sub(_), End, Next) | (Sub(_), Last, At) | (Sub(_), Tail, One)
                        if !self.growing =>
                    {
                        After
                    }
                    _ => return None,
                }
            }
            Expr::MethodCall(m) if m.attrs.is_empty() && m.turbofish.is_none() => {
                if *e == parse_quote!(self.#getter()) {
                    return Some(Value::Count(End));
                }
                if m.method == "as_mut_ptr" && m.args.is_empty() {
                    let col = self.column(&m.receiver)?;
                    if !self.borrowed.insert(col) || self.moved.contains(&col) {
                        return None;
                    }
                    return Some(Value::Pointer(col, Zero));
                }
                if m.method != "add" || m.args.len() != 1 {
                    return None;
                }
                let Value::Pointer(col, base) = self.value(&m.receiver)? else {
                    return None;
                };
                let pos = match (base, self.number(m.args.first()?)?) {
                    (Zero, x @ (At | Next)) => x,
                    (At, One) => Next,
                    _ => return None,
                };
                return Some(Value::Pointer(col, pos));
            }
            _ => return None,
        };
        Some(Value::Count(n))
    }

    fn block(&mut self, stmts: &[Stmt], raw: bool) -> Option<()> {
        let mut locals = Vec::new();
        for stmt in stmts {
            match stmt {
                Stmt::Local(decl) => {
                    let id = local(stmt)?;
                    let rhs = &decl.init.as_ref()?.expr;
                    if id == self.reserved
                        || self.vars.contains_key(id)
                        || *stmt != parse_quote!(let #id=#rhs;)
                    {
                        return None;
                    }
                    let value = self.value(rhs)?;
                    if !raw && matches!(value, Value::Pointer(..)) {
                        return None;
                    }
                    self.vars.insert(id.clone(), value);
                    self.unused.insert(id.clone());
                    locals.push(id);
                }
                Stmt::Expr(Expr::Unsafe(block), _) if !raw && block.attrs.is_empty() => {
                    self.block(&block.block.stmts, true)?;
                }
                Stmt::Expr(e, _) => self.transfer(e, raw)?,
                _ => return None,
            }
        }
        for id in locals {
            self.vars.remove(id);
            if self.unused.contains(id) {
                return None;
            }
        }
        Some(())
    }

    fn transfer(&mut self, e: &Expr, raw: bool) -> Option<()> {
        use Offset::*;
        let (from, to, amount) = if self.growing {
            (At, Next, Tail)
        } else {
            (Next, At, After)
        };
        let (src, dst, count) = match e {
            Expr::Call(c)
                if raw
                    && c.attrs.is_empty()
                    && *c.func == parse_quote!(ptr::copy)
                    && c.args.len() == 3 =>
            {
                (&c.args[0], &c.args[1], &c.args[2])
            }
            Expr::MethodCall(m)
                if m.attrs.is_empty() && m.turbofish.is_none() && m.args.len() == 2 =>
            {
                match m.method.to_string().as_str() {
                    "copy_to" if raw => (&*m.receiver, &m.args[0], &m.args[1]),
                    "copy_from" if raw => (&m.args[0], &*m.receiver, &m.args[1]),
                    "copy_within" => {
                        let col = self.column(&m.receiver)?;
                        let Expr::Range(r) = &m.args[0] else {
                            return None;
                        };
                        return (!self.layout.columns[col].shared
                            && !self.borrowed.contains(&col)
                            && r.attrs.is_empty()
                            && matches!(r.limits, syn::RangeLimits::HalfOpen(_))
                            && self.number(r.start.as_ref()?)? == from
                            && self.number(r.end.as_ref()?)? == End
                            && self.number(&m.args[1])? == to
                            && self.moved.insert(col))
                        .then_some(());
                    }
                    _ => return None,
                }
            }
            _ => return None,
        };
        let (Value::Pointer(a, x), Value::Pointer(b, y)) = (self.value(src)?, self.value(dst)?)
        else {
            return None;
        };
        (a == b && x == from && y == to && self.number(count)? == amount && self.moved.insert(a))
            .then_some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Column;

    #[test]
    fn each_column_must_move_its_own_suffix_once() {
        let fields: [(Ident, syn::Type); 2] = [
            (parse_quote!(ids), parse_quote!(u32)),
            (parse_quote!(data), parse_quote!(u16)),
        ];
        let layout = Layout {
            columns: fields
                .iter()
                .map(|(name, element)| Column {
                    name,
                    element,
                    shared: false,
                })
                .collect(),
            count: &parse_quote!(used),
            capacity: &parse_quote!(32),
            len: &parse_quote!(len),
            new: &parse_quote!(new),
        };
        let source = r#"{
            let end=self.len();
            let next=at+1;
            let amount=end-at;
            unsafe {
                let row=self.data.as_mut_ptr().add(at);
                ptr::copy(row,row.add(1),amount);
            }
            self.ids.copy_within(at..end,next);
        }"#;
        let accepts = |s: &str| {
            let block: syn::Block = syn::parse_str(s).unwrap();
            layout
                .shifts(
                    &block.stmts,
                    &parse_quote!(at),
                    &parse_quote!(row_value),
                    true,
                )
                .is_some()
        };
        assert!(accepts(source));
        for (old, new) in [
            ("row.add(1)", "self.ids.as_mut_ptr().add(next)"),
            ("self.ids.copy_within(at..end,next);", ""),
            ("self.ids.copy_within", "self.data.copy_within"),
            ("at..end", "at..=end"),
            ("at..end", "next..end"),
            ("end-at", "end-next"),
            ("let row=", "let row_value="),
            ("ptr::copy", "ptr::copy_nonoverlapping"),
        ] {
            let changed = source.replace(old, new);
            assert_ne!(source, changed);
            assert!(!accepts(&changed), "accepted {new}");
        }
    }
}
