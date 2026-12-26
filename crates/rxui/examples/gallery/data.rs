//! The page with a toolbar, a tree, a table and a menu at the pointer.
use rxui::{controls::*, *};

#[derive(Clone)]
struct File {
    path: String,
    size: u32,
}

impl File {
    fn is_folder(&self) -> bool {
        self.size == 0
    }
    fn parent(&self) -> Option<String> {
        self.path.rsplit_once('/').map(|(parent, _)| parent.into())
    }
    fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Column {
    Name,
    Folder,
    Size,
    Remove,
}

pub(crate) struct Data {
    files: ListValue<File>,
    /// The files without the folders, in the order of the table.
    shown: DerivedList<File>,
    tree: TreeState<File, String>,
    node: Selection,
    row: MultiSelection,
    sort: Value<Option<Sort<Column>>>,
    width: Value<f32>,
    split: Value<SplitPosition>,
    menu_at: Value<Option<[f32; 2]>>,
}

impl Data {
    pub fn new() -> Self {
        let files = [
            ("docs", 0),
            ("docs/design.md", 41_200),
            ("docs/guide.md", 18_310),
            ("src", 0),
            ("src/host", 0),
            ("src/host/macos.rs", 9_214),
            ("src/host/wayland.rs", 12_080),
            ("src/controls", 0),
            ("src/controls/menu.rs", 14_921),
            ("src/controls/table.rs", 22_377),
            ("src/lib.rs", 5_004),
            ("Cargo.toml", 1_201),
            ("README.md", 2_950),
        ];
        let files = ListValue::from_iter(files.map(|(path, size)| File {
            path: path.into(),
            size,
        }));
        let sort = Value::new(Some(Sort {
            column: Column::Name,
            is_descending: false,
        }));
        let shown = files.derive_list({
            let sort = sort.clone();
            move |rows| {
                rows.retain(|file| !file.is_folder());
                let Some(sort) = sort.get() else {
                    return;
                };
                match sort.column {
                    Column::Size => rows.sort_by_key(|file| file.size),
                    Column::Folder => rows.sort_by_key(|file| file.parent()),
                    _ => rows.sort_by(|a, b| a.name().cmp(b.name())),
                }
                if sort.is_descending {
                    rows.reverse();
                }
            }
        });
        let tree = TreeState::new(&files, |file| file.path.clone(), File::parent);
        tree.replace_open(["src", "src/controls"].map(String::from));
        Self {
            files,
            shown,
            tree,
            node: Selection::new(),
            row: MultiSelection::new(),
            sort,
            width: Value::new(180.),
            split: Value::new(SplitPosition::Pixels(260.)),
            menu_at: Value::new(None),
        }
    }
    fn close_all(&self, ui: &Ui<'_, Self>) -> MenuItem {
        let close = ui.listener(|this: &mut Self, (), _| this.tree.replace_open([]));
        MenuItem::new("Close all folders").on_click(close)
    }
    fn tools(&self, ui: &Ui<'_, Self>) -> Toolbar {
        let open = ui.listener(|this: &mut Self, (), _| {
            let folders = this.files.with(|files| {
                let folders = files.iter().filter(|file| file.is_folder());
                folders.map(|file| file.path.clone()).collect::<Vec<_>>()
            });
            this.tree.replace_open(folders);
        });
        toolbar(|bar| {
            let open = MenuItem::new("Open all folders").on_click(open);
            bar.item(open.icon(Icon::FOLDER_OPEN));
            bar.item(self.close_all(ui).icon(Icon::FOLDER));
            bar.separator();
            let sizes = [("Name", Column::Name), ("Size", Column::Size)];
            let order = sizes.map(|(title, column)| {
                let sort = ui.listener(move |this: &mut Self, (), _| {
                    this.sort.set(Some(Sort {
                        column,
                        is_descending: false,
                    }));
                });
                MenuItem::new(title).on_click(sort)
            });
            bar.menu(order.into_iter().fold(Menu::new("Sort by"), Menu::item));
        })
    }
    fn nodes(&self) -> impl Control<Self> + use<> {
        tree(&self.tree, |ui| {
            ui.text(|_: &Self, file: &Row<File>, out| out.push(file.name()))
                .bind_leading_icon(|_, file| match file.is_folder() {
                    true => Icon::FOLDER,
                    false => Icon::FILE,
                })
                .fill_width();
        })
        .selection(&self.node)
        .search_by(|file| file.name().to_owned())
    }
    fn table(&self, ui: &Ui<'_, Self>) -> impl Control<Self> + use<> {
        let remove = ui.listener(|this: &mut Self, row, _| drop(this.files.take(row)));
        table(&self.shown, theme::ROW_HEIGHT)
            .column(
                Column::Name,
                "Name",
                Width::pixels(&self.width),
                |_, file, out| out.push(file.name()),
            )
            .column(
                Column::Folder,
                "Folder",
                Width::fill(120.),
                |_, file, out| {
                    let folder = file.parent();
                    out.color(theme::TEXT_MUTED)
                        .push(folder.as_deref().unwrap_or("/"))
                },
            )
            .column(Column::Size, "Size", Width::fixed(90.), |_, file, out| {
                write!(out, "{}", file.size)
            })
            .align(Align::End)
            .column_with(Column::Remove, "", Width::fixed(40.), move |ui| {
                ui.icon_button(Icon::TRASH, "Remove")
                    .height(theme::ROW_HEIGHT)
                    .on_click(move |_, file, _| remove.call(Row::id(file)));
            })
            .align(Align::Center)
            .unsorted()
            .sort(&self.sort)
            .selection(&self.row)
            .search_by(|file| file.name().to_owned())
    }
}

impl View for Data {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_width().fill_height().show(|ui| {
            ui.add(self.tools(ui)).fill_width();
            let nodes = ui.content(|this, ui| {
                ui.add(this.nodes())
                    .fill_width()
                    .fill_height()
                    .accessibility_label("Files")
                    .on_context_menu(|this, e, _| this.menu_at.set(Some(e.position)));
                let menu = Menu::new("Files").item(this.close_all(ui));
                ui.add(context_menu(&this.menu_at, &menu));
            });
            let rows = ui.content(|this, ui| {
                ui.add(this.table(ui))
                    .fill_width()
                    .fill_height()
                    .accessibility_label("Sizes");
            });
            ui.add(
                split_row(&self.split, nodes, rows)
                    .min(160., 300.)
                    .label("Width of the files"),
            )
            .fill_width()
            .fill_height();
        });
    }
}
