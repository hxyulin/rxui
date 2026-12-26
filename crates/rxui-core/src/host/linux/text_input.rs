//! Input methods on Wayland.
//!
//! winit has an object for them too, but it does not tell the text around the caret, and it drops
//! the wish to delete some of it. So the host has its own, and never enables that of winit. It uses
//! the first seat.
//!
//! The events come in another queue than the keys of winit, but their order counts: a text can come
//! before Enter or after it. So a keyboard of our own marks the keys in our queue.
use super::display::{Display, Events};
use crate::{
    Window,
    host::keyboard::{Keyboard, Step},
};
use rustix::event::{PollFd, PollFlags, poll};
use std::{
    collections::VecDeque,
    os::{fd::AsFd, unix::net::UnixStream},
    sync::Arc,
    thread::{self, JoinHandle},
};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    protocol::{
        wl_keyboard::{self, WlKeyboard},
        wl_surface::WlSurface,
    },
};
use wayland_protocols::wp::text_input::zv3::client::{
    zwp_text_input_manager_v3::ZwpTextInputManagerV3,
    zwp_text_input_v3::{self, ChangeCause, ContentHint, ContentPurpose, ZwpTextInputV3},
};

/// What the compositor told, in its order.
#[derive(Debug)]
enum News {
    /// The input method works for this surface now.
    Entered(WlSurface),
    Left,
    /// With the number of our commits that the input method knew.
    Step(Step, u32),
    /// winit has this key too.
    Key,
}
/// What the queue has for the input method.
#[derive(Debug, Default)]
pub(in crate::host) struct Texts {
    news: VecDeque<News>,
    /// It counts with the next `done`.
    step: Step,
}
impl Texts {
    pub fn is_empty(&self) -> bool {
        self.news.is_empty()
    }
}
impl Dispatch<ZwpTextInputV3, ()> for Events {
    fn event(
        this: &mut Self,
        _: &ZwpTextInputV3,
        event: zwp_text_input_v3::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_text_input_v3::Event;
        let texts = &mut this.texts;
        match event {
            Event::Enter { surface } => texts.news.push_back(News::Entered(surface)),
            Event::Leave { .. } => {
                texts.step = Step::default();
                texts.news.push_back(News::Left);
            }
            Event::PreeditString {
                text,
                cursor_begin,
                cursor_end,
            } => {
                let caret = [cursor_begin, cursor_end].map(|at| usize::try_from(at).ok());
                let caret = caret[0].zip(caret[1]);
                texts.step.composed = text.map(|text| (text, caret));
            }
            Event::CommitString { text } => texts.step.text = text,
            Event::DeleteSurroundingText {
                before_length,
                after_length,
            } => texts.step.deletes = [before_length, after_length].map(|n| n as usize),
            Event::Done { serial } => {
                let step = std::mem::take(&mut texts.step);
                texts.news.push_back(News::Step(step, serial));
            }
            _ => {}
        }
    }
}
impl Dispatch<WlKeyboard, ()> for Events {
    fn event(
        this: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_keyboard::Event::Key { .. } = event {
            this.texts.news.push_back(News::Key);
        }
    }
}
delegate_noop!(Events: ZwpTextInputManagerV3);

/// Wakes the UI thread for the events of our queue. winit only wakes it for its own.
struct Listener {
    /// The thread ends when this closes.
    stop: Option<UnixStream>,
    thread: Option<JoinHandle<()>>,
    /// Its connection has to outlive the thread.
    _display: Arc<Display>,
}
impl Listener {
    fn new(display: &Arc<Display>, wake: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let (stop, stopped) = UnixStream::pair()?;
        let look = display.looker();
        let thread = thread::Builder::new()
            .name("rxui input method".into())
            .spawn(move || {
                loop {
                    // As long as this is there, nobody else can take the events unseen.
                    let Some(reading) = look.connection.prepare_read() else {
                        if look.has_texts() {
                            wake();
                        }
                        continue;
                    };
                    let file = reading.connection_fd();
                    let mut files = [file.as_fd(), stopped.as_fd()]
                        .map(|file| PollFd::from_borrowed_fd(file, PollFlags::IN));
                    let result = poll(&mut files, None);
                    let [events, stop] = files.map(|file| file.revents());
                    match result {
                        Err(rustix::io::Errno::INTR) => continue,
                        Err(_) => return,
                        Ok(_) if !stop.is_empty() => return,
                        Ok(_) if !events.contains(PollFlags::IN) => return,
                        Ok(_) => {}
                    }
                    if reading.read().is_err() {
                        // winit ends the program.
                        return;
                    }
                    if look.has_texts() {
                        wake();
                    }
                }
            })?;
        Ok(Self {
            stop: Some(stop),
            thread: Some(thread),
            _display: display.clone(),
        })
    }
}
impl Drop for Listener {
    fn drop(&mut self) {
        self.stop = None;
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
    }
}

