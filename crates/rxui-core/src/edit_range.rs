//! The selected range of an input as a value that both sides change.
use crate::{
    follow::{self, Follower, SCROLL, Track},
    value::Value,
    view::{Element, Ui, kinds},
    window::Window,
};
use std::ops::Range;

/// The value of the application, and what the input wrote there or took from it last.
pub(crate) struct SelectedRange {
    value: Value<Range<usize>>,
    shown: Option<Range<usize>>,
}

impl Window {
    /// Lets an input follow another value, or none.
    pub(crate) fn set_range(&mut self, e: u32, value: Option<Value<Range<usize>>>) {
        let Some(input) = self.tree.input_mut(e) else {
            return;
        };
        let old = input.range.as_ref().map(|r| r.value.address());
        if old == value.as_ref().map(Value::address) {
            return;
        }
        input.range = value.map(|value| Box::new(SelectedRange { value, shown: None }));
        self.follow_range(e);
    }
    /// Waits for the next change by the application.
    fn follow_range(&mut self, e: u32) {
        let birth = self.tree.heads[e as usize].birth;
        let input = self.tree.input(e).and_then(|i| i.range.as_ref());
        let Some(value) = input.map(|r| r.value.clone()) else {
            return;
        };
        let me = Follower {
            element: e,
            binding: SCROLL,
            window: self.home,
            birth,
        };
        follow::run(me, Follower::NOBODY, Track::Again, || value.with(|_| ()));
        self.tree.new_areas.push((e, birth));
    }
    /// Brings both sides together: what the application chose since the last time counts, and
    /// otherwise what the user did. The text has to be the new one already.
    pub(crate) fn sync_range(&mut self, e: u32) {
        let Some(input) = self.tree.input_mut(e) else {
            return;
        };
        let Some(range) = &mut input.range else {
            return;
        };
        let wanted = range.value.now();
        if range.shown.as_ref() == Some(&wanted) {
            return self.tell_range(e);
        }
        let is_composing = input.stop_composing();
        if is_composing {
            self.tree.touch_input(e, true);
        }
        let text = self.tree.texts[e as usize].as_str();
        let [start, end] =
            [wanted.start, wanted.end.max(wanted.start)].map(|at| text.floor_char_boundary(at));
        self.go_to(e, start, end);
    }
    /// Gives the application what is selected now.
    pub(crate) fn tell_range(&mut self, e: u32) {
        let Some(input) = self.tree.input_mut(e) else {
            return;
        };
        let now = input.selection();
        if let Some(range) = &mut input.range {
            range.shown = Some(now.clone());
            range.value.set(now);
        }
    }
}

macro_rules! range_methods {
    ($($kind:ident)*) => {$(
        impl<V: 'static> Element<'_, Ui<'_, V>, kinds::$kind> {
            /// The selected range, in both directions: the input writes there what the user selects,
            /// and shows what the application sets. Positions are bytes of the text, as for a slice of
            /// it. An empty range is the caret, and `0..0` is before the text.
            ///
            /// - What the application sets counts for the text of the same frame. A position after the
            ///   text, or inside of a character, moves to the closest one before it.
            /// - It does not need the focus, and does not take it. See [`Cx::focus`](crate::Cx::focus).
            /// - It ends the unfinished text of an input method.
            /// - In [`Self::on_propose`], it is still the range from before the edit.
            ///
            /// ```
            /// # extern crate rxui_core as rxui;
            /// use rxui::{ElementRef, Key, TestUi, Ui, Value, View};
            /// use std::ops::Range;
            ///
            /// #[derive(Default)]
            /// struct Search {
            ///     text: Value<String>,
            ///     range: Value<Range<usize>>,
            ///     field: ElementRef,
            /// }
            /// impl View for Search {
            ///     fn build(&self, ui: &mut Ui<'_, Self>) {
            ///         ui.text_input(&self.text)
            ///             .selected_range(&self.range)
            ///             .reference(&self.field);
            ///         ui.button("Again").on_click(|this, cx| {
            ///             this.range.set(0..this.text.with(String::len));
            ///             cx.focus(&this.field);
            ///         });
            ///     }
            /// }
            /// let mut t = TestUi::new(Search::default(), [300., 100.]);
            /// t.key(Key::Tab);
            /// t.write("channel");
            /// assert_eq!(t.read(|v| v.range.get()), 7..7);
            /// t.click("Again");
            /// t.write("5");
            /// assert_eq!(t.read(|v| v.text.get()), "5");
            /// ```
            pub fn selected_range(mut self, range: &Value<Range<usize>>) -> Self {
                self.spec().range = Some(range.clone());
                self
            }
        }
    )*};
}
range_methods!(Input TextArea);
