//! Keeps traits closed that only RXUI implements.
//!
//! Applications can name them, for example in the settings of a control, but not implement them:
//!
//! ```compile_fail
//! #[derive(Clone)]
//! struct Mine;
//! impl rxui_slice::Source for Mine {
//!     type Item = u32;
//!     fn read<R>(&self, f: impl FnOnce(&u32) -> R) -> R { f(&1) }
//! }
//! ```
//!
//! They can also not call what is only for RXUI. A derived list stays as it is:
//!
//! ```compile_fail
//! use rxui_slice::{ListSource, ListValue, derive_list};
//! let numbers = ListValue::new([1, 2, 3]);
//! let even = derive_list(&numbers, |rows| rows.retain(|n| **n % 2 == 0));
//! (&even).list().push(4);
//! ```
//!
//! ```compile_fail
//! fn page(ui: &mut rxui_slice::Ui<'_, Page>) {
//!     use rxui_slice::Surface;
//!     ui.recorder();
//! }
//! # struct Page;
//! # impl rxui_slice::View for Page { fn build(&self, _: &mut rxui_slice::Ui<'_, Self>) {} }
//! ```
//!
//! A control accepts them as before:
//!
//! ```
//! use rxui_slice::{Binding, IntoText, ListSource, Property, Source, Surface, Ui, Value};
//! fn slider(value: impl Into<Binding<f32>>, width: impl Property<f32>) {}
//! fn table<T>(rows: impl ListSource<T>) {}
//! fn title(ui: &mut impl Surface, text: impl IntoText) {}
//! fn shown(value: &impl Source<Item = f32>) -> f32 { value.read(|n| *n) }
//! let value = Value::new(1.);
//! slider(&value, &value);
//! slider(&value, 20.);
//! assert_eq!(shown(&value), 1.);
//! ```
use crate::{
    DerivedList, Gradient, Icon, ListValue, MultiSelection, RowUi, Rows, Selection, Size, Ui,
    scene::Paint,
    value::{Derived, Value},
};

/// Only this crate can name it, so only this crate can implement the traits that need it.
pub trait Sealed {}
impl<T: Sealed + ?Sized> Sealed for &T {}
impl<T> Sealed for Value<T> {}
impl<T> Sealed for Derived<T> {}
impl<T> Sealed for ListValue<T> {}
impl<T> Sealed for DerivedList<T> {}
impl<S> Sealed for Rows<S> {}
impl Sealed for Selection {}
impl Sealed for MultiSelection {}
impl<V> Sealed for Ui<'_, V> {}
impl<V, T> Sealed for RowUi<'_, V, T> {}
impl Sealed for str {}
impl Sealed for String {}
impl Sealed for std::fmt::Arguments<'_> {}
impl Sealed for f32 {}
impl Sealed for [f32; 2] {}
impl Sealed for Paint {}
impl Sealed for bool {}
impl Sealed for Size {}
impl Sealed for Gradient {}
impl Sealed for Icon {}
impl Sealed for Option<Icon> {}

/// An argument that only this crate has. A method with it is not for applications.
#[derive(Clone, Copy, Debug)]
pub struct Core(());
pub(crate) const CORE: Core = Core(());
