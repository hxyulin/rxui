use crate::*;
use std::{
    cell::{Cell, RefCell},
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
    time::Duration,
};

type Cx<'a> = ViewContext<'a, State>;
type Describe = fn(&State, &mut Cx<'_>) -> Element;
struct State {
    describe: Describe,
    /// What was built, in order.
    built: Rc<RefCell<Vec<&'static str>>>,
    value: u32,
    hidden: u32,
    order: Vec<u32>,
    other: Entity<u32>,
    this: Option<WeakEntity<State>>,
    scroll: ScrollHandle,
    anchor: AnchorHandle,
    docks: DockTree,
}
impl State {
    fn built(&self, what: &'static str) {
        self.built.borrow_mut().push(what);
    }
}
impl View for State {
    fn view(&self, cx: &mut Cx<'_>) -> impl IntoElement {
        (self.describe)(self, cx)
    }
}

/// Parts behave as in a release build while this lives.
struct Release;
impl Release {
    fn new() -> Self {
        #[cfg(debug_assertions)]
        super::UNCHECKED.set(true);
        Self
    }
}
impl Drop for Release {
    fn drop(&mut self) {
        #[cfg(debug_assertions)]
        super::UNCHECKED.set(false);
    }
}

struct Harness {
    runtime: Runtime,
    root: Entity<State>,
    ui: Ui,
    size: [f32; 2],
}
impl Harness {
    fn unprepared(describe: Describe) -> Self {
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| {
            let other = cx.new(|_| 0);
            cx.new(|cx| State {
                describe,
                built: Rc::default(),
                value: 0,
                hidden: 0,
                order: vec![0, 1, 2],
                other,
                this: Some(cx.entity()),
                scroll: ScrollHandle::new(),
                anchor: AnchorHandle::new(),
                docks: DockTree::from_panels(["a"]).unwrap(),
            })
        });
        let ui = Ui::new(&mut runtime, root.clone()).unwrap();
        let size = [400., 300.];
        Self {
            runtime,
            root,
            ui,
            size,
        }
    }
    fn new(describe: Describe) -> Self {
        let mut harness = Self::unprepared(describe);
        harness.prepare().unwrap();
        harness.built();
        harness
    }
    fn prepare(&mut self) -> Result<(), UiError> {
        self.ui
            .prepare(&mut self.runtime, self.size, &mut FixedMeasure)
    }
    /// Changes the view, and returns what was built for it.
    fn update(&mut self, f: impl FnOnce(&mut State)) -> Vec<&'static str> {
        self.runtime
            .update(|cx| self.root.update(cx, |state, _| f(state)));
        self.settle()
    }
    fn settle(&mut self) -> Vec<&'static str> {
        self.prepare().unwrap();
        self.built()
    }
    fn built(&mut self) -> Vec<&'static str> {
        self.runtime
            .update(|cx| self.root.read(cx).built.borrow_mut().drain(..).collect())
    }
    fn set_other(&mut self, value: u32) -> Vec<&'static str> {
        let other = self.runtime.update(|cx| self.root.read(cx).other.clone());
        self.runtime
            .update(|cx| other.update(cx, |other, _| *other = value));
        self.settle()
    }
    fn frame(&mut self, milliseconds: u64) -> Vec<&'static str> {
        self.runtime
            .begin_frame(Duration::from_millis(milliseconds));
        self.settle()
    }
    fn id(&self, key: &str) -> ElementId {
        self.element(key).id
    }
    fn element(&self, key: &str) -> ElementInfo<'_> {
        let mut found = self.ui.elements().filter(|e| e.key == Some(&key.into()));
        let element = found.next();
        element.unwrap_or_else(|| panic!("no element {key}"))
    }
    fn text(&self, key: &str) -> &str {
        self.element(key).text.unwrap()
    }
    fn texts(&self) -> Vec<String> {
        let texts = self.ui.elements().filter_map(|e| e.text);
        texts.map(str::to_owned).collect()
    }
    fn click(&mut self, key: &str) {
        let id = self.id(key);
        self.ui.focus(id);
        // False only says that the listener left the view as it was.
        self.ui.activate_focused(&mut self.runtime).unwrap();
    }
}
/// How often each view and part was built, for steps that build them in several passes.
fn count(built: &[&str], what: &str) -> usize {
    built.iter().filter(|b| **b == what).count()
}

/// A part that shows `value`, and `hidden`, which its value lacks.
fn part(state: &State, cx: &Cx<'_>) -> Element {
    cx.memo(state.value, |this, value, _| {
        this.built("part");
        label(format!("{value} {}", this.hidden)).key("text")
    })
}

#[test]
fn a_part_is_built_when_it_is_new_and_when_its_value_changes() {
    let _release = Release::new();
    let mut h = Harness::unprepared(|state, cx| {
        state.built("view");
        column().child(label("before")).child(part(state, cx))
    });
    assert_eq!(h.settle(), ["view", "part"]);
    let id = h.id("text");
    assert_eq!(h.settle(), [""; 0]);
    let stats = h.ui.stats();
    assert_eq!(h.update(|s| s.hidden = 7), ["view"]);
    // Neither the part nor what is in it was compared: the root, a label and the part.
    let after = h.ui.stats();
    assert_eq!(after.reused_nodes - stats.reused_nodes, 3);
    assert_eq!(after.component_evaluations - stats.component_evaluations, 1);
    assert_eq!(h.text("text"), "0 0");
    assert_eq!(h.update(|s| s.value = 1), ["view", "part"]);
    assert_eq!((h.text("text"), h.id("text")), ("1 7", id));
}

