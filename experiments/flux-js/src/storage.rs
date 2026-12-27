//! Lower an initialized prefix of parallel MaybeUninit arrays.
//!
//! Work on a whole, explicitly selected storage type. Every column must be
//! written before the length grows, read once on shrink, shifted by the same
//! range, and exposed only up to the shared length. Reject unrecognized code
//! before emitting any replacement. The ordinary Flux checks still apply.
mod table;
mod utf8;

use crate::types::Res;
use syn::{
    Block, Expr, FnArg, GenericArgument, Ident, ImplItem, ImplItemFn, Item, ItemImpl, ItemStruct,
    Pat, PathArguments, ReturnType, Stmt, Type, parse_quote,
    visit_mut::{self, VisitMut},
};

struct Column<'a> {
    name: &'a Ident,
    element: &'a Type,
    shared: bool,
}

struct Layout<'a> {
    columns: Vec<Column<'a>>,
    count: &'a Ident,
    capacity: &'a Expr,
    len: &'a Ident,
    new: &'a Ident,
}

fn wrapped<'a>(ty: &'a Type, wrapper: &str) -> Option<&'a Type> {
    let Type::Path(t) = ty else { return None };
    let path = &t.path;
    if t.qself.is_some()
        || path.leading_colon.is_some()
        || path.segments.len() != 1
        || path.segments[0].ident != wrapper
    {
        return None;
    }
    let PathArguments::AngleBracketed(args) = &path.segments[0].arguments else {
        return None;
    };
    let GenericArgument::Type(elem) = args.args.first()? else {
        return None;
    };
    (args.args.len() == 1).then_some(elem)
}

// Limit bitwise copies to primitives, transparent aliases of primitives and
// records that derive both Copy and Clone over primitive fields.
fn primitive(ty: &Type, context: &[Item]) -> bool {
    let Type::Path(t) = ty else { return false };
    let Some(id) = t.path.get_ident() else {
        return false;
    };
    matches!(
        id.to_string().as_str(),
        "u8" | "u16"
            | "u32"
            | "u64"
            | "usize"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "isize"
            | "char"
            | "bool"
            | "f32"
            | "f64"
    ) || context
        .iter()
        .any(|item| matches!(item, Item::Type(a) if a.ident == *id && primitive(&a.ty, &[])))
}

// Resolve the capacity only through selected constants. A count that could
// wrap before the buffer is full cannot represent the initialized prefix.
fn capacity<'a>(expr: &'a Expr, mut context: &'a [Item]) -> Option<u32> {
    let mut expr = expr;
    let mut seen = Vec::new();
    loop {
        match expr {
            Expr::Lit(l) if l.attrs.is_empty() => {
                let syn::Lit::Int(n) = &l.lit else {
                    return None;
                };
                return n.base10_parse().ok();
            }
            Expr::Path(p)
                if p.attrs.is_empty() && p.qself.is_none() && p.path.leading_colon.is_none() =>
            {
                let mut pieces = p.path.segments.iter();
                let last = &pieces.next_back()?.ident;
                for part in pieces {
                    context = context.iter().find_map(|item| match item {
                        Item::Mod(m) if m.ident == part.ident => {
                            m.content.as_ref().map(|(_, items)| items.as_slice())
                        }
                        _ => None,
                    })?;
                }
                let constant = context.iter().find_map(|item| match item {
                    Item::Const(c) if c.ident == *last && *c.ty == parse_quote!(usize) => Some(c),
                    _ => None,
                })?;
                expr = &constant.expr;
                if seen.contains(&expr) {
                    return None;
                }
                seen.push(expr);
            }
            _ => return None,
        }
    }
}

fn plain(ty: &Type, context: &[Item]) -> bool {
    let Type::Path(t) = ty else { return false };
    let Some(id) = t.path.get_ident() else {
        return false;
    };
    if primitive(ty, context) {
        return true;
    }
    context.iter().any(|item| {
        let Item::Struct(s) = item else { return false };
        if s.ident != *id || !s.fields.iter().all(|f| primitive(&f.ty, context)) {
            return false;
        }
        let mut copy = false;
        let mut clone = false;
        for attr in &s.attrs {
            if attr.path().is_ident("derive") {
                let Ok(paths) = attr.parse_args_with(
                    syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated,
                ) else {
                    return false;
                };
                copy |= paths.iter().any(|p| p.is_ident("Copy"));
                clone |= paths.iter().any(|p| p.is_ident("Clone"));
            }
        }
        copy && clone
    })
}

