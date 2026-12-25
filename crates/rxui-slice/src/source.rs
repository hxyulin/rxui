//! What content can depend on, and content that belongs to one item.
use crate::{
    record::Content,
    value::{Derived, Map, Value, derive},
    view::{Element, Ui, kinds},
};
use std::{
    fmt,
    hash::{DefaultHasher, Hash, Hasher},
    mem::discriminant,
    rc::Rc,
};

/// Calls the function that it gets with a value.
type With<T> = dyn Fn(&mut dyn FnMut(&T));
/// Reads something in place, and follows it.
pub struct Reader<T>(Rc<With<T>>);
impl<T> Clone for Reader<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<T> fmt::Debug for Reader<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Reader")
    }
}
impl<T> Reader<T> {
    pub(crate) fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let (mut f, mut result) = (Some(f), None);
        (self.0)(&mut |value| {
            if let Some(f) = f.take() {
                result = Some(f(value));
            }
        });
        result.expect("a source gives its value")
    }
}
/// What [`Ui::switch`] and [`Ui::dialog`] accept: a [`Value`], a [`Derived`] or a [`Map`]. Values can
/// be borrowed or moved.
pub trait Source<T> {
    #[doc(hidden)]
    fn reader(self) -> Reader<T>;
}
impl<T: 'static> Source<T> for Value<T> {
    fn reader(self) -> Reader<T> {
        Reader(Rc::new(move |f| self.with(|value| f(value))))
    }
}
impl<T: 'static> Source<T> for Derived<T> {
    fn reader(self) -> Reader<T> {
        Reader(Rc::new(move |f| self.with(|value| f(value))))
    }
}
impl<T: 'static> Source<T> for Map<T> {
    fn reader(self) -> Reader<T> {
        Reader(Rc::new(move |f| f(&(self.0)())))
    }
}
impl<T: 'static> Source<T> for &Value<T> {
    fn reader(self) -> Reader<T> {
        self.clone().reader()
    }
}
impl<T: 'static> Source<T> for &Derived<T> {
    fn reader(self) -> Reader<T> {
        self.clone().reader()
    }
}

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
    /// The holder runs only if this changes.
    pub(crate) fn new(
        is_open: impl Fn() -> bool + 'static,
        close: Option<Rc<dyn Fn()>>,
    ) -> Openness {
        let is_open = derive(is_open);
        Self {
            is_open: Rc::new(move || is_open.get()),
            close,
        }
    }
}
/// What [`Ui::popup`] accepts: a `Value<bool>`, which closing sets to false, or a [`Derived`] or
/// [`Map`], which only [`Element::on_close_request`] can close.
pub trait OpenState {
    #[doc(hidden)]
    fn openness(self) -> Openness;
}
impl OpenState for &Value<bool> {
    fn openness(self) -> Openness {
        let (now, open) = (self.clone(), self.clone());
        Openness {
            is_open: Rc::new(move || now.get()),
            close: Some(Rc::new(move || open.set(false))),
        }
    }
}
impl OpenState for Value<bool> {
    fn openness(self) -> Openness {
        (&self).openness()
    }
}
impl OpenState for &Derived<bool> {
    fn openness(self) -> Openness {
        self.clone().openness()
    }
}
impl OpenState for Derived<bool> {
    fn openness(self) -> Openness {
        Openness {
            is_open: Rc::new(move || self.get()),
            close: None,
        }
    }
}
impl OpenState for Map<bool> {
    fn openness(self) -> Openness {
        Openness::new(move || (self.0)(), None)
    }
}
/// What [`Ui::dialog`] accepts: a `Value<Option<T>>`, which closing sets to `None`, or a
/// [`Derived`] or [`Map`], which only [`Element::on_close_request`] can close.
pub trait DialogState<T>: Source<Option<T>> {
    #[doc(hidden)]
    fn parts(self) -> (Reader<Option<T>>, Openness);
}
fn read_only<T: 'static>(item: Reader<Option<T>>) -> (Reader<Option<T>>, Openness) {
    let now = item.clone();
    let openness = Openness::new(move || now.with(Option::is_some), None);
    (item, openness)
}
impl<T: 'static> DialogState<T> for &Value<Option<T>> {
    fn parts(self) -> (Reader<Option<T>>, Openness) {
        let (now, item) = (self.clone(), self.clone());
        let close: Rc<dyn Fn()> = Rc::new(move || {
            if item.with(Option::is_some) {
                let old = item.update(Option::take);
                // Dropping it may run code of the application, which may read the value.
                drop(old);
            }
        });
        let openness = Openness::new(move || now.with(Option::is_some), Some(close));
        (self.reader(), openness)
    }
}
impl<T: 'static> DialogState<T> for Value<Option<T>> {
    fn parts(self) -> (Reader<Option<T>>, Openness) {
        (&self).parts()
    }
}
impl<T: 'static> DialogState<T> for &Derived<Option<T>> {
    fn parts(self) -> (Reader<Option<T>>, Openness) {
        read_only(self.reader())
    }
}
impl<T: 'static> DialogState<T> for Derived<Option<T>> {
    fn parts(self) -> (Reader<Option<T>>, Openness) {
        read_only(self.reader())
    }
}
impl<T: 'static> DialogState<T> for Map<Option<T>> {
    fn parts(self) -> (Reader<Option<T>>, Openness) {
        read_only(self.reader())
    }
}

pub(crate) fn hash(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

impl<V: 'static> Ui<'_, V> {
    /// Shows content for a value, usually an `Option` or an enum.
    ///
    /// The content belongs to the whole value. Another value gets new elements, without the focus,
    /// the caret and the kept state of the old ones. For a value that changes while the user works
    /// in the content, or that has no `Hash`, use [`Self::switch_by`].
    #[track_caller]
    pub fn switch<T: Hash + 'static>(
        &mut self,
        value: impl Source<T>,
        f: impl Fn(&V, &T, &mut Ui<'_, V>) + 'static,
    ) -> Element<'_, Self, kinds::Group> {
        self.switch_by(value, |value| hash(value), f)
    }
    /// Like [`Self::switch`], with a key that names the item that the content belongs to, such as an
    /// ID. The elements stay while the variant and the key are the same.
    ///
    /// The content writes into the item for which it was made. So the key has to differ for
    /// different items, or an edit lands in the wrong one.
    #[track_caller]
    pub fn switch_by<T: 'static, K: Hash>(
        &mut self,
        value: impl Source<T>,
        key: impl Fn(&T) -> K + 'static,
        f: impl Fn(&V, &T, &mut Ui<'_, V>) + 'static,
    ) -> Element<'_, Self, kinds::Group> {
        let (entity, value) = (self.entity().clone(), value.reader());
        self.group(Content::Part(Rc::new(move |rec| {
            value.with(|item| {
                rec.start_variant(hash((discriminant(item), key(item))));
                entity.read(|view| f(view, item, &mut Ui::new(rec, &entity)));
            });
        })))
    }
}
