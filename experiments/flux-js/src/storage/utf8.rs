//! Recognize a private byte buffer exposed as UTF-8. Start empty, admit
//! writes from &str only, and require boundary checks on every edit.
//! Match the complete method bodies so an unrecognized write stops lowering.
use super::{binding, local, method, wrapped};
use crate::types::Res;
use syn::{
    Block, Expr, FnArg, Ident, ImplItem, ImplItemFn, Item, ItemImpl, ItemStruct, Type, parse_quote,
};

struct Buffer<'a> {
    name: &'a Ident,
    field: &'a Ident,
    container: Ident,
    view: &'a Ident,
    len: Option<&'a Ident>,
    reserve: Option<&'a Ident>,
    insert: Option<&'a Ident>,
}

fn argument(f: &ImplItemFn) -> Option<&Ident> {
    let FnArg::Typed(p) = f.sig.inputs.last()? else {
        return None;
    };
    binding(&p.pat)
}

fn clean(block: &ItemImpl) -> bool {
    block.attrs.is_empty()
        && block.generics == syn::Generics::default()
        && block.trait_.is_none()
        && block.unsafety.is_none()
        && block.defaultness.is_none()
}

// The inline capacity and layout cannot be observed through the admitted
// methods. Check the backing type and its Array implementation before eliding it.
fn container(items: &[Item], ty: &Type, owner: &Ident) -> Option<Ident> {
    let mut allowed = vec![parse_quote!(
        use std::str;
    )];
    let container = if *ty == parse_quote!(Vec<u8>) {
        parse_quote!(Vec)
    } else {
        let Type::Path(back) = wrapped(ty, "SmallVec")? else {
            return None;
        };
        let backing = back.path.get_ident()?;
        let array = items.iter().find_map(|item| match item {
            Item::Struct(s) if s.ident == *backing => Some(s),
            _ => None,
        })?;
        let Type::Array(a) = &array.fields.iter().next()?.ty else {
            return None;
        };
        let Expr::Path(size) = &a.len else {
            return None;
        };
        let n = size.path.get_ident()?;
        let mut definition = array.clone();
        definition.attrs.retain(|a| !a.path().is_ident("doc"));
        if definition != parse_quote!(#[derive(Copy,Clone)] struct #backing([u8;#n]);) {
            return None;
        }
        allowed.push(Item::Struct(array.clone()));
        allowed.push(parse_quote!(
            use smallvec::{Array, SmallVec};
        ));
        allowed.push(parse_quote! {
            unsafe impl Array for #backing {
                type Item = u8;
                fn size() -> usize { #n }
            }
        });
        let import = items.iter().find(|item| {
            let Item::Use(u) = item else { return false };
            let syn::UseTree::Path(root) = &u.tree else {
                return false;
            };
            let syn::UseTree::Path(module) = &*root.tree else {
                return false;
            };
            u.attrs.is_empty()
                && u.leading_colon.is_none()
                && matches!(u.vis, syn::Visibility::Inherited)
                && root.ident == "crate"
                && matches!(&*module.tree, syn::UseTree::Name(last) if last.ident == *n)
        })?;
        allowed.push(import.clone());
        parse_quote!(SmallVec)
    };
    for item in items {
        match item {
            Item::Struct(s) if s.ident == *owner => {}
            Item::Impl(b) if *b.self_ty == parse_quote!(#owner) && clean(b) => {}
            Item::Mod(m) if m.attrs == [parse_quote!(#[cfg(test)])] => {}
            _ => {
                let mut actual = item.clone();
                if let Item::Impl(b) = &mut actual {
                    b.attrs.retain(|a| !a.path().is_ident("doc"));
                }
                allowed.remove(allowed.iter().position(|i| i == &actual)?);
            }
        }
    }
    allowed.is_empty().then_some(container)
}

impl<'a> Buffer<'a> {
    fn infer(items: &[Item], record: &'a ItemStruct, block: &'a ItemImpl) -> Option<Self> {
        let name = &record.ident;
        let col = record.fields.iter().next()?;
        let field = col.ident.as_ref()?;
        let container = container(items, &col.ty, name)?;
        let mut view = None;
        let mut len = None;
        let mut reserve = None;
        let mut insert = None;
        // Identify the helpers by their operations, independent of method
        // names. Only a checked string insertion can initialize from text.
        for item in &block.items {
            let f = method(item)?;
            let id = &f.sig.ident;
            if f.sig == parse_quote!(fn #id(&self)->&str)
                && f.block == parse_quote!({unsafe{str::from_utf8_unchecked(self.#field.as_ref())}})
            {
                view = Some(id);
            }
            if f.sig == parse_quote!(fn #id(&self)->usize)
                && f.block == parse_quote!({self.#field.len()})
            {
                len = Some(id);
            }
            if let Some(n) = argument(f)
                && f.sig == parse_quote!(fn #id(#n:usize)->Self)
                && f.block == parse_quote!({#name{#field:#container::with_capacity(#n),}})
            {
                reserve = Some(id);
            }
        }
        let view = view?;
        for item in &block.items {
            let f = method(item)?;
            let id = &f.sig.ident;
            if let Some(FnArg::Typed(k)) = f.sig.inputs.iter().nth(1)
                && let Some(i) = binding(&k.pat)
                && let Some(s) = argument(f)
                && f.sig == parse_quote!(fn #id(&mut self,#i:usize,#s:&str))
                && f.block
                    == parse_quote!({
                        assert!(self.#view().is_char_boundary(#i));
                        self.#field.insert_from_slice(#i, #s.as_bytes());
                    })
            {
                insert = Some(id);
            }
        }
        Some(Self {
            name,
            field,
            container,
            view,
            len,
            reserve,
            insert,
        })
    }

    fn lower(&self, f: &ImplItemFn) -> Option<Block> {
        let Self {
            name,
            field,
            container,
            view,
            len,
            reserve,
            insert,
        } = self;
        let id = &f.sig.ident;
        let stmts = f.block.stmts.as_slice();
        if id == *view {
            return Some(parse_quote!({self.#field.as_str()}));
        }
        if *len == Some(id) {
            return Some(f.block.clone());
        }
        if f.sig == parse_quote!(fn #id()->Self)
            && f.block == parse_quote!({#name{#field:#container::new(),}})
        {
            return Some(parse_quote!({#name{#field:String::new()}}));
        }
        if f.sig == parse_quote!(fn #id(&mut self))
            && *container == "SmallVec"
            && f.block
                == parse_quote!({
                    if self.#field.spilled() && (self.#field.len() <= self.#field.inline_size()) {
                        self.#field.shrink_to_fit();
                    }
                })
        {
            return Some(parse_quote!({}));
        }
        let x = argument(f)?;
        if *reserve == Some(id) {
            return Some(parse_quote!({#name{#field:String::with_capacity(#x)}}));
        }
        if let (Some(reserve), Some(insert), Some(target)) =
            (reserve, insert, stmts.first().and_then(local))
            && x != target
            && f.sig == parse_quote!(fn #id(#x:&str)->Self)
            && f.block
                == parse_quote!({
                    let mut #target = #name::#reserve(#x.len());
                    #target.#insert(0, #x);
                    #target
                })
        {
            return Some(parse_quote!({#name{#field:#x.to_string()}}));
        }
        let Some(FnArg::Typed(arg)) = f.sig.inputs.iter().nth(1) else {
            return None;
        };
        let i = binding(&arg.pat)?;
        if *insert == Some(id) {
            return Some(parse_quote!({ self.#field.insert_str(#i,#x); }));
        }
        if f.sig == parse_quote!(fn #id(&mut self,#x:&str))
            && f.block == parse_quote!({self.#field.extend_from_slice(#x.as_bytes());})
        {
            return Some(parse_quote!({self.#field.push_str(#x);}));
        }
        let len = (*len)?;
        if f.sig == parse_quote!(fn #id(&mut self,#x:usize))
            && f.block
                == parse_quote!({
                    debug_assert!(#x <= self.#len());
                    assert!(self.#view().is_char_boundary(#x));
                    self.#field.truncate(#x);
                })
        {
            return Some(f.block.clone());
        }
        if f.sig == parse_quote!(fn #id(&mut self,#i:usize,#x:usize)) {
            let [_, _, _, _, a, b, _, _] = stmts else {
                return None;
            };
            let (n, d) = (local(a)?, local(b)?);
            if n == d || [i, x].contains(&n) || [i, x].contains(&d) {
                return None;
            }
            if f.block
                == parse_quote!({
                    assert!(#i <= #x);
                    debug_assert!(#x <= self.#len());
                    assert!(self.#view().is_char_boundary(#i));
                    assert!(self.#view().is_char_boundary(#x));
                    let #n = self.#len();
                    let #d = #x - #i;
                    self.#field.copy_within(#x..#n,#i);
                    self.#field.truncate(#n-#d);
                })
            {
                return Some(parse_quote!({
                    assert!(#i<=#x);
                    let #n=self.#field[#x..].to_string();
                    self.#field.truncate(#i);
                    self.#field.push_str(&#n);
                }));
            }
        }
        if f.sig == parse_quote!(fn #id(&mut self,#x:usize)->Self) {
            let [_, _, a, b, _, _, _] = stmts else {
                return None;
            };
            let (n, other, reserve) = (local(a)?, local(b)?, (*reserve)?);
            if n == x || other == x || other == n {
                return None;
            }
            if f.block
                == parse_quote!({
                    debug_assert!(#x <= self.#len());
                    assert!(self.#view().is_char_boundary(#x));
                    let #n = self.#len();
                    let mut #other = #name::#reserve(#n - #x);
                    #other.#field.extend_from_slice(&self.#field[#x..]);
                    self.#field.truncate(#x);
                    #other
                })
            {
                return Some(parse_quote!({
                    let #other=self.#field[#x..].to_string();
                    self.#field.truncate(#x);
                    #name { #field: #other }
                }));
            }
        }
        None
    }
}

pub(super) fn lower(items: &[Item], record: &ItemStruct) -> Res<Vec<Item>> {
    let name = &record.ident;
    let mut blocks = items.iter().filter_map(|i| match i {
        Item::Impl(b) if *b.self_ty == parse_quote!(#name) => Some(b),
        _ => None,
    });
    let invalid = || format!("cannot establish a private UTF-8 buffer for {name}");
    let original = blocks.next().ok_or_else(invalid)?;
    let field = record.fields.iter().next().ok_or_else(invalid)?;
    if blocks.next().is_some()
        || record.fields.len() != 1
        || !field.attrs.is_empty()
        || !matches!(field.vis, syn::Visibility::Inherited)
        || !record.attrs.iter().all(|a| {
            a.path().is_ident("doc")
                || *a == parse_quote!(#[repr(C)])
                || *a == parse_quote!(#[derive(Clone,Default)])
        })
    {
        return Err(invalid());
    }
    let buffer = Buffer::infer(items, record, original).ok_or_else(invalid)?;
    let field = buffer.field;
    let definition = parse_quote!(#[derive(Clone,Default,Debug)] struct #name{#field:String});
    let mut block = original.clone();
    for item in &mut block.items {
        let ImplItem::Fn(f) = item else {
            return Err(invalid());
        };
        f.block = buffer
            .lower(f)
            .ok_or_else(|| format!("unproven UTF-8 access in {name}::{}", f.sig.ident))?;
    }
    Ok(vec![definition, Item::Impl(block)])
}

#[cfg(test)]
mod tests {
    use super::super::lower;
    use crate::tests::assert_module;

    const BUFFER: &str = r#"
        use std::str;
        #[derive(Clone, Default)]
        struct Word { octets: Vec<u8> }
        impl Word {
            fn blank() -> Self { Word { octets:Vec::new(), } }
            fn read(&self)->&str { unsafe { str::from_utf8_unchecked(self.octets.as_ref()) } }
            fn size(&self)->usize { self.octets.len() }
            fn add(&mut self, fragment:&str) { self.octets.extend_from_slice(fragment.as_bytes()); }
            fn cut(&mut self, stop:usize) {
                debug_assert!(stop<=self.size());
                assert!(self.read().is_char_boundary(stop));
                self.octets.truncate(stop);
            }
        }
    "#;

    fn translate(source: &str) -> crate::types::Res {
        let mut file = syn::parse_file(source).unwrap();
        file.items = lower(&file.items, &syn::parse_quote!(Word), &[])?;
        Ok(prettyplease::unparse(&file))
    }

    #[test]
    fn utf8_is_inferred_from_reads_and_checked_writes() {
        let public = BUFFER
            .replace("struct Word", "pub struct Word")
            .replace("fn ", "pub fn ");
        let mut code = format!("mod words {{ {public} }}");
        code.push_str(
            r#"
            pub fn edit(n:usize)->(String,usize){
                let mut w=words::Word::blank();
                w.add("a𠮷");
                w.add("é");
                w.cut(n);
                (w.read().to_owned(),w.size())
            }
        "#,
        );
        let js = crate::module(&code, "words.rs".as_ref()).unwrap();
        assert_module(
            &js,
            r#"
            assert.deepEqual(m.edit(5),["a𠮷",5]);
            assert.deepEqual(m.edit(7),["a𠮷é",7]);
            assert.throws(()=>m.edit(3));
            assert.throws(()=>m.edit(10));
        "#,
        );
    }

    #[test]
    fn rejects_invalidating_writes_escapes_and_changed_guards() {
        for (before, after) in [
            ("octets: Vec", "pub octets: Vec"),
            ("Vec<u8>", "Vec<u16>"),
            ("fragment.as_bytes()", "&[255]"),
            ("fragment.as_bytes()", "&fragment.as_bytes()[1..]"),
            ("is_char_boundary(stop)", "is_char_boundary(0)"),
            ("self.octets.truncate(stop)", "self.octets.truncate(stop-1)"),
            (
                "fn cut",
                "fn leak(&mut self)->&mut Vec<u8>{&mut self.octets} fn cut",
            ),
            ("fn cut", "#[cfg(feature=\"unchecked\")] fn cut"),
            ("use std::str;", "use other::str;"),
        ] {
            assert!(
                translate(&BUFFER.replace(before, after)).is_err(),
                "{after}"
            );
        }
    }
}
