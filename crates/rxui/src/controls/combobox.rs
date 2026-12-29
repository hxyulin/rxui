//! A text input that searches in a list.
use super::matcher::{FuzzyMatcher, Matcher};
use crate::{
    Align, Binding, Color, Control, Cx, DerivedList, ElementRef, Key, KeyEvent, ListValue,
    Listener, Listens, Row, RowId, RowUi, StandardText, Text, Ui, Value, derive, theme,
};
use std::{cmp::Reverse, fmt, rc::Rc};

/// Page Up and Page Down go this many rows, and the popup shows as many.
const PAGE: usize = 10;

/// The rows that a [`combobox`] searches in: a [`ListValue`] or a [`DerivedList`].
pub trait ComboboxItems<T> {
    /// See [`ListValue::derive_list`].
    fn choose_from(&self, f: impl Fn(&mut Vec<Row<T>>) + 'static) -> DerivedList<T>;
}
impl<T: 'static> ComboboxItems<T> for &ListValue<T> {
    fn choose_from(&self, f: impl Fn(&mut Vec<Row<T>>) + 'static) -> DerivedList<T> {
        self.derive_list(f)
    }
}
impl<T: 'static> ComboboxItems<T> for &DerivedList<T> {
    fn choose_from(&self, f: impl Fn(&mut Vec<Row<T>>) + 'static) -> DerivedList<T> {
        self.derive_list(f)
    }
}