#[test]
fn a_part_is_built_when_something_else_that_it_read_changes() {
    let _release = Release::new();
    // Another entity.
    let mut h = Harness::new(|state, cx| {
        state.built("view");
        cx.memo((), |this, (), cx| {
            this.built("part");
            label(this.other.read(cx).to_string()).key("text")
        })
    });
    assert_eq!(h.set_other(5), ["part"]);
    assert_eq!(h.text("text"), "5");
    assert_eq!(h.update(|_| {}), ["view"]);
    assert_eq!(h.set_other(6), ["part"]);

    // Its own state.
    let mut h = Harness::new(|state, cx| {
        state.built("view");
        cx.memo((), |this, (), cx| {
            this.built("part");
            let count = cx.use_state(|_| 0);
            let text = count.read(cx).to_string();
            button(text)
                .key("text")
                .on_click(cx.listener(move |_, _, cx| {
                    cx.unchanged();
                    count.update(cx, |count, _| *count += 1);
                }))
        })
    });
    h.click("text");
    assert_eq!(h.settle(), ["part"]);
    assert_eq!(h.update(|_| {}), ["view"]);
    assert_eq!(h.text("text"), "1");

    // The theme and the window size.
    let mut h = Harness::new(|state, cx| {
        state.built("view");
        cx.memo((), |this, (), cx| {
            this.built("part");
            let dark = cx.theme() == Theme::dark();
            label(format!("{dark} {}", cx.window_size()[0])).key("text")
        })
    });
    h.ui.set_theme(Theme::light()).unwrap();
    assert_eq!(h.settle(), ["part"]);
    h.size[0] = 500.;
    assert_eq!(h.settle(), ["part"]);
    assert_eq!(h.text("text"), "false 500");

    // A scroll handle and an anchor.
    let mut h = Harness::new(|state, cx| {
        state.built("view");
        let area = column()
            .size(100., 100.)
            .scroll_y()
            .scroll_handle(state.scroll.clone())
            .child(column().size(50., 500.));
        let anchor = column()
            .size(10. + state.value as f32, 10.)
            .anchor_handle(state.anchor.clone());
        column()
            .child(area)
            .child(anchor)
            .child(cx.memo((), |this, (), cx| {
                this.built("scroll");
                let state = this.scroll.state(cx);
                label(state.map_or(0., |s| s.offset[1]).to_string()).key("scroll")
            }))
            .child(cx.memo((), |this, (), cx| {
                this.built("anchor");
                let bounds = this.anchor.bounds(cx);
                label(bounds.map_or(0., |b| b.full.width).to_string()).key("anchor")
            }))
    });
    assert_eq!(h.text("anchor"), "10");
    assert!(h.ui.scroll([10., 10.], [0., 30.]).unwrap());
    assert_eq!(h.settle(), ["scroll"]);
    assert_eq!(h.text("scroll"), "30");
    assert_eq!(h.update(|s| s.value = 5), ["view", "anchor"]);
    assert_eq!(h.text("anchor"), "15");
}

#[test]
fn a_part_is_built_for_the_frames_and_wakeups_that_it_asks_for() {
    let _release = Release::new();
    let mut h = Harness::new(|state, cx| {
        state.built("view");
        let animated = cx.memo(state.value, |this, value, cx| {
            this.built("animated");
            let transition = Transition::linear(Duration::from_millis(100));
            let width = cx.animate("width", *value as f32, transition);
            column().key("bar").size(width, 10.)
        });
        let clock = cx.memo((), |this, (), cx| {
            this.built("clock");
            let seconds = cx.frame_time().as_secs();
            cx.request_wakeup_at(Duration::from_secs(seconds + 1));
            label(seconds.to_string()).key("clock")
        });
        column().child(animated).child(clock)
    });
    h.frame(0);
    assert_eq!(h.update(|s| s.value = 100), ["view", "animated"]);
    // The animation starts with the next frame.
    h.frame(10);
    assert_eq!(h.frame(60), ["animated"]);
    assert_eq!(h.element("bar").bounds.width, 50.);
    // Another change of the view neither stops nor repeats it.
    assert_eq!(h.update(|_| {}), ["view"]);
    assert_eq!(h.frame(110), ["animated"]);
    assert_eq!(h.element("bar").bounds.width, 100.);
    assert_eq!(h.frame(120), [""; 0]);
    assert_eq!(h.frame(1000), ["clock"]);
    assert_eq!(h.text("clock"), "1");
}

#[test]
fn reading_the_view_through_its_handle_follows_every_change() {
    let _release = Release::new();
    let mut h = Harness::new(|state, cx| {
        state.built("view");
        cx.memo((), |this, (), cx| {
            this.built("part");
            let this = this.this.as_ref().unwrap().upgrade().unwrap();
            label(this.read(cx).hidden.to_string()).key("text")
        })
    });
    assert_eq!(h.update(|s| s.hidden = 3), ["view", "part"]);
    assert_eq!(h.text("text"), "3");
}

#[test]
fn listeners_and_later_builds_are_current() {
    let _release = Release::new();
    let mut h = Harness::new(|state, cx| {
        let captured = state.hidden;
        cx.memo(state.value, move |this, _, cx| {
            let other = *this.other.read(cx);
            button(format!("{captured} {other}"))
                .key("text")
                .on_click(cx.listener(|this, _, _| this.value = this.hidden * 10))
        })
    });
    h.update(|s| s.hidden = 4);
    assert_eq!(h.text("text"), "0 0");
    // The part changes alone, and uses the closure of the last evaluation of the view.
    h.set_other(1);
    assert_eq!(h.text("text"), "4 1");
    h.update(|s| s.hidden = 5);
    h.click("text");
    h.settle();
    let value = h.runtime.update(|cx| h.root.read(cx).value);
    assert_eq!((value, h.text("text")), (50, "5 1"));
}

