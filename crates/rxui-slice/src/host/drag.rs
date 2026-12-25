//! Dragging between the windows, and files from the system.
//!
//! While a button is down, the system tells only the window with the press where the pointer is. So
//! the host finds the window below it. This is different on each system, see `find_target` and
//! `follow_drag` there.
use super::{ContentId, Contents, now};
use crate::Window;
use std::path::PathBuf;
use winit::event::{ElementState, MouseButton, WindowEvent};

/// Seconds between two looks at the pointer while it holds files. winit tells no movement then.
const LOOK: f64 = 1. / 30.;

/// Files of the system above a window. winit tells one after the other, and gives no place.
#[derive(Debug, Default)]
pub(super) struct Files {
    news: Vec<PathBuf>,
    is_over: bool,
    /// The user released them.
    is_dropped: bool,
    next_look: f64,
}
impl Files {
    pub fn event(&mut self, window: &mut Window, event: &WindowEvent) {
        match event {
            WindowEvent::HoveredFile(path) => self.news.push(path.clone()),
            WindowEvent::DroppedFile(path) => {
                if !std::mem::replace(&mut self.is_dropped, true) {
                    self.news.clear();
                }
                self.news.push(path.clone());
            }
            WindowEvent::HoveredFileCancelled => {
                self.news.clear();
                if std::mem::take(&mut self.is_over) {
                    window.cancel_drag();
                }
            }
            _ => {}
        }
    }
    /// Tells the window what is new, after all events. `place` asks the system where the pointer is.
    pub fn turn(&mut self, window: &mut Window, place: impl FnOnce() -> Option<[f32; 2]>) {
        if !self.news.is_empty() {
            window.files_over(std::mem::take(&mut self.news), place());
            self.is_over = true;
            self.next_look = now() + LOOK;
        } else if self.is_over && self.next_look <= now() {
            if let Some(place) = place() {
                window.drag_to(Some(place));
            }
            self.next_look = now() + LOOK;
        }
        if std::mem::take(&mut self.is_dropped) {
            self.is_over = false;
            window.drop_drag();
        }
    }
    pub fn wakes_at(&self) -> Option<f64> {
        self.is_over.then_some(self.next_look)
    }
}

/// Whether the user releases what this window drags. Then the window below the pointer gets it, and
/// not the one with the event.
pub(super) fn is_drop(event: &WindowEvent, window: &Window) -> bool {
    let is_release = matches!(
        event,
        WindowEvent::MouseInput {
            state: ElementState::Released,
            button: MouseButton::Left,
            ..
        }
    );
    is_release && window.is_drag_source()
}
/// Tells all windows where the drag is, if it began in `source`.
pub(super) fn follow(
    contents: &mut Contents,
    source: ContentId,
    find_target: impl FnOnce() -> Option<(ContentId, [f32; 2])>,
) {
    if contents.get(source).is_drag_source() {
        contents.0.move_drag(find_target());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DragEvent, Entity, Files as Payload, Ui, Value, View, Windows};

    #[derive(Default)]
    struct Page {
        log: Value<Vec<String>>,
    }
    impl View for Page {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.block()
                .width(50.)
                .height(50.)
                .on_drag_over(|this, e: &DragEvent<Payload>, _| {
                    let text = format!("over {:?}", e.position);
                    this.log.update(|log| log.push(text));
                })
                .on_drag_leave(|this, _| this.log.update(|log| log.push("leave".into())))
                .on_drop(|this, e: &DragEvent<Payload>, _| {
                    let text = format!("drop {}", e.payload.paths.len());
                    this.log.update(|log| log.push(text));
                });
        }
    }
    #[test]
    fn files_of_one_drag_come_together() {
        let page = Entity::new(Page::default());
        let mut all = Windows::new();
        let id = all.open(&page, [100., 100.], 1.);
        let window = all.get(id).expect("it is open");
        window.frame(&mut crate::engine::tests::engine());
        let log = || page.read(|p| p.log.update(std::mem::take)).join(", ");
        let mut files = Files::default();
        let [a, b] = ["/a", "/b"].map(PathBuf::from);
        for path in [&a, &b] {
            files.event(window, &WindowEvent::HoveredFile(path.clone()));
        }
        files.turn(window, || Some([10., 10.]));
        assert_eq!(log(), "over [10.0, 10.0]");
        assert!(files.wakes_at().is_some());
        // They go away and come back.
        files.event(window, &WindowEvent::HoveredFileCancelled);
        files.turn(window, || unreachable!("nothing is above the window"));
        assert_eq!((log(), files.wakes_at()), ("leave".into(), None));
        files.event(window, &WindowEvent::HoveredFile(a.clone()));
        files.turn(window, || Some([90., 90.]));
        files.next_look = 0.;
        files.turn(window, || Some([20., 20.]));
        for path in [&a, &b] {
            files.event(window, &WindowEvent::DroppedFile(path.clone()));
        }
        files.turn(window, || Some([30., 30.]));
        assert_eq!(
            log(),
            "over [20.0, 20.0], leave, over [30.0, 30.0], leave, drop 2"
        );
        assert_eq!(files.wakes_at(), None);
    }
}
