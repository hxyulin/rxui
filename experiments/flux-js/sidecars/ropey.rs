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
flux_traits!("slice.rs", RopeSlice, std::fmt::Display);
flux_methods!(
    "rope.rs",
    Rope,
    new,
    from_str,
    len_bytes,
    len_chars,
    len_lines,
    len_utf16_cu,
    is_instance,
    char_to_byte,
    char_to_line,
    char_to_utf16_cu,
    byte_to_line,
    byte_to_char,
    utf16_cu_to_char,
    line_to_byte,
    line_to_char,
    try_byte_to_line,
    try_byte_to_char,
    try_char_to_byte,
    try_char_to_line,
    try_char_to_utf16_cu,
    try_utf16_cu_to_char,
    try_line_to_char,
    try_line_to_byte,
    chunk_at_byte,
    chunk_at_char,
    chunk_at_line_break,
    get_chunk_at_byte,
    get_chunk_at_char,
    get_chunk_at_line_break,
    byte,
    get_byte,
    char,
    get_char,
    pull_up_singular_nodes,
    try_insert,
    insert,
    insert_internal,
    try_split_off,
    split_off,
    append,
    chars,
    chars_at,
    get_chars_at,
    bytes,
    bytes_at,
    get_bytes_at,
    byte_slice,
    slice,
    get_slice,
    line,
    get_byte_slice,
    get_byte_slice_impl,
    insert_char,
    try_remove,
    remove,
    chunks,
    chunks_at_char,
    get_chunks_at_char,
    chunks_at_byte,
    get_chunks_at_byte,
    chunks_at_line_break,
    get_chunks_at_line_break,
);
#[flux_omit_import(crate::slice::RSEnum)]
#[flux_omit_import(crate::str_utils::{count_chars, count_utf16_surrogates})]
flux_methods!("rope.rs", Rope, get_line);

// A char already has a native string representation. Avoid a stack
// buffer whose only purpose is to encode it back into a string.
#[flux_replace("rope.rs")]
impl Rope {
    pub fn try_insert_char(&mut self, char_idx: usize, ch: char) -> Result<()> {
        self.try_insert(char_idx, &ch.to_string())
    }
}
flux_items!("slice.rs", RopeSlice, RSEnum);
flux_methods!(
    "slice.rs",
    RopeSlice,
    new_with_range,
    new_with_byte_range,
    len_bytes,
    len_chars,
    len_lines,
    len_utf16_cu,
    as_str,
    chunks,
    slice,
    get_slice,
    chars,
    chars_at,
    get_chars_at,
    bytes,
    bytes_at,
    get_bytes_at
);
flux_items!("iter.rs", Bytes, Chars);
flux_methods!(
    "iter.rs",
    Bytes,
    new,
    new_with_range,
    new_with_range_at,
    from_str,
    from_str_at,
    prev,
    reverse,
    reversed,
    next_impl,
    prev_impl
);
flux_methods!(
    "iter.rs",
    Chars,
    new,
    new_with_range,
    new_with_range_at,
    from_str,
    from_str_at,
    prev,
    reverse,
    reversed,
    next_impl,
    prev_impl
);
flux_traits!("iter.rs", Bytes, Iterator);
flux_traits!("iter.rs", Chars, Iterator);
flux_items!("iter.rs", Chunks, ChunksEnum);
flux_methods!(
    "iter.rs",
    Chunks,
    new,
    from_str,
    new_with_range,
    new_with_range_at_byte,
    new_with_range_at_char,
    new_with_range_at_line_break,
    prev,
    reverse,
    reversed
);
#[flux_pattern((node, ref mut child_i) => (node, child_i))]
flux_methods!("iter.rs", Chunks, next_impl, prev_impl);
flux_traits!("iter.rs", Chunks, Iterator);
flux_items!("rope_builder.rs", NextText);
#[flux_field(stack, SmallVec<[Arc<Node>; 4]> => Vec<Arc<Node>>)]
flux_items!("rope_builder.rs", RopeBuilder);
flux_methods!(
    "rope_builder.rs",
    RopeBuilder,
    new,
    append,
    finish,
    append_internal,
    finish_internal,
    get_next_leaf_text,
    append_leaf_node
);

// UTF-8 length and byte access scan a JS string. Feed bounded slices to
// Ropey's incremental builder so a long suffix is never scanned per leaf.
#[flux_replace("rope_builder.rs")]
impl RopeBuilder {
    pub(crate) fn build_at_once(mut self, chunk: &str) -> Rope {
        let mut rest = chunk;
        while rest.encode_utf16().count() > MAX_BYTES {
            let mut i = MAX_BYTES;
            while !rest.is_char_boundary(i) {
                i -= 1;
            }
            let (mut block, mut tail) = rest.split_at(i);
            if block.ends_with('\r') && tail.starts_with('\n') {
                (block, tail) = rest.split_at(i - 1);
            }
            self.append_leaf_node(Arc::new(Node::Leaf(NodeText::from_str(block))));
            rest = tail;
        }
        self.append_internal(rest, true);
        self.finish_internal(true)
    }
}