#[test]
fn another_part_in_the_same_place_is_new() {
    let _release = Release::new();
    let mut h = Harness::new(|state, cx| {
        let first = (state.value == 0).then(|| cx.memo((), |_, (), _| label("first")));
        let second = cx.memo((), |_, (), _| label("second"));
        column()
            .children(first)
            .child(second)
            .child(if state.value == 0 {
                label("third")
            } else {
                cx.memo((), |_, (), _| label("fourth"))
            })
    });
    assert_eq!(h.texts(), ["first", "second", "third"]);
    h.update(|s| s.value = 1);
    assert_eq!(h.texts(), ["second", "fourth"]);
    h.update(|s| s.value = 0);
    assert_eq!(h.texts(), ["first", "second", "third"]);

    // The same function, called in two places.
    fn text(state: &State, (): &(), _: &mut Cx<'_>) -> Element {
        label(format!("text {}", state.value))
    }
    type Build = fn(&State, &(), &mut Cx<'_>) -> Element;
    let mut h = Harness::new(|state, cx| {
        let first = (state.value == 0).then(|| cx.memo((), text as Build));
        first.unwrap_or_else(|| cx.memo((), text as Build))
    });
    h.update(|s| s.value = 1);
    assert_eq!(h.texts(), ["text 1"]);
}

#[test]
fn a_part_belongs_to_its_call_also_after_a_hot_reload_moves_it() {
    let _release = Release::new();
    fn counter(_: &State, (): &(), cx: &mut Cx<'_>) -> Element {
        let count = cx.use_state(|_| 0);
        let text = count.read(cx).to_string();
        button(text)
            .key("text")
            .on_click(cx.listener(move |_, _, cx| {
                count.update(cx, |count, _| *count += 1);
            }))
    }
    type Build = fn(&State, &(), &mut Cx<'_>) -> Element;
    let mut h = Harness::new(|state, cx| {
        let first = (state.value == 0).then(|| cx.memo((), counter as Build));
        first.unwrap_or_else(|| cx.memo((), counter as Build))
    });
    h.click("text");
    h.settle();
    assert_eq!(h.text("text"), "1");
    h.update(|s| s.value = 1);
    assert_eq!(h.text("text"), "0");
    h.click("text");
    h.settle();
    // The call is at another line in the new code.
    let id = h.id("text");
    h.runtime.inner.invalidate_mounts();
    h.update(|s| s.value = 0);
    assert_eq!((h.text("text"), h.id("text")), ("1", id));
}

/// Shows the last of `order` in a part that a container describes.
fn last_in_container(state: &State, cx: &mut Cx<'_>) -> Element {
    let container = cx.container_width(
        |_| (),
        |this, (), cx| {
            let last = this.order.len() - 1;
            cx.memo(last, |this, last, cx| {
                this.built("part");
                let other = *this.other.read(cx);
                label(format!("{} {other}", this.order[*last])).key("text")
            })
        },
    );
    let hidden = state.hidden > 0;
    column().fill_width().child(container.layout(|s| {
        if hidden {
            s.display = taffy::Display::None;
        }
    }))
}
#[test]
fn a_part_waits_for_the_container_that_describes_it() {
    for release in [true, false] {
        let _release = release.then(Release::new);
        let mut h = Harness::new(last_in_container);
        let change = |h: &mut Harness, other: u32, f: fn(&mut State)| {
            let entity = h.runtime.update(|cx| h.root.read(cx).other.clone());
            h.runtime
                .update(|cx| entity.update(cx, |value, _| *value = other));
            h.update(f)
        };
        assert_eq!(change(&mut h, 1, |s| s.order.truncate(2)), ["part"]);
        assert_eq!(h.text("text"), "1 1");
        // Below a hidden container it waits too, and does not ask for more passes.
        h.update(|s| s.hidden = 1);
        assert_eq!(change(&mut h, 2, |s| s.order.truncate(1)), [""; 0]);
        assert!(!h.ui.needs_prepare(&h.runtime).unwrap());
        assert_eq!(h.set_other(3), [""; 0]);
        assert_eq!(h.update(|s| s.hidden = 0), ["part"]);
        assert_eq!(h.text("text"), "0 3");
    }
}

#[test]
fn a_child_view_waits_for_the_container_that_places_it() {
    struct List(Vec<u32>, Vec<Entity<Item>>);
    struct Item(WeakEntity<List>, usize);
    impl View for List {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            cx.container_width(
                |_| (),
                |this, (), _| {
                    let items = this.1.iter().take(this.0.len()).cloned();
                    column().children(items.map(IntoElement::into_element))
                },
            )
        }
    }
    impl View for Item {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            let list = self.0.upgrade().unwrap();
            label(list.read(cx).0[self.1].to_string())
        }
    }
    let mut runtime = Runtime::new();
    let list = runtime.update(|cx| {
        cx.new(|cx| {
            let this = cx.entity();
            let items = (0..3).map(|index| cx.new(|_| Item(this.clone(), index)));
            List(vec![5, 6, 7], items.collect())
        })
    });
    let mut ui = Ui::new(&mut runtime, list.clone()).unwrap();
    for rows in [vec![5, 6, 7], vec![8], vec![1, 2, 3]] {
        runtime.update(|cx| list.update(cx, |list, _| list.0.clone_from(&rows)));
        ui.prepare(&mut runtime, [100., 100.], &mut FixedMeasure)
            .unwrap();
        let texts: Vec<_> = ui.elements().filter_map(|e| e.text).collect();
        assert_eq!(texts, rows.iter().map(u32::to_string).collect::<Vec<_>>());
        assert!(!ui.needs_prepare(&runtime).unwrap());
    }
}

/// A container whose content follows every width.
fn width<T: 'static>(cx: &ViewContext<'_, T>) -> Element {
    cx.container_width(
        |width| width as u32,
        |_, width, _| label(width.to_string()).key("width"),
    )
}
#[test]
fn a_container_in_something_that_stays_follows_its_width() {
    struct Child;
    impl View for Child {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            width(cx)
        }
    }
    struct Root(Entity<Child>, bool);
    impl View for Root {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            cx.container_width(
                |width| width < 300.,
                |this, _, cx| {
                    let content = if this.1 {
                        cx.memo((), |_, (), cx| width(cx))
                    } else {
                        this.0.clone().into_element()
                    };
                    content.fill_width()
                },
            )
        }
    }
    for part in [false, true] {
        let _release = Release::new();
        let mut runtime = Runtime::new();
        let child = runtime.update(|cx| cx.new(|_| Child));
        let root = runtime.update(|cx| cx.new(|_| Root(child, part)));
        let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
        for size in [400_u32, 350, 280, 250, 310] {
            // Alone, and together with a change of the view.
            for size in [size, size + 5] {
                ui.prepare(&mut runtime, [size as f32, 100.], &mut FixedMeasure)
                    .unwrap();
                let texts: Vec<_> = ui.elements().filter_map(|e| e.text).collect();
                assert_eq!(texts, [size.to_string()], "part: {part}");
                runtime.update(|cx| root.update(cx, |_, _| {}));
            }
        }
    }
}

