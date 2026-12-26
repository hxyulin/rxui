//! What the window of the inspector shows.
use super::{Fact, Found, Page, Panel, Shown};
use crate::{
    Align, Canvas, Color, Icon, Role, Stroke, TextRole, TextStyle, Ui, View,
    controls::*,
    devtools::{self, FrameInfo},
    theme,
};

/// The phases of a frame, with their colors in the graph.
const PHASES: [(&str, Color); 4] = [
    ("Evaluation", Color::rgb(58, 124, 220)),
    ("Layout", Color::rgb(230, 145, 40)),
    ("Preparation", Color::rgb(30, 160, 140)),
    ("Painting", Color::rgb(150, 100, 210)),
];
fn phases(frame: &FrameInfo) -> [f32; 4] {
    [
        frame.evaluation,
        frame.layout,
        frame.preparation,
        frame.painting,
    ]
}
/// A frame that takes longer than this many frames of the display fills the graph.
const MOST_INTERVALS: f32 = 4.;
/// Distance between two frames in the graph.
const BAR: f32 = 4.;

impl View for Panel {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.on_unmount(|this, _| this.close());
        ui.column()
            .fill_width()
            .fill_height()
            .background(theme::BACKGROUND)
            .show(|ui| {
                self.header(ui);
                ui.switch(&self.page, |this, page, ui| match page {
                    Page::Elements => this.elements(ui),
                    Page::Problems => this.problems(ui),
                    Page::Values => this.values(ui),
                    Page::Updates => this.updates(ui),
                });
            });
    }
}
impl Panel {
    fn header(&self, ui: &mut Ui<'_, Self>) {
        ui.row()
            .fill_width()
            .align(Align::Center)
            .gap(12.)
            .padding_x(8.)
            .padding_y(4.)
            .background(theme::SURFACE)
            .border_bottom(1.)
            .border_color(theme::DIVIDER)
            .show(|ui| {
                ui.button("Pick element")
                    .bind_text(|this, out| {
                        out.push(match this.is_picking.get() {
                            true => "Click an element",
                            false => "Pick element",
                        })
                    })
                    .leading_icon(Some(Icon::SEARCH))
                    .on_click(|this, _| this.is_picking.update(|on| *on = !*on));
                let problems = self.problem_count.derive(|count| match count {
                    0 => "Problems".to_owned(),
                    count => format!("Problems ({count})"),
                });
                let pages = tabs(&self.page)
                    .tab(Page::Elements, "Elements")
                    .tab(Page::Problems, problems)
                    .tab(Page::Values, "Values")
                    .tab(Page::Updates, "Updates");
                ui.add(pages).accessibility_label("Pages");
                ui.spacer();
                ui.part(|this, ui| {
                    let windows = this.windows.get();
                    if windows.len() < 2 {
                        return;
                    }
                    let all = windows.into_iter().map(|window| (window.id, window.title));
                    let choice = all.fold(select(&this.window), |select, (id, title)| {
                        select.option(Some(id), title)
                    });
                    ui.add(choice).max_width(200.).accessibility_label("Window");
                });
            });
    }

    fn elements(&self, ui: &mut Ui<'_, Self>) {
        let nodes = ui.content(|this, ui| {
            let nodes = tree(&this.tree, |ui| {
                ui.row()
                    .fill_width()
                    .fill_height()
                    .align(Align::Center)
                    .gap(8.)
                    .on_hover(|this: &mut Panel, node, is_over, _| match is_over {
                        true => this.hovered.set(Some(node.id)),
                        false if this.hovered.get() == Some(node.id) => this.hovered.set(None),
                        false => {}
                    })
                    .show(|ui| {
                        ui.text(|_, node, out| out.push(&node.label)).shrink_width();
                        ui.text(|_, node, out| out.push(node.view.as_deref().unwrap_or("")))
                            .color(theme::TEXT_MUTED)
                            .fill_width();
                        ui.when(
                            |_, node| node.has_problem,
                            |_, _, ui| {
                                ui.icon(Icon::TRIANGLE_ALERT)
                                    .size(14.)
                                    .color(theme::WARNING)
                                    .accessibility_label("Has a problem");
                            },
                        );
                    });
            })
            .selection(&this.chosen)
            .search_by(|node| node.label.clone());
            ui.add(nodes)
                .fill_width()
                .fill_height()
                .reference(&this.tree_list)
                .accessibility_label("Elements");
        });
        let details = ui.content(|_, ui| {
            ui.scroll()
                .fill_width()
                .fill_height()
                .background(theme::SURFACE)
                .show(|ui| {
                    ui.part(|this, ui| match this.shown.get() {
                        Some(shown) => details(ui, &shown),
                        None => empty(ui, "Choose an element, or pick one in the window"),
                    });
                });
        });
        ui.add(split_row(&self.splits[0], nodes, details).min(160., 200.));
    }