fn method(item: &ImplItem) -> Option<&ImplItemFn> {
    let ImplItem::Fn(f) = item else { return None };
    f.attrs
        .iter()
        .all(|a| a.path().is_ident("inline") || a.path().is_ident("doc"))
        .then_some(f)
}

// Unify the two spellings of the count once the getter is known. Removing
// redundant parentheses here leaves the parsed operator tree unchanged.
struct Normalize<'a>(&'a Layout<'a>);
impl VisitMut for Normalize<'_> {
    fn visit_expr_mut(&mut self, expr: &mut Expr) {
        visit_mut::visit_expr_mut(self, expr);
        if let Expr::Paren(p) = expr
            && p.attrs.is_empty()
        {
            *expr = (*p.expr).clone();
        }
        let count = self.0.count;
        if matches!(expr, Expr::Cast(_)) && *expr == parse_quote!(self.#count as usize) {
            let len = self.0.len;
            *expr = parse_quote!(self.#len());
        }
    }
    fn visit_expr_tuple_mut(&mut self, e: &mut syn::ExprTuple) {
        visit_mut::visit_expr_tuple_mut(self, e);
        if e.elems.len() > 1 {
            e.elems.pop_punct();
        }
    }
}

fn binding(pat: &Pat) -> Option<&Ident> {
    let Pat::Ident(p) = pat else { return None };
    (!p.ident.to_string().starts_with("r#")).then_some(&p.ident)
}
fn local(stmt: &Stmt) -> Option<&Ident> {
    let Stmt::Local(l) = stmt else { return None };
    binding(&l.pat)
}
fn for_binding(stmt: &Stmt) -> Option<&Pat> {
    let Stmt::Expr(Expr::ForLoop(f), None) = stmt else {
        return None;
    };
    Some(&f.pat)
}

