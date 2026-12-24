//! Desktop integration test for frame submission and managed device-loss shutdown.

use rxui::{
    host::{Callback, ErrorAction, RunError, drawing::GpuEvent},
    prelude::*,
};
use std::{cell::RefCell, error::Error, rc::Rc, time::Duration};

struct TestView;

impl View for TestView {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column().fill_width().fill_height()
    }
}

#[derive(Default)]
struct State {
    events: Vec<&'static str>,
    skipped: Option<WindowHandle>,
    window: Option<WindowHandle>,
    pending: Option<WindowHandle>,
    /// Runs of the second render and submission hooks.
    later: [u32; 2],
}

fn main() -> Result<(), ApplicationError> {
    // Winit requires the process main thread on macOS, so this test owns main.
    if std::env::var_os("RXUI_TEST_NATIVE_WINDOW").is_none() {
        return Ok(());
    }
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(30));
        eprintln!("timed out waiting for native frame events or device-loss shutdown");
        std::process::exit(1);
    });

    let state = Rc::new(RefCell::new(State::default()));
    let prepare = state.clone();
    let render = state.clone();
    let submitted = state.clone();
    let render_later = state.clone();
    let submitted_later = state.clone();
    let errors = state.clone();
    let exiting = state.clone();
    let result = Application::new()
        .accessibility(false)
        .system_fonts(false)
        .prepare_graphics(move |frame, cx| {
            let mut state = prepare.borrow_mut();
            if state.window.is_none() {
                state.events.push("skip");
                // The first frame is drawn before its window appears.
                #[cfg(any(target_os = "macos", target_os = "windows"))]
                assert_eq!(
                    frame.window.native_window().unwrap().is_visible(),
                    Some(false)
                );
                let root = cx.new(|_| TestView);
                state.window = Some(cx.open_window(WindowOptions::new(), root)?);
                cx.close_window(frame.window)?;
            } else if state.events.last() == Some(&"skip") {
                return Err(ApplicationError::InvalidWindowOptions);
            }
            Ok(())
        })
        .render_graphics(move |handle, window, frame| {
            let mut state = render.borrow_mut();
            assert_eq!(handle.id(), state.window.as_ref().unwrap().id());
            match state.events.last() {
                Some(&"prepare error") => return Err(ApplicationError::InvalidWindowOptions),
                Some(&"render error") => frame.encoder().pop_debug_group(),
                Some(&"validation error") => state.events.push("recorded"),
                Some(&"submitted") => window.graphics().device().destroy(),
                other => panic!("unexpected frame after {other:?}"),
            }
            Ok(())
        })
        .frame_submitted(move |window, _, cx| {
            let mut state = submitted.borrow_mut();
            assert_eq!(window.id(), state.window.as_ref().unwrap().id());
            assert_eq!(state.events.last(), Some(&"recorded"));
            state.events.push("submitted");
            cx.request_redraw(window).unwrap();
        })
        .render_graphics(move |_, _, _| {
            // The first hook's error skips this one.
            let mut state = render_later.borrow_mut();
            assert_ne!(state.events.last(), Some(&"prepare error"));
            state.later[0] += 1;
            Ok(())
        })
        .frame_submitted(move |_, _, _| {
            let mut state = submitted_later.borrow_mut();
            assert_eq!(state.events.last(), Some(&"submitted"));
            state.later[1] += 1;
        })
        .error(move |error, cx| {
            let mut state = errors.borrow_mut();
            match error {
                RunError::Handler {
                    callback: Callback::Prepare,
                    ..
                } => state.events.push("prepare error"),
                RunError::Handler {
                    callback: Callback::Render,
                    ..
                } => state.events.push("render error"),
                RunError::Graphics {
                    source: GpuEvent::Validation(_),
                    ..
                } => state.events.push("validation error"),
                RunError::Graphics {
                    source: GpuEvent::DeviceLost { .. },
                    ..
                } => {
                    state.events.push("device lost");
                    let root = cx.new(|_| TestView);
                    state.pending = Some(cx.open_window(WindowOptions::new(), root).unwrap());
                }
                other => panic!("unexpected native error: {other}"),
            }
            ErrorAction::Continue
        })
        .exiting(move |cx| {
            let mut state = exiting.borrow_mut();
            for handle in [&state.skipped, &state.window, &state.pending] {
                let handle = handle.as_ref().unwrap();
                assert!(handle.is_closed());
                assert!(handle.native_window().is_none());
            }
            assert!(matches!(cx.request_quit(), Err(ApplicationError::Exited)));
            state.events.push("exiting");
        })
        .run(|cx| {
            let root = cx.new(|_| TestView);
            state.borrow_mut().skipped = Some(cx.open_window(WindowOptions::new(), root)?);
            Ok(())
        });

    let error = result.expect_err("device loss should make Application::run fail");
    assert!(matches!(
        error
            .source()
            .and_then(|source| source.downcast_ref::<RunError>()),
        Some(RunError::Graphics {
            source: GpuEvent::DeviceLost { .. },
            ..
        })
    ));
    assert!(error.to_string().contains("device lost"), "{error}");
    assert_eq!(
        state.borrow().events,
        [
            "skip",
            "prepare error",
            "render error",
            "validation error",
            "recorded",
            "submitted",
            "device lost",
            "exiting"
        ],
    );
    let [rendered, submitted] = state.borrow().later;
    assert!(rendered >= 2, "{rendered}");
    assert_eq!(submitted, 1);
    Ok(())
}
