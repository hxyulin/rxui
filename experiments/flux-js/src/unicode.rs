//! Materialize the exact Unicode predicates requested by a dependency.
//! Browser property escapes can use a different Unicode version.
use crate::types::Res;
use syn::{Ident, Item, ItemMacro};
use unicode_properties::UnicodeEmoji;

pub fn expand(directive: &ItemMacro) -> Res<Item> {
    let name = directive
        .mac
        .parse_body::<Ident>()
        .map_err(|e| e.to_string())?;
    if name == "PROPERTIES_VERSION" {
        let (major, minor, patch) = unicode_properties::UNICODE_VERSION;
        return Ok(
            syn::parse_quote!(pub const UNICODE_VERSION:(u64,u64,u64)=(#major,#minor,#patch);),
        );
    }
    if name == "UNICODE_VERSION" {
        let (major, minor, patch) = unicode_ident::UNICODE_VERSION;
        return Ok(syn::parse_quote!(pub const UNICODE_VERSION:(u8,u8,u8)=(#major,#minor,#patch);));
    }
    let (check, ascii): (fn(char) -> bool, syn::Expr) = match name.to_string().as_str() {
        "is_xid_start" => (
            unicode_ident::is_xid_start,
            syn::parse_quote!(c.is_ascii_alphabetic()),
        ),
        "is_xid_continue" => (
            unicode_ident::is_xid_continue,
            syn::parse_quote!(c.is_ascii_alphanumeric() || c == '_'),
        ),
        "is_emoji_char" => (
            UnicodeEmoji::is_emoji_char,
            syn::parse_quote!(c.is_ascii_digit() || c == '*' || c == '#'),
        ),
        _ => return Err(format!("unknown Unicode predicate {name}")),
    };
    // The boundary at which a run begins is included. Even positions after
    // the binary search correspond to gaps between runs.
    let mut boundaries = Vec::new();
    let mut inside = false;
    for c in '\u{80}'..=char::MAX {
        if check(c) != inside {
            boundaries.push(c as u32);
            inside = !inside;
        }
    }
    Ok(syn::parse_quote! {
        pub fn #name(c:char) -> bool {
            if c.is_ascii(){return #ascii;}
            let boundaries: &[u32] = &[#(#boundaries),*];
            boundaries.partition_point(|n|*n<=c as u32)%2==1
        }
    })
}
