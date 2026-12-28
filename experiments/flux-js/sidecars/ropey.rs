// Ropey 1.6.1 with LF line endings. All selected methods come from the
// resolved Cargo package. The browser uses a Vec stack and native strings.
use std::iter::Zip;
use std::ops::{Add, AddAssign, Bound, Deref, RangeBounds, Sub, SubAssign};
use std::slice;
use std::sync::Arc;
use std::vec::Vec as SmallVec;

#[derive(Debug)]
flux_file!("lib.rs", std::fmt::Display);
flux_file!("rope.rs", std::fmt::Display, std::default::Default);
#[flux_omit_import(crate::slice::RSEnum)]
#[flux_omit_import(crate::str_utils::{count_chars, count_utf16_surrogates})]
flux_methods!("rope.rs", Rope, get_line);

flux_file!("slice.rs", std::fmt::Display, From<&'a str>);
flux_file!("iter.rs", Iterator);
#[flux_pattern((node, ref mut child_i) => (node, child_i))]
flux_methods!("iter.rs", Chunks, next_impl, prev_impl);
#[flux_field(stack, SmallVec<[Arc<Node>; 4]> => Vec<Arc<Node>>)]
flux_file!("rope_builder.rs");
flux_file!("str_utils.rs");
flux_file!("tree/mod.rs");
flux_file!("tree/text_info.rs", Add, AddAssign, Sub, SubAssign);
flux_file!("tree/node.rs");
#[derive(Debug)]
flux_file!("tree/node_children.rs");
#[derive(Debug)]
flux_file!("tree/node_text.rs", Deref);
mod crlf;

// Match the native 64-bit layout's fanout and leaf budget. No JS storage
// layout depends on Rust's allocation size or alignment.
mod tree {
    pub const MAX_BYTES: usize = 984;
    pub const MAX_CHILDREN: usize = 24;
}
use tree::{MAX_BYTES, MAX_CHILDREN};
const MIN_CHILDREN: usize = MAX_CHILDREN / 2;
const MIN_BYTES: usize = MAX_BYTES / 2 - MAX_BYTES / 32;

// Safe scalar equivalents for str_indices with LF line endings.
fn count_chars(t: &str) -> usize {
    t.chars().count()
}
fn count_line_breaks(t: &str) -> usize {
    t.split('\n').count() - 1
}
pub(crate) fn count_utf16_surrogates(t: &str) -> usize {
    t.encode_utf16().count() - count_chars(t)
}
pub(crate) fn char_to_byte_idx(t: &str, i: usize) -> usize {
    if t.is_ascii() {
        return i.min(t.encode_utf16().count());
    }
    t.char_indices().nth(i).map_or_else(|| t.len(), |p| p.0)
}
fn prefix(t: &str, i: usize) -> &str {
    let mut end = i.min(t.len());
    while !t.is_char_boundary(end) {
        end -= 1;
    }
    &t[..end]
}
pub(crate) fn byte_to_char_idx(t: &str, i: usize) -> usize {
    if t.is_ascii() {
        return i.min(t.encode_utf16().count());
    }
    count_chars(prefix(t, i))
}
fn byte_to_line_idx(t: &str, i: usize) -> usize {
    count_line_breaks(prefix(t, i))
}
fn line_to_byte_idx(t: &str, i: usize) -> usize {
    t.split_inclusive('\n').take(i).map(|line| line.len()).sum()
}
mod lines {
    pub(super) use super::{byte_to_line_idx as from_byte_idx, line_to_byte_idx as to_byte_idx};
}
mod str_indices {
    pub mod chars {
        pub(crate) use super::super::{
            byte_to_char_idx as from_byte_idx, char_to_byte_idx as to_byte_idx,
        };
    }
    pub mod utf16 {
        pub(crate) use super::super::count_utf16_surrogates as count_surrogates;
        pub fn to_byte_idx(t: &str, i: usize) -> usize {
            if t.is_ascii() {
                return i.min(t.len());
            }
            let mut n = 0;
            for (b, x) in t.char_indices() {
                n += x.len_utf16();
                if n > i {
                    return b;
                }
            }
            t.len()
        }
    }
}
