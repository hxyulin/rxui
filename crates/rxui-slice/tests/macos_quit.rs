//! What happens when the Dock or the end of a session wants an application to quit.
//!
//! The end of a session ends the process, so each case runs in a process of its own. They need the
//! main thread and an event loop of winit, open no window, and do not appear in the Dock.
#[cfg(not(all(target_os = "macos", feature = "window")))]
fn main() {}

#[cfg(all(target_os = "macos", feature = "window"))]
#[path = "../src/host/macos/quit.rs"]
mod quit;

#[cfg(all(target_os = "macos", feature = "window"))]
fn main() {
    macos::main();
}

#[cfg(all(target_os = "macos", feature = "window"))]
mod macos {
    #![allow(unsafe_code)]
    use super::quit;
    use objc2::{MainThreadMarker, class, msg_send, rc::Retained, runtime::AnyObject};
    use objc2_app_kit::NSApplication;
    use objc2_foundation::NSAppleEventDescriptor;
    use std::{
        cell::Cell,
        process::Command,
        rc::Rc,
        time::Duration,
    };
    use winit::{
        application::ApplicationHandler,
        event::WindowEvent,
        event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
        platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS as _},
        window::WindowId,
    };

    pub fn main() {
        let mut args = std::env::args();
        if args.any(|arg| arg == "--case") {
            run(&args.next().expect("a case"));
            return;
        }
        // The Dock gets a refusal at once, and the event loop ends by itself.
        assert_eq!(case("dock"), ["asked", "goes on", "returned"]);
        assert_eq!(case("dock-refused"), ["asked", "goes on", "returned"]);
        // The system waits for the answer. Then the process ends without a return.
        assert_eq!(case("session"), ["asked", "agrees", "goes on", "exiting"]);
        assert_eq!(
            case("session-refused"),
            ["asked", "refuses", "goes on", "returned"]
        );
        println!("ok");
    }
    fn case(name: &str) -> Vec<String> {
        let this = std::env::current_exe().unwrap();
        let child = Command::new(this).args(["--case", name]).output().unwrap();
        let text = String::from_utf8_lossy(&child.stdout).into_owned();
        let errors = String::from_utf8_lossy(&child.stderr);
        assert!(child.status.success(), "{name}: {text}{errors}");
        text.lines().map(str::to_owned).collect()
    }

    /// What the system sends at the end of a session.
    fn log_out() {
        let code = |name: &[u8; 4]| u32::from_be_bytes(*name);
        // SAFETY: These are the types of the methods. An event can go to its own process.
        unsafe {
            let class = class!(NSAppleEventDescriptor);
            let this: Retained<NSAppleEventDescriptor> =
                msg_send![class, currentProcessDescriptor];
            let event: Retained<NSAppleEventDescriptor> = msg_send![
                class,
                appleEventWithEventClass: code(b"aevt"),
                eventID: code(b"quit"),
                targetDescriptor: &*this,
                returnID: -1_i16,
                transactionID: 0_i32,
            ];
            let reason: Retained<NSAppleEventDescriptor> =
                msg_send![class, descriptorWithTypeCode: code(b"logo")];
            let _: () = msg_send![
                &event,
                setAttributeDescriptor: &*reason,
                forKeyword: code(b"why?"),
            ];
            // Without an answer.
            let _: Option<Retained<NSAppleEventDescriptor>> = msg_send![
                &event,
                sendEventWithOptions: 1_usize,
                timeout: 1_f64,
                error: std::ptr::null_mut::<*mut AnyObject>(),
            ];
        }
    }

    /// An application that decides in a turn of its event loop, as a host does.
    struct App {
        mtm: MainThreadMarker,
        is_session: bool,
        refuses: bool,
        asked: Rc<Cell<bool>>,
        was_sent: bool,
    }
    impl ApplicationHandler for App {
        fn resumed(&mut self, _: &ActiveEventLoop) {}
        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            let wait = Duration::from_millis(20);
            event_loop.set_control_flow(ControlFlow::wait_duration(wait));
            if self.asked.take() {
                if self.is_session {
                    assert!(quit::is_waiting());
                    println!("{}", if self.refuses { "refuses" } else { "agrees" });
                    quit::answer(self.mtm, !self.refuses);
                }
                if self.refuses || !self.is_session {
                    event_loop.exit();
                }
            }
        }
        fn new_events(&mut self, _: &ActiveEventLoop, _: winit::event::StartCause) {
            if !std::mem::replace(&mut self.was_sent, true) {
                let (is_session, mtm) = (self.is_session, self.mtm);
                // Outside of the handlers of winit, as from the system.
                let send = block2::RcBlock::new(move || {
                    match is_session {
                        true => log_out(),
                        false => NSApplication::sharedApplication(mtm).terminate(None),
                    }
                    println!("goes on");
                });
                // SAFETY: The block runs on this thread.
                unsafe { objc2_foundation::NSRunLoop::currentRunLoop().performBlock(&send) };
            }
        }
        fn exiting(&mut self, _: &ActiveEventLoop) {
            if self.is_session && !self.refuses {
                println!("exiting");
            }
        }
    }
    fn run(name: &str) {
        let mtm = MainThreadMarker::new().unwrap();
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(5));
            eprintln!("nothing ended it");
            std::process::exit(1);
        });
        let event_loop = EventLoop::builder()
            .with_activation_policy(ActivationPolicy::Prohibited)
            .with_activate_ignoring_other_apps(false)
            .with_default_menu(false)
            .build()
            .unwrap();
        let asked = Rc::new(Cell::new(false));
        let ask = asked.clone();
        assert!(quit::install(mtm, move || {
            println!("asked");
            ask.set(true);
        }));
        let mut app = App {
            mtm,
            is_session: name.starts_with("session"),
            refuses: name.ends_with("refused"),
            asked,
            was_sent: false,
        };
        event_loop.run_app(&mut app).unwrap();
        quit::remove();
        println!("returned");
    }
}
