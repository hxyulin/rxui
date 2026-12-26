//! Plays the person, without a window. `RXUI_HANDS_PICTURES=folder` also draws each step.
use super::*;
use rxui::{
    ColorScheme, Find, Key, Role, SystemState, TestUi, WheelPhase,
    render::{engine::Engine, text::TextEngine},
};
use std::{path::PathBuf, time::Duration};

const SIZE: [f32; 2] = [980., 680.];

fn start(steps: &[Step]) -> TestUi<Tour> {
    let tour = Tour::start(steps.to_vec(), false, Rc::new(Record::default()));
    TestUi::of(&tour, SIZE)
}
fn file<E: TextEngine>(t: &TestUi<Tour, E>) -> String {
    t.read(|tour| tour.record.text())
}
#[track_caller]
fn has_seen(t: &TestUi<Tour>, name: &str) {
    let text = file(t);
    assert!(text.contains(&format!("seen {name}:")), "{name} in {text}");
}
fn set_system(t: &mut TestUi<Tour, impl TextEngine>, scheme: ColorScheme, reduce_motion: bool) {
    t.set_system(SystemState {
        color_scheme: Some(scheme),
        reduce_motion,
        ..SystemState::default()
    });
}

#[test]
fn each_answer_opens_the_next_step_and_is_in_the_file() {
    let mut t = start(Step::ALL);
    for (at, step) in Step::ALL.iter().copied().enumerate() {
        assert!(t.has(step.title()));
        assert!(t.has(&format!("{} of {}", at + 1, Step::ALL.len())));
        assert_eq!(t.unnamed(), []);
        assert_eq!(t.warnings(), []);
        if step == Step::Docking {
            t.click((Role::TextInput, "What does not work?"));
            t.write("the preview flickers");
            t.click("Does not work");
        } else {
            t.click(if step == Step::Voice { "Skip" } else { "Works" });
        }
    }
    let text = file(&t);
    assert!(
        text.contains("answer dock: fails 0s the preview flickers"),
        "{text}"
    );
    assert!(text.contains("answer voice: skipped 0s"), "{text}");
    assert!(text.contains("not seen quit dock-quit"), "{text}");
    assert!(text.ends_with("finished"), "{text}");
    assert!(t.has("the preview flickers"));
    t.click("Finish");
    assert!(t.has_quit());
}
#[test]
fn a_new_start_goes_on_with_the_same_file() {
    let base = std::env::var_os("RAMTMP").map_or_else(std::env::temp_dir, PathBuf::from);
    let path = base.join(format!("rxui-hands-{}.txt", std::process::id()));
    let open = || Rc::new(Record::open(Some(path.clone())).unwrap());
    let steps = [Step::Looks, Step::Closing, Step::Voice];
    let mut t = TestUi::of(&Tour::start(steps.to_vec(), false, open()), SIZE);
    t.click("Works");
    t.request_close();
    t.click("Cancel");
    assert!(!t.request_quit());
    t.click("Discard");
    assert!(t.has_quit());
    drop(t);
    let t = TestUi::of(&Tour::start(steps.to_vec(), false, open()), SIZE);
    assert!(t.has("2 of 3"));
    let text = file(&t);
    assert!(text.contains("seen quit button: the window asked"));
    assert!(text.contains("seen quit again:"));
    // It still knows the first one, so it does not write it again.
    assert_eq!(text.matches("seen quit button").count(), 1);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn scrolling_marks_what_it_sees() {
    let mut t = start(&[Step::Scrolling]);
    let Some(Page::Scrolling(page)) = t.read(|tour| tour.page.get()) else {
        panic!("another step is open");
    };
    let tell = |phase, is_above_small| page.update(|page, _| page.step(phase, is_above_small));
    // Beside the small list.
    let [x, y, ..] = t.find(Find::key("sheet")).rect;
    let mut beside = |by: [f32; 2]| {
        t.window().pointer_moved([x + 20., y + 20.]);
        assert!(t.window().wheel(by));
        t.window().end_wheel();
        t.settle();
    };
    beside([60., 0.]);
    beside([0., 60.]);
    tell(WheelPhase::Momentum, false);
    tell(WheelPhase::Began, false);
    beside([0., -5.]);
    (0..6).for_each(|_| tell(WheelPhase::Changed, true));
    // The test cannot hold a gesture, so the steps at the end only come from here.
    tell(WheelPhase::Began, true);
    t.scroll(Find::key("small"), [0., 2000.]);
    (0..6).for_each(|_| tell(WheelPhase::Changed, true));
    for name in ["both", "momentum", "crosses", "stays"] {
        has_seen(&t, &format!("scroll {name}"));
    }
    std::thread::sleep(Duration::from_millis(450));
    t.hover(Find::key("list"));
    let list = t.find(Find::key("list")).rect;
    t.click_at([list[0] + list[2] - 4., list[1] + list[3] - 20.]);
    has_seen(&t, "scroll thumb");
    assert!(!file(&t).contains("wrong"), "{}", file(&t));
}
#[test]
fn a_panel_goes_to_the_second_window_and_back() {
    let mut t = start(&[Step::Docking, Step::Looks]);
    let [first, second] = t.windows()[..] else {
        panic!("the second window is open");
    };
    t.click((Role::TextInput, "Write a word"));
    t.write("kept");
    t.click("Count");
    t.grab((Role::Tab, "Note"));
    let log = t.find("Nothing happened").center();
    t.drag_to((first, [log[0], log[1] + 160.]));
    assert!(t.release());
    has_seen(&t, "dock inside");
    t.grab((Role::Tab, "Note"));
    t.switch_to(second);
    t.drag_over("No parts");
    assert!(t.release());
    assert!(t.has("kept"));
    has_seen(&t, "dock outside");
    t.switch_to(first);
    assert!(t.drop_files(&["/private/plan.pdf"], "Right"));
    assert!(t.has("plan.pdf"));
    has_seen(&t, "dock file");
    // The name is nobody's business.
    assert!(!file(&t).contains("plan.pdf"));
    // The second window can go, and its panels come here. A panel can have another one.
    t.close(second);
    assert!(t.has((Role::Tab, "Parts")));
    t.grab((Role::Tab, "Parts"));
    t.drag_outside();
    t.release();
    assert_eq!(t.windows().len(), 2);
    t.click("Works");
    assert_eq!(t.windows().len(), 1);
}
#[test]
fn text_marks_accents_undo_and_pasting() {
    let mut t = start(&[Step::Writing]);
    t.click(Role::TextArea);
    t.write("é");
    has_seen(&t, "text accent");
    t.write(" word");
    assert!(!file(&t).contains("text undo"));
    t.key(Key::Char('z').with_command());
    has_seen(&t, "text undo");
    assert!(!file(&t).contains("text paste"));
    t.copy("from elsewhere");
    t.key(Key::Char('v').with_command());
    has_seen(&t, "text paste");
    // One drag from the first city to the second one.
    let [x, y, ..] = t.find("Bergen 4.2 °C").rect;
    let [_, _, width, height] = t.find("Lisbon 17.9 °C").rect;
    t.window().pointer_moved([x + 1., y + height / 2.]);
    t.window().pointer_pressed(rxui::PointerButton::Primary);
    t.settle();
    t.window().pointer_moved([x + width, y + height * 1.5 + 6.]);
    t.settle();
    t.window().pointer_released(rxui::PointerButton::Primary);
    t.key(Key::Char('c').with_command());
    assert_eq!(t.clipboard().unwrap(), writing::CITIES.join("\n"));
    t.click(Role::TextArea);
    t.key(Key::Char('v').with_command());
    has_seen(&t, "text cities");
    t.write("日");
    has_seen(&t, "text method");
}
#[test]
fn each_way_to_quit_asks() {
    let mut t = start(&[Step::Closing]);
    t.choose_menu("Open…");
    t.choose_files(["/private/plan.pdf"]);
    has_seen(&t, "quit menu");
    t.click("Open a panel");
    assert_eq!(t.windows().len(), 2);
    t.click("Open a panel");
    assert_eq!(t.windows().len(), 2);
    for name in ["quit menu-quit", "quit dock-quit"] {
        assert!(!t.request_quit());
        has_seen(&t, name);
        t.click("Cancel");
    }
    assert!(!t.request_close());
    has_seen(&t, "quit button");
    t.key(Key::Enter);
    assert!(!t.has("Discard"));
    t.request_quit();
    t.click("Discard");
    assert!(t.has_quit());
}
#[test]
fn colors_sizes_and_movement_follow() {
    let mut t = start(&[Step::Looks, Step::Motion]);
    set_system(&mut t, ColorScheme::Light, false);
    set_system(&mut t, ColorScheme::Dark, false);
    has_seen(&t, "look system");
    for look in ["Light", "Dark", "High contrast"] {
        t.click((Role::Button, look));
    }
    has_seen(&t, "look colors");
    let height = t.find((Role::Button, "Works")).rect[3];
    t.click("Compact");
    has_seen(&t, "look sizes");
    assert!(t.find((Role::Button, "Works")).rect[3] < height);
    t.click("Works");
    assert_eq!(t.find((Role::Button, "Works")).rect[3], height);
    t.advance(Duration::from_millis(1200));
    set_system(&mut t, ColorScheme::Dark, true);
    has_seen(&t, "motion less");
    set_system(&mut t, ColorScheme::Dark, false);
    has_seen(&t, "motion more");
    t.advance(Duration::from_secs(5));
}
#[test]
fn tab_goes_through_the_page_for_voice_over() {
    let mut t = start(&[Step::Motion, Step::Voice]);
    t.click("Works");
    t.key(Key::Tab);
    assert_eq!(t.focused().unwrap().name, "Save");
    t.key(Key::Char(' '));
    assert!(t.has("Saved one file"));
    t.key(Key::Tab);
    assert_eq!(t.focused().unwrap().role, Role::CheckBox);
    t.key(Key::Char(' '));
    t.key(Key::Tab);
    assert_eq!(t.focused().unwrap().name, "Your name");
    t.write("a");
    t.key(Key::Tab);
    assert_eq!(t.focused().unwrap().name, "Cities");
    t.key(Key::Down);
    for name in ["button", "checkbox", "input", "list"] {
        has_seen(&t, &format!("voice {name}"));
    }
}

#[test]
fn the_short_tour_has_a_few_things_for_each_step() {
    let steps = vec![Step::Scrolling, Step::Docking, Step::Motion];
    let mut t = TestUi::of(&Tour::start(steps, true, Rc::default()), SIZE);
    for count in [3, 1, 1] {
        let page = t.read(|tour| tour.page.get()).unwrap();
        assert_eq!(t.read(|tour| tour.checks(&page).len()), count);
        t.click("Works");
    }
    assert!(!file(&t).contains("not seen dock file"));
}

#[test]
fn pictures() {
    let Some(folder) = std::env::var_os("RXUI_HANDS_PICTURES").map(PathBuf::from) else {
        return;
    };
    for scheme in [ColorScheme::Light, ColorScheme::Dark] {
        let mut engine = Engine::new();
        engine.load_system_fonts();
        let tour = Tour::start(Step::ALL.to_vec(), false, Rc::new(Record::default()));
        let mut t = TestUi::with_engine(&tour, SIZE, engine);
        set_system(&mut t, scheme, false);
        let save = |t: &mut TestUi<Tour, Engine>, name: &str| {
            let picture = t.picture(1.5);
            let name = format!("{scheme:?}-{name}.png").to_lowercase();
            let file = std::fs::File::create(folder.join(name)).unwrap();
            let mut encoder = png::Encoder::new(file, picture.size[0], picture.size[1]);
            encoder.set_color(png::ColorType::Rgba);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&picture.pixels).unwrap();
        };
        for (at, step) in Step::ALL.iter().copied().enumerate() {
            let name = format!("{}-{}", at + 1, step.name());
            match step {
                Step::Scrolling => {
                    t.scroll(Find::key("list"), [0., 300.]);
                    t.scroll(Find::key("sheet"), [60., 50.]);
                }
                Step::Docking => {
                    let second = t.windows()[1];
                    t.switch_to(second);
                    save(&mut t, "2-dock-second");
                    let first = t.windows()[0];
                    t.switch_to(first);
                    t.grab((Role::Tab, "Note"));
                    t.drag_over("Nothing happened");
                    save(&mut t, "2-dock-drag");
                    t.release();
                    t.drop_files(&["/tmp/Plan of the year.pdf"], "Right");
                }
                Step::Closing => {
                    t.request_quit();
                    save(&mut t, "4-quit-question");
                    t.click("Cancel");
                    t.click("Open a panel");
                    let panel = t.windows()[1];
                    t.switch_to(panel);
                    save(&mut t, "4-quit-panel");
                    let first = t.windows()[0];
                    t.switch_to(first);
                }
                Step::Looks => {
                    t.click((Role::Button, "High contrast"));
                    save(&mut t, "5-look-high-contrast");
                    t.click((Role::Button, "System"));
                    t.click("Compact");
                    save(&mut t, "5-look-compact");
                    t.click("Balanced");
                }
                Step::Motion => {
                    t.advance(Duration::from_millis(1300));
                    save(&mut t, "6-motion-middle");
                    t.advance(Duration::from_millis(700));
                }
                #[cfg(windows)]
                Step::Window => {}
                Step::Voice => {
                    t.click((Role::Button, "Save"));
                    t.click("Wrap lines");
                    t.click("Lisbon");
                }
                Step::Writing => {}
            }
            save(&mut t, &name);
            if step == Step::Docking {
                t.click((Role::TextInput, "What does not work?"));
                t.write("The preview flickers above the second window");
                t.click("Does not work");
            } else {
                t.click((Role::Button, "Works"));
            }
        }
        save(&mut t, "8-end");
    }
}
