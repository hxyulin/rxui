//! Desktop integration test: an update that changes nothing visible draws no frame.
//! Opens a window for about two seconds; run with `RXUI_TEST_NATIVE_WINDOW=1`.
use rxui::prelude::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

struct Model {
    evaluations: Rc<Cell<u32>>,
    shown: u32,
}
impl View for Model {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        self.evaluations.set(self.evaluations.get() + 1);
        label(format!("Shown {}", self.shown)).padding(20.)
    }
}

fn main() -> Result<(), ApplicationError> {
    // Winit requires the process main thread on macOS, so this test owns main.
    if std::env::var_os("RXUI_TEST_NATIVE_WINDOW").is_none() {
        return Ok(());
    }
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(30));
        eprintln!("timed out waiting for the updates to finish");
        std::process::exit(1);
    });
    let frames = Rc::new(Cell::new(0));
    let evaluations = Rc::new(Cell::new(0));
    // Frames and evaluations before each step.
    let log = Rc::new(RefCell::new(Vec::new()));
    let opened = Rc::new(RefCell::new(None));
    let (submitted, counted, steps, window) = (
        frames.clone(),
        evaluations.clone(),
        log.clone(),
        opened.clone(),
    );
    Application::new()
        .frame_submitted(move |_, _, _| submitted.set(submitted.get() + 1))
        .woken(move |cx| {
            steps.borrow_mut().push((frames.get(), counted.get()));
            let opened = window.borrow();
            let (window, model): &(WindowHandle, Entity<Model>) = opened.as_ref().unwrap();
            match steps.borrow().len() {
                1..=3 => model.update(cx, |_, _| ()),
                4 => cx.request_redraw(window).unwrap(),
                5 => model.update(cx, |model, _| model.shown += 1),
                _ => cx.exit().unwrap(),
            }
        })
        .run(|cx| {
            let model = cx.new(|_| Model {
                evaluations,
                shown: 0,
            });
            let window = cx.open_window(WindowOptions::new(), model.clone())?;
            *opened.borrow_mut() = Some((window, model));
            let wake = cx.wake_handle()?;
            std::thread::spawn(move || {
                // The window system may ask for frames while the window appears.
                std::thread::sleep(Duration::from_secs(1));
                while wake.wake().is_ok() {
                    std::thread::sleep(Duration::from_millis(150));
                }
            });
            Ok(())
        })?;
    let log = log.borrow();
    let steps: Vec<_> = log
        .windows(2)
        .map(|step| (step[1].0 - step[0].0, step[1].1 - step[0].1))
        .collect();
    println!("frames and evaluations of each step: {steps:?}");
    assert_eq!(steps, [(0, 1), (0, 1), (0, 1), (1, 0), (1, 1)]);
    Ok(())
}
