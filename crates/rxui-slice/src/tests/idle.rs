//! A window that nobody uses costs nothing: no frame, no timer and no wakeup.
use crate::{Key, ListValue, Menu, MenuItem, Pose, Spring, TestUi, Ui, Value, View, controls::*};
use std::time::Duration;

type Fill = fn(&mut Ui<'_, All>, &All);
struct All {
    fill: Fill,
    on: Value<bool>,
    unit: Value<u32>,
    size: Value<f32>,
    text: Value<String>,
    at: Value<SplitPosition>,
    names: ListValue<String>,
    /// Two numbers in each branch.
    nodes: TreeState<u32, u32>,
    point: Value<Option<[f32; 2]>>,
    messages: ListValue<Toast>,
    menu: Menu,
}
impl View for All {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(20.).gap(20.).show(|ui| {
            (self.fill)(ui, self);
            ui.button("other");
        });
    }
}
fn page(fill: Fill) -> TestUi<All> {
    let names = ["Ada", "Grace", "Mary"].map(str::to_owned);
    let all = All {
        fill,
        on: Value::new(false),
        unit: Value::new(1),
        size: Value::new(0.5),
        text: Value::new("text".to_owned()),
        at: Value::new(SplitPosition::Pixels(60.)),
        names: ListValue::from(names),
        nodes: TreeState::new(
            &ListValue::from([0, 1, 2, 3]),
            |n| *n,
            |n| (n % 2 == 1).then(|| n - 1),
        ),
        point: Value::new(None),
        messages: ListValue::new(),
        menu: Menu::new("Edit")
            .item(MenuItem::new("Copy"))
            .item(MenuItem::new("Paste")),
    };
    TestUi::new(all, [400., 400.])
}
/// What would wake the thread, as in `sleep` of the host.
fn wakes(t: &mut TestUi<All>) -> Vec<&'static str> {
    let window = t.window();
    let all = [
        ("frame", window.needs_frame()),
        ("caret or tooltip", window.wakes_at().is_some()),
        ("scroll bar", window.bars_hide_at().is_some()),
        ("transition", window.moves_at().is_some()),
        ("animation", crate::animation::next().is_some()),
        ("timer", crate::timer::next().is_some()),
    ];
    all.into_iter().filter(|a| a.1).map(|a| a.0).collect()
}
#[track_caller]
fn rests(t: &mut TestUi<All>, what: &str) {
    assert_eq!(wakes(t), [""; 0], "{what}");
}
/// Every ready-made control but `spinner()`, which moves for as long as it exists.
const CONTROLS: [(&str, Fill); 24] = [
    ("callout", |ui, _| {
        ui.add(callout(Tone::Accent, "text"));
    }),
    ("checkbox", |ui, this| {
        ui.add(checkbox(&this.on, "on"));
    }),
    ("combobox", |ui, this| {
        ui.add(combobox(&this.names, String::clone));
    }),
    ("disclosure", |ui, this| {
        ui.add(disclosure(&this.on, "more"));
    }),
    ("context menu", |ui, this| {
        ui.button("open")
            .on_click(|this, _| this.point.set(Some([90., 90.])));
        ui.add(context_menu(&this.point, &this.menu));
    }),
    ("field", |ui, this| {
        field("Name").show(ui, |ui| {
            ui.text_input(&this.text);
        });
    }),
    ("menu", |ui, this| {
        ui.button("open").on_click(|this, _| this.on.set(true));
        ui.add(menu(&this.on, &this.menu));
    }),
    ("number field", |ui, this| {
        ui.add(number_field(&this.unit));
    }),
    ("progress", |ui, this| {
        ui.add(progress(&this.size));
    }),
    ("radio", |ui, this| {
        ui.add(radio(&this.unit).option(1, "one").option(2, "two"));
    }),
    ("segmented", |ui, this| {
        ui.add(segmented(&this.unit).option(1, "one").option(2, "two"));
    }),
    ("select", |ui, this| {
        ui.add(select(&this.unit).option(1, "one").option(2, "two"));
    }),
    ("slider", |ui, this| {
        ui.add(slider(&this.size));
    }),
    ("split", |ui, this| {
        let [first, second] = ["left", "right"].map(|text| {
            ui.content(move |_, ui| {
                ui.label(text);
            })
        });
        ui.add(split_row(&this.at, first, second)).height(60.);
    }),
    ("switch", |ui, this| {
        ui.add(switch(&this.on, "on"));
    }),
    ("table", |ui, this| {
        let table = table(&this.names, 20.)
            .column(1, "Name", Width::fill(100.), |_, name, out| out.push(name))
            .column(2, "Again", Width::fixed(100.), |_, name, out| {
                out.push(name)
            });
        ui.add(table).height(60.);
    }),
    ("tabs", |ui, this| {
        ui.add(tabs(&this.unit).tab(1, "one").tab(2, "two"));
    }),
    ("text area", |ui, this| {
        ui.text_area(&this.text).height(60.);
    }),
    ("toasts", |ui, this| {
        ui.button("save").on_click(|this, _| {
            this.messages.push(Toast::new("Saved"));
        });
        ui.add(toasts(&this.messages));
    }),
    ("toolbar", |ui, _| {
        ui.add(toolbar(|bar| bar.item(MenuItem::new("Copy"))));
    }),
    ("tree", |ui, this| {
        let tree = tree(&this.nodes, |ui| {
            ui.text(|_, n, out| write!(out, "node {}", **n));
        });
        ui.add(tree).height(60.);
    }),
    ("list", |ui, this| {
        ui.list(&this.names, 20., |ui| {
            ui.text(|_, name, out| out.push(name));
        })
        .height(30.);
    }),
    ("popup", |ui, this| {
        ui.button("open").on_click(|this, _| this.on.set(true));
        ui.popup(&this.on, |_, ui| {
            ui.label("inside");
        });
    }),
    ("tooltip", |ui, _| {
        ui.button("save").tooltip("Save the file");
    }),
];