#[test]
fn parts_nest() {
    let _release = Release::new();
    let mut h = Harness::new(|state, cx| {
        state.built("view");
        cx.memo((state.value, state.hidden), |this, _, cx| {
            this.built("outer");
            let inner = cx.memo(this.value, |this, value, cx| {
                this.built("inner");
                label(format!("{value} {}", *this.other.read(cx))).key("text")
            });
            column().child(label(this.hidden.to_string())).child(inner)
        })
    });
    assert_eq!(h.update(|_| {}), ["view"]);
    assert_eq!(h.update(|s| s.hidden = 1), ["view", "outer"]);
    assert_eq!(h.set_other(2), ["inner"]);
    assert_eq!(h.update(|s| s.value = 3), ["view", "outer", "inner"]);
    assert_eq!(h.text("text"), "3 2");
}

#[test]
fn keyed_parts_keep_their_content_when_they_move() {
    let _release = Release::new();
    let mut h = Harness::new(|state, cx| {
        let rows = state.order.iter().map(|&row| {
            cx.memo(row, |this, row, cx| {
                this.built("row");
                let clicks = cx.use_state(|_| 0);
                let text = format!("{row}: {}", *clicks.read(cx));
                button(text)
                    .key(format!("button {row}"))
                    .on_click(cx.listener(move |_, _, cx| {
                        cx.unchanged();
                        clicks.update(cx, |clicks, _| *clicks += 1);
                    }))
            })
            .key(row)
        });
        column().children(rows).child(label("last"))
    });
    h.click("button 1");
    h.settle();
    assert_eq!(h.update(|s| s.order = vec![2, 1, 3, 0]), ["row"]);
    assert_eq!(h.texts(), ["2: 0", "1: 1", "3: 0", "0: 0", "last"]);
    assert_eq!(h.update(|s| s.order = vec![1]), [""; 0]);
    assert_eq!(h.texts(), ["1: 1", "last"]);
}

#[test]
fn a_part_can_hold_a_list_and_be_a_row_of_one() {
    let _release = Release::new();
    let mut h = Harness::new(|state, cx| {
        state.built("view");
        cx.memo(state.value, |this, _, cx| {
            this.built("list");
            virtual_list(1000, 30., &this.scroll, cx, |row| {
                cx.memo((this.value, row), |this, (value, row), _| {
                    this.built("row");
                    label(format!("{row} {value}"))
                })
            })
            .fill_height()
            .into_element()
        })
        .fill_width()
        .fill_height()
    });
    assert_eq!(h.update(|_| {}), ["view"]);
    assert!(h.ui.scroll([10., 10.], [0., 60.]).unwrap());
    let built = h.settle();
    assert_eq!((count(&built, "view"), count(&built, "list")), (0, 1));
    assert!(count(&built, "row") <= 2, "{built:?}");
    assert!(h.texts().contains(&"11 0".to_owned()));
    let rows = h.texts().len();
    let built = h.update(|s| s.value = 1);
    assert_eq!(count(&built, "row"), rows);
    assert!(h.texts().iter().all(|text| text.ends_with(" 1")));
}

/// Views that place `part` in every kind of host.
fn hosts() -> Vec<Describe> {
    vec![
        |state, cx| {
            column()
                .fill_width()
                .child(popover([5., 5.], part(state, cx)).width(100.))
        },
        |state, cx| cx.memo(state.value, |this, _, cx| popover([5., 5.], part(this, cx))),
        |state, cx| {
            tabs()
                .selected("a")
                .tab(tab("a", "A", part(state, cx)))
                .tab(tab("b", "B", label("other")))
                .into_element()
        },
        |state, cx| dock(&state.docks, |_| dock_panel("Panel", part(state, cx))).into_element(),
        |state, cx| split_row(part(state, cx), column()).into_element(),
        |_, cx| cx.container_width(|_| (), |this, (), cx| part(this, cx)),
        |state, cx| stack().child(part(state, cx)).child(label("above")),
        |state, cx| button(part(state, cx)),
    ]
}
#[test]
fn parts_work_in_every_host() {
    let _release = Release::new();
    for (index, view) in hosts().into_iter().enumerate() {
        let mut h = Harness::new(view);
        assert_eq!(h.text("text"), "0 0", "host {index}");
        assert_eq!(count(&h.update(|s| s.hidden = 1), "part"), 0, "{index}");
        assert_eq!(count(&h.update(|s| s.value = 1), "part"), 1, "{index}");
        assert_eq!(h.text("text"), "1 1", "host {index}");
    }
}

#[test]
fn a_part_decides_when_the_containers_in_it_are_built() {
    let _release = Release::new();
    let mut h = Harness::new(|state, cx| {
        cx.memo(state.value, |_, _, cx| {
            cx.container_width(
                |width| width < 300.,
                |this, narrow, cx| {
                    this.built("container");
                    let other = *this.other.read(cx);
                    label(format!("{narrow} {} {other}", this.hidden)).key("text")
                },
            )
        })
        .fill_width()
    });
    assert_eq!(h.update(|s| s.hidden = 1), [""; 0]);
    assert_eq!(h.set_other(2), ["container"]);
    assert_eq!(h.update(|s| s.value = 1), ["container"]);
    h.size[0] = 200.;
    assert_eq!(h.settle(), ["container"]);
    assert_eq!(h.text("text"), "true 1 2");
}

