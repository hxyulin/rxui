//! What the text system of macOS asks the view of a window, and what it changes.
//!
//! This calls the methods of the view as input methods, press and hold, and the emoji picker do. It
//! needs the main thread and a window of winit, which stays hidden. The program does not appear in
//! the Dock and never becomes active.
#[cfg(not(all(target_os = "macos", feature = "native")))]
fn main() {}

#[cfg(all(target_os = "macos", feature = "native"))]
#[path = "../src/host/macos/text_view.rs"]
#[allow(dead_code)]
mod text_view;

#[cfg(all(target_os = "macos", feature = "native"))]
fn main() {
    macos::main();
}

#[cfg(all(target_os = "macos", feature = "native"))]
mod macos {
    #![allow(unsafe_code)]
    use super::text_view::{Answers, Edit, TextView};
    use objc2::{msg_send, rc::Retained, runtime::AnyObject, sel};
    use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType, NSView};
    use objc2_foundation::{
        NSAttributedString, NSNotFound, NSPoint, NSRange, NSRect, NSSize, NSString,
    };
    use std::{cell::Cell, ops::Range, rc::Rc};
    use winit::{
        application::ApplicationHandler,
        event::{Ime, WindowEvent},
        event_loop::{ActiveEventLoop, EventLoop},
        platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS as _},
        raw_window_handle::{HasWindowHandle as _, RawWindowHandle},
        window::{Window, WindowId},
    };

    /// "🦀 cafe" with the caret at the end. A unit is 10 wide, and the text is at 20, 30.
    struct Known {
        composition: Option<Range<usize>>,
        selection: Range<usize>,
    }
    const TEXT: &str = "🦀 cafe";
    fn unit(units: usize) -> usize {
        let mut left = units;
        let mut chars = TEXT.char_indices();
        chars
            .find_map(|(at, c)| {
                let found = (left < c.len_utf16()).then_some(at);
                left = left.saturating_sub(c.len_utf16());
                found
            })
            .unwrap_or(TEXT.len())
    }
    impl Answers for Known {
        fn selection(&self) -> Range<usize> {
            self.selection.clone()
        }
        fn composition(&self) -> Option<Range<usize>> {
            self.composition.clone()
        }
        fn text(&self, range: Range<usize>) -> Option<(String, Range<usize>)> {
            let bytes = self.bytes(range.clone());
            Some((TEXT[bytes].to_owned(), range.start..range.end.min(7)))
        }
        fn rect(&self, range: Range<usize>) -> [f64; 4] {
            [
                20. + range.start as f64 * 10.,
                30.,
                range.len() as f64 * 10.,
                16.,
            ]
        }
        fn position(&self, [x, _]: [f64; 2]) -> Option<usize> {
            Some(((x - 20.) / 10.).round() as usize)
        }
        fn bytes(&self, range: Range<usize>) -> Range<usize> {
            unit(range.start)..unit(range.end)
        }
    }
    fn known(composition: Option<Range<usize>>) -> Option<Box<dyn Answers>> {
        Some(Box::new(Known {
            composition,
            selection: 7..7,
        }))
    }
    const NOWHERE: NSRange = NSRange {
        location: NSNotFound as usize,
        length: 0,
    };

    pub fn main() {
        let mut builder = EventLoop::builder();
        builder
            .with_activation_policy(ActivationPolicy::Prohibited)
            .with_default_menu(false);
        let mut test = Test::default();
        builder.build().unwrap().run_app(&mut test).unwrap();
        assert!(test.is_done);
        println!("ok");
    }
    #[derive(Default)]
    struct Test {
        native: Option<Window>,
        text: Option<TextView>,
        view: Option<Retained<NSView>>,
        wakes: Rc<Cell<u32>>,
        events: Vec<String>,
        step: usize,
        is_done: bool,
    }
    impl ApplicationHandler for Test {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            let attributes = Window::default_attributes().with_visible(false);
            let native = event_loop.create_window(attributes).unwrap();
            let RawWindowHandle::AppKit(handle) = native.window_handle().unwrap().as_raw() else {
                unreachable!("macOS has no other windows");
            };
            // SAFETY: The window lives, and has this view.
            let view: Retained<NSView> =
                unsafe { Retained::retain(handle.ns_view.as_ptr().cast()) }.unwrap();
            let wakes = self.wakes.clone();
            self.text = Some(TextView::new(&view, move || wakes.set(wakes.get() + 1)));
            native.set_ime_allowed(true);
            self.answers(&view);
            (self.native, self.view) = (Some(native), Some(view));
        }
        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
            match event {
                WindowEvent::Ime(Ime::Enabled | Ime::Disabled) => {}
                WindowEvent::Ime(event) => self.events.push(format!("{event:?}")),
                WindowEvent::KeyboardInput { event, .. } => {
                    let text = self.text.as_ref().unwrap();
                    self.events.push(format!(
                        "key {:?} {} {}",
                        event.logical_key.to_text(),
                        event.repeat,
                        text.keeps_key(event.repeat)
                    ));
                }
                _ => {}
            }
        }
        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            // macOS can end one more turn after `exit`.
            if self.is_done {
                return;
            }
            // Events of winit come after the handler that caused them.
            self.step += 1;
            self.run(self.step);
            if self.is_done {
                event_loop.exit();
            } else {
                event_loop.set_control_flow(winit::event_loop::ControlFlow::Poll);
            }
        }
    }
    fn insert(view: &NSView, text: &str, range: NSRange) {
        let text = NSString::from_str(text);
        // SAFETY: All views of winit have this method, and these are its types.
        unsafe { msg_send![view, insertText: &*text, replacementRange: range] }
    }
    fn mark(view: &NSView, text: &str, range: NSRange) {
        let text = NSString::from_str(text);
        let selection = NSRange::new(text.length(), 0);
        // SAFETY: As above.
        unsafe {
            msg_send![view, setMarkedText: &*text, selectedRange: selection, replacementRange: range]
        }
    }
    impl Test {
        fn answers(&self, view: &NSView) {
            let text = self.text.as_ref().unwrap();
            let ask_range = |marked: bool| -> NSRange {
                // SAFETY: As above.
                unsafe {
                    match marked {
                        true => msg_send![view, markedRange],
                        false => msg_send![view, selectedRange],
                    }
                }
            };
            assert_eq!(ask_range(false), NOWHERE);
            text.set(known(None));
            assert_eq!(
                (ask_range(false), ask_range(true)),
                (NSRange::new(7, 0), NOWHERE)
            );
            text.set(known(Some(3..5)));
            assert_eq!(ask_range(true), NSRange::new(3, 2));
            text.set(known(None));

            let mut actual = NOWHERE;
            let range = NSRange::new(0, 3);
            // SAFETY: As above. The place for the range lives.
            let found: Option<Retained<NSAttributedString>> = unsafe {
                msg_send![
                    view,
                    attributedSubstringForProposedRange: range,
                    actualRange: &raw mut actual,
                ]
            };
            assert_eq!(found.unwrap().string().to_string(), "🦀 ");
            assert_eq!(actual, range);
            // SAFETY: As above.
            let rect: NSRect = unsafe {
                msg_send![
                    view,
                    firstRectForCharacterRange: NSRange::new(3, 2),
                    actualRange: std::ptr::null_mut::<NSRange>(),
                ]
            };
            assert_eq!(rect.size, NSSize::new(20., 16.));
            let window = view.window().unwrap();
            let expected = NSRect::new(NSPoint::new(50., 30.), rect.size);
            let expected = window.convertRectToScreen(view.convertRect_toView(expected, None));
            assert_eq!(rect, expected);
            // The point is on the screen.
            // SAFETY: As above.
            let index: usize = unsafe { msg_send![view, characterIndexForPoint: rect.origin] };
            assert_eq!(index, 3);
            // The methods of other systems still reach the view.
            // SAFETY: As above.
            let _: () = unsafe { msg_send![view, doCommandBySelector: sel!(insertNewline:)] };
        }
        fn edits(&self) -> Vec<Edit> {
            self.text.as_ref().unwrap().take_edits()
        }
        fn press(&self, letter: &str, code: u16, repeats: bool) {
            let native = self.view.as_ref().unwrap().window().unwrap();
            let letter = NSString::from_str(letter);
            let event =
                NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                    NSEventType::KeyDown,
                    NSPoint::ZERO,
                    NSEventModifierFlags::empty(),
                    0.,
                    native.windowNumber(),
                    None,
                    &letter,
                    &letter,
                    repeats,
                    code,
                );
            let view = self.view.as_ref().unwrap();
            // SAFETY: As above.
            let _: () = unsafe {
                msg_send![
                    &**view,
                    performSelector: sel!(keyDown:),
                    withObject: &*event.unwrap(),
                    afterDelay: 0_f64,
                ]
            };
        }
        fn run(&mut self, step: usize) {
            let view = self.view.clone().unwrap();
            let events = std::mem::take(&mut self.events);
            match step {
                // The emoji picker and dictation write without a key.
                1 => {
                    insert(&view, "🎉", NOWHERE);
                    assert_eq!(self.edits(), [Edit::Insert(None, "🎉".into())]);
                    assert_eq!(self.wakes.get(), 1);
                    // An accent replaces the letter before the caret.
                    insert(&view, "é", NSRange::new(6, 1));
                    assert_eq!(self.edits(), [Edit::Insert(Some(8..9), "é".into())]);
                    // Korean input methods compose a finished letter again.
                    mark(&view, "ab", NSRange::new(5, 2));
                    assert_eq!(self.edits(), [Edit::ComposeAt(7..9)]);
                    // Later ones replace the unfinished text by themselves.
                    mark(&view, "abc", NSRange::new(5, 2));
                    assert_eq!(self.edits(), []);
                }
                2 => {
                    assert!(events.last().unwrap().contains("abc"), "{events:?}");
                    // The end of a composition goes through winit.
                    insert(&view, "abd", NOWHERE);
                    assert_eq!(self.edits(), []);
                }
                3 => {
                    assert_eq!(events.last().unwrap(), "Commit(\"abd\")");
                    mark(&view, "", NOWHERE);
                    mark(&view, "x", NOWHERE);
                    // What is unfinished stays as it is.
                    // SAFETY: As above.
                    let _: () = unsafe { msg_send![&*view, unmarkText] };
                    assert_eq!(self.edits(), [Edit::Insert(None, "x".into())]);
                }
                4 => {
                    // Without the focus, winit does what it did before.
                    self.text.as_ref().unwrap().set(None);
                    insert(&view, "y", NOWHERE);
                    assert_eq!(self.edits(), []);
                    self.text.as_ref().unwrap().set(known(None));
                    self.press("b", 11, false);
                    self.press("b", 11, true);
                }
                // The keys come with the next turns of the run loop.
                5..=40 => {
                    self.events = events;
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                41 => {
                    // A held letter repeats, because the text system answers for each press.
                    let expected = ["key Some(\"b\") false false", "key Some(\"b\") true false"];
                    assert_eq!(events, expected);
                    assert_eq!(self.edits(), []);
                    self.text = None;
                    let object: &AnyObject = view.as_ref();
                    // SAFETY: As above.
                    let range: NSRange = unsafe { msg_send![object, selectedRange] };
                    assert_eq!(range, NOWHERE);
                    self.is_done = true;
                }
                _ => unreachable!(),
            }
        }
    }
}