    fn problems(&self, ui: &mut Ui<'_, Self>) {
        ui.when(
            |this| this.problem_count.get() == 0,
            |_, ui| empty(ui, "No problems"),
        );
        ui.list(&self.problems, 44., |ui| {
            ui.row()
                .fill_width()
                .fill_height()
                .align(Align::Center)
                .gap(8.)
                .padding_x(12.)
                .hover_background(theme::ROW_HOVER)
                .pressable()
                .on_hover(|this: &mut Panel, found, is_over, _| {
                    this.hovered.set(found.problem.element.filter(|_| is_over));
                })
                .on_click(|this, found, _| {
                    if let Some(element) = found.problem.element {
                        this.choose(element);
                    }
                })
                .show(|ui| {
                    ui.icon(Icon::TRIANGLE_ALERT)
                        .color(theme::WARNING)
                        .accessibility_hidden(true);
                    ui.column().fill_width().show(|ui| {
                        ui.text(|_, found: &crate::Row<Found>, out| {
                            if let Some(label) = &found.label {
                                write!(out, "{label}: ")?;
                            }
                            out.push(&found.problem.message)
                        })
                        .fill_width();
                        ui.text(|_, found, out| {
                            out.push(found.problem.place.as_deref().unwrap_or(""))
                        })
                        .text_role(TextRole::Caption)
                        .color(theme::TEXT_MUTED)
                        .fill_width();
                    });
                });
        })
        .fill_width()
        .fill_height()
        .accessibility_label("Problems");
    }

    fn values(&self, ui: &mut Ui<'_, Self>) {
        let sort = self.sort.clone();
        let values = self.values.derive_list(move |rows| {
            let Some(sort) = sort.get() else {
                return;
            };
            match sort.column {
                "name" => rows.sort_by(|a, b| a.name.cmp(&b.name)),
                "kind" => rows.sort_by(|a, b| a.kind.cmp(&b.kind)),
                "count" => rows.sort_by_key(|value| value.count),
                "followers" => rows.sort_by_key(|value| value.followers),
                "sets" => rows.sort_by_key(|value| value.sets),
                "frames" => rows.sort_by_key(|value| value.frames),
                _ => rows.sort_by(|a, b| a.place.cmp(&b.place)),
            }
            if sort.is_descending {
                rows.reverse();
            }
        });
        let [name, kind] = &self.widths;
        let values = table(&values, theme::ROW_HEIGHT)
            .column("name", "Name", Width::pixels(name), |_, value, out| {
                out.push(value.name.as_deref().unwrap_or("–"))
            })
            .column("kind", "Type", Width::pixels(kind), |_, value, out| {
                out.push(&value.kind)
            })
            .column("place", "Made at", Width::fill(160.), |_, value, out| {
                out.push(short_place(&value.place))
            })
            .column("count", "Count", Width::fixed(64.), |_, value, out| {
                write!(out, "{}", value.count)
            })
            .align(Align::End)
            .column(
                "followers",
                "Followers",
                Width::fixed(86.),
                |_, value, out| write!(out, "{}", value.followers),
            )
            .align(Align::End)
            .column("sets", "Set", Width::fixed(64.), |_, value, out| {
                write!(out, "{}", value.sets)
            })
            .align(Align::End)
            .column("frames", "In frames", Width::fixed(86.), |_, value, out| {
                write!(out, "{}", value.frames)
            })
            .align(Align::End)
            .sort(&self.sort)
            .search_by(|value| value.name.clone().unwrap_or_default());
        ui.add(values)
            .fill_width()
            .fill_height()
            .accessibility_label("Values");
    }

