//! What VoiceOver finds in the windows of `controls_window`.
//!
//! The tree goes through the adapter of macOS into a real window, and the test asks that window as
//! assistive technology does. This needs the main thread and a window server, so it only runs with
//! `RXUI_TEST_NATIVE_WINDOW=1`. The window stays hidden and the program never becomes active.
//! `--print` also prints what is there.
// The pages of the examples name the crate as an application does.
#[cfg(all(target_os = "macos", feature = "native"))]
extern crate rxui_core as rxui;

#[cfg(not(all(target_os = "macos", feature = "native")))]
fn main() {}

#[cfg(all(target_os = "macos", feature = "native"))]
fn main() {
    if std::env::var("RXUI_TEST_NATIVE_WINDOW").as_deref() != Ok("1") {
        println!("skipped, set RXUI_TEST_NATIVE_WINDOW=1 to run");
        return;
    }
    macos::run();
    println!("ok");
}

#[cfg(all(target_os = "macos", feature = "native"))]
#[path = "../../rxui/examples/shared/controls.rs"]
mod controls;
#[cfg(all(target_os = "macos", feature = "native"))]
#[path = "../../rxui/examples/shared/dashboard.rs"]
#[allow(dead_code)]
mod dashboard;
#[cfg(all(target_os = "macos", feature = "native"))]
#[path = "../../rxui/examples/shared/controls_page.rs"]
mod page;
#[cfg(all(target_os = "macos", feature = "native"))]
#[path = "../../rxui/examples/shared/usage.rs"]
mod usage;
// The host uses it, and a test cannot run the host without showing a window.
#[cfg(all(target_os = "macos", feature = "native"))]
#[path = "../src/host/macos/notices.rs"]
mod notices;

