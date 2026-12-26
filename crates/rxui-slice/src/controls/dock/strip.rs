//! The tabs of one group, with the look of [`tabs`](super::super::tabs()).
use super::{
    super::menu::menu,
    area::{AreaView, Dragged, Mark, beside},
    state::{Group, Name, To},
};
use crate::{
    Align, Color, Control, Cx, Derived, DragEvent, ElementRef, Icon, Key, KeyEvent, Menu, MenuItem,
    PointerButton, Role, ScrollAxes, ScrollBars, Ui, Value, derive, theme,
};
use std::rc::Rc;

/// The mark for a drop between two tabs.
const MARK: f32 = 2.;

/// Scrolls to a tab when it is the chosen one. It asks after the tab exists.
struct Reveal(ElementRef);
impl<V: 'static> Control<V> for Reveal {
    fn show(self, ui: &mut Ui<'_, V>) {
        ui.control(self, |_, ui| ui.on_mount(|this, cx| cx.reveal(&this.0)));
    }
}

impl AreaView {
    pub(super) fn strip(&self, group: &Rc<Group>, title: Derived<String>, ui: &mut Ui<'_, Self>) {
        let (over, drop, outside) = (group.clone(), group.clone(), group.clone());
        ui.stack()
            .fill_width()
            .height(theme::CONTROL_HEIGHT)
            .on_drag_over(move |this, e: &DragEvent<Dragged>, cx| {
                this.over_tab(&over, usize::MAX, e, cx);
            })
            .on_drag_leave(|this, _| this.parts.mark.set(None))
            .on_drop(move |this, e: &DragEvent<Dragged>, _| {
                this.take(e, To::Tab(drop.clone(), usize::MAX));
            })
            .on_drop_outside(move |this, e: &DragEvent<Dragged>, _| this.detach(&outside, e))
            .show(|ui| {
                line(ui);
                ui.row().fill_width().show(|ui| {
                    ui.scroll()
                        .axes(ScrollAxes::Horizontal)
                        .bars(ScrollBars::None)
                        .scroll_handle(&group.scroll)
                        .fill_width()
                        .height(theme::CONTROL_HEIGHT)
                        .show(|ui| self.tabs(group, title, ui));
                    self.more(group, ui);
                    let chosen = group.clone();
                    ui.part(move |this, ui| {
                        if let Some(name) = chosen.active.get()
                            && let Some(panel) = this.state.panel(&name).get()
                        {
                            ui.add_keyed(&name, Reveal(panel.tab.clone()));
                        }
                    });
                    let group = group.clone();
                    ui.part(move |this, ui| {
                        let name = group.active.get();
                        if let (Some(actions), Some(name)) = (&this.set.actions, name) {
                            for item in actions(&name) {
                                action(&item, ui);
                            }
                        }
                    });
                });
            });
    }
    fn tabs(&self, group: &Rc<Group>, title: Derived<String>, ui: &mut Ui<'_, Self>) {
        let (keys, focus, press) = (group.clone(), group.clone(), group.clone());
        let (of_tabs, of_menu, id) = (group.clone(), group.clone(), group.id);
        ui.row()
            .focusable(true)
            .focus_border_color(Color::NONE)
            .reference(&group.strip)
            // So the active tab in it counts for assistive technology.
            .accessibility_controls(&group.strip)
            .accessibility_role(Role::TabList)
            // Several of them are beside each other, and this tells them apart.
            .accessibility_label(title)
            // The key for a menu goes to what has the focus.
            .on_context_menu(move |this, e, _| {
                if let Some(name) = of_menu.active.get() {
                    this.open_menu(&name, e.position);
                }
            })
            .on_pointer_down(move |_, _, _| {
                press.is_pressed.set(true);
                press.shows_focus.set(false);
            })
            .on_focus(move |_, inside, _| {
                let is_pressed = focus.is_pressed.take();
                focus.shows_focus.set(inside && !is_pressed);
                focus.has_focus.set(inside);
            })
            .on_key(move |this, e, cx| {
                if this.strip_key(&keys, e, cx) {
                    keys.shows_focus.set(true);
                    cx.prevent_default();
                }
            })
            .show(|ui| {
                ui.each_by(&group.tabs, Clone::clone, |ui| {
                    ui.part(move |this, name, ui| this.tab(&of_tabs, name, ui));
                });
                mark(ui, move |mark| *mark == Mark::End(id));
            });
    }
    fn tab(&self, group: &Rc<Group>, name: &Name, ui: &mut Ui<'_, Self>) {
        let panel = ui.keep("panel", || self.state.panel(name));
        let Some(panel) = panel.get() else {
            return;
        };
        let (at_over, at_drop) = (name.clone(), name.clone());
        let index = |group: &Group, name: &Name| {
            group
                .tabs
                .with(|tabs| tabs.iter().position(|t| t == name).unwrap_or(0))
        };
        let (group_over, group_drop) = (group.clone(), group.clone());
        // Half of a tab counts for the place before it, and the other half for the one after it.
        let after = |e: &DragEvent<Dragged>, cx: &Cx<'_, Self>| {
            usize::from(cx.element_rect().is_some_and(|r| e.local[0] > r[2] / 2.))
        };
        let is_active = {
            let (group, name) = (group.clone(), name.clone());
            move || group.active.with(|now| now.as_ref() == Some(&name))
        };
        let [selected, active, color, below, border] = [(); 5].map(|()| is_active.clone());
        let focus = group.shows_focus.clone();
        let [click, large, middle, menu, drag] = [(); 5].map(|()| name.clone());
        let modified = panel.modified.clone();
        ui.stack()
            .height(theme::CONTROL_HEIGHT)
            .radius(theme::RADIUS_SMALL)
            .border(2.)
            .bind_border_color(move |_| match focus.get() && border() {
                true => theme::FOCUS,
                false => Color::NONE,
            })
            .reference(&panel.tab)
            .accessibility_role(Role::Tab)
            .bind_accessibility_selected(move |_| selected())
            .bind_accessibility_active(move |_| active())
            .bind_accessibility_description(move |_, out| {
                out.push(if modified.get() { "Modified" } else { "" })
            })
            .on_click(move |this, _| this.select(&click))
            .on_double_click(move |this, _| this.turn_maximized(&large))
            .on_pointer_up(move |this, e, _| {
                if e.button == Some(PointerButton::Middle) {
                    this.close(&middle);
                }
            })
            .on_context_menu(move |this, e, _| this.open_menu(&menu, e.position))
            .on_drag_start(move |this, _, cx| this.start_drag(&drag, cx))
            .on_drag_over(move |this, e: &DragEvent<Dragged>, cx| {
                let at = index(&group_over, &at_over) + after(e, cx);
                this.over_tab(&group_over, at, e, cx);
            })
            .on_drag_leave(|this, _| this.parts.mark.set(None))
            .on_drop(move |this, e: &DragEvent<Dragged>, cx| {
                let at = index(&group_drop, &at_drop) + after(e, cx);
                let from = group_drop
                    .has(&e.payload.name)
                    .then(|| index(&group_drop, &e.payload.name));
                // Its old place is before the new one, and goes.
                let at = at - usize::from(from.is_some_and(|from| from < at));
                this.take(e, To::Tab(group_drop.clone(), at));
            })
            .show(|ui| {
                ui.row()
                    .height(theme::CONTROL_HEIGHT)
                    .padding_x(theme::CONTROL_PADDING)
                    .gap(4.)
                    .align(Align::Center)
                    .show(|ui| {
                        ui.label(&panel.title)
                            .leading_icon(&panel.icon)
                            .bind_color(move |_| match color() {
                                true => theme::TEXT,
                                false => theme::TEXT_MUTED,
                            });
                        let modified = panel.modified.clone();
                        ui.when(
                            move |_| modified.get(),
                            |_, ui| {
                                ui.block()
                                    .width(6.)
                                    .height(6.)
                                    .radius(3.)
                                    .background(theme::TEXT_MUTED);
                            },
                        );
                        let (closable, name) = (panel.closable.clone(), name.clone());
                        ui.when(
                            move |_| closable.get(),
                            move |_, ui| {
                                let name = name.clone();
                                // The keys close it too, so it is no Tab stop.
                                ui.icon_button(Icon::X, "Close")
                                    .focusable(false)
                                    .icon_size(12.)
                                    .min_width(16.)
                                    .height(16.)
                                    .color(theme::TEXT_MUTED)
                                    .on_click(move |this, _| this.close(&name));
                            },
                        );
                    });
                ui.block()
                    .fill_width()
                    .height(2.)
                    .align_self(Align::Start, Align::End)
                    .bind_background(move |_| match below() {
                        true => theme::ACCENT,
                        false => Color::NONE,
                    });
                let name = name.clone();
                mark(ui, move |mark| matches!(mark, Mark::Tab(at) if *at == name));
            });
    }
    /// Lists all tabs of a strip that has not enough room for them. The button has its room always,
    /// so it does not decide whether it is needed.
    fn more(&self, group: &Rc<Group>, ui: &mut Ui<'_, Self>) {
        let is_needed = derive({
            let scroll = group.scroll.clone();
            move || scroll.content_size()[0] as f32 > scroll.area_size()[0] + 0.5
        });
        let group = group.clone();
        let content = move |this: &Self, ui: &mut Ui<'_, Self>| {
            let is_open: Value<bool> = ui.keep("open", Value::default);
            ui.icon_button(Icon::CHEVRON_DOWN, "All tabs")
                .bind_accessibility_expanded({
                    let is_open = is_open.clone();
                    move |_| is_open.get()
                })
                .on_click({
                    let is_open = is_open.clone();
                    move |_, _| is_open.update(|open| *open = !*open)
                });
            let all = group.tabs.get().into_iter().map(|name| {
                let title = this.state.title(&name);
                let is_active = group.active.derive({
                    let name = name.clone();
                    move |now| now.as_ref() == Some(&name)
                });
                let choose = ui.listener(move |this: &mut Self, (), _| this.select(&name));
                MenuItem::new(title).checked(is_active).on_click(choose)
            });
            let all = all.fold(Menu::new("All tabs"), Menu::item);
            ui.add(menu(&is_open, &all));
        };
        ui.stack()
            .width(theme::CONTROL_HEIGHT)
            .show(|ui| drop(ui.when(move |_| is_needed.get(), content)));
    }

    fn start_drag(&self, name: &Name, cx: &mut Cx<'_, Self>) {
        let panel = self.state.panel(name).get();
        let Some(panel) = panel.filter(|panel| panel.movable.get()) else {
            return;
        };
        let dragged = Dragged {
            state: self.state.clone(),
            name: name.clone(),
            area: self.area.id,
        };
        cx.start_drag(dragged, move |_, ui| {
            ui.label(&panel.title)
                .leading_icon(&panel.icon)
                .padding(theme::ROW_PADDING)
                .radius(theme::RADIUS)
                .background(theme::RAISED)
                .border(1.)
                .border_color(theme::RAISED_BORDER)
                .shadow(theme::POPOVER_SHADOW);
        });
    }
    /// Shows where among the tabs a drop would put the panel.
    fn over_tab(&self, group: &Group, at: usize, e: &DragEvent<Dragged>, cx: &mut Cx<'_, Self>) {
        if !self.takes(&e.payload) {
            cx.prevent_default();
            return self.parts.mark.set(None);
        }
        let next = group.tabs.with(|tabs| tabs.get(at).cloned());
        self.parts
            .mark
            .set(Some(next.map_or(Mark::End(group.id), Mark::Tab)));
    }
    fn strip_key(&self, group: &Rc<Group>, e: &KeyEvent, cx: &mut Cx<'_, Self>) -> bool {
        let m = e.modifiers;
        if m.control || m.meta || m.shift {
            return false;
        }
        let ends = |is_last: bool| {
            group.tabs.with(|tabs| match is_last {
                true => tabs.last().cloned(),
                false => tabs.first().cloned(),
            })
        };
        let next = match e.key {
            Key::Left | Key::Right if m.alt => {
                self.shift(group, 0, e.key == Key::Left, cx);
                return true;
            }
            Key::Up | Key::Down if m.alt => {
                self.shift(group, 1, e.key == Key::Up, cx);
                return true;
            }
            _ if m.alt => return false,
            Key::Left | Key::Right => beside(group, e.key == Key::Left, true),
            Key::Home => ends(false),
            Key::End => ends(true),
            Key::Delete | Key::Backspace if !e.is_repeat => {
                if let Some(name) = group.active.get() {
                    self.close(&name);
                }
                return true;
            }
            _ => return false,
        };
        if let Some(next) = next {
            self.select(&next);
        }
        true
    }
}
/// A line where the panel goes that the user holds. It is always there, so a step of the drag only
/// changes colors.
fn mark(ui: &mut Ui<'_, AreaView>, is_here: impl Fn(&Mark) -> bool + 'static) {
    ui.block()
        .width(MARK)
        .height(theme::CONTROL_HEIGHT)
        .bind_background(move |this| {
            match this.parts.mark.with(|m| m.as_ref().is_some_and(&is_here)) {
                true => theme::ACCENT,
                false => Color::NONE,
            }
        });
}
fn action(item: &MenuItem, ui: &mut Ui<'_, AreaView>) {
    let choose = item.clone();
    let button = match item.shown_icon() {
        Some(icon) => ui.icon_button(icon, item.title()),
        None => ui.button(item.title()).quiet(),
    };
    button
        .key(item.title())
        .disabled(!item.is_enabled())
        .on_click(move |_, cx| choose.choose(cx));
}
/// The line below all tabs.
fn line(ui: &mut Ui<'_, AreaView>) {
    ui.block()
        .fill_width()
        .height(1.)
        .align_self(Align::Start, Align::End)
        .background(theme::DIVIDER);
}