    fn updates(&self, ui: &mut Ui<'_, Self>) {
        ui.row()
            .fill_width()
            .height(96.)
            .padding(8.)
            .gap(8.)
            .border_bottom(1.)
            .border_color(theme::DIVIDER)
            .show(|ui| {
                ui.canvas(Self::graph)
                    .fill_width()
                    .fill_height()
                    .accessibility_label("Times of the frames");
                ui.icon_button(Icon::PAUSE, "Stop the list")
                    .quiet()
                    .bind_leading_icon(|this| match this.stands_still() {
                        true => Icon::PLAY,
                        false => Icon::PAUSE,
                    })
                    .bind_accessibility_checked(|this| this.stands_still())
                    .on_click(|this, _| {
                        this.is_paused.set(!this.stands_still());
                        this.frame.clear();
                    });
            });
        let list = ui.content(|this, ui| {
            let newest_first = this.frames.derive_list(|rows| rows.reverse());
            let frames = table(&newest_first, theme::ROW_HEIGHT)
                .column("number", "Frame", Width::fixed(64.), |_, frame, out| {
                    write!(out, "{}", frame.number)
                })
                .align(Align::End)
                .unsorted()
                .column("total", "ms", Width::fixed(56.), |_, frame, out| {
                    out.number(f64::from(frame.total()), 2)
                })
                .align(Align::End)
                .unsorted()
                .column(
                    "cause",
                    "Cause",
                    Width::fill(120.),
                    |_, frame, out| match frame.causes.as_slice() {
                        [] => out.push("–"),
                        [cause] => out.push(cause),
                        [cause, rest @ ..] => write!(out, "{cause}, and {} more", rest.len()),
                    },
                )
                .unsorted()
                .selection(&this.frame);
            ui.add(frames)
                .fill_width()
                .fill_height()
                .accessibility_label("Frames");
        });
        let details = ui.content(|_, ui| {
            ui.scroll()
                .fill_width()
                .fill_height()
                .background(theme::SURFACE)
                .show(|ui| {
                    ui.part(|this, ui| match this.frame_now() {
                        Some(frame) => this.frame_details(ui, &frame),
                        None => empty(ui, "Nothing changed yet"),
                    });
                });
        });
        ui.add(split_row(&self.splits[1], list, details).min(200., 200.));
    }
    /// The list takes no new frames.
    fn stands_still(&self) -> bool {
        self.is_paused.get() || self.frame.get().is_some()
    }
    fn graph(&self, canvas: &mut Canvas) {
        let [width, height] = canvas.size();
        let interval = self.interval.get();
        let chosen = self.frame.get();
        self.frames.with(|frames| {
            let room = (width / BAR).max(0.) as usize;
            let frames = &frames[frames.len().saturating_sub(room)..];
            let longest = frames.iter().map(|frame| frame.total()).fold(0., f32::max);
            if longest <= 0. {
                return;
            }
            let top = longest.min(interval * MOST_INTERVALS).max(0.01);
            let first = width - frames.len() as f32 * BAR;
            for (at, frame) in frames.iter().enumerate() {
                let x = first + at as f32 * BAR;
                if chosen == Some(crate::Row::id(frame)) {
                    canvas.fill_rect([x - 1., 0., BAR + 1., height], 0., theme::SELECTION);
                }
                let total = frame.total();
                // A frame that is too long keeps the proportions of its phases.
                let scale = height / top * (top / total.max(top));
                let mut y = height;
                for (time, (_, color)) in phases(frame).into_iter().zip(PHASES) {
                    let part = time * scale;
                    y -= part;
                    canvas.fill_rect([x, y, BAR - 1., part], 0., color);
                }
            }
            if interval < top {
                let y = height * (1. - interval / top);
                canvas.line([0., y], [width, y], Stroke::new(1., theme::DANGER));
            }
            let text = format!("{top:.2} ms");
            canvas.text([0., 0.], text, TextStyle::new(11., theme::TEXT_MUTED));
        });
    }
    fn frame_details(&self, ui: &mut Ui<'_, Self>, frame: &FrameInfo) {
        ui.column().fill_width().padding(12.).gap(4.).show(|ui| {
            ui.label(format!("Frame {}", frame.number))
                .text_role(TextRole::Subheading);
            section(ui, "Causes");
            for cause in &frame.causes {
                paragraph(ui, cause);
            }
            if frame.causes.is_empty() {
                paragraph(ui, "–");
            }
            section(ui, "Time");
            for ((name, color), time) in PHASES.into_iter().zip(phases(frame)) {
                ui.row().gap(8.).align(Align::Center).show(|ui| {
                    ui.block().width(8.).height(8.).radius(2.).background(color);
                    ui.label(name).width(100.).color(theme::TEXT_MUTED);
                    ui.label(format!("{time:.3} ms")).tabular();
                });
            }
            if frame.dropped > 0 {
                ui.label(format!("{} frames of the display missed", frame.dropped))
                    .color(theme::DANGER);
            }
            section(ui, "Work");
            let counts = &frame.counts;
            for (name, count) in [
                ("Values", counts.values),
                ("Bindings", counts.bindings),
                ("Parts", counts.parts),
                ("Canvases", counts.canvases),
                ("Laid out", counts.laid_out),
                ("Texts", counts.texts),
                ("Instances", counts.instances),
                ("Draws", counts.draws),
            ] {
                if count > 0 {
                    fact(ui, name, &count.to_string(), None);
                }
            }
            if frame.effects.is_empty() {
                return;
            }
            section(ui, "Changed elements");
            for (at, (element, text)) in frame.effects.iter().enumerate() {
                let element = *element;
                let inspection = self.inspection.borrow();
                let Some(label) = inspection.element(element).map(devtools::Inspected::title)
                else {
                    paragraph(ui, &format!("Gone: {text}"));
                    continue;
                };
                ui.button(label)
                    .key(at)
                    .quiet()
                    .on_hover(move |this, is_over, _| {
                        this.hovered.set(is_over.then_some(element));
                    })
                    .on_click(move |this, _| this.choose(element));
                paragraph(ui, text);
            }
            if frame.more_effects > 0 {
                paragraph(ui, &format!("{} more", frame.more_effects));
            }
        });
    }
}