impl<'a> Layout<'a> {
    fn infer(record: &'a ItemStruct, methods: &'a ItemImpl, context: &[Item]) -> Option<Self> {
        let mut columns = Vec::new();
        let mut extent = None;
        let mut count = None;
        for field in &record.fields {
            let name = field.ident.as_ref()?;
            if !matches!(field.vis, syn::Visibility::Inherited)
                || field.attrs.iter().any(|a| !a.path().is_ident("doc"))
            {
                return None;
            }
            match &field.ty {
                Type::Array(a) => {
                    if extent.replace(&a.len).is_some_and(|n| n != &a.len) {
                        return None;
                    }
                    let element = wrapped(&a.elem, "MaybeUninit")?;
                    let shared = wrapped(element, "Arc").is_some();
                    if !shared && !plain(element, context) {
                        return None;
                    }
                    columns.push(Column {
                        name,
                        element,
                        shared,
                    });
                }
                Type::Path(p)
                    if p.path.is_ident("u8")
                        || p.path.is_ident("u16")
                        || p.path.is_ident("usize") =>
                {
                    let max = if p.path.is_ident("u8") {
                        u32::from(u8::MAX)
                    } else if p.path.is_ident("u16") {
                        u32::from(u16::MAX)
                    } else {
                        u32::MAX
                    };
                    if count.replace((name, max)).is_some() {
                        return None;
                    }
                }
                _ => return None,
            }
        }
        let (count, max) = count?;
        let extent = extent?;
        if capacity(extent, context)? > max {
            return None;
        }
        let ty = &record.ident;
        let mut len = None;
        let mut new = None;
        for item in &methods.items {
            let f = method(item)?;
            let id = &f.sig.ident;
            if f.sig == parse_quote!(fn #id(&self)->usize)
                && f.block == parse_quote!({self.#count as usize})
            {
                if len.replace(id).is_some() {
                    return None;
                }
            } else if f.sig == parse_quote!(fn #id()->#ty) {
                let names = columns.iter().map(|c| c.name);
                if f.block
                    != parse_quote!({
                        #ty {
                            #(#names: unsafe { MaybeUninit::uninit().assume_init() },)*
                            #count: 0,
                        }
                    })
                    || new.replace(id).is_some()
                {
                    return None;
                }
            }
        }
        Some(Self {
            columns,
            count,
            capacity: extent,
            len: len?,
            new: new?,
        })
    }

    fn slice(&self, f: &ImplItemFn) -> Option<Block> {
        let name = &f.sig.ident;
        let ReturnType::Type(_, output) = &f.sig.output else {
            return None;
        };
        let mutable = f.sig.receiver()?.mutability;
        if f.sig != parse_quote!(fn #name(&#mutable self)->#output) {
            return None;
        }
        let len = self.len;
        let mut seen = Vec::new();
        let mut view = |expr: &Expr, ty: &Type| -> Option<Expr> {
            let field = self
                .columns
                .iter()
                .find(|c| {
                    let col = c.name;
                    let elem = c.element;
                    let prefix: Expr = parse_quote!(unsafe {
                        mem::transmute(&#mutable self.#col[..self.#len()])
                    });
                    *ty == parse_quote!(&#mutable [#elem]) && *expr == prefix
                })?
                .name;
            if seen.contains(&field) {
                return None;
            }
            seen.push(field);
            Some(parse_quote!(&#mutable self.#field))
        };
        let [Stmt::Expr(expr, None)] = f.block.stmts.as_slice() else {
            return None;
        };
        let result: Expr = if let (Expr::Tuple(tuple), Type::Tuple(types)) = (expr, &**output) {
            if !tuple.attrs.is_empty()
                || tuple.elems.len() != types.elems.len()
                || tuple.elems.len() < 2
            {
                return None;
            }
            let views = tuple
                .elems
                .iter()
                .zip(&types.elems)
                .map(|(e, t)| view(e, t))
                .collect::<Option<Vec<_>>>()?;
            parse_quote!((#(#views),*))
        } else {
            view(expr, output)?
        };
        Some(parse_quote!({#result}))
    }

    // Match one shift on each array. Both representations of an overlapping
    // move must describe precisely the suffix adjacent to the edit.
    fn shifts(&self, stmts: &[Stmt], index: &Ident, growing: bool) -> Option<()> {
        let (save, moves) = stmts.split_first()?;
        let len = local(save)?;
        let getter = self.len;
        if *save != parse_quote!(let #len=self.#getter();)
            || moves.len() != self.columns.len()
            || len == index
        {
            return None;
        }
        let next: Expr = parse_quote!(#index+1);
        let at: Expr = parse_quote!(#index);
        let (from, to, amount): (Expr, Expr, Expr) = if growing {
            (at, next, parse_quote!(#len-#index))
        } else {
            (next, at, parse_quote!(#len-#index-1))
        };
        for (stmt, column) in moves.iter().zip(&self.columns) {
            let field = column.name;
            if column.shared {
                column_shift(stmt, field, index, len, &from, &to, &amount)?;
            } else if *stmt != parse_quote!(self.#field.copy_within(#from..#len,#to);) {
                return None;
            }
        }
        Some(())
    }
}

// Resolve single-assignment pointer aliases only inside one shift. Each
// derived address must originate in this column and be one of the two
// endpoints. Even unused offsets could be out of bounds, so reject them.
fn column_shift(
    stmt: &Stmt,
    field: &Ident,
    index: &Ident,
    len: &Ident,
    from: &Expr,
    to: &Expr,
    amount: &Expr,
) -> Option<()> {
    let Stmt::Expr(Expr::Unsafe(u), None) = stmt else {
        return None;
    };
    if !u.attrs.is_empty() {
        return None;
    }
    let [root, aliases @ .., copy] = u.block.stmts.as_slice() else {
        return None;
    };
    let base = local(root)?;
    if base == index || base == len || *root != parse_quote!(let #base=self.#field.as_mut_ptr();) {
        return None;
    }
    let mut pointers = std::collections::BTreeMap::new();
    pointers.insert(base.clone(), parse_quote!(#base));
    let resolve = |expr: &Expr, known: &std::collections::BTreeMap<Ident, Expr>| -> Option<Expr> {
        let get = |e: &Expr| match e {
            Expr::Path(path) if path.attrs.is_empty() && path.qself.is_none() => {
                known.get(path.path.get_ident()?).cloned()
            }
            _ => None,
        };
        if let Some(x) = get(expr) {
            return Some(x);
        }
        let Expr::MethodCall(call) = expr else {
            return None;
        };
        if get(&call.receiver)? != parse_quote!(#base) {
            return None;
        }
        let mut normalized = call.clone();
        normalized.receiver = Box::new(parse_quote!(#base));
        let address = Expr::MethodCall(normalized);
        (address == parse_quote!(#base.add(#from)) || address == parse_quote!(#base.add(#to)))
            .then_some(address)
    };
    for alias in aliases {
        let id = local(alias)?;
        if id == index || id == len || pointers.contains_key(id) {
            return None;
        }
        let Stmt::Local(decl) = alias else {
            return None;
        };
        let value = &decl.init.as_ref()?.expr;
        if *alias != parse_quote!(let #id=#value;) {
            return None;
        }
        pointers.insert(id.clone(), resolve(value, &pointers)?);
    }
    let Stmt::Expr(Expr::Call(call), Some(_)) = copy else {
        return None;
    };
    let (src, dst) = (call.args.first()?, call.args.iter().nth(1)?);
    if *copy != parse_quote!(ptr::copy(#src,#dst,#amount);)
        || resolve(src, &pointers)? != parse_quote!(#base.add(#from))
        || resolve(dst, &pointers)? != parse_quote!(#base.add(#to))
    {
        return None;
    }
    Some(())
}

impl Layout<'_> {
    fn edit(&self, f: &ImplItemFn) -> Option<Block> {
        let len = self.len;
        let count = self.count;
        let cap = self.capacity;
        let name = &f.sig.ident;
        let mut params = f.sig.inputs.iter().skip(1);
        let growing = matches!(f.sig.output, ReturnType::Default);
        let index = if params.len() == usize::from(growing) + 1 {
            let FnArg::Typed(arg) = params.next()? else {
                return None;
            };
            Some(binding(&arg.pat)?)
        } else {
            None
        };
        let (row, arg) = match &f.sig.output {
            ReturnType::Default => {
                let FnArg::Typed(arg) = params.next()? else {
                    return None;
                };
                (&*arg.ty, Some(binding(&arg.pat)?))
            }
            ReturnType::Type(_, ty) => (&**ty, None),
        };
        if arg.is_some() && arg == index {
            return None;
        }
        let index_arg = index.map(|i| -> FnArg { parse_quote!(#i:usize) });
        let row_arg = arg.map(|value| -> FnArg { parse_quote!(#value:#row) });
        let args = index_arg.into_iter().chain(row_arg);
        let output = &f.sig.output;
        if f.sig != parse_quote!(fn #name(&mut self #(,#args)*) #output) {
            return None;
        }
        if let Expr::Path(p) = cap
            && [arg, index]
                .into_iter()
                .flatten()
                .any(|id| p.path.is_ident(id))
        {
            return None;
        }
        let elements = match row {
            Type::Tuple(t) => t.elems.iter().collect::<Vec<_>>(),
            _ => vec![row],
        };
        if elements.len() != self.columns.len() {
            return None;
        }
        // Infer the permutation of the storage columns from the row type.
        // Ambiguous column types cannot be assigned without more evidence.
        let fields = elements
            .iter()
            .map(|ty| self.columns.iter().find(|column| column.element == *ty))
            .collect::<Option<Vec<_>>>()?;
        if fields
            .iter()
            .enumerate()
            .any(|(i, c)| fields[..i].iter().any(|p| p.name == c.name))
        {
            return None;
        }
        let at: Expr = match index {
            Some(i) => parse_quote!(#i),
            None => parse_quote!(self.#len()),
        };
        let mut source = f.block.stmts.as_slice();
        let mut guards = Vec::<Stmt>::new();
        if growing {
            if let Some(i) = index {
                guards.push(parse_quote!(assert!(#i<=self.#len());));
            }
            guards.push(parse_quote!(assert!(self.#len()<#cap);));
        } else {
            guards.push(parse_quote!(assert!(self.#len()>0);));
            if let Some(i) = index {
                guards.push(parse_quote!(assert!(#i<self.#len());));
            }
        }
        source = source.strip_prefix(&guards[..])?;
        let mut operations = Vec::<Expr>::new();
        if let Some(value) = arg {
            if let Some(i) = index {
                let (moves, writes) = source.split_at_checked(self.columns.len() + 1)?;
                if local(&moves[0])? == value {
                    return None;
                }
                self.shifts(moves, i, true)?;
                source = writes;
            }
            for (j, col) in fields.iter().enumerate() {
                let field = col.name;
                let elem: Expr = if matches!(row, Type::Tuple(_)) {
                    let k = syn::Index::from(j);
                    parse_quote!(#value.#k)
                } else {
                    parse_quote!(#value)
                };
                let (write, rest) = source.split_first()?;
                if *write != parse_quote!(self.#field[#at]=MaybeUninit::new(#elem);) {
                    return None;
                }
                source = rest;
                operations.push(if index.is_some() {
                    parse_quote!(self.#field.insert(#at,#elem))
                } else {
                    parse_quote!(self.#field.push(#elem))
                });
            }
            let stmt: Stmt = parse_quote!(self.#count+=1;);
            if source != [stmt] {
                return None;
            }
            Some(parse_quote!({#(#guards)* #(#operations;)*}))
        } else {
            let mut reads = Vec::<Expr>::new();
            for col in fields {
                let field = col.name;
                reads.push(if col.shared {
                    parse_quote!(unsafe{ptr::read(&self.#field[#at]).assume_init()})
                } else {
                    parse_quote!(unsafe{self.#field[#at].assume_init()})
                });
                operations.push(if index.is_some() {
                    parse_quote!(self.#field.remove(#at))
                } else {
                    parse_quote!(self.#field.pop().unwrap())
                });
            }
            let tuple = |mut parts: Vec<Expr>| -> Option<Expr> {
                if matches!(row, Type::Tuple(_)) {
                    Some(parse_quote!((#(#parts),*)))
                } else {
                    parts.pop()
                }
            };
            let take = tuple(reads)?;
            let result = tuple(operations)?;
            let shrink: Stmt = parse_quote!(self.#count-=1;);
            if let Some(i) = index {
                let [read, moves @ .., dec, ret] = source else {
                    return None;
                };
                let value = local(read)?;
                if value == i
                    || local(moves.first()?)? == value
                    || *read != parse_quote!(let #value=#take;)
                    || *dec != shrink
                    || *ret != parse_quote!(return #value;)
                {
                    return None;
                }
                self.shifts(moves, i, false)?;
            } else if source != [shrink, Stmt::Expr(take, None)] {
                return None;
            }
            Some(parse_quote!({#(#guards)* #result}))
        }
    }

    fn drop_body(&self, f: &ImplItemFn) -> Option<()> {
        let len = self.len;
        let mut stmts = f.block.stmts.iter();
        if f.sig != parse_quote!(fn drop(&mut self)) {
            return None;
        }
        for col in self.columns.iter().filter(|c| c.shared) {
            let field = col.name;
            let stmt = stmts.next()?;
            let slot = binding(for_binding(stmt)?)?;
            if *stmt
                != parse_quote!(for #slot in &mut self.#field[..self.#len()]{
                    unsafe {ptr::drop_in_place(#slot.as_mut_ptr())};
                })
            {
                return None;
            }
        }
        stmts.next().is_none().then_some(())
    }

    fn clone_body(&self, ty: &Ident, f: &ImplItemFn) -> Option<()> {
        let len = self.len;
        let count = self.count;
        let new = self.new;
        let [create, rest @ .., result] = f.block.stmts.as_slice() else {
            return None;
        };
        let copy = local(create)?;
        if f.sig != parse_quote!(fn clone(&self)->#ty)
            || *create != parse_quote!(let mut #copy=#ty::#new();)
            || *result != Stmt::Expr(parse_quote!(#copy), None)
        {
            return None;
        }
        let (loops, tail) = rest.split_at_checked(self.columns.len())?;
        let [set, extra @ ..] = tail else { return None };
        if *set != parse_quote!(#copy.#count=self.#count;) {
            return None;
        }
        // The browser configuration strips debug-only checks.
        for stmt in extra {
            let Stmt::Expr(Expr::Block(b), None) = stmt else {
                return None;
            };
            if b.attrs != [parse_quote!(#[cfg(debug_assertions)])] {
                return None;
            }
        }
        for (stmt, col) in loops.iter().zip(&self.columns) {
            let field = col.name;
            let Pat::Tuple(pat) = for_binding(stmt)? else {
                return None;
            };
            let dest = binding(pat.elems.first()?)?;
            let src = binding(pat.elems.last()?)?;
            if src == dest {
                return None;
            }
            let value: Expr = if col.shared {
                parse_quote!(MaybeUninit::new(Arc::clone(unsafe{&*#src.as_ptr()})))
            } else {
                parse_quote!(*#src)
            };
            if *stmt
                != parse_quote!(for (#dest,#src) in Iterator::zip(
                #copy.#field[..self.#len()].iter_mut(),
                self.#field[..self.#len()].iter(),
            ){*#dest=#value;})
            {
                return None;
            }
        }
        Some(())
    }

    fn lower(&self, f: &mut ImplItemFn) -> Option<Block> {
        if f.sig.ident == *self.len {
            let first = self.columns.first()?.name;
            return Some(parse_quote!({self.#first.len()}));
        }
        if f.sig.ident == *self.new {
            let names = self.columns.iter().map(|c| c.name);
            return Some(parse_quote!({Self{#(#names:Vec::new(),)*}}));
        }
        Normalize(self).visit_block_mut(&mut f.block);
        self.slice(f).or_else(|| self.edit(f))
    }
}

fn parent_item(name: &Ident, context: &[Item]) -> bool {
    if matches!(
        name.to_string().as_str(),
        "Vec" | "Clone" | "Drop" | "Iterator"
    ) {
        return false;
    }
    context.iter().any(|item| match item {
        Item::Struct(t) => t.ident == *name,
        Item::Enum(t) => t.ident == *name,
        Item::Const(c) => c.ident == *name,
        _ => false,
    })
}

// Resolve the small vocabulary of memory operations only in a closed
// module with direct standard-library imports. Unknown aliases, cfg changes,
// extra impls and helper functions could change their meaning.
fn storage_module(items: &[Item], record: &ItemStruct, context: &[Item]) -> bool {
    let std = [
        parse_quote!(
            use std::mem::MaybeUninit;
        ),
        parse_quote!(
            use std::mem;
        ),
        parse_quote!(
            use std::ptr;
        ),
        parse_quote!(
            use std::sync::Arc;
        ),
    ];
    let name = &record.ident;
    if !record
        .attrs
        .iter()
        .all(|a| a.path().is_ident("doc") || *a == parse_quote!(#[repr(C)]))
    {
        return false;
    }
    let requires_arc = record.fields.iter().any(|f| {
        let Type::Array(a) = &f.ty else { return false };
        wrapped(&a.elem, "MaybeUninit")
            .and_then(|ty| wrapped(ty, "Arc"))
            .is_some()
    });
    if !items.contains(&std[0])
        || !items.contains(&std[1])
        || (requires_arc && (!items.contains(&std[2]) || !items.contains(&std[3])))
    {
        return false;
    }
    items.iter().all(|item| match item {
        Item::Struct(s) => s.ident == *name,
        Item::Impl(b) => {
            *b.self_ty == parse_quote!(#name)
                && b.defaultness.is_none()
                && b.trait_.as_ref().is_none_or(|(neg, _, _)| neg.is_none())
        }
        Item::Use(_) if std.contains(item) => true,
        Item::Use(u)
            if u.attrs.is_empty()
                && u.leading_colon.is_none()
                && matches!(u.vis, syn::Visibility::Inherited) =>
        {
            let syn::UseTree::Path(p) = &u.tree else {
                return false;
            };
            let syn::UseTree::Group(g) = &*p.tree else {
                return false;
            };
            p.ident == "super"
                && g.items
                    .iter()
                    .all(|i| matches!(i,syn::UseTree::Name(n) if parent_item(&n.ident,context)))
        }
        _ => false,
    })
}

/// Try an entire child module. Only a single private representation with
/// a closed set of operations qualifies. Otherwise use ordinary compilation.
pub(crate) fn infer_module(source: &str) -> Option<String> {
    if !source.contains("MaybeUninit") && !source.contains("Vec") {
        return None;
    }
    let mut file = syn::parse_file(source).ok()?;
    if !file.attrs.is_empty() {
        return None;
    }
    file.items = match file.items.as_slice() {
        [Item::Struct(s), Item::Impl(b)] => table::lower(s, b)?,
        items => {
            let mut structs = items.iter().filter_map(|i| match i {
                Item::Struct(s) => Some(s),
                _ => None,
            });
            let s = structs.next()?;
            if structs.next().is_some()
                || !items
                    .iter()
                    .all(|i| matches!(i, Item::Use(_) | Item::Struct(_) | Item::Impl(_)))
            {
                return None;
            }
            let mut out = lower(items, &s.ident, &[]).ok()?;
            let Item::Struct(record) = out.first_mut()? else {
                return None;
            };
            record.vis = s.vis.clone();
            if items.contains(&parse_quote!(
                use std::sync::Arc;
            )) {
                out.insert(
                    0,
                    parse_quote!(
                        use std::sync::Arc;
                    ),
                );
            }
            out
        }
    };
    Some(prettyplease::unparse(&file))
}

pub(crate) fn lower(items: &[Item], name: &Ident, context: &[Item]) -> Res<Vec<Item>> {
    let mut records = items.iter().filter_map(|i| match i {
        Item::Struct(s) if s.ident == *name => Some(s),
        _ => None,
    });
    let Some(record) = records.next() else {
        return Err(format!("missing storage {name}"));
    };
    if records.next().is_some() || record.generics != syn::Generics::default() {
        return Err(format!("ambiguous storage {name}"));
    }
    if record.fields.len() == 1 {
        return utf8::lower(items, record);
    }
    if !storage_module(items, record, context) {
        return Err(format!("expected a closed storage module for {name}"));
    }
    let mut blocks = Vec::new();
    let mut traits = Vec::new();
    for item in items {
        if let Item::Impl(b) = item
            && *b.self_ty == parse_quote!(#name)
        {
            if b.generics != syn::Generics::default() || !b.attrs.is_empty() || b.unsafety.is_some()
            {
                return Err(format!("unsupported impl for {name}"));
            }
            if let Some((_, path, _)) = &b.trait_ {
                traits.push((path, b));
            } else {
                blocks.push(b);
            }
        }
    }
    let [methods] = blocks.as_slice() else {
        return Err(format!("expected one inherent impl for {name}"));
    };
    let layout = Layout::infer(record, methods, context)
        .ok_or_else(|| format!("cannot infer initialized prefix of {name}"))?;
    let mut clone = false;
    let mut drop = false;
    for (path, b) in traits {
        let [member] = b.items.as_slice() else {
            return Err(format!("unexpected trait items for {name}"));
        };
        let Some(mut f) = method(member).cloned() else {
            return Err(format!("unknown member of {name}"));
        };
        Normalize(&layout).visit_block_mut(&mut f.block);
        if path.is_ident("Drop") && !drop && layout.drop_body(&f).is_some() {
            drop = true;
        } else if path.is_ident("Clone") && !clone && layout.clone_body(name, &f).is_some() {
            clone = true;
        } else {
            return Err(format!(
                "unproven storage trait for {name}::{}",
                f.sig.ident
            ));
        }
    }
    if layout.columns.iter().any(|c| c.shared) && !drop {
        return Err(format!("missing initialized-prefix destruction for {name}"));
    }
    let derive: syn::Attribute = if clone {
        parse_quote!(#[derive(Clone,Debug)])
    } else {
        parse_quote!(#[derive(Debug)])
    };
    let fields = layout.columns.iter().map(|c| c.name);
    let types = layout.columns.iter().map(|c| c.element);
    let record: Item = parse_quote!(#derive struct #name {#(#fields:Vec<#types>,)*});
    let mut block = (*methods).clone();
    for item in &mut block.items {
        let ImplItem::Fn(f) = item else {
            return Err(format!("unexpected member of {name}"));
        };
        f.block = layout
            .lower(f)
            .ok_or_else(|| format!("unproven storage operation {name}::{}", f.sig.ident))?;
    }
    Ok(vec![record, Item::Impl(block)])
}

#[cfg(test)]
mod tests {
    use super::*;

    // Different names and a single column exercise inference independently
    // of the parallel arrays in the Ropey differential harness.
    const STASH: &str = r#"
        use std::mem;
        use std::mem::MaybeUninit;
        use std::ptr;
        use std::sync::Arc;
        struct Stash { values:[MaybeUninit<Arc<u32>>; 6], used:u8 }
        impl Stash {
            fn empty()->Stash { Stash { values:unsafe{MaybeUninit::uninit().assume_init()},used:0, } }
            fn count(&self)->usize { self.used as usize }
            fn entries(&self)->&[Arc<u32>] {
                unsafe {mem::transmute(&self.values[..self.count()])}
            }
            fn append(&mut self,x:Arc<u32>) {
                assert!(self.count()<6);
                self.values[self.count()]=MaybeUninit::new(x);
                self.used+=1;
            }
            fn splice(&mut self,at:usize,x:Arc<u32>){
                assert!(at<=self.count());
                assert!(self.count()<6);
                let n=self.count();
                unsafe {
                    let base=self.values.as_mut_ptr();
                    ptr::copy(base.add(at),base.add(at+1),n-at);
                }
                self.values[at]=MaybeUninit::new(x);
                self.used+=1;
            }
            fn take(&mut self,at:usize)->Arc<u32>{
                assert!(self.count()>0);
                assert!(at<self.count());
                let old=unsafe{ptr::read(&self.values[at]).assume_init()};
                let n=self.count();
                unsafe {
                    let base=self.values.as_mut_ptr();
                    ptr::copy(base.add(at+1),base.add(at),n-at-1);
                }
                self.used-=1;
                return old;
            }
        }
        impl Drop for Stash{
            fn drop(&mut self){
                for elem in &mut self.values[..self.used as usize]{
                    unsafe{ptr::drop_in_place(elem.as_mut_ptr())};
                }
            }
        }
        impl Clone for Stash{
            fn clone(&self)->Stash{
                let mut new=Stash::empty();
                for (next,prior) in Iterator::zip(new.values[..self.count()].iter_mut(),self.values[..self.count()].iter(),){
                    *next=MaybeUninit::new(Arc::clone(unsafe{&*prior.as_ptr()}));
                }
                new.used=self.used;
                new
            }
        }
    "#;
    fn translated(src: &str) -> Res {
        let mut file = syn::parse_file(src).unwrap();
        file.items = lower(&file.items, &parse_quote!(Stash), &[])?;
        Ok(prettyplease::unparse(&file))
    }

    #[test]
    fn inferred_prefix_preserves_order_and_snapshot_identity() {
        let mut src = String::from("use std::sync::Arc;\n");
        src.push_str(&translated(STASH).unwrap());
        assert!(!src.contains("unsafe"));
        assert!(!src.contains("MaybeUninit"));
        src.push_str(
            r#"
            pub fn run()->Vec<u32>{
                let mut stash=Stash::empty();
                stash.append(Arc::new(2));
                stash.append(Arc::new(7));
                let copy=stash.clone();
                stash.splice(1,Arc::new(4));
                let removed=stash.take(0);
                assert!(Arc::ptr_eq(&removed,&copy.entries()[0]));
                vec![*removed,*stash.entries()[0],*stash.entries()[1],*copy.entries()[0]]
            }
            pub fn overflow(){
                let mut stash=Stash::empty();
                for i in 0..7 {stash.append(Arc::new(i));}
            }
        "#,
        );
        crate::tests::assert_js(
            &src,
            "assert.deepEqual(m.run(),[2,4,7,2]);assert.throws(()=>m.overflow());",
        );
    }

    #[test]
    fn follows_local_pointer_aliases_in_a_closed_module() {
        let src=STASH.replace("struct Stash","pub struct Stash")
            .replace("fn empty", "pub fn empty").replace("fn splice", "pub fn splice")
            .replace("fn take", "pub fn take")
            .replace("ptr::copy(base.add(at),base.add(at+1),n-at);",
                     "let alias=base; let first=alias.add(at); let to=base.add(at+1); let src=first; ptr::copy(src,to,n-at);");
        let program = format!(
            "mod queue {{{src}}} pub fn run()->u32{{let mut q=queue::Stash::empty();q.splice(0,std::sync::Arc::new(42));*q.take(0)}}"
        );
        let js = crate::module(&program, "buffer.rs".as_ref()).unwrap();
        crate::tests::assert_module(&js, "assert.equal(m.run(),42)");
        for replacement in [
            "let alias=other;",
            "let alias=base.add(at+3);",
            "let alias=base; escape(alias);",
            "let alias=base; let at=n;",
        ] {
            assert!(infer_module(&src.replace("let alias=base;", replacement)).is_none());
        }
        assert!(infer_module(&src.replace("copy(src,to", "copy(to,src")).is_none());
    }

    #[test]
    fn refuses_unproven_access_or_extra_effects() {
        let shadowed = STASH
            .replacen("let n=", "let at=", 1)
            .replacen("n-at", "at-at", 1);
        assert!(translated(&shadowed).is_err());
        assert!(translated(&STASH.replace('6', "256")).is_err());
        for (old, new) in [
            ("used:0", "used:1"),
            ("; 6]", "; 4]"),
            ("self.values[..self.count()]", "self.values[..6]"),
            ("&[Arc<u32>]", "&[u32]"),
            ("self.used+=1;", "self.used+=2;"),
            ("ptr::read", "other::read"),
            ("base.add(at+1)", "base.add(at+2)"),
            ("n-at-1", "n-at"),
            ("self.used-=1;", "drop(1);self.used-=1;"),
            ("let n=self.count();", "let r#at=self.count();"),
            ("let n=self.count();", "let x=self.count();"),
            (
                "assert!(at<self.count());",
                "assert!(audit(at)<self.count());",
            ),
            ("self.values[self.count()]", "self.values[side_effect()]"),
            ("assert!(self.count()<6);", ""),
            ("fn entries", "#[cfg(test)] fn entries"),
            ("impl Stash", "fn escape(_: &Stash){} impl Stash"),
            ("use std::ptr;", "use replacements::ptr;"),
            ("use std::mem;", "use super::{assert}; use std::mem;"),
            ("use std::mem;", "use super::*; use std::mem;"),
            ("use std::mem;", "use other::take as mem;"),
            ("elem.as_mut_ptr()", "another_ptr()"),
            ("Arc::clone", "other_clone"),
            ("new.used=self.used;", "new.used=self.used; audit();"),
        ] {
            let src = STASH.replacen(old, new, 1);
            assert_ne!(src, STASH, "test case {old}");
            assert!(translated(&src).is_err(), "accepted {old} => {new}");
        }
    }
}
