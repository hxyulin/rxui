//! What content can depend on, and content that belongs to one item.
use crate::{
    record::{NodeContent, Recorder},
    seal::{Core, Sealed},
    value::{Derived, Source, Value},
    view::{Element, Ui, kinds},
};
use std::{fmt, mem::discriminant, rc::Rc};

/// Whether something is open, and how to close it.
pub struct Openness {
    pub(crate) is_open: Rc<dyn Fn() -> bool>,
    /// None if nothing can be written.
    pub(crate) close: Option<Rc<dyn Fn()>>,
}
impl fmt::Debug for Openness {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Openness")
    }
}
impl Openness {
    fn new(is_open: Derived<bool>, close: Option<Rc<dyn Fn()>>) -> Self {
        Self {
            is_open: Rc::new(move || is_open.get()),
            close,
        }
    }
}
/// What [`Ui::popup`] accepts: a `Value<bool>`, which closing sets to false, or a
/// `Derived<bool>`, which only [`Element::on_close_request`] can close.
/// Only RXUI implements it.
pub trait OpenState: Sealed {
    #[doc(hidden)]
    fn openness(&self, _: Core) -> Openness;
}
impl OpenState for Value<bool> {
    fn openness(&self, _: Core) -> Openness {
        let (now, open) = (self.clone(), self.clone());
        Openness {
            is_open: Rc::new(move || now.get()),
            close: Some(Rc::new(move || open.set(false))),
        }
    }
}
impl OpenState for Derived<bool> {
    fn openness(&self, _: Core) -> Openness {
        Openness::new(self.clone(), None)
    }
}
/// What [`Ui::dialog`] accepts: a `Value<Option<T>>`, which closing sets to `None`, or a
/// `Derived<Option<T>>`, which only [`Element::on_close_request`] can close.
pub trait DialogState<T>: Sealed + Source<Item = Option<T>> {
    /// The holder of the dialog runs only if this changes, not for each change of the item.
    #[doc(hidden)]
    fn openness(&self, _: Core) -> Openness;
}
impl<T: 'static> DialogState<T> for Value<Option<T>> {
    fn openness(&self, _: Core) -> Openness {
        let item = self.clone();
        let close: Rc<dyn Fn()> = Rc::new(move || {
            if item.with(Option::is_some) {
                let old = item.update(Option::take);
                // Dropping it may run code of the application, which may read the value.
                drop(old);
            }
        });
        Openness::new(self.derive(Option::is_some), Some(close))
    }
}
impl<T: 'static> DialogState<T> for Derived<Option<T>> {
    fn openness(&self, _: Core) -> Openness {
        Openness::new(self.derive(Option::is_some), None)
    }
}

impl<V: 'static> Ui<'_, V> {
    /// Shows content for a value, usually an `Option` or an enum.
    ///
    /// The content belongs to the whole value. Another value gets new elements, without the focus,
    /// the caret and the kept state of the old ones. For a value that changes while the user works
    /// in the content, use [`Self::switch_by`]. RXUI keeps a copy of the value to compare it with the
    /// next one.
    #[track_caller]
    pub fn switch<T: Clone + PartialEq + 'static>(
        &mut self,
        value: &impl Source<Item = T>,
        f: impl Fn(&V, &T, &mut Ui<'_, V>) + 'static,
    ) -> Element<'_, Self, kinds::Group> {
        self.switch_on(
            value,
            |rec, item| rec.start_variant(item, |last, item| last == *item, T::clone),
            f,
        )
    }
    /// Like [`Self::switch`], with a key that names the item that the content belongs to, such as an
    /// ID. The elements stay while the variant and the key are the same.
    ///
    /// The content writes into the item for which it was made. So the key has to differ for
    /// different items, or an edit lands in the wrong one.
    #[track_caller]
    pub fn switch_by<T: 'static, K: PartialEq + 'static>(
        &mut self,
        value: &impl Source<Item = T>,
        key: impl Fn(&T) -> K + 'static,
        f: impl Fn(&V, &T, &mut Ui<'_, V>) + 'static,
    ) -> Element<'_, Self, kinds::Group> {
        let start = move |rec: &mut Recorder, item: &T| {
            let key = (discriminant(item), key(item));
            rec.start_variant(key, PartialEq::eq, |key| key);
        };
        self.switch_on(value, start, f)
    }
    /// Shows content while a value is `Some`, with what is in it:
    /// `ui.when_some(&self.error, |_, error, ui| _ = ui.label(error))`.
    ///
    /// The elements stay if one `Some` follows another, like those of a [`Self::part`]. The function
    /// runs again and only changes what differs, so the focus, the caret, offsets and the kept state
    /// stay. After `None`, all of it is new.
    ///
    /// If each item needs elements of its own, such as an editor for one contact of many, use
    /// [`Self::switch`], or [`Self::switch_by`] with the ID of the item as the key.
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// use rxui::{TestUi, Ui, Value, View};
    ///
    /// struct Page {
    ///     error: Value<Option<String>>,
    /// }
    /// impl View for Page {
    ///     fn build(&self, ui: &mut Ui<'_, Self>) {
    ///         ui.when_some(&self.error, |_, error, ui| {
    ///             ui.label(error);
    ///             ui.button("Close").on_click(|this, _| this.error.set(None));
    ///         });
    ///     }
    /// }
    /// let error = Value::new(Some("No access".to_owned()));
    /// let mut t = TestUi::new(Page { error }, [200., 100.]);
    /// t.find("No access");
    /// t.click("Close");
    /// assert!(!t.has("No access"));
    /// ```
    #[track_caller]
    pub fn when_some<T: 'static>(
        &mut self,
        value: &impl Source<Item = Option<T>>,
        f: impl Fn(&V, &T, &mut Ui<'_, V>) + 'static,
    ) -> Element<'_, Self, kinds::Group> {
        self.switch_on(
            value,
            |_, _| (),
            move |view, item, ui| {
                if let Some(item) = item {
                    f(view, item, ui);
                }
            },
        )
    }
    #[track_caller]
    fn switch_on<T: 'static>(
        &mut self,
        value: &impl Source<Item = T>,
        start: impl Fn(&mut Recorder, &T) + 'static,
        f: impl Fn(&V, &T, &mut Ui<'_, V>) + 'static,
    ) -> Element<'_, Self, kinds::Group> {
        let (entity, place, value) = (self.entity().clone(), self.place(), value.clone());
        self.group(NodeContent::Part(Rc::new(move |rec| {
            value.with(|item| {
                start(rec, item);
                entity.read(|view| f(view, item, &mut Ui::at(rec, &entity, place)));
            });
        })))
    }
}