#[test]
fn a_view_in_a_part_is_independent_and_cannot_be_the_view_itself() {
    struct Child(Rc<Cell<usize>>);
    impl View for Child {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            self.0.set(self.0.get() + 1);
            label("child")
        }
    }
    struct Parent(Entity<Child>, Option<Entity<Parent>>);
    impl View for Parent {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            cx.memo(self.1.is_some(), |this, _, _| {
                column()
                    .child(this.0.clone())
                    .children(this.1.clone().map(IntoElement::into_element))
            })
        }
    }
    let evaluations = Rc::new(Cell::new(0));
    let mut runtime = Runtime::new();
    let child = runtime.update(|cx| cx.new(|_| Child(evaluations.clone())));
    let root = runtime.update(|cx| cx.new(|_| Parent(child.clone(), None)));
    let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
    let mut prepare = |runtime: &mut Runtime| ui.prepare(runtime, [100., 100.], &mut FixedMeasure);
    prepare(&mut runtime).unwrap();
    runtime.update(|cx| root.update(cx, |_, _| {}));
    prepare(&mut runtime).unwrap();
    assert_eq!(evaluations.get(), 1);
    runtime.update(|cx| child.update(cx, |_, _| {}));
    prepare(&mut runtime).unwrap();
    assert_eq!(evaluations.get(), 2);
    runtime.update(|cx| root.update(cx, |s, _| s.1 = Some(root.clone())));
    let error = prepare(&mut runtime);
    assert!(matches!(error, Err(UiError::RecursiveComponent(_))));
    runtime.update(|cx| root.update(cx, |s, _| s.1 = None));
}

#[test]
fn a_failed_build_is_tried_again() {
    let _release = Release::new();
    let mut h = Harness::new(|state, cx| {
        cx.memo(state.value, |this, value, _| {
            assert_ne!(this.hidden, 1, "the build unwinds");
            let height = if this.hidden == 2 { f32::NAN } else { 20. };
            label(value.to_string()).key("text").height(height)
        })
    });
    let quiet = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    for hidden in [1, 2] {
        let value = hidden + 10;
        h.runtime.update(|cx| {
            h.root
                .update(cx, |s, _| (s.value, s.hidden) = (value, hidden));
        });
        let result = catch_unwind(AssertUnwindSafe(|| h.prepare()));
        assert!(!matches!(result, Ok(Ok(()))));
        // The value is the one that failed, but nothing was built for it.
        h.update(|s| s.hidden = 0);
        assert_eq!(h.text("text"), value.to_string());
    }
    std::panic::set_hook(quiet);
}

#[test]
fn a_part_is_laid_out_like_a_child_view() {
    struct Child;
    fn content() -> Element {
        column()
            .key("content")
            .fill_width()
            .height(40.)
            .child(label("some text"))
    }
    impl View for Child {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            content()
        }
    }
    struct Root(Entity<Child>, usize, bool);
    impl View for Root {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            let element = if self.2 {
                cx.memo((), |_, (), _| content())
            } else {
                self.0.clone().into_element()
            };
            let next = label("next").key("next");
            match self.1 {
                0 => row().child(element).child(next),
                1 => row().child(element.flex_grow(1.)).child(next),
                2 => row().height(100.).child(element.width(70.)).child(next),
                3 => column().child(element.fill_width()).child(next),
                4 => column().align_items(AlignItems::START).child(element),
                _ => stack().child(element.absolute().right(5.)).child(next),
            }
        }
    }
    let mut runtime = Runtime::new();
    let child = runtime.update(|cx| cx.new(|_| Child));
    for case in 0..6 {
        let mut bounds = [false, true].map(|part| {
            let root = runtime.update(|cx| cx.new(|_| Root(child.clone(), case, part)));
            let mut ui = Ui::new(&mut runtime, root).unwrap();
            ui.prepare(&mut runtime, [300., 200.], &mut FixedMeasure)
                .unwrap();
            ui.elements().map(|e| e.bounds).collect::<Vec<_>>()
        });
        let part = std::mem::take(&mut bounds[1]);
        assert_eq!(bounds[0], part, "case {case}");
    }
}

#[test]
fn changes_that_affect_every_view_build_parts_again() {
    let _release = Release::new();
    let view: Describe = |state, cx| {
        let dark = cx.theme() == Theme::dark();
        let part = cx.memo((), move |this, (), _| {
            this.built("part");
            label(dark.to_string()).key("text")
        });
        if state.value == 0 {
            part
        } else {
            // The part belongs to an evaluation that did not read the theme itself.
            cx.container_width(
                |_| (),
                move |_, (), cx| {
                    cx.memo((), move |this, (), _| {
                        this.built("part");
                        label(dark.to_string()).key("text")
                    })
                },
            )
        }
    };
    for value in [0, 1] {
        let mut h = Harness::new(view);
        h.update(|s| s.value = value);
        assert_eq!(h.text("text"), "true");
        h.ui.set_theme(Theme::light()).unwrap();
        assert_eq!(h.settle(), ["part"]);
        assert_eq!(h.text("text"), "false");
        // A hot reload and a new keymap. Other code can be behind an equal closure, so the
        // part waits for the container around it, and is built once.
        h.runtime.inner.invalidate_mounts();
        assert_eq!(count(&h.settle(), "part"), 1);
        assert_eq!(h.update(|_| {}), [""; 0]);
    }
}

#[cfg(feature = "devtools")]
#[test]
fn the_inspector_counts_builds() {
    let _release = Release::new();
    let mut h = Harness::new(|state, cx| column().child(part(state, cx).key("part")));
    h.update(|s| s.value = 1);
    h.update(|s| s.hidden = 1);
    let inspection = h.ui.inspect(None);
    let mut found = inspection
        .elements
        .iter()
        .filter(|e| e.part_builds.is_some());
    let element = found.next().unwrap();
    assert_eq!(element.key, Some("part".into()));
    assert_eq!(
        (element.part_builds, element.container_builds),
        (Some(2), None)
    );
    assert!(element.view.unwrap().ends_with("::State"));
    assert!(found.next().is_none());
}

/// Debug builds build a part anyway, and warn if that mattered.
#[cfg(debug_assertions)]
mod checks {
    use super::*;

    /// The lines of the parts warned about since the last call.
    fn warnings() -> Vec<u32> {
        let warned = super::super::WARNED.take();
        assert!(warned.iter().all(|at| at.file().ends_with("memo_tests.rs")));
        let mut lines: Vec<_> = warned.iter().map(|at| at.line()).collect();
        lines.sort_unstable();
        lines
    }
    /// How many parts are warned about after `hidden` changes and after a second change.
    fn after_hidden(view: Describe) -> [usize; 2] {
        warnings();
        let mut h = Harness::new(view);
        h.update(|_| {});
        h.frame(10);
        h.update(|_| {});
        assert_eq!(warnings(), [0; 0], "nothing changed");
        h.update(|s| s.hidden = 1);
        let first = warnings().len();
        h.update(|s| s.hidden = 2);
        [first, warnings().len()]
    }