/// What the compositor knows about the text with the focus.
#[derive(Clone, Debug, Default, PartialEq)]
struct Told {
    text: String,
    caret: i32,
    anchor: i32,
    rect: [i32; 4],
}
/// The input method of the first seat.
pub(super) struct InputMethod {
    display: Arc<Display>,
    object: ZwpTextInputV3,
    listener: Option<Listener>,
    /// The surface that it works for.
    surface: Option<WlSurface>,
    /// None while it is off.
    told: Option<Told>,
    /// Where the caret was last.
    place: Option<[f32; 4]>,
    commits: u32,
    /// The change that comes next is from the input method.
    is_own_change: bool,
    /// The input method has not seen our last commit. Then it must not get another in this turn.
    is_behind: bool,
}
impl InputMethod {
    /// None if the compositor has none.
    pub fn new(display: &Arc<Display>) -> Option<Self> {
        Some(Self {
            object: display.text_input()?,
            display: display.clone(),
            listener: None,
            surface: None,
            told: None,
            place: None,
            commits: 0,
            is_own_change: false,
            is_behind: false,
        })
    }
    /// The next step of the input method, and the surface that it is for. `until_key` stops after
    /// the mark of the next key.
    pub fn next(&mut self, until_key: bool) -> Option<(WlSurface, Option<Step>)> {
        loop {
            let news = self.display.dispatch().1.texts.news.pop_front()?;
            match news {
                News::Entered(surface) => {
                    self.surface = Some(surface);
                    self.told = None;
                }
                News::Left => {
                    let surface = self.surface.take();
                    self.told = None;
                    // It wants this for each `leave`.
                    self.object.disable();
                    self.commit();
                    if let Some(surface) = surface {
                        return Some((surface, None));
                    }
                }
                News::Step(step, serial) => {
                    self.is_behind = serial != self.commits;
                    if let Some(surface) = &self.surface {
                        self.is_own_change = true;
                        return Some((surface.clone(), Some(step)));
                    }
                }
                News::Key if until_key => return None,
                News::Key => {}
            }
        }
    }
    /// Whether it works for this surface.
    pub fn is_in(&self, surface: &WlSurface) -> bool {
        self.surface.as_ref() == Some(surface)
    }
    /// Tells it about the text with the focus of its window, after a turn. `waker` makes the
    /// function that wakes the thread. Dropping one wakes the thread too, so only make it once.
    pub fn follow<W: Fn() + Send + 'static>(
        &mut self,
        keyboard: &mut Keyboard,
        window: &mut Window,
        waker: impl FnOnce() -> W,
    ) {
        if keyboard.check_composition(window) && self.told.take().is_some() {
            // It forgets its text. It starts again below.
            self.object.disable();
            self.commit();
        }
        if std::mem::take(&mut self.is_behind) && self.told.is_some() {
            return;
        }
        let is_own_change = std::mem::take(&mut self.is_own_change);
        let new = window.takes_composition().then(|| {
            let [x, y, w, h] = window.caret_place(self.place);
            self.place = Some([x, y, w, h]);
            let around = window
                .text_state()
                .unwrap_or_default()
                .without_composition();
            Told {
                text: around.text,
                caret: (around.caret - around.start) as i32,
                anchor: (around.anchor - around.start) as i32,
                rect: [x, y, w.max(1.), h].map(|v| v.round() as i32),
            }
        });
        if new.is_none() {
            self.place = None;
        }
        if new == self.told {
            return;
        }
        let object = &self.object;
        match &new {
            None => object.disable(),
            Some(new) => {
                let is_on = self.told.is_some();
                if !is_on {
                    object.enable();
                    object.set_content_type(ContentHint::None, ContentPurpose::Normal);
                }
                object.set_surrounding_text(new.text.clone(), new.caret, new.anchor);
                if is_on && !is_own_change {
                    object.set_text_change_cause(ChangeCause::Other);
                }
                let [x, y, width, height] = new.rect;
                object.set_cursor_rectangle(x, y, width, height);
            }
        }
        self.told = new;
        self.commit();
        if self.listener.is_none() {
            self.display.mark_keys();
            self.listener = Listener::new(&self.display, waker())
                .inspect_err(|error| log::warn!("no thread for the input method: {error}"))
                .ok();
        }
    }
    fn commit(&mut self) {
        self.object.commit();
        self.commits = self.commits.wrapping_add(1);
        self.display.flush();
    }
}