flux_items!("tree/mod.rs", Count);
flux_items!("tree/text_info.rs", TextInfo);
flux_methods!("tree/text_info.rs", TextInfo, new, from_str);
flux_traits!(
    "tree/text_info.rs",
    TextInfo,
    Add,
    AddAssign,
    Sub,
    SubAssign
);
flux_items!("tree/node.rs", Node);
flux_methods!(
    "tree/node.rs",
    Node,
    new,
    byte_count,
    char_count,
    line_break_count,
    utf16_surrogate_count,
    edit_chunk_at_char,
    remove_char_range,
    append_at_depth,
    prepend_at_depth,
    split,
    get_chunk_at_byte,
    get_chunk_at_char,
    get_chunk_at_utf16_code_unit,
    get_chunk_at_line_break,
    char_to_text_info,
    byte_to_text_info,
    text_info,
    is_char_boundary,
    child_count,
    children,
    children_mut,
    leaf_text,
    leaf_text_mut,
    is_leaf,
    is_undersized,
    depth,
    fix_crlf_seam,
    get_chunk_at_byte_mut,
    fix_info_left,
    fix_info_right,
    zip_fix_left,
    zip_fix_right,
    fix_tree_seam,
);
#[derive(Debug)]
flux_items!("tree/node_children.rs", NodeChildren);
flux_items!("tree/node_children.rs", MAX_LEN);
flux_methods!(
    "tree/node_children.rs",
    NodeChildren,
    new,
    len,
    is_full,
    nodes,
    nodes_mut,
    info,
    info_mut,
    data_mut,
    update_child_info,
    push,
    push_split,
    merge_distribute,
    distribute_with,
    compact_leaves,
    pop,
    insert,
    insert_split,
    remove,
    split_off,
    get_two_mut,
    combined_info,
    search_by,
    search_byte_idx,
    search_char_idx,
    search_utf16_code_unit_idx,
    search_char_idx_only,
    search_line_break_idx,
    search_char_idx_range,
    is_info_accurate,
);
#[derive(Debug)]
flux_items!("tree/node_text.rs", NodeText);
flux_items!("tree/node_text.rs", fix_segment_seam);
flux_methods!(
    "tree/node_text.rs",
    NodeText,
    new,
    from_str,
    insert_str,
    insert_str_split,
    push_str,
    push_str_split,
    truncate,
    truncate_front,
    remove_range,
    split_off
);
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

// Replace MaybeUninit slots and manual drop with initialized vectors.
#[derive(Debug, Clone)]
struct NodeChildrenInternal {
    items: Vec<Arc<Node>>,
    meta: Vec<TextInfo>,
}
#[flux_replace("tree/node_children.rs", inner)]
impl NodeChildrenInternal {
    fn new() -> NodeChildrenInternal {
        Self {
            items: Vec::new(),
            meta: Vec::new(),
        }
    }
    fn len(&self) -> usize {
        self.items.len()
    }
    fn nodes(&self) -> &[Arc<Node>] {
        &self.items
    }
    fn nodes_mut(&mut self) -> &mut [Arc<Node>] {
        &mut self.items
    }
    fn info(&self) -> &[TextInfo] {
        &self.meta
    }
    fn info_mut(&mut self) -> &mut [TextInfo] {
        &mut self.meta
    }
    fn data_mut(&mut self) -> (&mut [TextInfo], &mut [Arc<Node>]) {
        (&mut self.meta, &mut self.items)
    }
    fn push(&mut self, item: (TextInfo, Arc<Node>)) {
        self.items.push(item.1);
        self.meta.push(item.0);
    }
    fn pop(&mut self) -> (TextInfo, Arc<Node>) {
        (self.meta.pop().unwrap(), self.items.pop().unwrap())
    }
    fn insert(&mut self, i: usize, item: (TextInfo, Arc<Node>)) {
        self.items.insert(i, item.1);
        self.meta.insert(i, item.0);
    }
    fn remove(&mut self, i: usize) -> (TextInfo, Arc<Node>) {
        (self.meta.remove(i), self.items.remove(i))
    }
}
#[derive(Debug, Clone, Default)]
struct NodeSmallString(String);
#[flux_replace("tree/node_text.rs", inner)]
impl NodeSmallString {
    fn as_str(&self) -> &str {
        &self.0
    }
    fn new() -> Self {
        Self(String::new())
    }
    fn from_str(s: &str) -> Self {
        Self(s.to_string())
    }
    fn insert_str(&mut self, i: usize, s: &str) {
        self.0.insert_str(i, s);
    }
    fn truncate(&mut self, i: usize) {
        self.0.truncate(i);
    }
    fn remove_range(&mut self, i: usize, j: usize) {
        let end = self.0[j..].to_string();
        self.0.truncate(i);
        self.0.push_str(&end);
    }
    fn split_off(&mut self, i: usize) -> Self {
        let end = self.0[i..].to_string();
        self.0.truncate(i);
        Self(end)
    }
    fn inline_if_possible(&mut self) {}
}

// Safe scalar equivalents for str_indices with LF line endings.
fn count_chars(t: &str) -> usize {
    if t.is_ascii() {
        t.encode_utf16().count()
    } else {
        t.chars().count()
    }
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