/// The file and the folder around it, because a narrow column cuts off the end.
fn short_place(place: &str) -> &str {
    let mut ends = place.rmatch_indices('/');
    ends.nth(1).map_or(place, |(at, _)| &place[at + 1..])
}
fn details(ui: &mut Ui<'_, Panel>, shown: &Shown) {
    ui.column().fill_width().padding(12.).gap(4.).show(|ui| {
        ui.label(&shown.label)
            .text_role(TextRole::Subheading)
            .fill_width()
            .selectable();
        if let Some(place) = &shown.place {
            ui.label(place)
                .color(theme::TEXT_MUTED)
                .fill_width()
                .wrap()
                .selectable();
        }
        for problem in &shown.problems {
            ui.add(callout(Tone::Warning, problem)).fill_width();
        }
        facts(ui, "Size", &shown.size);
        facts(ui, "Properties", &shown.properties);
        if !shown.changes.is_empty() {
            section(ui, "Last changes");
            for change in &shown.changes {
                paragraph(ui, change);
            }
        }
        facts(ui, "Cost", &shown.cost);
    });
}
fn facts(ui: &mut Ui<'_, Panel>, title: &str, facts: &[Fact]) {
    if facts.is_empty() {
        return;
    }
    section(ui, title);
    for Fact {
        name,
        value,
        source,
    } in facts
    {
        fact(ui, name, value, source.as_deref());
    }
}
fn fact(ui: &mut Ui<'_, Panel>, name: &str, value: &str, source: Option<&str>) {
    ui.row().fill_width().gap(8.).show(|ui| {
        ui.label(name).width(100.).color(theme::TEXT_MUTED);
        ui.column().fill_width().show(|ui| {
            ui.label(value).fill_width().wrap().selectable();
            if let Some(source) = source {
                ui.label(format!("from {source}"))
                    .text_role(TextRole::Caption)
                    .color(theme::TEXT_MUTED)
                    .fill_width()
                    .wrap()
                    .selectable();
            }
        });
    });
}
fn section(ui: &mut Ui<'_, Panel>, title: &str) {
    ui.label(title)
        .font_weight(600)
        .margin_top(12.)
        .accessibility_role(Role::Heading);
}
fn paragraph(ui: &mut Ui<'_, Panel>, text: &str) {
    ui.label(text).fill_width().wrap().selectable();
}
fn empty(ui: &mut Ui<'_, Panel>, text: &str) {
    ui.label(text)
        .color(theme::TEXT_MUTED)
        .padding(12.)
        .fill_width()
        .wrap();
}