    #[test]
    fn a_part_shows_what_its_value_lacks_and_warns_once() {
        for (index, view) in hosts().into_iter().enumerate() {
            warnings();
            let mut h = Harness::new(view);
            assert_eq!(count(&h.update(|_| {}), "part"), 1);
            assert_eq!(warnings(), [0; 0], "host {index}");
            // The second build tells whether the difference comes from the state.
            assert_eq!(count(&h.update(|s| s.hidden = 1), "part"), 2, "{index}");
            assert_eq!(h.text("text"), "0 1", "host {index}");
            assert_eq!(super::super::WARNED.with_borrow(|w| w.len()), 1);
            assert_eq!(count(&h.update(|s| s.hidden = 2), "part"), 1);
            assert_eq!(h.text("text"), "0 2", "host {index}");
            assert_eq!(warnings().len(), 1, "host {index}");
            // A new value explains any difference.
            h.update(|s| (s.value, s.hidden) = (1, 3));
            assert_eq!(warnings(), [0; 0], "host {index}");
        }
    }

    #[test]
    fn every_visible_difference_counts() {
        struct Save;
        impl Command for Save {}
        let views: [Describe; 16] = [
            |_, cx| cx.memo((), |this, (), _| column().width(this.hidden as f32)),
            |_, cx| cx.memo((), |this, (), _| button("a").disabled(this.hidden > 0)),
            |_, cx| {
                cx.memo((), |this, (), _| {
                    column().children((0..this.hidden).map(|_| column()))
                })
            },
            |_, cx| {
                cx.memo((), |this, (), _| {
                    stack().child(column()).child(if this.hidden > 0 {
                        label("a")
                    } else {
                        column()
                    })
                })
            },
            // The value of an inner part that shows it.
            |_, cx| {
                cx.memo((), |this, (), cx| {
                    cx.memo(this.hidden, |_, hidden, _| label(hidden.to_string()))
                })
            },
            // Something that a container in the part shows.
            |_, cx| {
                cx.memo((), |_, (), cx| {
                    cx.container_width(|_| (), |this, (), _| label(this.hidden.to_string()))
                })
            },
            // A new target, although the first frame looks the same.
            |_, cx| {
                cx.memo((), |this, (), cx| {
                    let transition = Transition::linear(Duration::from_millis(100));
                    let width = cx.animate("width", this.hidden as f32, transition);
                    column().width(width)
                })
            },
            // Plain data that does not paint.
            |_, cx| {
                cx.memo((), |this, (), _| {
                    column().child(popover([this.hidden as f32, 5.], label("a")))
                })
            },
            |_, cx| {
                cx.memo((), |this, (), _| {
                    let gap = this.hidden as f32;
                    column().child(popover([5., 5.], label("a")).gap(gap))
                })
            },
            |_, cx| {
                cx.memo((), |this, (), _| {
                    let cursors = [Cursor::Default, Cursor::Text, Cursor::Move];
                    column().cursor(cursors[this.hidden as usize])
                })
            },
            |_, cx| {
                cx.memo((), |this, (), _| {
                    let events = [PointerEvents::Auto, PointerEvents::None];
                    column().pointer_events(events[this.hidden.min(1) as usize])
                })
            },
            |_, cx| cx.memo((), |this, (), _| label("a").key(this.hidden)),
            |_, cx| {
                cx.memo((), |this, (), _| {
                    column().accessibility_label(this.hidden.to_string())
                })
            },
            |_, cx| {
                cx.memo((), |this, (), cx| {
                    let save = cx.command(Save, |_, _, _| {});
                    column().on_command(save.enabled(this.hidden == 0))
                })
            },
            |_, cx| {
                cx.memo((), |this, (), cx| {
                    let save = cx.command(Save, |_, _, _| {});
                    column().on_command(save.label(this.hidden.to_string()))
                })
            },
            // The text of a tooltip that is not open.
            |_, cx| {
                cx.memo((), |this, (), cx| {
                    tooltip(cx, label("a"), this.hidden.to_string())
                })
            },
        ];
        for (index, view) in views.into_iter().enumerate() {
            assert_eq!(after_hidden(view)[0], 1, "view {index}");
        }
    }

    struct Unequal;
    impl PartialEq for Unequal {
        fn eq(&self, _: &Self) -> bool {
            false
        }
    }
    impl CustomElement for Unequal {
        type State = ();
    }
    #[derive(PartialEq)]
    struct Samples(*const Cell<u32>, Rc<Cell<u32>>);
    impl CustomElement for Samples {
        type State = ();
    }
    thread_local! {
        /// Kept, so that every address is new.
        static NEW: RefCell<Vec<Rc<usize>>> = const { RefCell::new(Vec::new()) };
    }
    #[test]
    fn what_cannot_be_judged_does_not_warn() {
        let views: [Describe; 11] = [
            // Listeners.
            |state, cx| {
                let captured = state.hidden;
                cx.memo((), move |_, (), cx| {
                    button("a").on_click(cx.listener(move |this, _, _| this.value = captured))
                })
            },
            // Custom elements that never equal another, or only themselves.
            |_, cx| cx.memo((), |_, (), _| custom(Unequal)),
            |_, cx| {
                cx.memo((), |this, (), _| {
                    let samples = Rc::new(Cell::new(this.hidden));
                    custom(Samples(Rc::as_ptr(&samples), samples))
                })
            },
            // Values that follow the time.
            |state, cx| {
                let hidden = state.hidden;
                cx.memo((), move |_, (), cx| {
                    label(format!("{hidden} {:?}", cx.frame_time()))
                })
            },
            |_, cx| {
                cx.memo((), |this, (), cx| {
                    cx.request_animation_frame();
                    label(this.hidden.to_string())
                })
            },
            |_, cx| cx.memo((), |_, (), cx| spinner(cx)),
            // An image that each build creates.
            |_, cx| {
                cx.memo((), |_, (), _| {
                    image(Image::from_rgba8(1, 1, vec![0; 4]).unwrap())
                })
            },
            // An inner part whose value changes, but not its look.
            |_, cx| {
                cx.memo((), |this, (), cx| {
                    cx.memo(this.hidden, |_, _, _| label("same"))
                })
            },
            // Handles that each build creates, with everything else of a popover.
            |_, cx| {
                cx.memo((), |_, (), cx| {
                    let anchor = AnchorHandle::new();
                    column()
                        .child(tooltip(cx, label("a"), "tip").anchor_handle(anchor.clone()))
                        .child(popover(anchor, label("b")))
                        .accessibility_label("c")
                        .cursor(Cursor::Text)
                })
            },
            // A key that each build creates.
            |_, cx| {
                cx.memo((), |_, (), _| {
                    label("a").key(format!(
                        "{:p}",
                        Rc::as_ptr(&NEW.with(|new| {
                            let next = Rc::new(new.borrow().len());
                            new.borrow_mut().push(next.clone());
                            next
                        }))
                    ))
                })
            },
            // Children of stacks, whose retained style has a cell.
            |_, cx| {
                cx.memo((), |_, (), _| {
                    stack().child(stack().child(label("a"))).child(label("b"))
                })
            },
        ];
        for (index, view) in views.into_iter().enumerate() {
            assert_eq!(after_hidden(view), [0, 0], "view {index}");
        }
    }

