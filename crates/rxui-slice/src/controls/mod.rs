//! Ready-made controls.
//!
//! They use only what the crate gives to an application, so each one can be copied and changed. See
//! `docs/design-0.3-controls.md`.
mod menu;
mod rows;
mod table;
mod toast;
mod tone;
mod toolbar;
mod tree;
mod typed;

pub use menu::{MenuPopup, context_menu, menu};
pub use rows::{RowSelection, TableRows};
pub use table::{Sort, Table, Width, table};
pub use toast::{Toast, Toasts, toasts};
pub use tone::Tone;
pub use toolbar::{Toolbar, toolbar};
pub use tree::{Tree, TreeState, tree};

#[cfg(test)]
mod menu_tests;
#[cfg(test)]
mod table_tests;
#[cfg(test)]
mod toast_tests;
#[cfg(test)]
mod toolbar_tests;
#[cfg(test)]
mod tree_tests;
