//! The value of a control.
use crate::{
    entity::Handler,
    record::{Site, report},
    value::{Derived, Value},
};
use std::fmt;

/// What a control shows and changes: a [`Value`] or a [`Derived`].
///
/// A control takes `impl Into<Binding<T>>`, so its user writes `slider(&self.gain)`. As in a text
/// input, the control writes its value unless the application wants to decide:
///
/// - Without [`Self::on_change`], [`Self::propose`] sets the value.
/// - With it, the listener gets the proposal. Whatever it sets is what the control shows. If it sets
///   nothing, the control stays as it is.
///
/// A [`Derived`] cannot be set, so it needs the listener.
pub struct Binding<T> {
    source: Source<T>,
    change: Option<Handler<T>>,
}
enum Source<T> {
    Value(Value<T>),
    Derived(Derived<T>),
}
impl<T> Clone for Binding<T> {
    fn clone(&self) -> Self {
        Self {
            source: match &self.source {
                Source::Value(value) => Source::Value(value.clone()),
                Source::Derived(value) => Source::Derived(value.clone()),
            },
            change: self.change.clone(),
        }
    }
}
impl<T: fmt::Debug> fmt::Debug for Binding<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Binding(")?;
        match &self.source {
            Source::Value(value) => value.fmt(f)?,
            Source::Derived(value) => value.fmt(f)?,
        }
        f.write_str(")")
    }
}
impl<T: 'static> Binding<T> {
    /// Gives each proposal to `f` instead of setting the value. A control has a method with the
    /// same name that calls this.
    pub fn on_change(&mut self, f: Handler<T>) {
        self.change = Some(f);
    }
    /// Returns a copy. A binding or a part that calls this follows the value.
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.with(T::clone)
    }
    /// Reads the value in place, like [`Self::get`].
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        match &self.source {
            Source::Value(value) => value.with(f),
            Source::Derived(value) => value.with(f),
        }
    }
    /// The user chose something: sets the value, or asks the application.
    ///
    /// The application answers directly after the running listener. So [`Self::get`] can still have
    /// the old value here.
    #[track_caller]
    pub fn propose(&self, new: T)
    where
        T: PartialEq,
    {
        match (&self.change, &self.source) {
            (Some(change), _) => change.call(new),
            (None, Source::Value(value)) => value.set(new),
            (None, Source::Derived(_)) => report(
                Site::here(),
                "a control cannot change a derived value. Give the control an `on_change`",
            ),
        }
    }
    /// Gives `f` the value that is there after the application has answered all proposals. For the
    /// `on_commit` of a control: at the end of a drag, or after a key.
    pub fn commit(&self, f: &Handler<T>)
    where
        T: Clone,
    {
        let now = self.clone();
        f.call_with(move || now.get());
    }
}
impl<T> From<&Value<T>> for Binding<T> {
    fn from(value: &Value<T>) -> Self {
        value.clone().into()
    }
}
impl<T> From<Value<T>> for Binding<T> {
    fn from(value: Value<T>) -> Self {
        Self {
            source: Source::Value(value),
            change: None,
        }
    }
}
impl<T> From<&Derived<T>> for Binding<T> {
    fn from(value: &Derived<T>) -> Self {
        value.clone().into()
    }
}
impl<T> From<Derived<T>> for Binding<T> {
    fn from(value: Derived<T>) -> Self {
        Self {
            source: Source::Derived(value),
            change: None,
        }
    }
}
