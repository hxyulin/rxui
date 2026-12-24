//! A table against a plain virtual list of the same rows and columns. CPU description
//! and layout only: mock text, no GPU or native frame timing.
use rxui::{ElementId, TextMeasure, TextOverflow, TextRequest, UiError, prelude::*};
use std::{hint::black_box, time::Instant};

const COLUMNS: usize = 12;
const WIDTH: f32 = 90.;
const HEIGHT: f32 = 24.;
const SIZE: [f32; 2] = [1200., 600.];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Rows of labels in a virtual list.
    List,
    /// The same with the roles and indices of a table.
    DescribedList,
    /// A table with a header.
    Table,
    /// A table that can be selected, sorted and resized.
    Interactive,
}
struct Rows {
    kind: Kind,
    count: usize,
    /// The cell that changes.
    live: u64,
    width: f32,
    scroll: ScrollHandle,
    selection: ListSelection,
}
impl Rows {
    fn cells(&self, row: usize) -> [rxui::Element; COLUMNS] {
        std::array::from_fn(|column| {
            if (row % 10, column) == (5, 3) {
                label(self.live.to_string())
            } else {
                label(format!("{row}.{column}"))
            }
        })
    }
}
impl View for Rows {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        if matches!(self.kind, Kind::List | Kind::DescribedList) {
            return virtual_list(self.count, HEIGHT, &self.scroll, cx, |index| {
                let row = row().key(index).text_overflow(TextOverflow::Ellipsis);
                let cells = self.cells(index).map(|cell| cell.width(WIDTH));
                if self.kind == Kind::List {
                    return row.children(cells);
                }
                row.accessibility_role(SemanticRole::TableRow)
                    .accessibility_row_index(index)
                    .children(cells.into_iter().enumerate().map(|(column, cell)| {
                        cell.accessibility_role(SemanticRole::TableCell)
                            .accessibility_row_index(index)
                            .accessibility_column_index(column)
                    }))
            })
            .fill_width()
            .fill_height()
            .into_element();
        }
        let interactive = self.kind == Kind::Interactive;
        let mut table = table(cx)
            .fill_height()
            .scroll_handle(&self.scroll, cx)
            .columns((0..COLUMNS).map(|index| {
                let width = if index == 0 { self.width } else { WIDTH };
                let column = TableColumn::new(index, format!("Column {index}")).width(width);
                if interactive {
                    column.sortable().resizable()
                } else {
                    column
                }
            }))
            .rows(self.count, |row| self.cells(row));
        if interactive {
            table = table
                .selection(&self.selection)
                .on_change(cx.listener(|s, e: &ListSelectionEvent, _| {
                    s.selection = e.selection.clone();
                }))
                .on_sort(cx.listener(|_, _: &TableSort, _| ()))
                .on_resize(cx.listener(|s, e: &TableResizeEvent, _| s.width = e.width));
        }
        table.into_element()
    }
}
struct Measure;
impl TextMeasure for Measure {
    fn measure(&mut self, _: ElementId, r: TextRequest<'_>) -> Result<[f32; 2], UiError> {
        Ok([r.text.len() as f32 * 8., 20.])
    }
}
struct Bench {
    runtime: Runtime,
    root: Entity<Rows>,
    ui: Ui,
    name: &'static str,
    count: usize,
}
impl Bench {
    fn new(kind: Kind, name: &'static str, count: usize) -> Self {
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| {
            cx.new(|_| Rows {
                kind,
                count,
                live: 0,
                width: WIDTH,
                scroll: ScrollHandle::new(),
                selection: ListSelection::new(SelectionMode::Multiple),
            })
        });
        let ui = Ui::new(&mut runtime, root.clone()).unwrap();
        let mut bench = Self {
            runtime,
            root,
            ui,
            name,
            count,
        };
        bench.prepare();
        bench
    }
    fn prepare(&mut self) {
        self.ui
            .prepare(&mut self.runtime, SIZE, &mut Measure)
            .unwrap();
        black_box(self.ui.stats());
    }
    fn update(&mut self, edit: impl FnOnce(&mut Rows)) {
        self.runtime
            .update(|cx| self.root.update(cx, |s, _| edit(s)));
        self.prepare();
    }
    fn scroll(&mut self, delta: [f32; 2]) {
        self.ui.scroll([20., 60.], delta).unwrap();
        self.prepare();
    }
    /// Evaluations, new nodes, text measurements and layout passes of `f`.
    fn work(&mut self, f: impl FnOnce(&mut Self)) -> [u64; 4] {
        let count = |b: &Self| {
            let s = b.ui.stats();
            [
                s.component_evaluations,
                s.created_nodes,
                s.measurements,
                s.layout_passes,
            ]
        };
        let before = count(self);
        f(self);
        let after = count(self);
        std::array::from_fn(|i| after[i] - before[i])
    }
    fn run(&mut self, operation: &str, mut f: impl FnMut(&mut Self, bool)) {
        let mut forward = false;
        let mut step = |bench: &mut Self| {
            forward = !forward;
            f(bench, forward);
        };
        for _ in 0..20 {
            step(self);
        }
        let mut times = Vec::new();
        for _ in 0..50 {
            let start = Instant::now();
            for _ in 0..20 {
                step(self);
            }
            times.push(start.elapsed().as_secs_f64() * 1e6 / 20.);
        }
        times.sort_by(f64::total_cmp);
        let nodes = self.ui.elements().count();
        println!(
            "{},{operation},{},{nodes},{:.1},{:.1}",
            self.name, self.count, times[25], times[47]
        );
    }
}
fn main() {
    println!("kind,operation,total_rows,live_elements,median_us,p95_us");
    for count in [100, 100_000] {
        let mut expected = None;
        for (kind, name) in [
            (Kind::List, "list"),
            (Kind::DescribedList, "described_list"),
            (Kind::Table, "table"),
            (Kind::Interactive, "interactive"),
        ] {
            let mut b = Bench::new(kind, name, count);
            // Start inside the rows, so that a crossing mounts and unmounts one.
            b.scroll([0., 40. * HEIGHT]);
            // A table does the work of a list with its rows.
            let work = [
                b.work(|b| b.update(|s| s.live += 1)),
                b.work(|b| b.scroll([0., HEIGHT])),
                b.work(|b| b.scroll([0., -HEIGHT])),
            ];
            assert_eq!(*expected.get_or_insert(work), work, "{name}");
            b.run("cell_update", |b, _| b.update(|s| s.live += 1));
            b.run("row_crossing", |b, forward| {
                b.scroll([0., if forward { HEIGHT } else { -HEIGHT }]);
            });
            b.scroll([0., 10.]);
            b.run("within_row", |b, forward| {
                b.scroll([0., if forward { 0.25 } else { -0.25 }]);
            });
            if matches!(kind, Kind::List | Kind::DescribedList) {
                continue;
            }
            b.run("resize", |b, forward| {
                b.update(|s| s.width = if forward { 95. } else { 85. });
            });
            b.update(|s| s.width = 400.);
            b.run("sideways", |b, forward| {
                b.scroll([if forward { 20. } else { -20. }, 0.]);
            });
            if kind == Kind::Interactive {
                let all = (0..count).map(Key::from).collect::<Vec<_>>();
                b.update(|s| s.selection.set(all, None));
                b.run("update_all_selected", |b, _| b.update(|s| s.live += 1));
            }
        }
    }
}
