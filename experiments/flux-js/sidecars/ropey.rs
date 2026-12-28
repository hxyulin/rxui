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
mod str_utils;
use str_utils::*;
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
