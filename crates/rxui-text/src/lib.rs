// SPDX-License-Identifier: MIT OR Apache-2.0
// From cosmic-text 0.19.0, src/lib.rs. Copyright (c) 2022 System76. Changed; see CHANGES.md.

//! Shapes text and breaks it into lines, for RXUI. Applications do not use this crate.
//!
//! It is a copy of the parts of [cosmic-text](https://github.com/pop-os/cosmic-text) that RXUI
//! needs. `CHANGES.md` lists what is different.
//!
//! [`ShapeLine::new`] turns a paragraph into glyphs, with the fonts of a [`FontSystem`] and the
//! styles in an [`AttrsList`]. [`ShapeLine::layout_to_buffer`] breaks it into lines for a size and
//! a width. A paragraph can be laid out again without shaping it.

pub use fontdb;
pub use skrifa;
pub use unicode_bidi::Level;

pub use self::attrs::*;
mod attrs;

pub use self::font::*;
mod font;

pub use self::layout::*;
mod layout;

pub use self::line_ending::*;
mod line_ending;

pub use self::shape::*;
mod shape;

pub use self::table::is_simple;
mod table;

type HashMap<K, V> = rustc_hash::FxHashMap<K, V>;
