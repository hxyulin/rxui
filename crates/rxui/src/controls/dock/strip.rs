//! The tabs of one group, with the look of [`tabs`](super::super::tabs()).
use super::{
    super::menu::menu,
    area::{AreaView, Dragged, Mark, beside},
    state::{Group, Name, Tab, To},
};
use crate::{
    Align, Color, Control, Cx, Derived, DragEvent, ElementRef, Icon, Key, KeyEvent, Menu, MenuItem,
    PointerButton, Role, ScrollAxes, ScrollBars, StandardText, Ui, Value, derive, theme,
};
use std::rc::Rc;

/// The mark for a drop between two tabs.
const MARK: f32 = 2.;

/// Scrolls to a tab when it is the chosen one. It asks after the tab exists.
struct Reveal(ElementRef);
impl<V: 'static> Control<V> for Reveal {
    fn show(self, ui: &mut Ui<'_, V>) {
        ui.control(self, |_, ui| {
            ui.stack().width(0.);
            ui.on_mount(|this, cx| cx.reveal(&this.0));
        });
    }
}

impl AreaView {
    pub(super) fn strip(&self, group: &Rc<Group>, title: Derived<String>, ui: &mut Ui<'_, Self>) {
        let (over, drop, outside) = (group.clone(), group.clone(), group.clone());
        ui.row()
            .fill_width()
            .height(self.set.tab_height)
            .background(theme::BACKGROUND)
            // The line below all tabs. The one of the chosen tab is above it.
            .border_bottom(1.)
            .border_color(theme::DIVIDER)
            .on_drag_over(move |this, e: &DragEvent<Dragged>, cx| {
                this.over_tab(&over, usize::MAX, e, cx);
            })
            .on_drag_leave(|this, _| this.parts.mark.set(None))
            .on_drop(move |this, e: &DragEvent<Dragged>, _| {
                this.take(e, To::Tab(drop.clone(), usize::MAX));
            })
            .on_drop_outside(move |this, e: &DragEvent<Dragged>, _| this.detach(&outside, e))
            .show(|ui| {
                // Share space with the toolbar once, independently of the overflow button.
                ui.row()
                    .fill_width()
                    .height(self.set.tab_height)
                    .reference(&group.tab_area)
                    .show(|ui| {
                        ui.scroll()
                            .axes(ScrollAxes::Horizontal)
                            .bars(ScrollBars::None)
                            .scroll_handle(&group.scroll)
                            .fill()
                            .show(|ui| self.tabs(group, title, ui));
                        self.more(group, ui);
                    });
                if self.set.tab_content.is_some() {
                    // A new active panel must not inherit another toolbar's focus or undo.
                    ui.switch(&group.active, |this, active, ui| {
                        if let (Some(content), Some(name)) = (&this.set.tab_content, active)
                            && let Some(tools) = content(name)
                        {
                            ui.insert(&tools);
                        }
                    });
                }
                if self.set.actions.is_some() {
                    let group = group.clone();
                    ui.part(move |this, ui| {
                        if let (Some(actions), Some(name)) = (&this.set.actions, group.active.get())
                        {
                            for item in actions(&name) {
                                action(&item, this.set.tab_height, ui);
                            }
                        }
                    });
                }
            });
    }
    fn tabs(&self, group: &Rc<Group>, title: Derived<String>, ui: &mut Ui<'_, Self>) {
        let (keys, focus, press) = (group.clone(), group.clone(), group.clone());
        let (of_tabs, of_menu, id) = (group.clone(), group.clone(), group.id);
        ui.row()
            .focusable(true)
            .focus_border_color(Color::NONE)
            // As wide as the tabs, so that the mark for a drop is after the last one.
            .align_self(Align::Start, Align::Start)
            .border_right(MARK)
            .bind_border_color(move |this| this.mark_color(|mark| *mark == Mark::End(id)))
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
                ui.each_by(
                    &group.tabs,
                    |tab| tab.name.clone(),
                    |ui| {
                        ui.part(move |this, tab, ui| this.tab(&of_tabs, tab, ui));
                    },
                );
            });
    }
    fn tab(&self, group: &Rc<Group>, tab: &Tab, ui: &mut Ui<'_, Self>) {
        let Tab { name, panel } = tab;
        let (at_over, at_drop) = (name.clone(), name.clone());
        let index = |group: &Group, name: &Name| {
            group
                .tabs
                .with(|tabs| tabs.iter().position(|t| t.name == *name).unwrap_or(0))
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
        let [click, large, middle, menu, drag, here] = [(); 6].map(|()| name.clone());
        let modified = panel.modified.clone();
        ui.stack()
            .height(self.set.tab_height)
            .radius(theme::RADIUS_SMALL)
            .hover_background(theme::ROW_HOVER)
            .pressed_background(theme::ACCENT_SUBTLE)
            .border(2.)
            .bind_border_color(move |_| match focus.get() && border() {
                true => theme::FOCUS,
                false => Color::NONE,
            })
            .reference(&panel.tab)
            .accessibility_role(Role::Tab)
            .bind_accessibility_selected(move |_| selected())
            .bind_accessibility_active(move |_| active())
            .bind_accessibility_description(move |_, out| match modified.get() {
                true => out.push(&StandardText::Modified.get()),
                false => Ok(()),
            })
            .on_click(move |this, _| this.select(&click))
            .on_double_click(move |this, _| this.turn_maximized(&large))
            .on_pointer_up(move |this, e, _| {
                if e.button == Some(PointerButton::Middle) && !e.is_cancelled {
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
                    .height(self.set.tab_height)
                    .padding_right(theme::CONTROL_PADDING)
                    .gap(4.)
                    .align(Align::Center)
                    .border_bottom(2.)
                    .bind_border_color(move |_| match below() {
                        true => theme::ACCENT,
                        false => Color::NONE,
                    })
                    .show(|ui| {
                        ui.label(&panel.title)
                            .leading_icon(&panel.icon)
                            .padding_left(theme::CONTROL_PADDING)
                            .bind_color(move |_| match color() {
                                true => theme::FOCUS,
                                false => theme::TEXT_MUTED,
                            })
                            // For a drop before this tab. It is no element, and a step of the drag
                            // only changes a color.
                            .border_left(MARK)
                            .bind_border_color(move |this| {
                                this.mark_color(|mark| matches!(mark, Mark::Tab(at) if *at == here))
                            });
                        // These change seldom, so the tab runs again for them.
                        if panel.modified.get() {
                            ui.block()
                                .width(6.)
                                .height(6.)
                                .radius(3.)
                                .background(theme::FOCUS);
                        }
                        if panel.closable.get() {
                            let name = name.clone();
                            // The keys close it too, so it is no Tab stop.
                            ui.icon_button(Icon::X, StandardText::Close)
                                .focusable(false)
                                .icon_size(12.)
                                .min_width(16.)
                                .height(16.)
                                .color(theme::TEXT_MUTED)
                                .on_click(move |this, _| this.close(&name));
                        }
                    });
            });
    }
    /// Compare with the entire slot so that showing the button cannot keep itself visible.
    fn more(&self, group: &Rc<Group>, ui: &mut Ui<'_, Self>) {
        let is_needed = derive({
            let area = group.tab_area.clone();
            let scroll = group.scroll.clone();
            move || {
                area.rect()
                    .is_some_and(|r| scroll.content_size()[0] as f32 > r[2] + 0.5)
            }
        });
        let group = group.clone();
        let content = move |this: &Self, ui: &mut Ui<'_, Self>| {
            if let Some(name) = group.active.get()
                && let Some(panel) = this.state.panel(&name)
            {
                // Recheck the selection when the viewport shrinks or earlier tabs grow.
                let key = (
                    name,
                    group.scroll.area_size()[0].to_bits(),
                    group.scroll.content_size()[0].to_bits(),
                );
                ui.add_keyed(key, Reveal(panel.tab.clone()));
            }
            let is_open: Value<bool> = ui.keep("open", Value::default);
            ui.icon_button(Icon::CHEVRON_DOWN, StandardText::AllTabs)
                .height(this.set.tab_height)
                .min_width(this.set.tab_height)
                .bind_accessibility_expanded({
                    let is_open = is_open.clone();
                    move |_| is_open.get()
                })
                .on_click({
                    let is_open = is_open.clone();
                    move |_, _| is_open.toggle()
                });
            let all = group.tabs.get().into_iter().map(|Tab { name, .. }| {
                let title = this.state.title(&name);
                let is_active = group.active.derive({
                    let name = name.clone();
                    move |now| now.as_ref() == Some(&name)
                });
                MenuItem::new(title)
                    .checked(is_active)
                    .on_click(ui, move |this, _| this.select(&name))
            });
            let all = all.fold(Menu::new(StandardText::AllTabs.get()), Menu::item);
            ui.add(menu(&is_open, &all));
        };
        ui.when(
            move |_| is_needed.get(),
            move |this, ui| {
                ui.stack()
                    .width(this.set.tab_height)
                    .show(|ui| content(this, ui));
            },
        );
    }

    fn start_drag(&self, name: &Name, cx: &mut Cx<'_, Self>) {
        let panel = self.state.panel(name);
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
    fn mark_color(&self, is_here: impl Fn(&Mark) -> bool) -> Color {
        match self
            .parts
            .mark
            .with(|mark| mark.as_ref().is_some_and(is_here))
        {
            true => theme::ACCENT,
            false => Color::NONE,
        }
    }
    /// Shows where among the tabs a drop would put the panel.
    fn over_tab(&self, group: &Group, at: usize, e: &DragEvent<Dragged>, cx: &mut Cx<'_, Self>) {
        if !self.takes(&e.payload) {
            cx.prevent_default();
            return self.parts.mark.set(None);
        }
        let next = group
            .tabs
            .with(|tabs| tabs.get(at).map(|tab| tab.name.clone()));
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
                true => tabs.last().map(|tab| tab.name.clone()),
                false => tabs.first().map(|tab| tab.name.clone()),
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
fn action(item: &MenuItem, height: crate::Size, ui: &mut Ui<'_, AreaView>) {
    let choose = item.clone();
    let button = match item.shown_icon() {
        Some(icon) => ui.icon_button(icon, item.title()).min_width(height),
        None => ui.button(item.title()).quiet(),
    };
    button
        .height(height)
        .key(item.title())
        .disabled(!item.is_enabled())
        .on_click(move |_, cx| choose.choose(cx));
}
