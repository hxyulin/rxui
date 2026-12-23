//! Standalone popovers, modal dialogs, dock context menus, typed commands and a keymap.
//! Primary+K then Primary+R restores the layout; the status bar shows the pending key.
use rxui::prelude::*;
use std::collections::HashMap;

struct NewPanel;
impl Command for NewPanel {}
struct ClosePanel(Option<(DockNodeId, Key)>);
impl Command for ClosePanel {}
struct RequestRestore;
impl Command for RequestRestore {}
struct ConfirmRestore;
impl Command for ConfirmRestore {}
struct CancelRestore;
impl Command for CancelRestore {}
struct ShowHelp;
impl Command for ShowHelp {}
struct Desktop {
    layout: DockTree,
    notes: HashMap<Key, String>,
    next: u32,
    menu: Option<DockContextEvent>,
    confirm: bool,
    status: String,
    help: Option<CommandRegistration>,
    /// First key of a sequence, until the next one.
    pending: Option<Shortcut>,
}
fn first_group(node: &DockNode) -> DockNodeId {
    match node {
        DockNode::Tabs(n) => n.id(),
        DockNode::Split(n) => first_group(n.first()),
    }
}
fn panel_name(key: &Key) -> String {
    match key {
        Key::String(name) if name.as_ref() == "editor" => "Editor".into(),
        Key::String(name) if name.as_ref() == "preview" => "Preview".into(),
        Key::String(name) => name.to_string(),
        Key::Integer(number) => format!("Document {}", number + 1),
    }
}
impl View for Desktop {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let group = first_group(self.layout.root());
        let active = self
            .layout
            .node(group)
            .and_then(DockNode::tabs)
            .and_then(DockTabs::selected)
            .map(|key| (group, key.clone()));
        let new = cx
            .command(NewPanel, |s, _, _| {
                let panel = Key::from(s.next);
                s.next += 1;
                let group = first_group(s.layout.root());
                let index = s.layout.node(group).unwrap().tabs().unwrap().panels().len();
                s.layout.insert(group, index, panel.clone()).unwrap();
                s.layout.select(group, &panel).unwrap();
                s.notes.insert(panel, "New document".into());
                s.status = "Panel created.".into();
            })
            .label("New panel");
        let close_target = self
            .menu
            .as_ref()
            .map(|e| (e.group, e.panel.clone()))
            .or(active);
        let can_close = close_target
            .as_ref()
            .is_some_and(|(group, key)| self.layout.group_for(key) == Some(*group));
        let close = cx
            .command(ClosePanel(close_target), |s, command, _| {
                if let Some((group, panel)) = &command.0 {
                    match s.layout.apply(&DockEvent::Close {
                        group: *group,
                        panel: panel.clone(),
                    }) {
                        Ok(_) => s.status = "Panel closed; its document data is retained.".into(),
                        Err(error) => s.status = error.to_string(),
                    }
                }
            })
            .label("Close panel")
            .enabled(can_close);
        let restore = cx
            .command(RequestRestore, |s, _, _| {
                s.confirm = true;
            })
            .label("Restore layout");
        let actions = || {
            Menu::new("Actions")
                .item(MenuItem::from(&new).icon(Icon::PLUS))
                .item(MenuItem::from(&close).icon(Icon::X))
                .separator()
                .item(MenuItem::from(&restore).icon(Icon::ROTATE_CCW))
        };
        let tools = row().padding(12.).child(
            toolbar()
                .accessibility_label("Panels")
                .child(new.button())
                .child(close.button())
                .child(restore.button())
                .child(separator())
                .child(menu_button(cx, button("Actions…"), actions)),
        );
        let header_menu = self.menu.as_ref().map(|request| {
            menu_popover(cx, request.position, actions())
                .on_dismiss(cx.listener(|s, _: &DismissEvent, _| s.menu = None))
        });
        // The menu is logically inside this clipped bar, yet paints against
        // the viewport. The bar itself keeps ordinary layout/scroll behavior.
        let tools = column().height(52.).fill_width().clip().child(tools);
        let content = dock(&self.layout, |key| {
            let edit_key = key.clone();
            dock_panel(
                panel_name(key),
                column()
                    .padding(16.)
                    .gap(12.)
                    .child(
                        label("Right-click a tab header for commands.")
                            .color(ThemeColor::TextMuted),
                    )
                    .child(
                        text_input(self.notes.get(key).cloned().unwrap_or_default())
                            .fill_width()
                            .accessibility_label(format!("{} note", panel_name(key)))
                            .on_change(cx.listener(move |s, e: &TextChangeEvent, _| {
                                s.notes.insert(edit_key.clone(), e.value.clone());
                            })),
                    ),
            )
            .closable(true)
        })
        .min_pane_size(140., 120.)
        .on_event(cx.listener(|s, e: &DockEvent, _| {
            if let Err(error) = s.layout.apply(e) {
                s.status = error.to_string();
            }
        }))
        .on_context_menu(cx.listener(|s, e: &DockContextEvent, _| {
            s.menu = Some(e.clone());
        }));
        let mut root=column().fill_width().fill_height().on_command(new).on_command(close).on_command(restore)
            .on_key_sequence(cx.listener(|s, e: &KeySequenceEvent, _| s.pending = e.pending.clone()))
            .child(tools).child(content).children(header_menu)
            .child(row().fill_width().padding_x(12.).padding_y(8.).gap(16.)
                .border_top(1.).border_color(ThemeColor::Divider)
                .child(label("Primary+N: new · Primary+W: close · Primary+K Primary+R: restore · Primary+Shift+I: app help")
                    .color(ThemeColor::TextMuted).flex_grow(1.))
                .children(self.pending.clone().map(kbd))
                .child(label(self.status.clone()).color(ThemeColor::TextMuted)));
        if self.confirm {
            let confirm = cx
                .command(ConfirmRestore, |s, _, _| {
                    s.layout = DockTree::from_panels(["editor", "preview"]).unwrap();
                    s.confirm = false;
                    s.status = "Layout restored; document edits retained.".into();
                })
                .label("Restore");
            let cancel = cx
                .command(CancelRestore, |s, _, _| s.confirm = false)
                .label("Cancel");
            root = root.child(
                modal(
                    column()
                        .gap(12.)
                        .child(
                            label("Restore the workspace layout?").text_role(TextRole::Subheading),
                        )
                        .child(
                            label("Document edits remain in application state.")
                                .color(ThemeColor::TextMuted),
                        )
                        .child(
                            row()
                                .gap(8.)
                                .child(cancel.button())
                                .child(confirm.button().variant(ButtonVariant::Primary)),
                        ),
                )
                .key("restore-dialog")
                .width(420.)
                .padding(16.)
                .accessibility_label("Restore workspace layout")
                .on_dismiss(cx.listener(|s, _: &DismissEvent, _| s.confirm = false)),
            );
        }
        root
    }
}
fn main() -> Result<(), ApplicationError> {
    Application::new().run(|cx| {
        cx.set_keymap(
            Keymap::new()
                .bind::<NewPanel>(Shortcut::primary("n"))
                .bind::<ClosePanel>(Shortcut::primary("w"))
                .bind::<RequestRestore>(Shortcut::primary("k").then(Shortcut::primary("r")))
                .bind::<ShowHelp>(Shortcut::primary("i").shift()),
        );
        let desktop = cx.new(|_| Desktop {
            layout: DockTree::from_panels(["editor", "preview"]).unwrap(),
            notes: HashMap::from([
                (Key::from("editor"), "Editor document".into()),
                (Key::from("preview"), "Preview document".into()),
            ]),
            next: 0,
            menu: None,
            confirm: false,
            status: "Ready.".into(),
            help: None,
            pending: None,
        });
        let weak = desktop.downgrade();
        let help = cx
            .command(ShowHelp, move |_, cx| {
                let _ = weak.update(cx, |s, _| {
                    s.status =
                        "Application fallback command dispatched from the source window.".into()
                });
            })
            .label("Help");
        let registration = cx.register_command(&help);
        desktop.update(cx, |s, _| s.help = Some(registration));
        cx.open_window(
            WindowOptions::new()
                .title("RXUI — desktop interactions")
                .size(1000., 640.),
            desktop,
        )?;
        Ok(())
    })
}
