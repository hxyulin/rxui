//! One page with a table, a tree, a toolbar, menus and toasts.
use rxui_slice::{
    Align, Command, Entity, Icon, Key, ListValue, Menu, MenuItem, MenuRole, Role, Row, Selection,
    Ui, Value, View, controls::*, theme,
};

pub struct File {
    pub path: String,
    pub parent: Option<String>,
    pub name: String,
    pub size: u32,
    pub is_folder: bool,
}
fn file(path: &str, size: u32) -> File {
    let (parent, name) = path
        .rsplit_once('/')
        .map_or((None, path), |(parent, name)| {
            (Some(parent.to_owned()), name)
        });
    File {
        path: path.to_owned(),
        parent,
        name: name.to_owned(),
        size,
        is_folder: !name.contains('.'),
    }
}
pub struct Commands {
    pub save: Command,
    pub find: Command,
    pub print: Command,
}
pub struct Page {
    pub files: ListValue<File>,
    pub tree: TreeState<File, String>,
    pub node: Selection,
    pub row: Selection,
    pub sort: Value<Option<Sort<&'static str>>>,
    pub widths: [Value<f32>; 2],
    pub has_grid: Value<bool>,
    pub has_wrap: Value<bool>,
    pub menu: Value<bool>,
    pub menu_at: Value<Option<[f32; 2]>>,
    pub messages: ListValue<Toast>,
    pub commands: Commands,
}
impl Page {
    pub fn new() -> Entity<Self> {
        let files = ListValue::from([
            file("docs", 0),
            file("docs/design.md", 41_200),
            file("src", 0),
            file("src/host", 0),
            file("src/host/macos.rs", 9_214),
            file("src/host/wayland.rs", 12_080),
            file("src/controls", 0),
            file("src/controls/a_rather_long_name_for_a_file.rs", 3_377),
            file("src/controls/menu.rs", 14_921),
            file("src/lib.rs", 5_004),
            file("target", 0),
            file("Cargo.toml", 1_201),
            file("README.md", 2_950),
        ]);
        let tree = TreeState::with_branches(
            &files,
            |f| f.path.clone(),
            |f| f.parent.clone(),
            |f| f.is_folder,
        );
        tree.replace_open(["src", "src/controls"].map(String::from));
        Entity::new(Self {
            files,
            tree,
            node: Selection::new(),
            row: Selection::new(),
            sort: Value::new(Some(Sort {
                column: "name",
                is_descending: false,
            })),
            widths: [Value::new(170.), Value::new(90.)],
            has_grid: Value::new(true),
            has_wrap: Value::new(false),
            menu: Value::new(false),
            menu_at: Value::new(None),
            messages: ListValue::new(),
            commands: Commands {
                save: Command::new("Save").with_shortcut(Key::Char('s').with_command()),
                find: Command::new("Find").with_shortcut(Key::Char('f').with_command()),
                print: Command::new("Print"),
            },
        })
    }
    /// The same menu for the button and for the pointer.
    fn file_menu(&self, ui: &Ui<'_, Self>) -> Menu {
        let toggle = |value: &Value<bool>| {
            let value = value.clone();
            ui.listener(move |_: &mut Self, (), _| value.update(|on| *on = !*on))
        };
        let recent = Menu::new("Open recent")
            .item(MenuItem::new("design.md"))
            .item(MenuItem::new("lib.rs"))
            .separator()
            .item(MenuItem::new("Clear the list").disabled(true));
        Menu::new("File")
            .item(MenuItem::command(&self.commands.save).icon(Icon::SAVE))
            .item(MenuItem::command(&self.commands.find).icon(Icon::SEARCH))
            .item(MenuItem::command(&self.commands.print))
            .submenu(recent)
            .heading("View")
            .item(
                MenuItem::new("Grid")
                    .checked(&self.has_grid)
                    .on_click(toggle(&self.has_grid)),
            )
            .item(
                MenuItem::new("Wrap lines")
                    .checked(&self.has_wrap)
                    .on_click(toggle(&self.has_wrap)),
            )
            .separator()
            .role(MenuRole::Copy)
            .role(MenuRole::SelectAll)
    }
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let file = self.file_menu(ui);
        ui.stack()
            .fill_width()
            .fill_height()
            .background(theme::BACKGROUND)
            .on_command(&self.commands.save, |_, _| {})
            .on_command(&self.commands.find, |_, _| {})
            .show(|ui| {
                ui.column().fill_width().fill_height().show(|ui| {
                    ui.add(toasts(&self.messages));
                    ui.row()
                        .fill_width()
                        .align(Align::Center)
                        .padding_left(4.)
                        .background(theme::SURFACE)
                        .border_bottom(1.)
                        .border_color(theme::DIVIDER)
                        .show(|ui| {
                            ui.button("File")
                                .on_click(|this, _| this.menu.update(|open| *open = !*open));
                            ui.add(menu(&self.menu, &file));
                            ui.add(self.bar(ui)).fill_width();
                        });
                    ui.row().fill_width().fill_height().show(|ui| {
                        ui.column()
                            .width(240.)
                            .fill_height()
                            .background(theme::SURFACE)
                            .border_right(1.)
                            .border_color(theme::DIVIDER)
                            .on_context_menu(|this, e, _| this.menu_at.set(Some(e.position)))
                            .show(|ui| {
                                ui.add(self.nodes())
                                    .fill_height()
                                    .accessibility_label("Files");
                            });
                        ui.add(self.table(ui))
                            .fill_width()
                            .fill_height()
                            .accessibility_label("Sizes");
                    });
                });
                ui.add(context_menu(&self.menu_at, &file));
            });
    }
}
impl Page {
    fn bar(&self, ui: &Ui<'_, Self>) -> Toolbar {
        let toggle = |value: &Value<bool>| {
            let value = value.clone();
            ui.listener(move |_: &mut Self, (), _| value.update(|on| *on = !*on))
        };
        toolbar(|bar| {
            bar.labeled_item(MenuItem::command(&self.commands.save).icon(Icon::SAVE));
            bar.item(MenuItem::command(&self.commands.find).icon(Icon::SEARCH));
            bar.item(MenuItem::command(&self.commands.print).icon(Icon::FILE));
            bar.separator();
            bar.item(
                MenuItem::new("Grid")
                    .icon(Icon::LAYOUT_GRID)
                    .checked(&self.has_grid)
                    .on_click(toggle(&self.has_grid)),
            );
            bar.item(
                MenuItem::new("Wrap lines")
                    .checked(&self.has_wrap)
                    .on_click(toggle(&self.has_wrap)),
            );
            bar.separator();
            bar.menu(
                Menu::new("Branch")
                    .item(MenuItem::new("main"))
                    .item(MenuItem::new("develop")),
            );
            bar.item(MenuItem::new("Compare with the last version"));
            bar.item(MenuItem::new("Share"));
        })
    }
    fn nodes(&self) -> Tree<Self, File, String> {
        tree(&self.tree, |ui| {
            ui.text(|_: &Self, file: &Row<File>, out| out.push(&file.name))
                .bind_leading_icon(|_, file| match file.is_folder {
                    true => Icon::FOLDER_OPEN,
                    false => Icon::FILE,
                })
                .fill_width();
        })
        .selection(&self.node)
        .search_by(|file| file.name.clone())
    }
    fn table(&self, ui: &Ui<'_, Self>) -> Table<Self, rxui_slice::DerivedList<File>, &'static str> {
        let sort = self.sort.clone();
        let files = self.files.derive_list(move |rows| {
            rows.retain(|file| !file.is_folder);
            let Some(sort) = sort.get() else {
                return;
            };
            match sort.column {
                "name" => rows.sort_by(|a, b| a.name.cmp(&b.name)),
                "size" => rows.sort_by_key(|file| file.size),
                _ => rows.sort_by(|a, b| a.path.cmp(&b.path)),
            }
            if sort.is_descending {
                rows.reverse();
            }
        });
        let remove = ui.listener(|this: &mut Self, row, _| drop(this.files.take(row)));
        let [name, size] = &self.widths;
        table(&files, theme::ROW_HEIGHT)
            .column("name", "Name", Width::pixels(name), |_, file, out| {
                out.push(&file.name)
            })
            .column("folder", "Folder", Width::fill(120.), |_, file, out| {
                let folder = file.parent.as_deref().unwrap_or("/");
                out.color(theme::TEXT_MUTED).push(folder)
            })
            .column("size", "Size", Width::pixels(size), |_, file, out| {
                write!(out, "{}", file.size)
            })
            .align(Align::End)
            .column_with("remove", "", Width::fixed(40.), move |ui| {
                ui.icon(Icon::TRASH)
                    .size(14.)
                    .color(theme::TEXT_MUTED)
                    .accessibility_role(Role::Button)
                    .accessibility_label("Remove")
                    .on_click(move |_, file, _| remove.call(Row::id(file)));
            })
            .align(Align::Center)
            .unsorted()
            .sort(&self.sort)
            .selection(&self.row)
            .search_by(|file| file.name.clone())
    }
}
