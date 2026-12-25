//! Ready-made controls.
//!
//! They use only what the crate gives to an application, so each one can be copied and changed. See
//! `docs/design-0.3-controls.md`. The example `control_pictures` compiles the sources of this folder
//! as its own code, so it does not build if a control uses something else.
//!
//! ```
//! use rxui_slice::{Ui, Value, View, controls::*};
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
mod disclosure;
mod field;
mod matcher;
mod number;
mod number_field;
mod options;
mod progress;
mod radio;
mod segmented;
mod select;
mod slider;
mod split;
mod switch;
mod tabs;

pub use callout::{Callout, Tone, callout};
pub use checkbox::{Checkbox, checkbox};
pub use combobox::{Combobox, ComboboxItems, combobox};
pub use disclosure::{Disclosure, disclosure};
pub use field::{Field, field};
pub use matcher::{FuzzyMatcher, Match, Matcher, PassthroughMatcher, SubstringMatcher};
pub use number::Number;
pub use number_field::{NumberField, number_field};
pub use progress::{Progress, Spinner, progress, spinner};
pub use radio::{Radio, radio};
pub use segmented::{Segmented, segmented};
pub use select::{Select, select};
pub use slider::{Slider, slider};
pub use split::{Split, SplitPosition, split_column, split_row};
pub use switch::{Switch, switch};
pub use tabs::{Tabs, tabs};

#[cfg(test)]
mod callout_tests;
#[cfg(test)]
mod checkbox_tests;
#[cfg(test)]
mod combobox_tests;
#[cfg(test)]
mod field_tests;
#[cfg(test)]
mod matcher_tests;
#[cfg(test)]
mod number_field_tests;
#[cfg(test)]
mod options_tests;
#[cfg(test)]
mod places_tests;
#[cfg(test)]
mod select_tests;
#[cfg(test)]
mod slider_tests;
#[cfg(test)]
mod split_tests;
#[cfg(test)]
mod testing;
