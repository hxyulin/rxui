// Ropey 1.6.1 with LF line endings. All selected methods come from the
// resolved Cargo package. The browser uses a Vec stack and native strings.
flux_file!("lib.rs", std::fmt::Display);
flux_file!("rope.rs", std::fmt::Display, std::default::Default);
flux_file!("slice.rs", std::fmt::Display, From<&'a str>);
flux_file!("iter.rs", Iterator);
flux_file!("rope_builder.rs");
mod str_utils;
use str_utils::*;
flux_file!("tree/mod.rs");
flux_file!("tree/text_info.rs", Add, AddAssign, Sub, SubAssign);
flux_file!("tree/node.rs");
flux_file!("tree/node_children.rs");
flux_file!("tree/node_text.rs", Deref);
mod crlf;
