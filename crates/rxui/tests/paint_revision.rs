//! `Ui::paint_revision` must change whenever the pixels do, or a host that leaves out
//! unchanged frames keeps old ones on the screen.
#[allow(dead_code)]
#[path = "../examples/gallery.rs"]
mod gallery;

use rxui::drawing::GraphicsContext;
use rxui::{
    KeyEvent, KeyboardKey, Modifiers, PhysicalKey, PointerButton, PointerEvent, TestUi,
    TextInputEvent,
};
use std::time::Duration;

const FONT: &[u8] = include_bytes!("fonts/SourceSans3-Regular.otf");
const SIZE: [u32; 2] = [1100, 860];
const SEEDS: u64 = 8;
const STEPS: usize = 150;

/// A small deterministic generator, so a failing step can be repeated.
struct Random(u64);
impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
}

fn act(test: &mut TestUi<gallery::Gallery>, random: &mut Random, at: &mut [f32; 2]) -> String {
    let press = |position| PointerEvent::Down {
        position,
        button: PointerButton::Primary,
        modifiers: Modifiers::default(),
    };
    let release = |position| PointerEvent::Up {
        position,
        button: PointerButton::Primary,
        modifiers: Modifiers::default(),
    };
    match random.below(16) {
        0..=4 => {
            // Small steps often stay in one element.
            let near = random.below(3) == 0;
            for (v, size) in at.iter_mut().zip(SIZE) {
                *v = if near {
                    (*v + random.below(9) as f32 - 4.).clamp(0., size as f32)
                } else {
                    random.below(size.into()) as f32
                };
            }
            let _ = test.pointer(PointerEvent::Moved(*at));
            format!("move to {at:?}")
        }
        5 | 6 => {
            let _ = test.pointer(press(*at));
            format!("press at {at:?}")
        }
        7..=9 => {
            let _ = test.pointer(release(*at));
            format!("release at {at:?}")
        }
        10 => {
            let lines = random.below(5) as f32 - 2.;
            let _ = test.wheel(*at, [0., lines * 40.]);
            format!("scroll {lines} at {at:?}")
        }
        11 | 12 => {
            let keys = [
                KeyboardKey::Tab,
                KeyboardKey::Tab,
                KeyboardKey::ArrowDown,
                KeyboardKey::ArrowRight,
                KeyboardKey::Enter,
                KeyboardKey::Space,
                KeyboardKey::Escape,
            ];
            let key = keys[random.below(keys.len() as u64) as usize].clone();
            for pressed in [true, false] {
                let _ = test.key(KeyEvent {
                    key: key.clone(),
                    physical_key: PhysicalKey::Unidentified,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::default(),
                });
            }
            format!("{key:?}")
        }
        13 => {
            let event = match random.below(5) {
                0 => TextInputEvent::Backspace,
                1 => TextInputEvent::SelectAll,
                2 => TextInputEvent::Undo,
                3 => TextInputEvent::CancelComposition,
                _ => TextInputEvent::Insert("a".into()),
            };
            let name = format!("{event:?}");
            let _ = test.text_input(event);
            name
        }
        14 => {
            let on = random.below(2) == 0;
            test.parts().1.set_caret_visible(on);
            format!("caret {on}")
        }
        _ => {
            let on = random.below(12) != 0;
            test.parts().1.set_active(on);
            format!("active {on}")
        }
    }
}

/// Steps that changed nothing, and steps that changed the revision but no pixel.
fn walk(graphics: &GraphicsContext, seed: u64) -> [usize; 2] {
    let mut test = TestUi::new(graphics, SIZE, gallery::Gallery::default()).unwrap();
    test.painter_mut().register_font(FONT).unwrap();
    let mut random = Random(0x9e37_79b9_7f4a_7c15 ^ seed);
    let (mut at, mut time) = ([300.; 2], Duration::ZERO);
    let mut pixels = test.render().unwrap();
    let mut revision = test.parts().1.paint_revision();
    let (mut same, mut repainted) = (0, 0);
    for step in 0..STEPS {
        let action = act(&mut test, &mut random, &mut at);
        // The test has no host that applies the theme.
        let theme = test.read(gallery::Gallery::theme);
        if *test.ui().theme() != theme {
            test.parts().1.set_theme(theme).unwrap();
        }
        time += Duration::from_millis(random.below(120));
        test.runtime().begin_frame(time);
        test.settle().unwrap();
        let next = test.render().unwrap();
        let now = test.parts().1.paint_revision();
        let differ = pixels
            .chunks(4)
            .zip(next.chunks(4))
            .position(|(a, b)| a != b);
        match differ {
            Some(pixel) if now == revision => {
                let width = SIZE[0] as usize;
                let at = [pixel % width, pixel / width];
                panic!("seed {seed}, step {step}: {action} changed pixel {at:?}");
            }
            None if now == revision => same += 1,
            None => repainted += 1,
            Some(_) => {}
        }
        (pixels, revision) = (next, now);
    }
    [same, repainted]
}

#[test]
#[ignore = "requires a native GPU; run with --all-features -- --ignored"]
fn an_unchanged_paint_revision_means_unchanged_pixels() {
    let graphics = &pollster::block_on(GraphicsContext::headless()).unwrap();
    std::thread::scope(|threads| {
        let walks: Vec<_> = (1..=SEEDS)
            .map(|seed| threads.spawn(move || walk(graphics, seed)))
            .collect();
        for walk in walks {
            let [same, repainted] = walk.join().unwrap();
            println!("of {STEPS} steps {same} unchanged, {repainted} repainted needlessly");
            assert!((STEPS / 10..STEPS * 9 / 10).contains(&same));
        }
    });
}
