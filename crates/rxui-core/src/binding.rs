//! The value of a control.
use crate::{
    edit::InputSpec,
    entity::{Cx, Listener, Listens, run_deferred},
    record::{Site, Text, report},
    value::{Derived, Value},
};
use std::{fmt, rc::Rc};

/// What a control shows and changes: a [`Value`] or a [`Derived`].
///
/// A control takes `impl Into<Binding<T>>`, so its user writes `slider(&self.gain)`. As a text
/// input does, the control writes its value unless the application wants to decide:
///
/// - Without [`Self::on_propose`], [`Self::propose`] sets the value.
/// - With it, the listener gets the proposal. Whatever it sets is what the control shows. If it sets
///   nothing, the control stays as it is.
///
/// A [`Derived`] cannot be set, so it needs the listener.
pub struct Binding<T> {
    source: Source<T>,
    propose: Option<Listener<T>>,
    /// The changes of the source at the last proposal, and how many in a row changed nothing.
    #[cfg(debug_assertions)]
    refused: Rc<std::cell::Cell<(u32, u32)>>,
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
            propose: self.propose.clone(),
            #[cfg(debug_assertions)]
            refused: self.refused.clone(),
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
    /// same name that calls this: `self.value = self.value.on_propose(ui, f)`. See [`Listens`].
    #[must_use]
    pub fn on_propose<L: Listens>(
        self,
        ui: &L,
        f: impl Fn(&mut L::View, T, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        Self {
            propose: Some(ui.listener(f)),
            ..self
        }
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
        match (&self.propose, &self.source) {
            (Some(f), _) => {
                #[cfg(debug_assertions)]
                self.check_refusal(&new);
                f.call(new);
            }
            (None, Source::Value(value)) => value.set(new),
            (None, Source::Derived(_)) => report(
                Site::here(),
                "a control cannot change a derived value. Give the control an `on_propose`",
            ),
        }
    }
    /// Warns about an `on_propose` that seems to wait for a change instead of making it.
    #[cfg(debug_assertions)]
    #[track_caller]
    fn check_refusal(&self, new: &T)
    where
        T: PartialEq,
    {
        // The user asks for nothing new, for example at the end of a slider.
        if self.with(|now| now == new) {
            return;
        }
        let changes = match &self.source {
            Source::Value(value) => value.changes(),
            Source::Derived(value) => value.changes(),
        };
        let (before, refused) = self.refused.get();
        let refused = if changes == before { refused + 1 } else { 1 };
        self.refused.set((changes, refused));
        if refused == 4 {
            report(
                Site::here(),
                "`on_propose` of this control got three values and set none, so the control does \
                 not move. It runs instead of a change: set the value there. To react after a \
                 change, use `cx.on_change`. If this is on purpose, ignore it",
            );
        }
    }
    /// Gives `f` the value that is there after the application has answered all proposals. For the
    /// `on_commit` of a control: at the end of a drag, or after a key.
    pub fn commit(&self, f: &Listener<T>)
    where
        T: Clone,
    {
        let now = self.clone();
        f.call_with(move || now.get());
    }
}
impl Binding<String> {
    /// What an input needs.
    pub(crate) fn input(self) -> (Text, InputSpec) {
        let mut spec = InputSpec::default();
        if let Source::Value(value) = &self.source {
            #[cfg(all(target_arch = "wasm32", feature = "dom"))]
            if self.propose.is_none() {
                spec.dom = Some(crate::dom::string_editor(value.clone()));
            }
            let value = value.clone();
            spec.write = Some(Rc::new(move |text| value.set(text.to_owned())));
        }
        if let Some(f) = self.propose {
            spec.propose = Some(Rc::new(move |text| {
                f.call(text);
                run_deferred();
            }));
        }
        let text = match self.source {
            Source::Value(value) => value.into(),
            Source::Derived(value) => value.into(),
        };
        (text, spec)
    }
}
impl<T> From<&Binding<T>> for Binding<T> {
    fn from(value: &Binding<T>) -> Self {
        value.clone()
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
            propose: None,
            #[cfg(debug_assertions)]
            refused: Rc::default(),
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
            propose: None,
            #[cfg(debug_assertions)]
            refused: Rc::default(),
        }
    }
}
