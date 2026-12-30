//! Ready-made controls.
//!
//! They use only what the crate gives to an application, so each one can be copied and changed. See
//! `docs/design-0.3-controls.md`. The example `control_pictures` compiles the sources of this folder
//! as its own code, so it does not build if a control uses something else.
//!
//! ```
//! use rxui::{Ui, Value, View, controls::*};
//! struct Settings {
//!     wrap: Value<bool>,
//!     size: Value<f32>,
//! }
//! impl View for Settings {
//!     fn build(&self, ui: &mut Ui<'_, Self>) {
//!         ui.column().gap(12.).show(|ui| {
//!             ui.add(checkbox(&self.wrap, "Wrap lines"));
//!             ui.add(slider(&self.size).range(6., 72.).step(0.5));
//!         });
//!     }
//! }
//! ```
mod callout;
mod checkbox;
mod combobox;
mod dialog_buttons;
mod disclosure;
mod dock;
mod field;
mod matcher;
mod menu;
mod menu_bar;
mod number;
mod number_field;
mod options;
mod progress;
mod radio;
mod rows;
mod segmented;
mod select;
mod slider;
mod split;
mod switch;
mod table;
mod tabs;
mod toast;
mod toolbar;
mod tree;
mod typed;

pub use callout::{Callout, Tone, callout};
pub use checkbox::{Checkbox, checkbox};
pub use combobox::{Combobox, ComboboxItems, combobox};
pub use dialog_buttons::{DialogButtonOrder, DialogButtons, dialog_buttons};
pub use disclosure::{Disclosure, disclosure};
pub use dock::{
    Dock, DockLayout, DockLayoutError, DockNode, DockPanel, DockState, DockTarget, DockWindow, dock,
};
pub use field::{Field, field};
pub use matcher::{FuzzyMatcher, Match, Matcher, PassthroughMatcher, SubstringMatcher};
pub use menu::{MenuPopup, context_menu, menu};
pub use menu_bar::{MenuBarRow, menu_bar};
pub use number::Number;
pub use number_field::{NumberField, number_field};
pub use progress::{
    IndeterminateProgress, Progress, Spinner, indeterminate_progress, progress, spinner,
};
pub use radio::{Radio, radio};
pub use rows::{RowSelection, TableRows};
pub use segmented::{Segmented, segmented};
pub use select::{Select, select};
pub use slider::{Slider, slider};
pub use split::{Split, SplitAxis, SplitEvent, SplitPosition, split_column, split_row, splitter};
pub use switch::{Switch, switch};
pub use table::{Sort, Table, Width, table};
pub use tabs::{Tabs, tabs};
pub use toast::{Toast, Toasts, toasts};
pub use toolbar::{Toolbar, toolbar};
pub use tree::{Tree, TreeState, tree};

/// Lets the types that a function here returns be in a struct with `#[derive(Debug)]`. They hold
/// functions and texts that follow a value, so only the name is there.
macro_rules! named {
    ($($name:ident $(<$($p:ident $(: $bound:path)?),+>)?;)+) => {$(
        impl $(<$($p: $($bound +)? 'static),+>)? std::fmt::Debug for $name $(<$($p),+>)? {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        }
    )+};
}
named! {
    Callout;
    Checkbox<T>;
    Combobox<I, T>;
    Disclosure;
    Dock;
    Field;
    IndeterminateProgress;
    MenuPopup;
    NumberField<T>;
    Progress;
    Radio<T>;
    Segmented<T>;
    Select<T>;
    Slider<T>;
    Spinner;
    Split;
    Switch;
    Table<V, R: TableRows, K>;
    Tabs<T>;
    Toasts;
    Toolbar;
    Tree<V, T, K>;
}
