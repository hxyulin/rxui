// Ropey 1.6.1 with LF line endings. All selected methods come from the
// resolved Cargo package. The browser uses a Vec stack and native strings.
use std::ops::{Add, AddAssign, Bound, Deref, RangeBounds, Sub, SubAssign};
use std::sync::Arc;
use std::vec::Vec as SmallVec;

#[derive(Debug)]
flux_items!("lib.rs", Error);
flux_items!("lib.rs", Result, start_bound_to_num, end_bound_to_num);
flux_traits!("lib.rs", Error, std::fmt::Display);
flux_items!("rope.rs", Rope);
flux_traits!("rope.rs", Rope, std::fmt::Display, std::default::Default);
flux_traits!("slice.rs", RopeSlice, std::fmt::Display, From<&'a str>);
flux_impl!(
    "rope.rs",
    Rope,
    from_reader,
    write_to,
    assert_integrity,
    assert_invariants,
    assert_crlf_seams,
    get_line
);
#[flux_omit_import(crate::slice::RSEnum)]
#[flux_omit_import(crate::str_utils::{count_chars, count_utf16_surrogates})]
flux_methods!("rope.rs", Rope, get_line);

flux_items!("slice.rs", RopeSlice, RSEnum);
flux_impl!("slice.rs", RopeSlice);
flux_items!("iter.rs", Bytes, Chars);
flux_impl!("iter.rs", Bytes);
flux_impl!("iter.rs", Chars);
flux_traits!("iter.rs", Bytes, Iterator);
flux_traits!("iter.rs", Chars, Iterator);
flux_items!("iter.rs", Lines, LinesEnum);
flux_impl!("iter.rs", Lines, from_str_pt);
flux_traits!("iter.rs", Lines, Iterator);
flux_items!(
    "str_utils.rs",
    last_line_start_byte_idx,
    trim_line_break,
    ends_with_line_break
);
flux_items!("iter.rs", Chunks, ChunksEnum);
flux_impl!("iter.rs", Chunks, next_impl, prev_impl);
#[flux_pattern((node, ref mut child_i) => (node, child_i))]
flux_methods!("iter.rs", Chunks, next_impl, prev_impl);
flux_traits!("iter.rs", Chunks, Iterator);
flux_items!("rope_builder.rs", NextText);
#[flux_field(stack, SmallVec<[Arc<Node>; 4]> => Vec<Arc<Node>>)]
flux_items!("rope_builder.rs", RopeBuilder);
flux_impl!(
    "rope_builder.rs",
    RopeBuilder,
    _append_chunk,
    _finish_no_fix
);

flux_items!("tree/mod.rs", Count);
flux_items!("tree/text_info.rs", TextInfo);
flux_impl!("tree/text_info.rs", TextInfo);
flux_traits!(
    "tree/text_info.rs",
    TextInfo,
    Add,
    AddAssign,
    Sub,
    SubAssign
);
flux_items!("tree/node.rs", Node);
flux_impl!(
    "tree/node.rs",
    Node,
    is_crlf_split,
    assert_integrity,
    assert_balance,
    assert_node_size
);
#[derive(Debug)]
flux_items!("tree/node_children.rs", NodeChildren);
flux_items!("tree/node_children.rs", MAX_LEN);
flux_impl!("tree/node_children.rs", NodeChildren, iter);
#[derive(Debug)]
flux_items!("tree/node_text.rs", NodeText);
flux_items!("tree/node_text.rs", fix_segment_seam);
flux_impl!("tree/node_text.rs", NodeText);
flux_traits!("tree/node_text.rs", NodeText, Deref);
flux_items!(
    "crlf.rs",
    is_break,
    seam_is_break,
    prev_break,
    next_break,
    nearest_internal_break,
    find_good_split
);
mod crlf {
    pub use super::{
        find_good_split, is_break, nearest_internal_break, next_break, prev_break, seam_is_break,
    };
}

// Match the native 64-bit layout's fanout and leaf budget. No JS storage
// layout depends on Rust's allocation size or alignment.
mod tree {
    pub const MAX_BYTES: usize = 984;
    pub const MAX_CHILDREN: usize = 24;
}
use tree::{MAX_BYTES, MAX_CHILDREN};
const MIN_CHILDREN: usize = MAX_CHILDREN / 2;
const MIN_BYTES: usize = MAX_BYTES / 2 - MAX_BYTES / 32;
mod inner {
    pub(super) use super::{NodeChildrenInternal, NodeSmallString};
}

// Infer the initialized prefix shared by the child and metadata arrays.
flux_storage!("tree/node_children.rs", inner, NodeChildrenInternal);
// Infer UTF-8 storage from construction, boundary guards and byte edits.
flux_storage!("tree/node_text.rs", inner, NodeSmallString);

// Safe scalar equivalents for str_indices with LF line endings.
fn count_chars(t: &str) -> usize {
    t.chars().count()
}
fn count_line_breaks(t: &str) -> usize {
    t.split('\n').count() - 1
}
fn count_utf16_surrogates(t: &str) -> usize {
    t.encode_utf16().count() - count_chars(t)
}
fn char_to_byte_idx(t: &str, i: usize) -> usize {
    if t.is_ascii() {
        return i.min(t.encode_utf16().count());
    }
    t.char_indices().nth(i).map_or_else(|| t.len(), |p| p.0)
}
fn byte_to_char_idx(t: &str, mut i: usize) -> usize {
    if t.is_ascii() {
        return i;
    }
    while !t.is_char_boundary(i) {
        i -= 1;
    }
    count_chars(&t[..i])
}
fn byte_to_line_idx(t: &str, mut i: usize) -> usize {
    while !t.is_char_boundary(i) {
        i -= 1;
    }
    count_line_breaks(&t[..i])
}
fn line_to_byte_idx(t: &str, i: usize) -> usize {
    if i == 0 {
        return 0;
    }
    let mut n = 0;
    for line in t.split_inclusive('\n').take(i) {
        n += line.len();
    }
    n
}
fn line_to_char_idx(t: &str, i: usize) -> usize {
    byte_to_char_idx(t, line_to_byte_idx(t, i))
}
fn char_to_line_idx(t: &str, i: usize) -> usize {
    byte_to_line_idx(t, char_to_byte_idx(t, i))
}
fn byte_to_utf16_surrogate_idx(t: &str, mut i: usize) -> usize {
    if t.is_ascii() {
        return 0;
    }
    while !t.is_char_boundary(i) {
        i -= 1;
    }
    count_utf16_surrogates(&t[..i])
}
fn utf16_code_unit_to_char_idx(t: &str, i: usize) -> usize {
    if t.is_ascii() {
        return i;
    }
    let mut n = 0;
    let mut c = 0;
    for x in t.chars() {
        n += x.len_utf16();
        if n > i {
            break;
        }
        c += 1;
    }
    c
}
