//! Controls and views that test the model. They use only the public interface.
#![allow(dead_code, reason = "each example uses only some of them")]
use rxui_slice::{
    Align, DerivedList, ElementRef, Entity, Handler, Key, KeyEvent, ListValue, Place, Row, RowId,
    TextChange, Ui, Value, View, derive, derive_list, scene::Paint,
};

const PANEL: Paint = Paint::rgba(30, 33, 40, 255);
const LINE: Paint = Paint::rgba(70, 76, 90, 255);
const LIT: Paint = Paint::rgba(52, 78, 128, 255);

/// Shows a number with two buttons.
///
/// With a `value`, that is the number, and only `changed` can change it. Without one, the
/// stepper has a number of its own, and tells `changed` about it.
pub fn stepper<V: 'static>(
    ui: &mut Ui<'_, V>,
    key: &str,
    value: Option<&Value<i32>>,
    changed: Handler<i32>,
) {
    let own = value.is_none();
    let value = match value {
        Some(value) => value.clone(),
        None => ui.value(key, || 0),
    };
    ui.row().gap(4.).align(Align::Center).show(|ui| {
        for (text, by) in [("-", -1), ("+", 1)] {
            let (value, changed) = (value.clone(), changed.clone());
            ui.button(text).on_click(move |_, _| {
                let new = value.get() + by;
                if own {
                    value.set(new);
                }
                changed.call(new);
            });
        }
        ui.label(value.map(|v| v.to_string())).tabular();
    });
}

/// What a combobox remembers when the part around it runs again.
#[derive(Clone, Default)]
struct Typing {
    open: Value<bool>,
    /// None until something was typed.
    query: Value<Option<String>>,
    lit: Value<Option<RowId>>,
    list: ElementRef,
}
/// A combobox for one run of the part around it. Rows can only reach what is in here.
struct Combo {
    typing: Typing,
    shown: DerivedList<String>,
    choose: Handler<String>,
}
impl Combo {
    fn typed(&self, text: &str) {
        self.typing.query.set(Some(text.to_owned()));
        self.typing.lit.set(self.row(|_, _| 0).map(|row| row.1));
        self.typing.open.set(true);
    }
    /// The row that `next` chooses from the position of the lit row and the last position.
    fn row(&self, next: impl Fn(Option<usize>, usize) -> usize) -> Option<(usize, RowId)> {
        let lit = self.typing.lit.get();
        self.shown.with(|rows| {
            let last = rows.len().checked_sub(1)?;
            let at = rows.iter().position(|r| Some(Row::id(r)) == lit);
            let new = next(at, last);
            Some((new, Row::id(&rows[new])))
        })
    }
    fn choose_row(&self, row: &str) {
        self.typing.open.set(false);
        self.choose.call(row.to_owned());
    }
}
/// A text input that proposes the matching rows of `items`. It shows `value`, and only `choose`
/// can change that.
pub fn combobox<V: 'static>(
    ui: &mut Ui<'_, V>,
    key: &str,
    items: &ListValue<String>,
    value: &Value<String>,
    choose: Handler<String>,
) {
    let typing = ui.state(key, Typing::default).read(Clone::clone);
    let query = typing.query.clone();
    let shown = derive_list(items, move |rows| {
        if let Some(query) = query.get() {
            let query = query.to_lowercase();
            rows.retain(|row| row.to_lowercase().contains(&query));
        }
    });
    let (value, now) = (value.clone(), typing.clone());
    let text = derive(move || match now.query.get() {
        Some(query) if now.open.get() => query,
        _ => value.get(),
    });
    let open = typing.open.clone();
    let combo = Entity::new(Combo {
        typing,
        shown,
        choose,
    });
    ui.control(&combo, |ui| {
        ui.stack().width(220.).show(|ui| {
            ui.text_input(&text)
                .fill_width()
                .placeholder("Search")
                .on_change(|this, e: &TextChange, _| this.typed(&e.value))
                .on_focus(|this, inside, _| {
                    if !inside {
                        this.typing.open.set(false);
                    }
                })
                .on_key(|this, e: &KeyEvent, cx| {
                    let typing = &this.typing;
                    match e.key {
                        Key::Down | Key::Up if !typing.open.get() => {
                            typing.query.set(None);
                            typing.open.set(true);
                        }
                        Key::Down | Key::Up => {
                            let down = e.key == Key::Down;
                            let row = this.row(|at, last| match at {
                                Some(at) if down => (at + 1).min(last),
                                Some(at) => at.saturating_sub(1),
                                None => 0,
                            });
                            if let Some((at, row)) = row {
                                typing.lit.set(Some(row));
                                cx.reveal_row(&typing.list, at);
                            }
                        }
                        Key::Enter if typing.open.get() => {
                            if let Some((at, _)) = this.row(|at, _| at.unwrap_or(0)) {
                                let row = this.shown.with(|rows| rows[at].clone());
                                this.choose_row(&row);
                            }
                        }
                        _ => return,
                    }
                    cx.prevent_default();
                });
            let place = Place {
                gap: 4.,
                match_width: true,
                ..Place::default()
            };
            ui.popup(&open, place, |this, ui| {
                ui.list(&this.shown, 24., |ui| {
                    ui.row()
                        .paddings([8., 2., 8., 2.])
                        .fill_width()
                        .bind_background(|this, row| {
                            match this.typing.lit.get() == Some(Row::id(row)) {
                                true => LIT,
                                false => Paint::NONE,
                            }
                        })
                        .on_click(|this, row, _| this.choose_row(row))
                        .show(|ui| {
                            ui.text(|_, row, out| out.push(row)).fill_width();
                        });
                })
                .reference(&this.typing.list)
                .shrink_height()
                .max_height(240.)
                .background(PANEL)
                .border(1.)
                .border_color(LINE)
                .radius(4.);
            });
        });
    });
}

/// A long list with a filter. The selection stays while its row is hidden.
pub struct Filtered {
    pub rows: ListValue<String>,
    pub filter: Value<String>,
    pub shown: DerivedList<String>,
}
impl Filtered {
    pub fn new(count: usize) -> Self {
        let rows = ListValue::new((0..count).map(|i| format!("channel {i:05}")));
        let filter = Value::<String>::default();
        let needle = filter.clone();
        let shown = derive_list(&rows, move |rows| {
            needle.with(|needle| rows.retain(|row| row.contains(needle)));
        });
        Self {
            rows,
            filter,
            shown,
        }
    }
}
impl View for Filtered {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_width().padding(8.).gap(8.).show(|ui| {
            ui.text_input(&self.filter)
                .fill_width()
                .placeholder("Filter");
            let shown = self.shown.clone();
            ui.text(move |_, out| {
                out.number(shown.with(<[_]>::len) as f64, 0)?;
                out.push(" rows")
            });
            ui.list(&self.shown, 20., |ui| {
                ui.row()
                    .fill_width()
                    .bind_background(|this, row| match this.rows.is_selected(row) {
                        true => LIT,
                        false => Paint::NONE,
                    })
                    .on_click(|this, row, _| this.rows.select(Some(Row::id(row))))
                    .show(|ui| {
                        ui.text(|_, row, out| out.push(row)).fill_width();
                    });
            });
        });
    }
}
