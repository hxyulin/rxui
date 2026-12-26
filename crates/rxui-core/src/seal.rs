//! Keeps traits closed that only RXUI implements.
//!
//! Applications can name them, for example in the settings of a control, but not implement them:
//!
//! ```compile_fail
//! # extern crate rxui_core as rxui;
//! #[derive(Clone)]
//! struct Mine;
//! impl rxui::Source for Mine {
//!     type Item = u32;
//!     fn read<R>(&self, f: impl FnOnce(&u32) -> R) -> R { f(&1) }
//! }
//! ```
//!
//! They can also not call what is only for RXUI. A derived list stays as it is:
//!
//! ```compile_fail
//! # extern crate rxui_core as rxui;
//! use rxui::{ListValue, StoredList};
//! let numbers = ListValue::from([1, 2, 3]);
//! let even = numbers.derive_list(|rows| rows.retain(|n| **n % 2 == 0));
//! (&even).list().push(4);
//! ```
//!
//! ```compile_fail
//! # extern crate rxui_core as rxui;
//! fn page(ui: &mut rxui::Ui<'_, Page>) {
//!     use rxui::AnyUi;
//!     ui.recorder();
//! }
//! # struct Page;
//! # impl rxui::View for Page { fn build(&self, _: &mut rxui::Ui<'_, Self>) {} }
//! ```
//!
//! A control accepts them as before:
//!
//! ```
//! # extern crate rxui_core as rxui;
//! use rxui::{AnyList, AnyUi, Source, StoredList, Value};
//! fn table<T>(rows: impl AnyList<T>) {}
//! fn tree<T>(rows: impl StoredList<T>) {}
//! fn title(ui: &mut impl AnyUi) {}
//! fn shown(value: &impl Source<Item = f32>) -> f32 { value.with(|n| *n) }
//! let value = Value::new(1.);
//! assert_eq!(shown(&value), 1.);
//! ```
use crate::{
    DerivedList, LazyList, ListValue, MultiSelection, RowUi, Selection, Ui,
    value::{Derived, Value},
};

/// Only this crate can name it, so only this crate can implement the traits that need it.
pub trait Sealed {}
impl<T: Sealed + ?Sized> Sealed for &T {}
impl<T> Sealed for Value<T> {}
impl<T> Sealed for Derived<T> {}
impl<T> Sealed for ListValue<T> {}
impl<T> Sealed for DerivedList<T> {}
impl<S> Sealed for LazyList<S> {}
impl Sealed for Selection {}
impl Sealed for MultiSelection {}
impl<V> Sealed for Ui<'_, V> {}
impl<V> Sealed for crate::Cx<'_, V> {}
impl<V> Sealed for crate::Setup<V> {}
impl<V> Sealed for crate::WeakEntity<V> {}
impl<V, T> Sealed for RowUi<'_, V, T> {}

/// Compares handles by what they name, and not by its content.
macro_rules! identity {
    ($(<$($t:ident),*> $name:ty: $id:expr;)*) => {$(
        /// Whether both handles name the same thing. The content does not matter.
        impl<$($t),*> PartialEq for $name {
            fn eq(&self, other: &Self) -> bool {
                $id(self) == $id(other)
            }
        }
        impl<$($t),*> Eq for $name {}
        /// By identity, as in `==`. The content can change while the handle is a key of a map.
        impl<$($t),*> std::hash::Hash for $name {
            fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
                std::hash::Hash::hash(&$id(self), state);
            }
        }
    )*};
}
pub(crate) use identity;

/// An argument that only this crate has. A method with it is not for applications.
#[derive(Clone, Copy, Debug)]
pub struct Core(());
pub(crate) const CORE: Core = Core(());