type TextOf<T> = Rc<dyn Fn(&T) -> String>;
/// A text input that searches in a list, from [`combobox`].
pub struct Combobox<I, T: 'static> {
    items: I,
    label: TextOf<T>,
    detail: Option<TextOf<T>>,
    matcher: Rc<dyn Matcher>,
    value: Option<Binding<String>>,
    placeholder: String,
    empty: Text,
    choose: Option<Listener<Row<T>>>,
    query: Option<Listener<String>>,
}
/// Searches in many options. While the user types, a popup shows the items whose label matches, and
/// the best one first.
///
/// ```
/// # use rxui::{ListValue, Row, Ui, Value, View, controls::combobox};
/// # struct Form { cities: ListValue<String>, city: Value<String> }
/// # impl View for Form {
/// #     fn build(&self, ui: &mut Ui<'_, Self>) {
/// ui.add(
///     combobox(&self.cities, |city| city.clone())
///         .value(&self.city)
///         .on_choose(ui, |this, city, _| {
///             this.city.set(String::clone(&city));
///         }),
/// );
/// #     }
/// # }
/// ```
///
/// The focus stays in the input. Up and Down go through the results, Enter chooses, and Escape
/// closes the popup. The control is 220 pixels wide without a width.
///
/// Each key press compares all items, which takes about a millisecond for 10,000. For a longer list,
/// search in a thread with [`Combobox::on_query`].
pub fn combobox<I: ComboboxItems<T>, T: 'static>(
    items: I,
    label: impl Fn(&T) -> String + 'static,
) -> Combobox<I, T> {
    Combobox {
        items,
        label: Rc::new(label),
        detail: None,
        matcher: Rc::new(FuzzyMatcher),
        value: None,
        placeholder: String::new(),
        empty: StandardText::NoResults.into(),
        choose: None,
        query: None,
    }
}
impl<I, T: 'static> Combobox<I, T> {
    /// Gets the row that the user chose.
    pub fn on_choose<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, Row<T>, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.choose = Some(ui.listener(f));
        self
    }
    /// What the input shows while the user does not search, usually the label of the chosen item.
    /// Without it, the input is empty then. The control never writes it.
    pub fn value(mut self, text: impl Into<Binding<String>>) -> Self {
        self.value = Some(text.into());
        self
    }
    /// A less important text at the end of a row, such as the folder of a file. The search ignores it.
    pub fn detail(mut self, f: impl Fn(&T) -> String + 'static) -> Self {
        self.detail = Some(Rc::new(f));
        self
    }
    /// Another way to search. [`FuzzyMatcher`] is the usual one. With
    /// [`PassthroughMatcher`](super::PassthroughMatcher), the popup shows the items as they are.
    pub fn matcher(mut self, matcher: impl Matcher) -> Self {
        self.matcher = Rc::new(matcher);
        self
    }
    /// Gets what the user typed, for a search by the application. It puts the results into the items,
    /// and usually needs [`PassthroughMatcher`](super::PassthroughMatcher).
    pub fn on_query<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, String, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.query = Some(ui.listener(f));
        self
    }
    /// A text that is visible while the input is empty.
    pub fn placeholder(mut self, text: &str) -> Self {
        text.clone_into(&mut self.placeholder);
        self
    }
    /// What the popup shows without a result. The default is [`StandardText::NoResults`].
    pub fn empty_text(mut self, text: impl Into<Text>) -> Self {
        self.empty = text.into();
        self
    }
}
/// What a combobox keeps.
#[derive(Clone, Default)]
struct Search {
    open: Value<bool>,
    /// None until something was typed.
    query: Value<Option<String>>,
    lit: Value<Option<RowId>>,
    list: ElementRef,
}
struct Scope<T: 'static> {
    search: Search,
    shown: DerivedList<T>,
    label: TextOf<T>,
    detail: Option<TextOf<T>>,
    matcher: Rc<dyn Matcher>,
    choose: Option<Listener<Row<T>>>,
    query: Option<Listener<String>>,
}
impl<T: 'static> Scope<T> {
    fn typed(&self, text: String) {
        self.search.query.set(Some(text.clone()));
        self.search.lit.set(None);
        self.search.open.set(true);
        if let Some(query) = &self.query {
            query.call(text);
        }
    }
    /// The place of the lit row. This is the first one, unless the user went to another.
    fn lit(&self) -> Option<usize> {
        let lit = self.search.lit.get();
        self.shown.with(|rows| {
            let found = rows.iter().position(|row| Some(Row::id(row)) == lit);
            found.or(Some(0)).filter(|at| *at < rows.len())
        })
    }
    fn is_lit(&self, row: &Row<T>) -> bool {
        match self.search.lit.get() {
            Some(lit) if self.shown.position(lit).is_some() => lit == Row::id(row),
            _ => self
                .shown
                .with(|rows| rows.first().map(Row::id) == Some(Row::id(row))),
        }
    }
    fn choose(&self, row: Row<T>) {
        self.search.open.set(false);
        self.search.query.set(None);
        if let Some(choose) = &self.choose {
            choose.call(row);
        }
    }
    /// Returns whether the key means something here, and the row to show.
    fn key(&self, e: &KeyEvent) -> (bool, Option<RowId>) {
        let is_open = self.search.open.get();
        let m = e.modifiers;
        if m.alt || m.shift || (m.control || m.meta) && !matches!(e.key, Key::Home | Key::End) {
            return (false, None);
        }
        if !is_open {
            let opens = matches!(e.key, Key::Up | Key::Down);
            if opens {
                self.search.query.set(None);
                self.search.lit.set(None);
                self.search.open.set(true);
            }
            return (opens, None);
        }
        let count = self.shown.len();
        let Some(lit) = self.lit() else {
            // Without a result, Enter must not press the button of a dialog.
            return (matches!(e.key, Key::Enter | Key::Up | Key::Down), None);
        };
        let next = match e.key {
            Key::Down => (lit + 1) % count,
            Key::Up => (lit + count - 1) % count,
            Key::PageDown => (lit + PAGE).min(count - 1),
            Key::PageUp => lit.saturating_sub(PAGE),
            // Alone, these two move the caret.
            Key::Home if m.control || m.meta => 0,
            Key::End if m.control || m.meta => count - 1,
            Key::Enter => {
                if let Some(row) = self.shown.get_at(lit).filter(|_| !e.is_repeat) {
                    self.choose(row);
                }
                return (true, None);
            }
            _ => return (false, None),
        };
        let row = self.shown.with(|rows| Row::id(&rows[next]));
        self.search.lit.set(Some(row));
        (true, Some(row))
    }
}
impl<V: 'static, I: ComboboxItems<T>, T: 'static> Control<V> for Combobox<I, T> {
    fn show(self, ui: &mut Ui<'_, V>) {
        let search = ui.keep("search", Search::default);
        let (query, label, matcher) = (
            search.query.clone(),
            self.label.clone(),
            self.matcher.clone(),
        );
        let shown = self.items.choose_from(move |rows| {
            query.with(|query| {
                if let Some(query) = query.as_deref().filter(|q| !q.is_empty()) {
                    let scored = std::mem::take(rows).into_iter().filter_map(|row| {
                        let score = matcher.score(query, &label(&row))?.score;
                        Some((score, row))
                    });
                    let mut scored: Vec<_> = scored.collect();
                    scored.sort_by_key(|(score, _)| Reverse(*score));
                    rows.extend(scored.into_iter().map(|(_, row)| row));
                }
            });
        });
        let (value, now) = (self.value, search.clone());
        let text = derive(move || match now.query.get() {
            Some(query) if now.open.get() => query,
            _ => value.as_ref().map(Binding::get).unwrap_or_default(),
        });
        let scope = Scope {
            search,
            shown,
            label: self.label,
            detail: self.detail,
            matcher: self.matcher,
            choose: self.choose,
            query: self.query,
        };
        let (placeholder, empty) = (self.placeholder, self.empty);
        ui.control(scope, |this, ui| {
            ui.text_input(text)
                .width(220.)
                .placeholder(&placeholder)
                .accessibility_controls(&this.search.list)
                .on_propose(|this, text, _| this.typed(text))
                .on_focus(|this, inside, _| {
                    if !inside {
                        this.search.open.set(false);
                    }
                })
                .on_key(|this, e, cx| {
                    let (is_used, row) = this.key(e);
                    if let Some(row) = row {
                        cx.reveal_row(&this.search.list, row);
                    }
                    if is_used {
                        cx.prevent_default();
                    }
                });
            ui.popup(&this.search.open, move |this, ui| {
                let empty = empty.clone();
                ui.column()
                    .padding(4.)
                    .raised()
                    // The focus stays in the input.
                    .on_pointer_down(|_, _, cx| cx.prevent_default())
                    .show(|ui| {
                        ui.when(
                            |this| this.shown.is_empty(),
                            move |_, ui| {
                                ui.label(&empty)
                                    .height(theme::ROW_HEIGHT)
                                    .padding_x(theme::ROW_PADDING)
                                    .color(theme::TEXT_MUTED);
                            },
                        );
                        ui.list(&this.shown, theme::ROW_HEIGHT, |ui| row(ui, this))
                            .reference(&this.search.list)
                            .max_height(PAGE as f32 * 24.);
                    });
            })
            .distance(4.)
            .match_width();
        });
    }
}
fn row<T: 'static>(ui: &mut RowUi<'_, Scope<T>, T>, this: &Scope<T>) {
    ui.row()
        .fill_height()
        .padding_x(theme::ROW_PADDING)
        .gap(12.)
        .align(Align::Center)
        .radius(theme::RADIUS_SMALL)
        .bind_background(|this, row| match this.is_lit(row) {
            true => theme::ROW_SELECTED,
            false => Color::NONE,
        })
        .bind_accessibility_active(|this, row| this.is_lit(row))
        .on_hover(|this, row, inside, _| {
            if inside {
                this.search.lit.set(Some(Row::id(row)));
            }
        })
        .on_click(|this, row, _| this.choose(row.clone()))
        .show(|ui| {
            ui.text(|this, row, out| {
                let label = (this.label)(row);
                let query = this.search.query.get().filter(|q| !q.is_empty());
                let found = query.and_then(|query| this.matcher.score(&query, &label));
                let mut end = 0;
                for part in found.map(|m| m.ranges).unwrap_or_default() {
                    // A matcher of the application can be wrong.
                    if let (Some(before), Some(part_text)) =
                        (label.get(end..part.start), label.get(part.clone()))
                    {
                        out.push(before)?;
                        out.bold().color(theme::FOCUS).push(part_text)?;
                        end = part.end;
                    }
                }
                out.push(&label[end..])
            })
            .fill_width();
            if this.detail.is_some() {
                ui.text(|this, row, out| -> fmt::Result {
                    match &this.detail {
                        Some(detail) => out.push(&detail(row)),
                        None => Ok(()),
                    }
                })
                .color(theme::TEXT_MUTED);
            }
        });
}
