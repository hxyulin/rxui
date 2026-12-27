//! Recognize a private linear table from the way it reads and updates keys.
//! Preserve the vector if any operation can see order, capacity or duplicates.
use super::{binding, for_binding, method, primitive, wrapped};
use syn::{
    Block, FnArg, Ident, ImplItem, ImplItemFn, Item, ItemImpl, ItemStruct, Pat, Type, parse_quote,
};

struct Table<'a> {
    field: &'a Ident,
    key: &'a Type,
    value: &'a Type,
}

impl Table<'_> {
    fn operation(&self, f: &ImplItemFn) -> Option<Block> {
        let Self { field, key, value } = self;
        let name = &f.sig.ident;
        if f.sig == parse_quote!(fn #name() -> Self)
            && f.block == parse_quote!({ Self { #field: Vec::new() } })
        {
            return Some(parse_quote!({ Self { #field: std::collections::HashMap::new() } }));
        }
        if f.sig == parse_quote!(fn #name(&self) -> usize)
            && f.block == parse_quote!({ self.#field.len() })
        {
            return Some(f.block.clone());
        }
        let mut args = f.sig.inputs.iter().skip(1);
        let FnArg::Typed(arg) = args.next()? else {
            return None;
        };
        let query = binding(&arg.pat)?;
        let Pat::Tuple(pair) = for_binding(f.block.stmts.first()?)? else {
            return None;
        };
        let a = binding(pair.elems.first()?)?;
        let b = binding(pair.elems.last()?)?;
        if a == b || query == a || query == b {
            return None;
        }
        if f.sig == parse_quote!(fn #name(&self, #query: #key) -> Option<#value>)
            && f.block
                == parse_quote!({
                    for (#a, #b) in &self.#field {
                        if *#a == #query { return Some(*#b); }
                    }
                    None
                })
        {
            return Some(parse_quote!({ self.#field.get(&#query).copied() }));
        }
        let FnArg::Typed(arg) = args.next()? else {
            return None;
        };
        let v = binding(&arg.pat)?;
        if [a, b, query].contains(&v) {
            return None;
        }
        if f.sig == parse_quote!(fn #name(&mut self, #query: #key, #v: #value))
            && f.block
                == parse_quote!({
                    for (#a, #b) in &mut self.#field {
                        if *#a == #query { *#b = #v; return; }
                    }
                    self.#field.push((#query, #v));
                })
        {
            return Some(parse_quote!({ self.#field.insert(#query, #v); }));
        }
        None
    }
}

pub(super) fn lower(record: &ItemStruct, block: &ItemImpl) -> Option<Vec<Item>> {
    let name = &record.ident;
    if record.fields.len() != 1
        || !record.generics.params.is_empty()
        || !record
            .attrs
            .iter()
            .all(|a| a.path().is_ident("doc") || *a == parse_quote!(#[derive(Default)]))
        || !block.attrs.is_empty()
        || block.generics != syn::Generics::default()
        || block.trait_.is_some()
        || block.defaultness.is_some()
        || block.unsafety.is_some()
        || *block.self_ty != parse_quote!(#name)
    {
        return None;
    }
    let mut record = record.clone();
    let f = record.fields.iter_mut().next()?;
    if !matches!(f.vis, syn::Visibility::Inherited) || !f.attrs.is_empty() {
        return None;
    }
    let Type::Tuple(pair) = wrapped(&f.ty, "Vec")? else {
        return None;
    };
    let key = pair.elems.first()?;
    let value = pair.elems.last()?;
    if pair.elems.len() != 2
        || !primitive(key, &[])
        || !primitive(value, &[])
        || [parse_quote!(f32), parse_quote!(f64)].contains(key)
    {
        return None;
    }
    let table = Table {
        field: f.ident.as_ref()?,
        key,
        value,
    };
    let mut block = block.clone();
    let mut lookup = false;
    let mut update = false;
    for item in &mut block.items {
        let body = table.operation(method(item)?)?;
        let ImplItem::Fn(f) = item else { return None };
        lookup |= f.sig.inputs.len() == 2;
        update |= f.sig.inputs.len() == 3;
        f.block = body;
    }
    if !lookup || !update {
        return None;
    }
    f.ty = parse_quote!(std::collections::HashMap<#key,#value>);
    Some(vec![Item::Struct(record), Item::Impl(block)])
}