#[cfg(all(target_os = "macos", feature = "native"))]
mod macos {
    #![allow(unsafe_code)]
    use super::{dashboard, notices, page, usage};
    use accesskit::{
        ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, TreeUpdate,
    };
    use accesskit_winit::Adapter;
    use objc2::{msg_send, rc::Retained, runtime::AnyObject};
    use objc2_foundation::{NSArray, NSPoint, NSRect, NSString};
    use rxui::{Entity, Key, Role, TestElement, TestUi, Ui, View, render::engine::Engine};
    use winit::{
        application::ApplicationHandler,
        dpi::LogicalSize,
        event::WindowEvent,
        event_loop::{ActiveEventLoop, EventLoop},
        platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS as _},
        raw_window_handle::{HasWindowHandle as _, RawWindowHandle},
        window::{Window, WindowId},
    };

    struct Nothing;
    impl ActivationHandler for Nothing {
        fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
            None
        }
    }
    impl ActionHandler for Nothing {
        fn do_action(&mut self, _: ActionRequest) {}
    }
    impl DeactivationHandler for Nothing {
        fn deactivate_accessibility(&mut self) {}
    }

    /// What VoiceOver reads of one element.
    #[derive(Clone, Debug)]
    struct Seen {
        depth: usize,
        role: String,
        subrole: String,
        title: String,
        value: String,
        placeholder: String,
        is_element: bool,
        /// From the top left of the window.
        rect: [f64; 4],
    }
    impl Seen {
        fn says(&self, text: &str) -> bool {
            self.title.contains(text) || self.value.contains(text)
        }
    }

    struct Reader<V: 'static> {
        ui: TestUi<V, Engine>,
        adapter: Adapter,
        view: Retained<AnyObject>,
        native: Window,
        prints: bool,
    }
    impl<V: View> Reader<V> {
        /// A window whose adapter has no tree yet.
        fn empty(event_loop: &ActiveEventLoop, view: V, title: &str, size: [f32; 2]) -> Self {
            let attributes = Window::default_attributes()
                .with_title(title)
                .with_inner_size(LogicalSize::new(size[0], size[1]))
                .with_visible(false);
            let native = event_loop.create_window(attributes).unwrap();
            let mut ui = TestUi::with_engine(&Entity::new(view), size, usage::engine());
            ui.window().resize(size, native.scale_factor() as f32);
            ui.settle();
            let adapter =
                Adapter::with_direct_handlers(event_loop, &native, Nothing, Nothing, Nothing);
            let RawWindowHandle::AppKit(handle) = native.window_handle().unwrap().as_raw() else {
                unreachable!("macOS has no other windows");
            };
            // SAFETY: The window lives, and has this view.
            let view = unsafe { Retained::retain(handle.ns_view.as_ptr().cast()) }.unwrap();
            Self {
                ui,
                adapter,
                view,
                native,
                prints: std::env::args().any(|a| a == "--print"),
            }
        }
        fn new(event_loop: &ActiveEventLoop, view: V, title: &str, size: [f32; 2]) -> Self {
            let mut reader = Self::empty(event_loop, view, title, size);
            // The first question starts it, as with a screen reader.
            reader.read();
            let first = reader.ui.window().start_accessibility(title);
            reader.adapter.update_if_active(|| first);
            // Lists have more rows from now on.
            reader.update();
            reader
        }
        /// What the keyboard is at.
        fn focus(&mut self) -> Option<Seen> {
            // The window is never active, so only the adapter believes it.
            let focused = WindowEvent::Focused(true);
            self.adapter.process_event(&self.native, &focused);
            // SAFETY: All views have this method.
            let focus: Option<Retained<AnyObject>> =
                unsafe { msg_send![&*self.view, accessibilityFocusedUIElement] };
            focus.map(|focus| seen(&focus, 0, frame(&self.view)))
        }
        fn update(&mut self) {
            self.ui.settle();
            if let Some(update) = self.ui.window().accessibility_update() {
                self.adapter.update_if_active(|| update);
            }
        }
        /// The content of the window in the order of VoiceOver.
        fn read(&self) -> Vec<Seen> {
            let mut all = Vec::new();
            let bounds = frame(&self.view);
            for child in children(&self.view) {
                collect(&child, 0, bounds, &mut all);
            }
            all
        }
        /// What is at a place in the window.
        fn at(&self, [x, y]: [f32; 2]) -> Option<Seen> {
            let bounds = frame(&self.view);
            let point = NSPoint::new(
                bounds.origin.x + f64::from(x),
                bounds.origin.y + bounds.size.height - f64::from(y),
            );
            // SAFETY: All views have this method.
            let hit: Option<Retained<AnyObject>> =
                unsafe { msg_send![&*self.view, accessibilityHitTest: point] };
            hit.map(|hit| seen(&hit, 0, bounds))
        }
        /// Compares what is visible with what VoiceOver gets. Returns all differences.
        fn compare(&self, when: &str) -> Vec<String> {
            let all = self.read();
            if self.prints {
                println!("\n{when}");
                for s in &all {
                    let [x, y, w, h] = s.rect;
                    println!(
                        "{:indent$}{}{}{} title {:?} value {:?}{}{} at {x:.0},{y:.0} {w:.0}x{h:.0}",
                        "",
                        s.role,
                        if s.subrole.is_empty() { "" } else { "/" },
                        s.subrole,
                        s.title,
                        s.value,
                        if s.placeholder.is_empty() {
                            String::new()
                        } else {
                            format!(" placeholder {:?}", s.placeholder)
                        },
                        if s.is_element { "" } else { " IGNORED" },
                        indent = s.depth * 2,
                    );
                }
            }
            let mut faults = Vec::new();
            let mut last = 0;
            let labels = self.ui.find_all(Role::Label);
            let popup = self.ui.find_all(Role::Popup).pop().map(|p| p.visible);
            let is_shown = |l: &&TestElement| l.visible[2] > 1. && l.visible[3] > 1.;
            for label in labels.iter().filter(is_shown) {
                let text = &label.text;
                let is_here = |s: &Seen| {
                    s.says(text) && {
                        let [x, y] = label.center().map(f64::from);
                        let [left, top, width, height] = s.rect;
                        x >= left && x <= left + width && y >= top && y <= top + height
                    }
                };
                match all.iter().position(is_here) {
                    None => faults.push(format!("{when}: nothing reads {text:?}")),
                    Some(at) if at < last => {
                        faults.push(format!("{when}: {text:?} comes too early"));
                    }
                    Some(at) => last = at,
                }
                let [x, y] = label.center();
                let is_covered = popup.is_some_and(|[left, top, width, height]| {
                    x >= left && x < left + width && y >= top && y < top + height
                });
                match self.at(label.center()) {
                    Some(s) if s.says(text) || is_covered => {}
                    other => faults.push(format!("{when}: at {text:?} there is {other:?}")),
                }
            }
            for e in self.ui.unnamed() {
                faults.push(format!("{when}: the application gives no name to {e:?}"));
            }
            for s in &all {
                let is_named =
                    !s.title.is_empty() || !s.value.is_empty() && s.role == "AXStaticText";
                // The window itself has the name of the first one.
                if !is_named && s.depth > 0 {
                    faults.push(format!("{when}: no name: {s:?}"));
                }
                if !s.is_element || s.role == "AXUnknown" {
                    faults.push(format!("{when}: VoiceOver passes over {s:?}"));
                }
            }
            faults
        }
    }

    fn children(of: &AnyObject) -> Vec<Retained<AnyObject>> {
        // SAFETY: Views and accessibility elements have this method.
        let all: Option<Retained<NSArray>> = unsafe { msg_send![of, accessibilityChildren] };
        all.map_or_else(Vec::new, |all| all.to_vec())
    }
    fn frame(of: &AnyObject) -> NSRect {
        // SAFETY: Views and accessibility elements have this method.
        unsafe { msg_send![of, accessibilityFrame] }
    }
    fn seen(of: &AnyObject, depth: usize, bounds: NSRect) -> Seen {
        // SAFETY: Views and accessibility elements have these methods, and all give objects.
        let [role, subrole, title, value, placeholder]: [Option<Retained<AnyObject>>; 5] = unsafe {
            [
                msg_send![of, accessibilityRole],
                msg_send![of, accessibilitySubrole],
                msg_send![of, accessibilityTitle],
                msg_send![of, accessibilityValue],
                msg_send![of, accessibilityPlaceholderValue],
            ]
        };
        let text = |object: Option<Retained<AnyObject>>| {
            object.map_or_else(String::new, |object| {
                // SAFETY: All objects have a description.
                let text: Retained<NSString> = unsafe { msg_send![&*object, description] };
                text.to_string()
            })
        };
        let rect = frame(of);
        Seen {
            depth,
            role: text(role),
            subrole: text(subrole),
            title: text(title),
            value: text(value),
            placeholder: text(placeholder),
            // SAFETY: Views and accessibility elements have this method.
            is_element: unsafe { msg_send![of, isAccessibilityElement] },
            rect: [
                rect.origin.x - bounds.origin.x,
                bounds.origin.y + bounds.size.height - rect.origin.y - rect.size.height,
                rect.size.width,
                rect.size.height,
            ],
        }
    }
    fn collect(of: &AnyObject, depth: usize, bounds: NSRect, all: &mut Vec<Seen>) {
        all.push(seen(of, depth, bounds));
        for child in children(of) {
            collect(&child, depth + 1, bounds, all);
        }
    }

    /// Each role with a name, and a scroll area.
    struct Kinds;
    const KINDS: [Role; 12] = [
        Role::Heading,
        Role::Group,
        Role::Form,
        Role::Tab,
        Role::Table,
        Role::TableRow,
        Role::Tree,
        Role::Image,
        Role::Slider,
        Role::Switch,
        Role::CheckBox,
        Role::ScrollArea,
    ];
    impl View for Kinds {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            for role in KINDS {
                let row = ui.row().height(12.).accessibility_role(role);
                row.accessibility_label(format!("{role:?}")).show(|ui| {
                    ui.label("inside");
                });
            }
        }
    }
    /// All roles are ones that the system can say.
    fn all_roles_are_known(event_loop: &ActiveEventLoop) {
        let r = Reader::new(event_loop, Kinds, "Kinds", [400., 400.]);
        let all = r.read();
        for kind in KINDS {
            let name = format!("{kind:?}");
            let seen = all.iter().find(|s| s.title == name);
            let seen = seen.unwrap_or_else(|| panic!("nothing is called {name}"));
            assert!(seen.role.starts_with("AX"), "{seen:?}");
            assert_ne!(seen.role, "AXUnknown", "{seen:?}");
        }
        let heading = all.iter().find(|s| s.title == "Heading").unwrap();
        assert_eq!((&*heading.role, &*heading.value), ("AXHeading", "1"));
        assert_eq!(
            all.iter().filter(|s| s.value == "inside").count(),
            KINDS.len()
        );
    }
    /// The host has no tree when the first question comes.
    fn the_real_tree_replaces_the_empty_one(event_loop: &ActiveEventLoop) {
        let mut r = Reader::empty(event_loop, Kinds, "Later", [400., 400.]);
        let empty = r.read();
        assert_eq!(empty.len(), 1, "{empty:?}");
        let first = r.ui.window().start_accessibility("Later");
        notices::first_tree(&r.native, || r.adapter.update_if_active(|| first));
        assert_eq!(r.read().len(), 1 + 2 * KINDS.len());
    }

    pub fn run() {
        let event_loop = EventLoop::builder()
            .with_activation_policy(ActivationPolicy::Prohibited)
            .with_activate_ignoring_other_apps(false)
            .build()
            .unwrap();
        let mut test = Test::default();
        event_loop.run_app(&mut test).unwrap();
        assert!(test.faults.is_empty(), "{}", test.faults.join("\n"));
    }
    #[derive(Default)]
    struct Test {
        faults: Vec<String>,
    }
    impl ApplicationHandler for Test {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            event_loop.exit();
            all_roles_are_known(event_loop);
            the_real_tree_replaces_the_empty_one(event_loop);
            let faults = &mut self.faults;
            let page = page::Controls::new();
            let mut r = Reader::new(event_loop, page, "Controls", [680., 460.]);
            faults.extend(r.compare("Controls"));
            r.ui.click(Role::ComboBox);
            r.ui.key(Key::Down);
            r.update();
            assert_eq!(r.focus().unwrap().title, "Combobox");
            r.ui.key(Key::Down);
            r.update();
            // The arrow keys move through the popup, and VoiceOver follows.
            assert_eq!(r.focus().unwrap().value, "Amsterdam");
            faults.extend(r.compare("Controls with the open combobox"));
            assert_eq!(r.native.is_visible(), Some(false));

            let page = dashboard::Dashboard::new(40);
            let mut r = Reader::new(event_loop, page, "Dashboard", [1280., 800.]);
            faults.extend(r.compare("Dashboard"));
            r.ui.click("Alerts");
            r.update();
            faults.extend(r.compare("Dashboard with another tab"));
        }
        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
    }
}
