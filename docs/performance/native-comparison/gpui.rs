use gpui::{
    App, Bounds, Context, Entity, SharedString, StyleRefinement, Window, WindowBounds,
    WindowOptions, div, prelude::*, px, rgb, size,
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const N: usize = 400;

/// The text of label `i` after change `t`. No label takes over the recent text of another one,
/// because then a cache of shaped text would do most of the work.
fn value(t: usize, i: usize) -> String {
    let n = (t * 401 + i * 7919) % 100_000;
    format!("{}.{:02}", n / 100, n % 100)
}

struct Counter(i32);
impl Render for Counter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0xffffff))
            .text_size(px(13.))
            .p(px(24.))
            .flex()
            .flex_col()
            .items_start()
            .gap(px(12.))
            .child(format!("Count: {}", self.0))
            .child(
                div()
                    .id("increase")
                    .px(px(10.))
                    .py(px(4.))
                    .rounded(px(6.))
                    .bg(rgb(0xe5e5e5))
                    .child("Increase")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.0 += 1;
                        cx.notify();
                    })),
            )
    }
}

struct Cell(SharedString);
impl Render for Cell {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(52.)).h(px(20.)).child(self.0.clone())
    }
}

struct Grid(Vec<Entity<Cell>>);
impl Render for Grid {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let style = || StyleRefinement::default().w(px(52.)).h(px(20.));
        div()
            .size_full()
            .bg(rgb(0xffffff))
            .text_size(px(13.))
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(5.))
            .children(self.0.chunks(20).map(|cells| {
                div()
                    .flex()
                    .gap(px(2.))
                    .children(cells.iter().map(|cell| cell.clone().cached(style())))
            }))
    }
}

fn ready(window: &Window) {
    window.on_next_frame(|_, _| {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        println!("READY {}", now.as_secs_f64());
    });
}

fn main() {
    let mode = std::env::var("MODE").unwrap_or("idle".into());
    gpui_platform::application().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1100.), px(520.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        };
        cx.activate(true);
        if mode == "idle" {
            cx.open_window(options, |window, cx| {
                ready(window);
                cx.new(|_| Counter(0))
            })
            .detach_and_log_err(cx);
            return;
        }
        let cells: Vec<_> = (0..N)
            .map(|i| cx.new(|_| Cell(format!("{i}.00").into())))
            .collect();
        let shown = cells.clone();
        cx.open_window(options, move |window, cx| {
            ready(window);
            cx.new(|_| Grid(shown))
        })
        .detach_and_log_err(cx);
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let mut due = Instant::now();
            for t in 1usize.. {
                cx.update(|cx| {
                    let mut set = |i: usize| {
                        cells[i].update(cx, |cell, cx| {
                            cell.0 = value(t, i).into();
                            cx.notify();
                        })
                    };
                    if mode == "one" {
                        set(t % N);
                    } else {
                        (0..N).for_each(|i| set(i));
                    }
                });
                due += Duration::from_secs(1) / 120;
                let wait = due.saturating_duration_since(Instant::now());
                cx.background_executor().timer(wait).await;
            }
        })
        .detach();
    });
}