#[test]
fn a_window_with_any_control_rests() {
    for (name, fill) in CONTROLS {
        let mut t = page(fill);
        t.settle();
        rests(&mut t, name);
    }
}
#[test]
fn a_window_rests_again_after_its_controls_were_used() {
    for (name, fill) in CONTROLS {
        let mut t = page(fill);
        let mut was_open = false;
        for step in 0..60u32 {
            // Everywhere in the upper part, where the control is.
            let at = [
                25. + (step % 10) as f32 * 37.,
                25. + (step / 10) as f32 * 14.,
            ];
            t.window().pointer_moved(at);
            t.window().wheel([0., 10.]);
            t.advance(Duration::from_secs(1));
            t.click_at(at);
            for key in [Key::Other, Key::Down, Key::Right, Key::Tab, Key::Escape] {
                t.key(key);
                let popups = &t.window().tree.popups;
                was_open |= popups.iter().any(|p| !p.spec.is_overlay);
            }
            t.advance(Duration::from_millis(50));
        }
        let has_popup = ["combobox", "context menu", "menu", "popup", "select"].contains(&name);
        assert_eq!(was_open, has_popup, "{name}");
        t.key(Key::Escape);
        // The caret blinks for as long as an input has the focus.
        t.click("other");
        t.window().pointer_left();
        t.advance(Duration::from_secs(10));
        rests(&mut t, name);
    }
}
#[test]
fn a_window_rests_after_an_animation_and_a_tooltip() {
    let mut t = page(|ui, _| {
        ui.block()
            .width(40.)
            .height(10.)
            .bind_opacity(|this| if this.on.get() { 1. } else { 0.5 })
            .transition(Spring::default());
        ui.when(
            |this| this.on.get(),
            |_, ui| {
                let pose = Pose::FADED;
                ui.label("comes").enter_from(pose).exit_to(pose);
            },
        );
        ui.block().height(4.).bind_width(|this| this.size.get());
        ui.button("save").tooltip("Save the file");
    });
    let (on, size) = t.read(|this| (this.on.clone(), this.size.clone()));
    for step in 0..4 {
        on.set(step % 2 == 0);
        size.animate_to(step as f32 * 50., Spring::default());
        t.settle();
        assert!(wakes(&mut t).contains(&"animation"));
        assert!(wakes(&mut t).contains(&"transition"));
        for _ in 0..500 {
            t.advance(Duration::from_millis(10));
        }
        rests(&mut t, "the animation ended");
        t.hover("save");
        assert_eq!(wakes(&mut t), ["caret or tooltip"]);
        t.advance(Duration::from_secs(1));
        assert!(t.has("Save the file"));
        rests(&mut t, "the tooltip is open");
        t.window().pointer_left();
        t.advance(Duration::from_secs(1));
        rests(&mut t, "the tooltip is closed");
    }
}