    #[test]
    fn an_animation_in_flight_does_not_warn() {
        warnings();
        let mut h = Harness::new(|state, cx| {
            cx.memo(state.value, |_, value, cx| {
                let transition = Transition::linear(Duration::from_millis(100));
                let width = cx.animate("width", *value as f32, transition);
                column().key("bar").size(width, 10.)
            })
        });
        h.frame(0);
        h.update(|s| s.value = 100);
        for time in (10..150).step_by(20) {
            h.frame(time);
            h.update(|s| s.hidden += 1);
        }
        assert_eq!(h.element("bar").bounds.width, 100.);
        // The preference ends an animation between two frames.
        h.update(|s| s.value = 0);
        h.frame(200);
        h.runtime.set_reduce_motion(true);
        h.update(|s| s.hidden += 1);
        assert_eq!(warnings(), [0; 0]);
    }

    #[test]
    fn changes_from_elsewhere_do_not_warn() {
        warnings();
        let mut h = Harness::new(|state, cx| {
            let state = state.hidden;
            cx.memo((), move |_, (), cx| {
                cx.container_width(
                    |width| width as u32,
                    move |this, width, cx| {
                        let [_, height] = cx.window_size();
                        let other = *this.other.read(cx);
                        let dark = cx.theme() == Theme::dark();
                        let hidden = if state > 100 { "hidden" } else { "" };
                        label(format!("{width} {height} {other} {dark} {hidden}")).key("text")
                    },
                )
            })
            .fill_width()
        });
        // Each together with a change of the view.
        for step in 1..5 {
            let other = h.runtime.update(|cx| h.root.read(cx).other.clone());
            h.runtime.update(|cx| {
                h.root.update(cx, |s, _| s.hidden += 1);
                match step {
                    1 => other.update(cx, |other, _| *other += 1),
                    2 => h.size[0] += 10.,
                    3 => h.size[1] += 10.,
                    _ => {
                        h.ui.set_theme(Theme::light()).unwrap();
                    }
                }
            });
            h.settle();
            assert_eq!(warnings(), [0; 0], "step {step}");
        }
        assert_eq!(h.text("text"), "410 310 1 false ");
        h.update(|s| s.hidden = 200);
        assert_eq!(warnings().len(), 1);
    }
}

/// Everything that a view with parts and the same view without them read.
#[derive(Clone, Default)]
struct Model {
    parts: bool,
    count: u32,
    name: String,
    selected: Option<u32>,
    rows: Vec<u32>,
    narrow: bool,
    open: bool,
    scroll: ScrollHandle,
    shared: Option<Entity<u32>>,
    child: Option<Entity<Measured>>,
}
/// A view of its own that follows its width.
struct Measured;
impl View for Measured {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        width(cx)
    }
}
impl Model {
    /// A part, or the same content in an ordinary box that is laid out like one.
    fn part<K: PartialEq + 'static>(
        &self,
        cx: &mut ViewContext<'_, Self>,
        value: K,
        build: impl Fn(&Self, &K, &mut ViewContext<'_, Self>) -> Element + 'static,
    ) -> Element {
        if self.parts {
            cx.memo(value, build)
        } else {
            column().child(build(self, &value, cx))
        }
    }
    /// Containers and parts in each other.
    fn mixed(&self, cx: &mut ViewContext<'_, Self>) -> Element {
        let last = self.rows.len().checked_sub(1);
        let value = (last, last.map(|last| self.rows[last]));
        let row = self.part(cx, value, |this, (last, _), cx| {
            let shared = *this.shared.as_ref().unwrap().read(cx);
            // Out of bounds if an old value meets the new rows.
            let row = last.map(|last| this.rows[last]);
            column()
                .fill_width()
                .child(label(format!("{row:?} {shared}")))
                .child(width(cx))
        });
        let child = self.child.clone().unwrap().into_element();
        column()
            .fill_width()
            .child(row.fill_width())
            .child(child.fill_width())
    }
}
impl View for Model {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let header = self.part(cx, (self.count / 3, self.name.clone()), |this, v, cx| {
            let shared = *this.shared.as_ref().unwrap().read(cx);
            row()
                .gap(4.)
                .child(label(format!("{} {shared}", v.0)))
                .child(text_input(v.1.clone()).key("name"))
        });
        let rows = self.rows.iter().map(|&row| {
            let value = (row, self.selected == Some(row));
            self.part(cx, value, |_, (row, selected), _| {
                button(format!("Row {row}")).list_row(*selected)
            })
            .key(row)
        });
        let rows = column().children(rows.collect::<Vec<_>>());
        let list = self.part(cx, (self.rows.len(), self.selected), |this, _, cx| {
            virtual_list(this.rows.len() * 10, 20., &this.scroll, cx, |row| {
                label(format!("{row} {:?}", this.selected)).key(row)
            })
            .height(60.)
            .into_element()
        });
        let nested = self.part(
            cx,
            (self.count, self.open, self.selected, self.narrow),
            |this, _, cx| {
                let inner = this.part(cx, (this.open, this.selected), |this, _, cx| {
                    let selected = this.selected;
                    let content = cx.container_width(
                        |width| width < 200.,
                        move |_, narrow, _| label(format!("{narrow} {selected:?}")),
                    );
                    if this.open {
                        column()
                            .child(content)
                            .child(popover([5., 5.], label(format!("{selected:?}"))))
                    } else {
                        content
                    }
                });
                let root = if this.narrow {
                    column().width(150.)
                } else {
                    column().fill_width()
                };
                root.child(label(this.count.to_string()))
                    .child(inner.fill_width())
            },
        );
        // Hidden at times, also while what it shows changes.
        let hidden = self.count % 4 == 3;
        let mixed = cx.container_width(|width| width < 300., |this, _, cx| this.mixed(cx));
        let mixed = mixed.layout(|s| {
            if hidden {
                s.display = taffy::Display::None;
            }
        });
        let before = self.open.then(|| label("open"));
        column()
            .fill_width()
            .child(header)
            .children(before)
            .child(rows)
            .child(list.fill_width())
            .child(nested.fill_width())
            .child(mixed)
    }
}

