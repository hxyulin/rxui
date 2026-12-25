# RXUI 0.3 controls

Part of the [0.3 design](design-0.3.md). Status: proposal. Three controls on this page were built with
only the public API of `crates/rxui-slice`, with the branches for dialogs and reactions. Their tests
showed [what is missing](#what-the-public-api-lacks).

## How a control is written

```rust,ignore
ui.add(checkbox(&self.wrap, "Wrap lines"));
ui.add(slider(&self.gain).range(-12., 12.).step(0.5)).width(160.).disabled(&self.locked);
```

- **A control is a struct with its settings.** A function such as `slider(...)` makes it, and methods
  change optional settings. It does not know the view.
- **`Control` is a trait with one method,** `show(self, ui)`. It creates the elements with `ui.control`,
  and `ui.keep` holds what the control remembers.
- **`ui.add(control)`** shows it and returns the builder of its outermost element. So width, margin, key,
  `disabled` and listeners work for every control, and no control has to repeat them.
- **RXUI and applications use the same way.** The ready-made controls use only the public API. An
  application can copy one and change it.
- **A plain function is enough** for a piece without optional settings: `fn reading(ui, name, value)`.

```rust,ignore
pub trait Control<V: 'static> {
    fn show(self, ui: &mut Ui<'_, V>);
}
```

Labels, buttons, inputs, containers, lists and popups stay methods of `Ui`, because the core knows
them.

| Not chosen | Why |
| --- | --- |
| Only functions, as the design says today | A slider has eight settings. Each call would list all of them, or a struct of options |
| Each control is a typed element: `ui.slider(...)` | An application cannot add a method to `Ui` without a trait of its own. Then there are two ways |
| A view for each control | It needs an entity, and the application has to keep it |

**The close alternative** is `ui.slider(...)` for the ready-made controls, through a trait in the prelude. It is
shorter and easier to find in an editor. But own controls would look different from the ready-made ones,
so this page recommends `ui.add` for all.

## Binding

A control takes `impl Into<Binding<T>>`. This is a `&Value<T>` or a `&Derived<T>`.

```rust,ignore
ui.add(checkbox(&self.wrap, "Wrap lines"));                        // writes the value
ui.add(checkbox(&self.shared, "Share")
    .on_change(ui.handler(|this, on, cx| this.ask_to_share(on, cx)))); // only asks
```

The rule is the one of text inputs. Without `on_change`, the control writes its value. With it, the
control only proposes, and shows its value again. A `Derived` cannot be written, so it needs `on_change`,
and debug builds warn without it.

Inside of the control there are two methods: `binding.get()` and `binding.propose(new)`. So the rule exists
once, and each own control follows it.

Drags have two moments. `on_change` runs for each step, and **`on_commit`** runs once at the end or after a
key. Escape during a drag proposes the value from its start and commits nothing. These two replace the
phases of 0.2, of which there were six for a slider and six for a split. A document adds one step to its
undo in `on_commit`.

To only react to a value, use `cx.on_change` of [reactions](design-0.3-reactions.md).

## Look

1. **The theme** gives colors, height, padding and radius. The page about the theme describes the names.
   The controls below use constants in their place.
2. **The outermost element** takes layout and style through `ui.add(...)`.
3. **A setting,** if many applications want the difference, such as `button.quiet()`.
4. **A copy** of the control for all else. It has 40 to 200 lines.

There are no selectors, no names for parts and no style structs for each control. With those, each
element inside of a control would become a promise.

A control reacts to hover, press and focus through styles, which run no code. The border for the focus appears
only if a key gave the focus.

## Disabled, accessibility and tests

**Disabled** comes from `disabled(&value)` on the control or on any element around it. A control needs no code
for it. It gets no input, looks paler, and Tab leaves it out. An open popup in it closes.

**Accessibility.** A control sets the role and the state of its outermost element, with the methods of the
[page about accessibility](design-0.3-accessibility.md):

| Control | Role and state |
| --- | --- |
| Checkbox, switch, radio | Role, `checked`, and the label inside as the name |
| Slider, number field, split | Role, number, range and step, and an action to set the number |
| Select, combobox, menu | Role, open or closed, and which row is lit while the focus stays outside |
| Table, tree | Role, number of rows, `selected`, level and order |

The field around a control gives its name. A control without a visible text needs
`accessibility_label`, and debug builds warn.

**Tests** find a control by role, text or key, as a user does. `Find::role(Role::CheckBox)` needs the role that
the control sets. `t.click`, `t.key` and `t.drag` then work for ready-made and own controls alike.

## Three controls

This is the code that was tested. A small `Add` trait stands in for the real `ui.add`, and `Binding` is defined
as above. The select and the split take a key for `ui.keep`, which gap 3 below makes unnecessary.

### Simple: a checkbox

```rust,ignore
pub struct Checkbox {
    on: Binding<bool>,
    label: String,
}
pub fn checkbox(on: impl Into<Binding<bool>>, label: &str) -> Checkbox {
    Checkbox {
        on: on.into(),
        label: label.to_owned(),
    }
}
impl Checkbox {
    pub fn on_change(mut self, f: Handler<bool>) -> Self {
        self.on.on_change(f);
        self
    }
    fn toggle(&self) {
        self.on.propose(!self.on.get());
    }
}
impl<V: 'static> Control<V> for Checkbox {
    fn show(self, ui: &mut Ui<'_, V>) {
        let label = self.label.clone();
        ui.control(self, |ui| {
            ui.row()
                .gap(8.)
                .align(Align::Center)
                .focusable(true)
                .on_click(|this, cx| {
                    this.toggle();
                    cx.stop_propagation();
                })
                .on_key(|this, e, cx| {
                    if is_press(e) {
                        this.toggle();
                        cx.prevent_default();
                    }
                })
                .show(|ui| {
                    ui.stack()
                        .width(16.)
                        .height(16.)
                        .border(1.)
                        .border_color(BORDER)
                        .radius(3.)
                        .bind_background(|this| if this.on.get() { ACCENT } else { INPUT })
                        .show(|ui| {
                            ui.label("✓")
                                .font_size(11.)
                                .align_self(Align::Center, Align::Center)
                                .bind_opacity(|this| if this.on.get() { 1. } else { 0. });
                        });
                    ui.label(&*label).color(TEXT);
                });
        });
    }
}
fn is_press(e: &KeyEvent) -> bool {
    !e.repeat && matches!(e.key, Key::Enter | Key::Char(' '))
}
```

### With a popup: a select

The focus stays at the trigger. The popup needs no key listener of its own.

<details>
<summary>The code, 210 lines</summary>

```rust,ignore
pub struct Select<T: 'static> {
    key: String,
    chosen: Binding<T>,
    options: Vec<(T, String)>,
    placeholder: String,
}
pub fn select<T: Clone + PartialEq + 'static>(
    key: &str,
    chosen: impl Into<Binding<T>>,
) -> Select<T> {
    Select {
        key: key.to_owned(),
        chosen: chosen.into(),
        options: Vec::new(),
        placeholder: String::new(),
    }
}
impl<T: Clone + PartialEq + 'static> Select<T> {
    pub fn option(mut self, value: T, label: &str) -> Self {
        self.options.push((value, label.to_owned()));
        self
    }
    pub fn placeholder(mut self, text: &str) -> Self {
        self.placeholder = text.to_owned();
        self
    }
    pub fn on_change(mut self, f: Handler<T>) -> Self {
        self.chosen.on_change(f);
        self
    }
}
#[derive(Clone, Default)]
struct SelectState {
    open: Value<bool>,
    lit: Value<usize>,
}
struct SelectScope<T: 'static> {
    set: Select<T>,
    state: SelectState,
    rows: Vec<ElementRef>,
}
impl<T: Clone + PartialEq + 'static> SelectScope<T> {
    fn chosen(&self) -> Option<usize> {
        let now = self.set.chosen.get();
        self.set.options.iter().position(|o| o.0 == now)
    }
    fn open(&self) {
        self.state.lit.set(self.chosen().unwrap_or(0));
        self.state.open.set(true);
    }
    fn choose(&self, at: usize) {
        self.state.open.set(false);
        if let Some(option) = self.set.options.get(at) {
            self.set.chosen.propose(option.0.clone());
        }
    }
    fn starting_with(&self, c: char, from: usize) -> Option<usize> {
        let n = self.set.options.len();
        (1..=n)
            .map(|i| (from + i) % n)
            .find(|i| self.set.options[*i].1.to_lowercase().starts_with(c))
    }
    /// Returns the row to show, or none if the key means nothing here.
    fn key(&mut self, e: &KeyEvent) -> Option<usize> {
        let (last, lit) = (self.set.options.len().checked_sub(1)?, self.state.lit.get());
        if !self.state.open.get() {
            match e.key {
                Key::Up | Key::Down | Key::Enter | Key::Char(' ') => self.open(),
                Key::Char(c) => {
                    let next = self.starting_with(c, self.chosen().unwrap_or(last))?;
                    self.choose(next);
                    return Some(next);
                }
                _ => return None,
            }
            return Some(self.state.lit.get());
        }
        let next = match e.key {
            Key::Down => (lit + 1).min(last),
            Key::Up => lit.saturating_sub(1),
            Key::Home => 0,
            Key::End => last,
            Key::Enter | Key::Char(' ') => {
                self.choose(lit);
                lit
            }
            Key::Char(c) => self.starting_with(c, lit)?,
            _ => return None,
        };
        self.state.lit.set(next);
        Some(next)
    }
}
impl<V: 'static, T: Clone + PartialEq + 'static> Control<V> for Select<T> {
    fn show(self, ui: &mut Ui<'_, V>) {
        let state = ui.keep(&self.key, SelectState::default);
        let rows = self.options.iter().map(|_| ElementRef::new()).collect();
        let open = state.open.clone();
        ui.control(
            SelectScope {
                set: self,
                state,
                rows,
            },
            |ui| {
                ui.row().show(|ui| {
                    ui.row()
                        .fill_width()
                        .paddings([10., 4., 8., 4.])
                        .gap(8.)
                        .align(Align::Center)
                        .background(INPUT)
                        .border(1.)
                        .border_color(BORDER)
                        .radius(4.)
                        .focusable(true)
                        .on_click(|this, cx| {
                            match this.state.open.get() {
                                true => this.state.open.set(false),
                                false => this.open(),
                            }
                            cx.stop_propagation();
                        })
                        .on_focus(|this, inside, _| {
                            if !inside {
                                this.state.open.set(false);
                            }
                        })
                        .on_key(|this, e, cx| {
                            let m = e.modifiers;
                            if m.control
                                || m.meta
                                || m.alt
                                || (e.repeat
                                    && is_press(&KeyEvent {
                                        repeat: false,
                                        ..*e
                                    }))
                            {
                                return;
                            }
                            if let Some(row) = this.key(e) {
                                if this.state.open.get() {
                                    cx.reveal(&this.rows[row]);
                                }
                                cx.prevent_default();
                            }
                        })
                        .show(|ui| {
                            ui.text(|this, out| {
                                let at = this.chosen();
                                out.push(
                                    at.map_or(&this.set.placeholder, |i| &this.set.options[i].1),
                                )
                            })
                            .bind_color(|this| if this.chosen().is_some() { TEXT } else { MUTED })
                            .fill_width();
                            ui.label("▾").color(MUTED);
                        });
                    let place = Place {
                        gap: 4.,
                        match_width: true,
                        ..Place::default()
                    };
                    ui.popup(&open, place, |this, ui| {
                        ui.scroll()
                            .max_height(240.)
                            .padding(4.)
                            .background(PANEL)
                            .border(1.)
                            .border_color(BORDER)
                            .radius(6.)
                            .show(|ui| {
                                for (i, (_, label)) in this.set.options.iter().enumerate() {
                                    ui.row()
                                        .key(i)
                                        .reference(&this.rows[i])
                                        .paddings([6., 4., 8., 4.])
                                        .gap(6.)
                                        .radius(4.)
                                        .bind_background(move |this| {
                                            if this.state.lit.get() == i {
                                                LIT
                                            } else {
                                                Paint::NONE
                                            }
                                        })
                                        .on_hover(move |this, inside, _| {
                                            if *inside {
                                                this.state.lit.set(i);
                                            }
                                        })
                                        .on_click(move |this, cx| {
                                            this.choose(i);
                                            cx.stop_propagation();
                                        })
                                        .show(|ui| {
                                            ui.label("✓").bind_opacity(move |this| {
                                                if this.chosen() == Some(i) { 1. } else { 0. }
                                            });
                                            ui.label(&**label).color(TEXT);
                                        });
                                }
                            });
                    });
                });
            },
        );
    }
}
```

</details>

### With children: a split

The panes are content of the application, made with `ui.content(...)`. A drag runs one binding, and no
content.

```rust,ignore
let files = ui.content(|this, ui| this.show_files(ui));
let editor = ui.content(|this, ui| this.show_editor(ui));
ui.add(split_row("main", &self.sidebar, files, editor).min(120., 240.));
```

<details>
<summary>The code, 138 lines</summary>

```rust,ignore
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SplitPosition {
    Fraction(f32),
    Pixels(f32),
}
const BAR: f32 = 8.;
/// Two panes side by side. The bar changes the width of the first.
pub struct SplitRow {
    key: String,
    position: Binding<SplitPosition>,
    min: [f32; 2],
    commit: Option<Handler<SplitPosition>>,
    panes: [Slot; 2],
}
pub fn split_row(
    key: &str,
    position: impl Into<Binding<SplitPosition>>,
    first: Slot,
    second: Slot,
) -> SplitRow {
    SplitRow {
        key: key.to_owned(),
        position: position.into(),
        min: [40.; 2],
        commit: None,
        panes: [first, second],
    }
}
impl SplitRow {
    pub fn min(mut self, first: f32, second: f32) -> Self {
        self.min = [first, second];
        self
    }
    pub fn on_change(mut self, f: Handler<SplitPosition>) -> Self {
        self.position.on_change(f);
        self
    }
    /// Runs once at the end of a drag, and after a key.
    pub fn on_commit(mut self, f: Handler<SplitPosition>) -> Self {
        self.commit = Some(f);
        self
    }
    fn first(&self, room: f32) -> f32 {
        let wanted = match self.position.get() {
            SplitPosition::Fraction(f) => room * f,
            SplitPosition::Pixels(p) => p,
        };
        wanted.min(room - self.min[1]).max(self.min[0]).round()
    }
    fn move_to(&self, first: f32, room: f32) {
        let first = first.min(room - self.min[1]).max(self.min[0]);
        self.position.propose(match self.position.get() {
            SplitPosition::Fraction(_) => SplitPosition::Fraction(first / room),
            SplitPosition::Pixels(_) => SplitPosition::Pixels(first),
        });
    }
    fn commit(&self) {
        if let Some(commit) = &self.commit {
            commit.call(self.position.get());
        }
    }
}
struct SplitScope {
    set: SplitRow,
    /// The position when the bar was pressed, and the width then.
    held: Value<Option<(SplitPosition, f32)>>,
}
impl<V: 'static> Control<V> for SplitRow {
    fn show(self, ui: &mut Ui<'_, V>) {
        let held = ui.keep(&self.key, Value::default);
        ui.control(SplitScope { set: self, held }, |ui| {
            ui.sized(|this, size, ui| {
                let room = (size[0] - BAR).max(0.);
                ui.row().fill_width().fill_height().clip().show(|ui| {
                    ui.stack()
                        .bind_width(move |this| this.set.first(room))
                        .fill_height()
                        .clip()
                        .show(|ui| ui.insert(&this.set.panes[0]));
                    ui.stack()
                        .width(BAR)
                        .fill_height()
                        .focusable(true)
                        .on_pointer_down(move |this, _, cx| {
                            let at = (this.set.position.get(), this.set.first(room));
                            this.held.set(Some(at));
                            cx.capture_pointer();
                        })
                        .on_pointer_move(move |this, e, _| {
                            if let (Some((_, first)), Some(drag)) = (this.held.get(), e.drag) {
                                this.set.move_to(first + drag[0], room);
                            }
                        })
                        .on_pointer_up(|this, _, _| {
                            if this.held.get().is_some() {
                                this.held.set(None);
                                this.set.commit();
                            }
                        })
                        .on_key(move |this, e, cx| {
                            let first = this.set.first(room);
                            match (e.key, this.held.get()) {
                                (Key::Escape, Some((before, _))) => {
                                    this.held.set(None);
                                    this.set.position.propose(before);
                                }
                                (Key::Left | Key::Right, None) => {
                                    let by = if e.key == Key::Left { -16. } else { 16. };
                                    this.set.move_to(first + by, room);
                                    this.set.commit();
                                }
                                _ => return,
                            }
                            cx.prevent_default();
                        })
                        .show(|ui| {
                            ui.block()
                                .width(1.)
                                .fill_height()
                                .align_self(Align::Center, Align::Start)
                                .bind_background(|this| {
                                    if this.held.get().is_some() {
                                        ACCENT
                                    } else {
                                        BORDER
                                    }
                                });
                        });
                    ui.stack()
                        .fill_width()
                        .fill_height()
                        .clip()
                        .show(|ui| ui.insert(&this.set.panes[1]));
                });
            });
        });
    }
}
```

</details>

### Cost

Heap in the core for each one, from 2,000 in one window with the texts of tests:

| | Bytes |
| --- | ---: |
| Label | 104 |
| Button with a listener | 364 |
| Checkbox | 1,633 |
| Select, closed, three options | 2,799 |
| Split with two labels | 3,208 |

This is fine for forms, and a closed popup has no elements. A checkbox in each of 10,000 rows of `ui.each`
would take 16 MB. `ui.list` creates only rows near the view, so it can have one in each row today.

## What the public API lacks

17 tests cover pointer, keys, refusing, disabled, rows, cancelling and small windows. 11 pass. The other six
show the gaps 2, 3, 5, 7, 9 and 12. "Test" means that a test showed the gap, and "Code" that the control could
not be written as intended.

**Without these, controls are wrong or cannot be written:**

| | Missing | Found by | Proposal |
| ---: | --- | --- | --- |
| 1 | `ui.add` that returns a builder. Methods of `Element` always change the last element, so nothing can change the outermost one after its content | Code | A builder that knows its element |
| 2 | A sender that `on_mount` of a control made ends when the part around the control runs again, because the control's struct is made again. Tasks and `cx.on_change` would end too | Test | They belong to the place of the control, and call its newest struct. The branch for reactions found this too |
| 3 | Keys of `ui.keep` are shared by all controls of a part. Two selects with one key panic, and nothing is shown | Test | Each control has keys of its own, found by its place. In a loop, `ui.add_keyed(key, control)` |
| 4 | `ui.handler` and `ui.content` borrow `ui` mutably, so they do not compile inside of `ui.add(...)` | Compiler | Both take `&self`. They change nothing |
| 5 | A popup stays open and usable when its control becomes disabled | Test | The core closes it |
| 6 | A row template has no `ui.add` and no `ui.control`. A checkbox in a row needs `ui.part`, which each row then stores | Test | First accept this. Later, `Control` for rows |
| 7 | Content that a control inserts runs again with the control. A split with a minimum size needs `ui.sized`, so each new window width runs both panes completely | Test | Inserted content is a part of its own. It runs again only for what it reads |
| 8 | A row that acts as a button. `focusable` with `on_click` gets no Enter and no Space, and `ui.button` has only a text | Code | `ui.pressable().show(...)`, a button with content |
| 9 | Roles and states. `TestUi` finds the trigger of a select only as a label | Test | The branch for accessibility has roles, states and numbers with an action. `TestUi` has to use its `Role` in place of its own. Still missing there: naming the lit row of a popup while the focus is elsewhere |

**Without these, controls are worse than in 0.2:**

| | Missing | Proposal |
| ---: | --- | --- |
| 10 | A clock. Typing "me" in a select should search for "me", and a held button should repeat | `cx.after`, see [tasks](design-0.3-interaction.md#tasks) |
| 11 | The shape of the cursor above the bar of a split | `cursor` |
| 12 | A label above a button takes its click, as a test showed. So a mark or an icon cannot lie on a button | `pointer_events(false)` |
| 13 | Names for colors and sizes, and icons. The controls use constants, "✓" and "▾" | Pages about theme and icons |
| 14 | `Binding`. Each control library would write its own | Public in `rxui` |
| 15 | `t.drag(from, to)` in `TestUi`. The tests had to use the window | Add it |
| 16 | The struct of a control inside of its own `ui.control` closure. The checkbox has to clone its label for it | `ui.control(value, \|this, ui\| ...)` |
| 17 | The width of a select that fits its longest option | A container that measures hidden children |

Two points are no gaps, but traps:

- **A click goes on to the elements around a control.** The first version of the checkbox also clicked the
  row around it. `cx.stop_propagation()` ends this. `ui.button` lets clicks go on too. The proposal is that a click
  ends at the control that used it, as a key does by the rule for [keys](design-0.3-dialogs.md).
- **Debug builds run content twice to check it.** Tests that count runs have to turn this off with
  `window().set_checks(false)`.

These worked without a change: `ui.control`, capture with `e.drag`, Escape during a drag, `match_width`, the
focus with a popup, and disabling from outside.

## The ready-made controls

All take a binding for their value. "Keeps" is what `ui.keep` holds.

| Control | Call | Notes |
| --- | --- | --- |
| Button | `ui.button("Save").primary().icon(Icon::SAVE)` | Part of the core. Kinds: usual, `primary`, `quiet`, `danger` |
| Checkbox, switch | `checkbox(&on, "Wrap")`, `switch(&on, "Wi-Fi")` | `checkbox(&some_checked, ..)` also takes `Checked`, for "mixed" |
| Radio, segmented | `radio(&unit).option(Unit::Deg, "Degrees")` | One Tab stop. Arrow keys choose |
| Slider | `slider(&gain).range(0., 1.).step(0.1)` | `on_commit`. Without a step it is continuous |
| Select | `select(&size).option(..)` | Searches by typing. Keeps open, lit row and typed letters |
| Combobox | `combobox(&items, \|item, out\| ..)` with `on_choose` | Items are a list. Filters with the matcher of 0.2. `.items_from(&results)` turns the filter off for own search. Keeps query and lit row |
| Number field | `number_field(&size).range(6., 72.).step(0.5)` | Writes at Enter or when the focus leaves. Keeps the draft |
| Tabs | `tabs(&page).tab(Page::Log, "Log")` | Only the strip. The content is `ui.switch(&page, ..)` beside it |
| Split | `split_row(&position, first, second).min(120., 240.)` | Position in pixels or as a fraction. `on_commit` |
| Table | See below | |
| Tree | `tree(&nodes, \|ui\| ..)` | A list over the open nodes. The application has `TreeState`, with open nodes and selection |
| Toolbar | `toolbar(\|bar\| { bar.item(..); })` | What does not fit goes into a menu. One Tab stop |
| Menu | `ui.menu(&open, &menu)`, `ui.context_menu(..)` | The model of 0.2 stays, for native menus too. A context menu is at the pointer |
| Toasts | `toasts(&self.toasts)` | A list of the application. One control in the corner of a window. Time stops under the pointer |
| Field, callout | `field("Size", ..)`, `callout(Tone::Danger, "..")` | Containers with fixed content |

Options use the type of the application, such as an enum, and not a `Key` as in 0.2. So the application needs no
conversion, and a missing case is visible in a `match`.

Good behavior of 0.2 that stays: keys of all controls, long search by typing, commit of number fields, order of
Tab, and the overflow of toolbars. Its tests describe it.

### A table

```rust,ignore
ui.add(
    table(&self.frames, 22.)
        .column("id", "ID", Width::pixels(&self.id_width), |_, row, out| write!(out, "{:x}", row.id))
        .column("data", "Data", Width::fill(200.), |_, row, out| out.push(&row.text))
        .sort(&self.sort)
        .selection(&self.selection),
);
```

- It is a `ui.list` below a row of headers. It takes a `ListValue`, a derived list or `Rows`.
- **A column width is a value.** Cells follow it, so moving an edge runs one binding for each visible cell and no
  template. The application can store the widths.
- `sort` is a `Value<Option<Sort>>`. A click on a header changes it, and the application sorts with
  `derive_list`. The table does not sort by itself.
- `column_with(.., |ui| ...)` takes elements for a cell.
- Headers follow the horizontal offset of the list with `Scroll`.
- `Selection` holds one row today. It needs a form for many rows, with the rules of 0.2 for Shift and Command.

The struct of a table has the type of the view, because its functions get the view. A small test compiled this.
Rust finds the type for a function that ignores the view, as above. A function that uses it has to name it:
`|this: &Self, row, out|`. For the same reason, `on_change` of a control takes `ui.handler(...)` and not a
closure.

## Left out

- Slots for each part of a control, and styles by name.
- Controls that keep the value of the application by themselves. `ui.keep` in the application does this.
- Date and color pickers, trees with several columns, and tables with groups of columns.
- Validation. An input has `on_change`, and `field(..).error(&value)` shows the text.

## Decisions for the owner

| | Question | Recommended |
| ---: | --- | --- |
| 1 | `ui.add(slider(..))` for all, or `ui.slider(..)` for ready-made controls? | `ui.add` for all |
| 2 | Is a control a struct with a trait, and a function only for simple pieces? | Yes |
| 3 | Does a control write its value without `on_change`? | Yes, as inputs do |
| 4 | `on_commit` in place of the phases of 0.2? | Yes |
| 5 | Is a copy the answer to "I need another look inside"? | Yes, no names for parts |
| 6 | Does a click end at the control that used it, also for `ui.button`? | Yes. It changes a rule of 0.2 |
| 7 | Which gaps come before the first ready-made control? | 1 to 5, 7 and 8. They change how each control is written |
| 8 | May the first release need `ui.part` for a control in a row? | Yes, if a checkbox in a long list is measured first |