struct Random(u64);
impl Random {
    fn below(&mut self, end: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % end
    }
}
/// What a painter gets, apart from identities.
fn snapshot(ui: &Ui) -> Vec<String> {
    let line = |e: ElementInfo<'_>| {
        // A part is a component, and its box without parts is a column.
        let kind = match e.kind {
            ElementType::Component => ElementType::Column,
            kind => kind,
        };
        format!(
            "{:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
            kind,
            e.key,
            e.bounds,
            e.clip_bounds,
            e.text,
            e.paint,
            e.scroll_offset,
            e.viewport_overlay,
            e.disabled
        )
    };
    ui.elements().map(line).collect()
}
#[test]
fn a_view_with_parts_shows_the_same_as_one_without() {
    let seeds = 30_u64;
    for (checked, seed) in [false, true]
        .into_iter()
        .flat_map(|c| (1..=seeds).map(move |s| (c, s)))
    {
        let _release = (!checked).then(Release::new);
        #[cfg(debug_assertions)]
        super::WARNED.take();
        let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut runtime = Runtime::new();
        let shared = runtime.update(|cx| cx.new(|_| 0));
        let child = runtime.update(|cx| cx.new(|_| Measured));
        let mut size = [400., 500.];
        let mut views = [false, true].map(|parts| {
            let model = Model {
                parts,
                rows: vec![0, 1, 2],
                shared: Some(shared.clone()),
                child: Some(child.clone()),
                // Each has its own offset.
                scroll: ScrollHandle::new(),
                ..Model::default()
            };
            let root = runtime.update(|cx| cx.new(|_| model));
            let ui = Ui::new(&mut runtime, root.clone()).unwrap();
            (root, ui)
        });
        for step in 0..40 {
            for _ in 0..=random.below(2) {
                let (kind, n) = (random.below(11), random.below(6) as u32);
                for (root, ui) in &mut views {
                    let mut change = |f: &dyn Fn(&mut Model)| {
                        runtime.update(|cx| root.update(cx, |model, _| f(model)));
                    };
                    match kind {
                        0 | 1 => change(&|m| m.count += 1),
                        2 => change(&|m| m.name = format!("name {n}")),
                        3 => change(&|m| m.selected = (n > 0).then_some(n)),
                        4 => change(&|m| match m.rows.iter().position(|row| *row == n) {
                            Some(at) => _ = m.rows.remove(at),
                            None => m.rows.insert(0, n),
                        }),
                        5 => change(&|m| m.rows.reverse()),
                        6 => change(&|m| m.narrow = !m.narrow),
                        7 => change(&|m| m.open = !m.open),
                        8 => {
                            let list = ui.elements().find(|e| e.scroll_range[1] > 0.);
                            if let Some(bounds) = list.map(|e| e.bounds) {
                                let at = [bounds.x + 5., bounds.y + 5.];
                                ui.scroll(at, [0., n as f32 * 9. - 20.]).unwrap();
                            }
                        }
                        9 => {
                            let theme = if n % 2 == 0 {
                                Theme::light()
                            } else {
                                Theme::dark()
                            };
                            ui.set_theme(theme).unwrap();
                        }
                        _ => size[0] = 250. + n as f32 * 30.,
                    }
                }
                if kind == 10 && n > 3 {
                    runtime.update(|cx| shared.update(cx, |shared, _| *shared += 1));
                }
            }
            let [without, with] = [0, 1].map(|index| {
                let ui = &mut views[index].1;
                ui.prepare(&mut runtime, size, &mut FixedMeasure).unwrap();
                snapshot(ui)
            });
            assert_eq!(without, with, "seed {seed}, step {step}");
            // The same view in a new tree, which has nothing old to keep.
            let (root, ui) = &views[1];
            let mut new = Ui::new(&mut runtime, root.clone()).unwrap();
            new.set_theme(ui.theme().clone()).unwrap();
            new.prepare(&mut runtime, size, &mut FixedMeasure).unwrap();
            let list = ui.elements().find(|e| e.scroll_range[1] > 0.);
            if let Some((bounds, offset)) = list.map(|e| (e.bounds, e.scroll_offset)) {
                new.scroll([bounds.x + 5., bounds.y + 5.], offset).unwrap();
                new.prepare(&mut runtime, size, &mut FixedMeasure).unwrap();
            }
            assert_eq!(with, snapshot(&new), "new tree, seed {seed}, step {step}");
        }
        #[cfg(debug_assertions)]
        assert!(super::WARNED.with_borrow(|warned| warned.is_empty()));
        let compared = [0, 1].map(|index| views[index].1.stats().reused_nodes);
        assert!(checked || compared[1] < compared[0], "{compared:?}");
    }
}
