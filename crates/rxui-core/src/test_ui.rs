//! A window without a screen, for the tests of applications.
#[cfg(debug_assertions)]
use crate::record::WARNINGS;
use crate::style::Ellipsis;
use crate::{
    Checked, ColorScheme, Cursor, Cx, ElementRef, Entity, FrameCounts, Icon, KeyEvent, MotionEvent,
    PointerButton, PointerLock, RawKeyEvent, Role, View, Warning, WheelPhase, Window, WindowEvent,
    WindowId, Windows,
    app::{self, Life, Opening, Stage},
    clipboard,
    edit::Press,
    embed,
    files::{FileDialog, FileRequest},
    focus::Key,
    key::KeyId,
    menu,
    native::Wish,
    open::{OpenReply, Opened},
    scene::{Color, GlyphUpload, Kind as Shape},
    settings::{self, SystemState},
    standard_text,
    text::{Caret, CaretLine, Fit, FontStyle, Glyph, RichText, TextEngine, TextPart},
    timer,
    tree::{Kind, NONE},
};
use std::{borrow::Cow, fmt, hash::Hash, path::PathBuf, time::Duration};

/// Frames after one action, before [`TestUi::settle`] gives up.
const MOST_FRAMES: usize = 32;

/// Text without fonts, so that tests give the same sizes everywhere.
///
/// Each character is half as wide as the font size. Lines break between any two characters.
#[derive(Clone, Debug, Default)]
pub struct FixedText {
    pub(crate) generation: u32,
}
impl FixedText {
    fn scaled(text: &RichText<'_>) -> bool {
        matches!(text.fit, Fit::Line) && text.spans.iter().any(|span| span.font_scale() != 1.)
    }
    fn advance(text: &RichText<'_>, at: usize) -> f32 {
        let index = text.spans.partition_point(|span| span.end() <= at);
        let scale = text.spans.get(index).map_or(1., |s| s.font_scale());
        text.style.size * scale / 2.
    }
    /// What a text shows in lines of `most` characters, cut at one place.
    fn cut(text: &str, most: usize, lines: usize, ellipsis: Ellipsis) -> String {
        let most = most.max(1);
        let mut left = lines.max(1);
        let mut shown = String::new();
        let mut paragraphs = text.split('\n').peekable();
        while let Some(paragraph) = paragraphs.next() {
            let count = paragraph.chars().count();
            let needed = count.div_ceil(most).max(1);
            let is_last = paragraphs.peek().is_none();
            if needed < left || needed == left && is_last {
                left -= needed;
                shown.push_str(paragraph);
                if !is_last {
                    shown.push('\n');
                }
                continue;
            }
            let room = left * most - 1;
            let end = match ellipsis {
                Ellipsis::End => 0,
                Ellipsis::Start => most - 1,
                Ellipsis::Middle => (most - 1) / 2,
            };
            shown.extend(paragraph.chars().take(room - end));
            shown.push('…');
            shown.extend(paragraph.chars().skip(count.saturating_sub(end)));
            break;
        }
        shown
    }
    /// Lays text out, with a part of the free room of each line at its left.
    fn lay_out(
        text: &str,
        style: &FontStyle,
        fit: Fit,
        share: f32,
        out: &mut Vec<Glyph>,
    ) -> [f32; 2] {
        let advance = style.size / 2.;
        if let Fit::Lines {
            width,
            lines,
            ellipsis,
        } = fit
        {
            let text = Self::cut(text, (width / advance) as usize, lines as usize, ellipsis);
            return Self::lay_out(&text, style, Fit::Wrap(width), share, out);
        }
        let (room, wraps) = match fit {
            Fit::Line => (f32::INFINITY, false),
            Fit::Wrap(width) => (width, true),
            Fit::Ellipsis(width) | Fit::Lines { width, .. } => (width, false),
        };
        let most = ((room / advance) as usize).max(1);
        let (mut lines, mut widest) = (0, 0);
        for paragraph in text.split(|c| wraps && c == '\n') {
            let count = paragraph.chars().count();
            let cut = !wraps && count > most;
            for (i, c) in paragraph.chars().enumerate() {
                let (line, column) = if wraps { (i / most, i % most) } else { (0, i) };
                if cut && i >= most {
                    break;
                }
                let c = if cut && i == most - 1 { '…' } else { c };
                let left = match wraps && share > 0. {
                    true => {
                        let length = (count - line * most).min(most);
                        ((room - length as f32 * advance) * share).max(0.).round()
                    }
                    false => 0.,
                };
                if c != ' ' {
                    out.push(Glyph {
                        rect: [
                            left + column as f32 * advance,
                            (lines + line) as f32 * style.line_height,
                            advance,
                            style.line_height,
                        ],
                        // The tests of this crate read the character here.
                        texels: [c as u32 as f32, 0., 1., 1.],
                        kind: Shape::Glyph,
                    });
                }
            }
            widest = widest.max(count.min(most));
            lines += if wraps {
                count.div_ceil(most).max(1)
            } else {
                1
            };
        }
        [widest as f32 * advance, lines as f32 * style.line_height]
    }
}
impl TextEngine for FixedText {
    fn measure(&mut self, text: &str, style: &FontStyle, fit: Fit) -> [f32; 2] {
        Self::lay_out(text, style, fit, 0., &mut Vec::new())
    }
    fn glyphs(
        &mut self,
        text: &str,
        style: &FontStyle,
        fit: Fit,
        _: f32,
        out: &mut Vec<Glyph>,
    ) -> [f32; 2] {
        Self::lay_out(text, style, fit, 0., out)
    }
    fn aligned_glyphs(
        &mut self,
        text: &str,
        style: &FontStyle,
        width: f32,
        share: f32,
        _: f32,
        out: &mut Vec<Glyph>,
    ) -> [f32; 2] {
        Self::lay_out(text, style, Fit::Wrap(width), share, out)
    }
    fn measure_rich(&mut self, text: &RichText<'_>) -> [f32; 2] {
        if Self::scaled(text) {
            let width = text
                .text
                .char_indices()
                .map(|(at, _)| Self::advance(text, at))
                .sum();
            [width, text.style.line_height]
        } else {
            self.measure(text.text, &text.style, text.fit)
        }
    }
    fn rich_caret_lines(&mut self, text: &RichText<'_>, out: &mut Vec<CaretLine>) {
        if !Self::scaled(text) {
            return self.caret_lines(
                text.text,
                &text.style,
                text.fit,
                text.share.unwrap_or(0.),
                out,
            );
        }
        use unicode_segmentation::UnicodeSegmentation;
        let mut line = CaretLine::default();
        let mut x = 0.;
        for (at, part) in text.text.grapheme_indices(true) {
            let end = x + part
                .char_indices()
                .map(|(i, _)| Self::advance(text, at + i))
                .sum::<f32>();
            line.carets.push(Caret { at, x, end });
            x = end;
        }
        line.finish(text.text.len(), text.fit, 0.);
        out.push(line);
    }
    fn rich_glyphs(
        &mut self,
        text: &RichText<'_>,
        _: f32,
        out: &mut Vec<Glyph>,
        parts: &mut Vec<TextPart>,
    ) -> [f32; 2] {
        let RichText { style, fit, .. } = text;
        let first = out.len();
        if let Fit::Lines { .. } = fit {
            let share = text.share.unwrap_or(0.);
            let size = Self::lay_out(text.text, style, *fit, share, out);
            parts.push(TextPart {
                span: text.spans.len(),
                rect: [0., 0., size[0], size[1]],
                baseline: style.size,
                glyphs: out.len() - first,
            });
            return size;
        }
        // Each character has a glyph this way.
        let solid: String = text.text.chars().map(|_| 'x').collect();
        let mut places = Vec::new();
        let share = text.share.unwrap_or(0.);
        let mut size = Self::lay_out(&solid, style, *fit, share, &mut places);
        if Self::scaled(text) {
            let mut x = 0.;
            for ((at, _), place) in text.text.char_indices().zip(&mut places) {
                place.rect[0] = x;
                place.rect[2] = Self::advance(text, at);
                x += place.rect[2];
            }
            size[0] = x;
        }
        for ((at, c), place) in text.text.char_indices().zip(places) {
            let span = text.spans.iter().take_while(|s| s.end() <= at).count();
            let [x, y, width, height] = place.rect;
            if c != ' ' {
                let texels = [c as u32 as f32, 0., 1., 1.];
                out.push(Glyph { texels, ..place });
            }
            let glyphs = out.len() - first;
            match parts.last_mut() {
                Some(last) if last.span == span && last.rect[1] == y => {
                    last.rect[2] = x + width - last.rect[0];
                    last.glyphs = glyphs;
                }
                _ => parts.push(TextPart {
                    span,
                    rect: [x, y, width, height],
                    baseline: y + style.size,
                    glyphs,
                }),
            }
        }
        size
    }
    fn icon(&mut self, icon: Icon, size: f32, _: f32) -> Option<Glyph> {
        Some(Glyph {
            rect: [0., 0., size, size],
            // The tests of this crate see a character of the private area.
            texels: [(0xe000 + Icon::code(Some(icon))) as f32, 0., 1., 1.],
            kind: Shape::Glyph,
        })
    }
    fn shadow(&mut self, glyph: &Glyph, blur: f32, spread: f32) -> Option<Glyph> {
        let more = blur * 1.5 + spread;
        let [x, y, width, height] = glyph.rect;
        Some(Glyph {
            rect: [x - more, y - more, width + more * 2., height + more * 2.],
            ..*glyph
        })
    }
    fn texture_size(&self) -> u32 {
        1
    }
    fn take_uploads(&mut self) -> Vec<GlyphUpload> {
        Vec::new()
    }
    fn upload_again(&mut self) {}
    fn generation(&self) -> u32 {
        self.generation
    }
}

/// Which element a test means.
///
/// A text means the element that shows exactly this text. A [`Role`] and a pair such as
/// `(Role::Button, "Save")` work too. With a role, the text can also be the name that assistive
/// technology says, such as that of a switch with a label inside or of an input after a label.
#[derive(Clone, Default)]
pub struct Find {
    text: Option<String>,
    is_part: bool,
    role: Option<Role>,
    key: Option<KeyId>,
    reference: Option<ElementRef>,
    inside: Option<Box<Find>>,
    nth: Option<usize>,
}
impl Find {
    /// The element with this whole text. An empty input also has the text of its placeholder.
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: Some(text.into()),
            ..Self::default()
        }
    }
    /// An element whose text contains this one.
    pub fn containing(text: impl Into<String>) -> Self {
        Self {
            is_part: true,
            ..Self::text(text)
        }
    }
    /// An element with this role.
    pub fn role(role: Role) -> Self {
        Self {
            role: Some(role),
            ..Self::default()
        }
    }
    /// The element that got this key from [`Element::key`](crate::Element::key). Numbers need the
    /// type that they have there.
    pub fn key(key: impl Hash) -> Self {
        Self {
            key: Some(KeyId::of(key)),
            ..Self::default()
        }
    }
    /// The element that got this reference.
    pub fn reference(reference: &ElementRef) -> Self {
        Self {
            reference: Some(reference.clone()),
            ..Self::default()
        }
    }
    /// Only inside of another element. The content of a popup is inside of the elements around
    /// the place where the popup is written.
    #[must_use]
    pub fn inside(mut self, other: impl Into<Self>) -> Self {
        self.inside = Some(Box::new(other.into()));
        self
    }
    /// The one with this number of those that fit, from zero in the order of drawing.
    #[must_use]
    pub fn nth(mut self, n: usize) -> Self {
        self.nth = Some(n);
        self
    }
}
impl fmt::Debug for Find {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.role {
            Some(role) => write!(f, "{role:?}")?,
            None => f.write_str("element")?,
        }
        if let Some(text) = &self.text {
            let how = if self.is_part { "containing " } else { "" };
            write!(f, " {how}{text:?}")?;
        }
        if self.key.is_some() {
            f.write_str(" with the key")?;
        }
        if self.reference.is_some() {
            f.write_str(" with the reference")?;
        }
        if let Some(n) = self.nth {
            write!(f, " number {n}")?;
        }
        match &self.inside {
            Some(other) => write!(f, " inside of {other:?}"),
            None => Ok(()),
        }
    }
}
impl From<&str> for Find {
    fn from(text: &str) -> Self {
        Self::text(text)
    }
}
impl From<&String> for Find {
    fn from(text: &String) -> Self {
        Self::text(text)
    }
}
impl From<Role> for Find {
    fn from(role: Role) -> Self {
        Self::role(role)
    }
}
impl From<(Role, &str)> for Find {
    fn from((role, text): (Role, &str)) -> Self {
        Self {
            role: Some(role),
            ..Self::text(text)
        }
    }
}
impl From<&ElementRef> for Find {
    fn from(reference: &ElementRef) -> Self {
        Self::reference(reference)
    }
}

/// How an element was when a test found it.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TestElement {
    /// Its own text, without an ellipsis where it is cut. Empty for a container.
    pub text: String,
    /// What an input shows while it is empty.
    pub placeholder: String,
    /// What it is, from its kind or from
    /// [`Element::accessibility_role`](crate::Element::accessibility_role).
    pub role: Role,
    /// What assistive technology calls it.
    pub name: String,
    /// Help beside the name.
    pub description: String,
    /// The value of a control that is not a text input.
    pub value: String,
    /// The number of a slider or a progress.
    pub number: Option<f32>,
    /// Whether a check box, a switch or a radio button is on.
    pub checked: Option<Checked>,
    /// Whether it is chosen among others.
    pub selected: Option<bool>,
    /// Whether what it opens is open.
    pub expanded: Option<bool>,
    /// The keyboard is here, while another element has the focus.
    pub is_active: bool,
    /// Its value cannot be used.
    pub is_invalid: bool,
    /// Left, top, width and height in logical pixels of the window.
    pub rect: [f32; 4],
    /// The part of [`Self::rect`] that no area around it cuts off. Something can still be above.
    pub visible: [f32; 4],
    /// Product of its opacity and those around it. What is disabled is paler.
    pub opacity: f32,
    /// It, or something around it, is disabled. What is inert is not.
    pub is_disabled: bool,
    /// It has the keyboard focus.
    pub has_focus: bool,
    /// The color of its text.
    pub color: Color,
    /// The background while nothing points at it.
    pub background: Color,
    /// The color of its border.
    pub border_color: Color,
    /// Size of its text in logical pixels.
    pub font_size: f32,
}
impl TestElement {
    /// The middle of the visible part.
    pub fn center(&self) -> [f32; 2] {
        let [x, y, w, h] = self.visible;
        [x + w / 2., y + h / 2.]
    }
}

/// What a window shows, see [`TestUi::picture`].
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TestPicture {
    /// Width and height in pixels.
    pub size: [u32; 2],
    /// Red, green, blue and alpha of each pixel, row by row.
    pub pixels: Vec<u8>,
}
impl TestPicture {
    /// The color at a place, counted from the top left corner.
    ///
    /// # Panics
    /// If the place is outside.
    pub fn pixel(&self, [x, y]: [u32; 2]) -> [u8; 4] {
        let [width, height] = self.size;
        assert!(
            x < width && y < height,
            "{x}, {y} is outside of the picture"
        );
        let start = (y as usize * width as usize + x as usize) * 4;
        self.pixels[start..start + 4]
            .try_into()
            .expect("four bytes")
    }
}
impl fmt::Debug for TestPicture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TestPicture({} x {})", self.size[0], self.size[1])
    }
}

/// What the content of a window wants from the system, see [`TestUi::requested`].
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Requested {
    /// It has the pointer, or asks for it.
    pub wants_pointer_lock: bool,
    /// The last call of [`WindowHandle::set_fullscreen`](crate::WindowHandle::set_fullscreen), or
    /// the state that the test told since then.
    pub is_fullscreen: bool,
    /// The window was minimized and has not been brought back to the front.
    pub is_minimized: bool,
    is_fixed_size: bool,
    /// The application hides the pointer without a lock.
    pub is_cursor_hidden: bool,
    /// The shape of the pointer at its last position.
    pub cursor: Cursor,
    /// It wants to be in front with the keyboard, because of
    /// [`WindowHandle::focus`](crate::WindowHandle::focus) or because it refused to quit. The answer
    /// is [`WindowEvent::Focus`].
    pub wants_focus: bool,
    /// The text in the title bar. It is empty for a window that the test opened itself.
    pub title: String,
    /// The colors that the title bar has to have, because of [`Cx::set_theme_mode`] or
    /// [`WindowOptions::theme`](crate::WindowOptions::theme). None means as the system is set.
    pub color_scheme: Option<ColorScheme>,
}

/// A view in a window without a screen, for tests.
///
/// It finds visible elements by what the user sees, and uses them with the pointer and the
/// keyboard. Each action also runs the frames that follow from it. If a test finds no element or
/// more than one, it panics with a list of what is there.
///
/// ```
/// # extern crate rxui_core as rxui;
/// use rxui::{Role, TestUi, Ui, Value, View};
///
/// struct Counter(Value<u32>);
/// impl View for Counter {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.label(self.0.derive(|n| format!("{n} clicks")));
///         ui.button("More").on_click(|this, _| this.0.update(|n| *n += 1));
///     }
/// }
///
/// let mut t = TestUi::new(Counter(Value::new(0)), [400., 300.]);
/// t.click((Role::Button, "More"));
/// assert!(t.has("1 clicks"));
/// ```
///
/// Tests can [open](Self::open) several windows, and the application can too. All methods mean the
/// current one, which [`Self::switch_to`] changes.
#[derive(Debug)]
pub struct TestUi<V: 'static, E = FixedText> {
    view: Entity<V>,
    /// The current one has the elements.
    windows: Windows,
    current: WindowId,
    wishes: Vec<(WindowId, Requested)>,
    life: Life,
    /// Dialogs for files that wait for an answer.
    files: Vec<FileRequest>,
    opened: Vec<Opened>,
    window_error: Option<std::io::Error>,
    _desktop: menu::Desktop,
    engine: E,
    time: Duration,
    /// Warnings of this thread before the test.
    #[cfg(debug_assertions)]
    before: usize,
}
impl<V: View> TestUi<V> {
    /// Shows a view in a window of this size in logical pixels.
    pub fn new(view: V, size: [f32; 2]) -> Self {
        Self::of(&Entity::new(view), size)
    }
    /// Shows a view that something else has too, such as another window.
    pub fn of(view: &Entity<V>, size: [f32; 2]) -> Self {
        Self::with_engine(view, size, FixedText::default())
    }
}
impl<V: View, E: TextEngine> Stage for TestUi<V, E> {
    fn contents(&mut self) -> &mut Windows {
        &mut self.windows
    }
    fn open(&mut self, opening: Opening) -> std::io::Result<()> {
        if let Some(error) = self.window_error.take() {
            return Err(error);
        }
        let (size, title) = (opening.options.size, opening.options.title.get());
        let is_fullscreen = opening.options.is_fullscreen;
        let position = opening.options.position;
        let is_maximized = opening.options.is_maximized;
        let is_resizable = opening.options.is_resizable;
        let id = opening.open(&mut self.windows, size, 1.);
        self.prepare(id);
        self.on(id).set_placement(position, is_maximized);
        let wishes = self.wishes_of(id);
        wishes.is_fixed_size = !is_resizable;
        (wishes.title, wishes.is_fullscreen) = (title, is_fullscreen);
        Ok(())
    }
    fn close(&mut self, id: WindowId) {
        self.windows.close(id);
        self.wishes.retain(|w| w.0 != id);
        if self.current == id
            && let Some(other) = self.windows.ids().next()
        {
            self.current = other;
        }
    }
    fn bring_to_front(&mut self, id: WindowId) {
        let wishes = self.wishes_of(id);
        wishes.wants_focus = true;
        wishes.is_minimized = false;
    }
    fn minimize(&mut self, id: WindowId) {
        let wishes = self.wishes_of(id);
        wishes.is_minimized = true;
        wishes.wants_focus = false;
    }
    fn toggle_maximized(&mut self, id: WindowId) {
        let wishes = self.wishes_of(id);
        if !wishes.is_fullscreen && !wishes.is_fixed_size {
            let window = self.on(id);
            let handle = window.handle();
            window.set_placement(handle.position(), !handle.is_maximized());
        }
    }
    fn ask_for_files(&mut self, _: Option<WindowId>, request: FileRequest) {
        self.files.push(request);
    }
    fn show(&mut self, what: Opened, reply: OpenReply) {
        self.opened.push(what);
        reply.finish(Ok(()));
    }
}
#[cfg(feature = "devtools")]
impl<V: View, E: TextEngine> crate::devtools::Access for TestUi<V, E> {
    fn contents(&mut self) -> &mut Windows {
        &mut self.windows
    }
    fn is_hidden(&mut self, _: WindowId) -> bool {
        false
    }
    fn interval(&mut self, _: WindowId) -> Duration {
        crate::devtools::USUAL_INTERVAL
    }
    fn resize(&mut self, id: WindowId, size: [f32; 2]) {
        self.on(id).resize(size, 1.);
    }
    fn time(&self) -> Duration {
        self.time
    }
    fn advance(&mut self, id: WindowId) {
        self.frame_of(id);
    }
    fn picture(&mut self, id: WindowId) -> Vec<u8> {
        let window = self.windows.get(id).expect("the window is open");
        crate::devtools::picture(window, &mut self.engine)
    }
}
impl<V: View, E: TextEngine> TestUi<V, E> {
    /// Uses other texts than [`FixedText`], such as an [`Engine`](crate::engine::Engine) with the
    /// fonts of the application.
    pub fn with_engine(view: &Entity<V>, size: [f32; 2], engine: E) -> Self {
        #[cfg(debug_assertions)]
        let before = WARNINGS.with_borrow(Vec::len);
        clipboard::use_own();
        menu::forget();
        settings::forget();
        standard_text::forget();
        app::forget_requests();
        let desktop = menu::Desktop::enter();
        let mut windows = Windows::new();
        let current = windows.open(view, size, 1.);
        let mut test = Self {
            view: view.clone(),
            windows,
            current,
            wishes: Vec::new(),
            life: Life {
                opened: 1,
                ..Life::default()
            },
            files: Vec::new(),
            opened: Vec::new(),
            window_error: None,
            _desktop: desktop,
            engine,
            time: timer::now(),
            #[cfg(debug_assertions)]
            before,
        };
        test.prepare(current);
        test.settle();
        test
    }

    /// Opens another window, whose content can come from the others in a
    /// [`Movable`](crate::Movable). The current window stays the same.
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// use rxui::{Entity, Movable, TestUi, Ui, Value, View};
    ///
    /// struct Note(Value<String>);
    /// impl View for Note {
    ///     fn build(&self, ui: &mut Ui<'_, Self>) {
    ///         ui.text_input(&self.0).placeholder("Note");
    ///     }
    /// }
    /// /// Shows the note, or a button that takes it from the other window.
    /// struct Desk(Movable, Value<bool>);
    /// impl View for Desk {
    ///     fn build(&self, ui: &mut Ui<'_, Self>) {
    ///         ui.when(|this| this.1.get(), |this, ui| {
    ///             ui.movable(&this.0);
    ///         });
    ///         ui.button("Take").on_click(|this, _| this.1.set(true));
    ///     }
    /// }
    ///
    /// let note = Movable::new(&Entity::new(Note(Value::default())));
    /// let first = Desk(note.clone(), Value::new(true));
    /// let mut t = TestUi::new(first, [400., 300.]);
    /// let first = t.current();
    /// let second = t.open(&Entity::new(Desk(note, Value::new(false))), [400., 300.]);
    /// t.click("Note");
    /// t.write("half a sen");
    /// t.switch_to(second);
    /// t.click("Take");
    /// t.write("tence");
    /// assert!(t.find("half a sentence").has_focus);
    /// t.switch_to(first);
    /// assert!(!t.has("half a sentence"));
    /// ```
    pub fn open<W: View>(&mut self, view: &Entity<W>, size: [f32; 2]) -> WindowId {
        let id = self.windows.open(view, size, 1.);
        self.life.opened += 1;
        self.prepare(id);
        self.settle();
        id
    }
    /// Refuses the next window requested by the application with this error.
    /// Windows that the test opens directly with [`Self::open`] are unaffected.
    pub fn fail_next_window(&mut self, error: std::io::Error) {
        self.window_error = Some(error);
    }
    fn prepare(&mut self, id: WindowId) {
        let time = self.time;
        self.on(id).set_time(time);
        self.on(id).set_shortcuts(true);
    }
    /// Closes a window without asking its views. If it was the current one, the first of the others
    /// is it now. Without another one, the application [quits](Self::has_quit).
    ///
    /// # Panics
    /// If it is closed already.
    #[track_caller]
    pub fn close(&mut self, id: WindowId) {
        assert!(self.windows.ids().any(|w| w == id), "the window is closed");
        Stage::close(self, id);
        self.settle();
    }
    /// Uses the button in the title bar of the current window. Returns whether the window closed,
    /// which means that no view refused.
    ///
    /// See [`Cx::on_close_request`] for an example.
    pub fn request_close(&mut self) -> bool {
        let id = self.current;
        self.window().handle().request_close();
        self.settle();
        !self.windows.ids().any(|w| w == id)
    }
    /// Uses "Quit" in the menu, or the Dock. Returns whether the application quit.
    pub fn request_quit(&mut self) -> bool {
        app::request(app::Request::AskToQuit);
        self.settle();
        self.has_quit()
    }
    /// Whether the application quit, by [`Cx::quit`], by [`Cx::request_quit`] or because its last
    /// window closed. Most other methods panic then, because no window is left.
    pub fn has_quit(&self) -> bool {
        self.life.is_over
    }
    /// Chooses the item with this title in the menus of [`Cx::set_menus`]. The current window is the
    /// one with the focus.
    ///
    /// # Panics
    /// If there is no such item, or if it is disabled.
    #[track_caller]
    pub fn choose_menu(&mut self, title: &str) {
        let item = menu::find(|item| item.title == title);
        let item = item.unwrap_or_else(|| panic!("the menus have no {title:?}"));
        let was_chosen = self.window().choose_item(&item);
        assert!(was_chosen, "{title:?} is disabled or has no listener");
        self.settle();
    }
    /// The dialog for files that the application opened first and that has no answer yet.
    pub fn file_dialog(&self) -> Option<&FileDialog> {
        self.files.first().map(|request| &request.dialog)
    }
    /// Answers [`Self::file_dialog`] with these paths. An empty list means that the user chose
    /// nothing.
    ///
    /// # Panics
    /// If there is no dialog.
    #[track_caller]
    pub fn choose_files(&mut self, paths: impl IntoIterator<Item = impl Into<PathBuf>>) {
        assert!(!self.files.is_empty(), "no dialog for files is open");
        let request = self.files.remove(0);
        request
            .answer
            .send(Ok(paths.into_iter().map(Into::into).collect()));
        self.settle();
    }
    /// Answers the oldest file dialog with a host error.
    ///
    /// # Panics
    /// If there is no dialog.
    #[track_caller]
    pub fn fail_file_dialog(&mut self, error: std::io::Error) {
        assert!(!self.files.is_empty(), "no dialog for files is open");
        self.files.remove(0).answer.send(Err(error));
        self.settle();
    }
    /// What the application gave to other programs so far with [`Cx::open_url`],
    /// [`Cx::open_file`] and [`Cx::reveal_file`]. A test opens nothing.
    pub fn opened(&self) -> &[Opened] {
        &self.opened
    }
    /// The current window as rows of red, green, blue and alpha, drawn with the CPU at this scale.
    /// Alpha is multiplied into the colors.
    ///
    /// Texts need a real engine, see [`TestUi::with_engine`]. [`FixedText`] has no glyphs. The CPU
    /// draws the same pixels on all computers with the same fonts.
    pub fn picture(&mut self, scale: f32) -> TestPicture {
        self.settle();
        let id = self.current;
        let engine = &mut self.engine;
        let window = self.windows.get(id).expect("the window is open");
        let size = window.around.size.get();
        window.resize(size, scale);
        let physical = window.physical_size();
        let pixels = embed::picture(window, engine);
        window.resize(size, 1.);
        self.settle();
        TestPicture {
            size: physical.map(|side| side as u32),
            pixels,
        }
    }
    /// Sets what [`Cx::system`] tells. Each test starts with the default.
    pub fn set_system(&mut self, state: SystemState) {
        settings::set_system(state);
        self.settle();
    }
    /// The text that the application copied last, or that the test gave to [`Self::copy`]. Each
    /// `TestUi` starts with an empty clipboard, which is not the one of the system.
    pub fn clipboard(&self) -> Option<String> {
        clipboard::read()
    }
    /// Copies a text as another program does.
    pub fn copy(&mut self, text: &str) {
        clipboard::write(text);
    }
    /// The windows in the order in which they opened.
    pub fn windows(&self) -> Vec<WindowId> {
        self.windows.ids().collect()
    }
    /// The window that all methods mean.
    pub fn current(&self) -> WindowId {
        self.current
    }
    /// Makes a window the current one. The windows do not get or lose the keyboard focus of the
    /// system by this, see [`Self::window_event`].
    ///
    /// # Panics
    /// If it is closed.
    #[track_caller]
    pub fn switch_to(&mut self, id: WindowId) {
        assert!(self.windows.ids().any(|w| w == id), "the window is closed");
        self.current = id;
        self.window();
    }
    fn on(&mut self, id: WindowId) -> &mut Window {
        assert!(!self.life.is_over, "the application has quit");
        self.windows.get(id).expect("the window is open")
    }
    /// The current window. All methods leave the elements there.
    fn shown(&self) -> &Window {
        self.windows.last().expect("a window has the elements")
    }

    /// What the content of the window wants from the system. A test answers with
    /// [`Self::window_event`]. A window without a screen does nothing by itself, but ends a lock
    /// or a request for one as soon as the application asks for that.
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// use rxui::{PointerLock, TestUi, Ui, Value, View, WindowEvent};
    ///
    /// struct Game(Value<bool>);
    /// impl View for Game {
    ///     fn build(&self, ui: &mut Ui<'_, Self>) {
    ///         ui.column()
    ///             .on_window(|this, change, _| {
    ///                 if let WindowEvent::Lock(lock) = change {
    ///                     this.0.set(lock.is_active());
    ///                 }
    ///             })
    ///             .show(|ui| {
    ///                 ui.button("Steer")
    ///                     .on_click(|_, cx| cx.window().unwrap().lock_pointer());
    ///             });
    ///     }
    /// }
    ///
    /// let mut t = TestUi::new(Game(Value::new(false)), [400., 300.]);
    /// t.click("Steer");
    /// assert!(t.requested().wants_pointer_lock);
    /// t.window_event(WindowEvent::Lock(PointerLock::Locked));
    /// assert!(t.read(|game| game.0.get()));
    /// ```
    pub fn requested(&self) -> Requested {
        let found = self.wishes.iter().find(|w| w.0 == self.current);
        let window = self.shown();
        Requested {
            cursor: window.cursor(),
            is_cursor_hidden: window.hides_cursor(),
            ..found.map_or_else(Requested::default, |w| w.1.clone())
        }
    }
    /// Tells the current window that something about it changed, as the host does. This can be the
    /// answer to something in [`Self::requested`]. The loss of the focus ends the pointer lock.
    pub fn window_event(&mut self, event: WindowEvent) {
        let id = self.current;
        if event == WindowEvent::Focus(false) {
            self.unlock(id);
        }
        let wishes = self.wishes_of(id);
        match event {
            WindowEvent::Lock(lock) => wishes.wants_pointer_lock = lock.is_active(),
            WindowEvent::LockRefused => wishes.wants_pointer_lock = false,
            WindowEvent::Fullscreen(is_on) => wishes.is_fullscreen = is_on,
            WindowEvent::Focus(has_focus) => {
                wishes.wants_focus &= !has_focus;
                wishes.is_minimized &= !has_focus;
            }
        }
        self.on(id).window_event(event);
        self.settle();
    }
    fn wishes_of(&mut self, id: WindowId) -> &mut Requested {
        let at = self.wishes.iter().position(|w| w.0 == id);
        let at = at.unwrap_or_else(|| {
            self.wishes.push((id, Requested::default()));
            self.wishes.len() - 1
        });
        &mut self.wishes[at].1
    }
    /// Releases held input on focus loss or at the end of a pointer lock.
    fn unlock(&mut self, id: WindowId) {
        let had_lock = std::mem::take(&mut self.wishes_of(id).wants_pointer_lock);
        let window = self.on(id);
        window.forget_alt();
        while let Some((code, _)) = window.raw_held.last() {
            window.raw_key(RawKeyEvent {
                code: *code,
                is_pressed: false,
                is_repeat: false,
            });
        }
        window.cancel_buttons();
        if !had_lock {
            return;
        }
        window.window_event(match window.known().lock.is_active() {
            true => WindowEvent::Lock(PointerLock::Off),
            false => WindowEvent::LockRefused,
        });
    }
    /// Takes the new wishes of all windows. Returns whether there were any.
    fn take_wishes(&mut self) -> bool {
        let mut life = std::mem::take(&mut self.life);
        let mut any = life.serve(self);
        self.life = life;
        for id in self.windows() {
            if let Some(title) = self.on(id).take_title() {
                self.wishes_of(id).title = title;
            }
            self.wishes_of(id).color_scheme = self.on(id).title_scheme();
            for wish in self.on(id).take_wishes() {
                any = true;
                match wish {
                    Wish::Lock => {
                        self.wishes_of(id).wants_pointer_lock = true;
                        let window = self.on(id);
                        let is_waiting = !window.known().lock.is_active();
                        window.native.is_waiting.set(is_waiting);
                    }
                    Wish::Unlock => {
                        if self.wishes_of(id).wants_pointer_lock {
                            self.unlock(id);
                        }
                    }
                    // The system has the pointer from now on.
                    Wish::Drag => self.on(id).cancel_buttons(),
                    Wish::Fullscreen(is_on) => self.wishes_of(id).is_fullscreen = is_on,
                }
            }
        }
        any
    }

    /// What RXUI found wrong in the code of the application since the test began, with the place in
    /// the code. The checks run only in debug builds, so it is empty in others.
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// use rxui::{TestUi, Ui, View};
    ///
    /// struct Counter(u32);
    /// impl View for Counter {
    ///     fn build(&self, ui: &mut Ui<'_, Self>) {
    ///         ui.part(|this, ui| {
    ///             ui.label(this.0.to_string());
    ///         });
    ///         // `cx.notify()` is missing.
    ///         ui.button("More").on_click(|this, _| this.0 += 1);
    ///     }
    /// }
    /// let mut t = TestUi::new(Counter(0), [400., 300.]);
    /// assert_eq!(t.warnings(), []);
    /// t.click("More");
    /// # #[cfg(debug_assertions)]
    /// assert!(t.warnings()[0].message.contains("Call `cx.notify()`"));
    /// ```
    pub fn warnings(&self) -> Vec<Warning> {
        #[cfg(debug_assertions)]
        return WARNINGS.with_borrow(|all| all[self.before..].to_vec());
        #[cfg(not(debug_assertions))]
        Vec::new()
    }

    /// Runs one frame of the current window, also if nothing changed. Tests of the cost of a change need it.
    pub fn frame(&mut self) -> FrameCounts {
        self.frame_of(self.current)
    }
    fn frame_of(&mut self, id: WindowId) -> FrameCounts {
        let window = self.windows.get(id).expect("the window is open");
        let counts = window.frame(&mut self.engine);
        // A frame that no one takes is still waiting.
        window.scene();
        counts
    }
    /// Runs frames of all windows until nothing is left to do. Needed after a change outside of [`Self::update`].
    ///
    /// # Panics
    /// If each of many frames asks for another one.
    pub fn settle(&mut self) {
        for _ in 0..MOST_FRAMES {
            let mut is_idle = !self.take_wishes();
            for id in self.windows() {
                if self.on(id).needs_frame() {
                    is_idle = false;
                    self.frame_of(id);
                }
            }
            #[cfg(feature = "devtools")]
            if is_idle && !self.has_quit() && crate::devtools::serve(self, true) {
                is_idle = false;
            }
            if is_idle {
                if !self.has_quit() {
                    // The other methods look there.
                    self.window();
                }
                return;
            }
        }
        panic!("the window still changes after {MOST_FRAMES} frames");
    }
    /// The view.
    pub fn view(&self) -> &Entity<V> {
        &self.view
    }
    /// Reads the view.
    pub fn read<R>(&self, f: impl FnOnce(&V) -> R) -> R {
        self.view.read(f)
    }
    /// Changes the view.
    pub fn update<R>(&mut self, f: impl FnOnce(&mut V, &mut Cx<'_, V>) -> R) -> R {
        let result = self.view.update(f);
        self.settle();
        result
    }
    /// Does what happens after new code was loaded.
    #[cfg(all(test, feature = "hot-reload"))]
    pub(crate) fn reload(&mut self) -> u32 {
        crate::hot::reload(&mut self.windows)
    }
    /// The window, for what this type does not have. [`Self::settle`] shows the result.
    pub fn window(&mut self) -> &mut Window {
        self.on(self.current)
    }
    /// Lets time pass, for the caret, for double clicks and for [`Cx::after`].
    pub fn advance(&mut self, by: Duration) {
        // An animation that a change starts begins now, not at the new time.
        self.settle();
        let end = self.time + by;
        // Each timer runs at its own time, so one that it starts can run too.
        while let Some(at) = timer::next().filter(|at| *at <= end) {
            self.time = at.max(self.time);
            self.set_time();
        }
        self.time = end;
        self.set_time();
    }
    fn set_time(&mut self) {
        let time = self.time;
        for id in self.windows() {
            self.on(id).set_time(time);
        }
        self.settle();
    }
    /// Waits until all tasks of this thread have given their results, such as those of
    /// [`Cx::spawn`]. Timers are not among them, see [`Self::advance`].
    ///
    /// # Panics
    /// If one still runs after ten seconds.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn finish_tasks(&mut self) {
        let start = std::time::Instant::now();
        self.settle();
        while crate::tasks::running() > 0 {
            let time = start.elapsed();
            assert!(time.as_secs() < 10, "a task still runs after ten seconds");
            std::thread::sleep(Duration::from_micros(200));
            self.settle();
        }
    }
    /// Changes the size of the window.
    pub fn resize(&mut self, size: [f32; 2]) {
        self.window().resize(size, 1.);
        self.settle();
    }

    /// The element that fits.
    ///
    /// # Panics
    /// If it is not visible, or if several fit.
    #[track_caller]
    pub fn find(&self, what: impl Into<Find>) -> TestElement {
        self.describe(self.one(&what.into()))
    }
    /// All visible elements that fit, in the order of drawing.
    pub fn find_all(&self, what: impl Into<Find>) -> Vec<TestElement> {
        let all = self.all(&what.into());
        all.into_iter().map(|e| self.describe(e)).collect()
    }
    /// Whether an element that fits is visible.
    pub fn has(&self, what: impl Into<Find>) -> bool {
        !self.all(&what.into()).is_empty()
    }
    /// All visible texts in the order of drawing.
    pub fn texts(&self) -> Vec<String> {
        let all = self.visible().into_iter().map(|e| self.own_text(e));
        all.filter(|t| !t.is_empty()).map(Cow::into_owned).collect()
    }
    /// Visible elements that assistive technology says without a name: what takes clicks or the
    /// focus, lists, popups and pictures. A name without a letter or a digit, such as "+", counts
    /// as none, because screen readers often leave it out.
    ///
    /// A test can check each page of an application with it:
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// # use rxui::{TestUi, Ui, Value, View};
    /// struct Search(Value<String>);
    /// impl View for Search {
    ///     fn build(&self, ui: &mut Ui<'_, Self>) {
    ///         ui.label("Search");
    ///         ui.text_input(&self.0);
    ///         ui.button("×").accessibility_label("Clear");
    ///     }
    /// }
    /// let t = TestUi::new(Search(Value::default()), [400., 300.]);
    /// assert_eq!(t.unnamed(), []);
    /// ```
    pub fn unnamed(&self) -> Vec<TestElement> {
        let tree = &self.shown().tree;
        let is_hidden = |e: u32| {
            let around = tree.path(e).into_iter().map(|(e, _)| e);
            around
                .chain([e])
                .any(|e| self.shown().facts_now(e).is_hidden)
        };
        let mut all = self.visible();
        all.retain(|e| {
            if !self.shown().is_shown(*e) {
                return false;
            }
            let role = self.shown().role(*e);
            let is_named_kind = matches!(
                role,
                Role::List | Role::ListBox | Role::Table | Role::Tree | Role::Popup | Role::Dialog
            ) || matches!(role, Role::Image | Role::Canvas | Role::Video);
            (is_named_kind || self.shown().can_click(*e) || tree.takes_focus(*e)) && !is_hidden(*e)
        });
        let all = all.into_iter().map(|e| self.describe(e));
        all.filter(|e| !e.name.contains(char::is_alphanumeric))
            .collect()
    }
    /// Interactive elements that are cut off even after allowing every scroll
    /// position. Each edge is checked independently, so a tall control that can
    /// scroll fully into view in parts is fine. Does not test occlusion, rounded
    /// corners or virtual rows that have not been created.
    pub fn clipped_controls(&self) -> Vec<TestElement> {
        let tree = &self.shown().tree;
        let [w, h] = tree.scene.size;
        let mut clipped = Vec::new();
        let mut pending = vec![tree.layer, tree.root];
        while let Some(e) = pending.pop() {
            if tree.has_left(e) || tree.style(e).look.shown_opacity(&tree.theme) <= 0. {
                continue;
            }
            let mut child = tree.first_child(e);
            while child != NONE {
                pending.push(child);
                child = tree.next_child(child, e);
            }
            if !self.shown().can_click(e) && !tree.takes_focus(e) {
                continue;
            }
            let [x, y, width, height] = tree.window_rect(e);
            // How far the near and far edges can move toward the visible part
            // of each enclosing clip. A higher scroll cannot undo an inner cut.
            let (mut near, mut far) = ([x, y], [x + width, y + height]);
            let mut parent = tree.links[e as usize].parent;
            loop {
                let rect = if parent == NONE {
                    [0., 0., w, h]
                } else {
                    let kind = tree.heads[parent as usize].kind;
                    let next = tree.links[parent as usize].parent;
                    let cuts = tree.style(parent).look.clip != 0 || kind.has_space();
                    if !cuts {
                        parent = next;
                        continue;
                    }
                    let mut rect = tree.window_rect(parent);
                    if kind.scrolls() {
                        let scale = tree.window_place(parent).1;
                        let offset = tree.offset(parent);
                        let most = tree.most_scroll(parent);
                        let view = tree.view_of(parent);
                        for axis in 0..2 {
                            near[axis] += offset[axis] as f32 * scale;
                            far[axis] -= (most[axis] - offset[axis]) as f32 * scale;
                            rect[axis + 2] = view[axis] * scale;
                        }
                    }
                    rect
                };
                if (0..2).any(|a| {
                    rect[a + 2] <= 0.
                        || near[a] < rect[a] - 0.5
                        || far[a] > rect[a] + rect[a + 2] + 0.5
                }) {
                    clipped.push(self.describe(e));
                    break;
                }
                if parent == NONE {
                    break;
                }
                for a in 0..2 {
                    near[a] = near[a].min(rect[a] + rect[a + 2]);
                    far[a] = far[a].max(rect[a]);
                }
                parent = tree.links[parent as usize].parent;
            }
        }
        clipped
    }

    /// The element with the keyboard focus, also if it is not visible.
    pub fn focused(&self) -> Option<TestElement> {
        self.shown().focused().map(|e| self.describe(e))
    }

    /// Requests the action through the window's accessibility tree and settles the result.
    /// Returns false if the control does not advertise or accept the action. This starts
    /// accessibility on the current window if needed and consumes pending tree updates.
    ///
    /// # Panics
    /// As [`Self::find`] if the target is missing or ambiguous.
    #[cfg(feature = "accessibility")]
    #[track_caller]
    pub fn semantic_action(
        &mut self,
        what: impl Into<Find>,
        action: crate::SemanticAction,
    ) -> bool {
        if !self.window().has_accessibility() {
            self.window().start_accessibility("test");
        }
        self.settle();
        self.window().accessibility_update();
        let element = self.one(&what.into());
        let handled = action.dispatch(self.window(), element);
        self.settle();
        handled
    }

    /// Clicks in the middle of the visible part of an element. It is never the second click of a
    /// double click.
    ///
    /// # Panics
    /// As [`Self::find`], and if something else gets the click because it is above the element.
    #[track_caller]
    pub fn click(&mut self, what: impl Into<Find>) {
        self.hover(what);
        self.window().press = Press::default();
        self.press_and_release();
        self.settle();
    }
    /// Clicks on a link of a text. The number is the one that [`Out::link`](crate::Out::link) got.
    ///
    /// # Panics
    /// As [`Self::click`], and if the text does not show the link.
    #[track_caller]
    pub fn click_link(&mut self, what: impl Into<Find>, link: u32) {
        let what = what.into();
        let e = self.one(&what);
        let places = self.shown().tree.link_places.get(&e);
        let place = places.and_then(|p| p.iter().find(|p| p.0 == link));
        let Some(&(_, [x, y, width, height])) = place else {
            panic!("{what:?} shows no link {link}");
        };
        let (at, scale) = self.shown().tree.window_place(e);
        self.click_at([
            at[0] + (x + width / 2.) * scale,
            at[1] + (y + height / 2.) * scale,
        ]);
    }
    /// Clicks twice in the middle of the visible part of an element, within a tenth of a second.
    ///
    /// # Panics
    /// As [`Self::click`].
    #[track_caller]
    pub fn double_click(&mut self, what: impl Into<Find>) {
        self.click(what);
        self.advance(Duration::from_millis(100));
        self.press_and_release();
        self.settle();
    }
    /// Clicks at a position in the window, whatever is there.
    pub fn click_at(&mut self, position: [f32; 2]) {
        self.window().pointer_moved(position);
        self.settle();
        self.window().press = Press::default();
        self.press_and_release();
        self.settle();
    }
    fn press_and_release(&mut self) {
        self.window().pointer_pressed(PointerButton::Primary);
        self.settle();
        self.window().pointer_released(PointerButton::Primary);
    }
    /// Moves the pointer to the middle of the visible part of an element.
    ///
    /// # Panics
    /// As [`Self::click`].
    #[track_caller]
    pub fn hover(&mut self, what: impl Into<Find>) {
        let what = what.into();
        let e = self.one(&what);
        let position = self.describe(e).center();
        let tree = &self.window().tree;
        let hit = tree.hit(position);
        let mut at = hit.unwrap_or(NONE);
        while at != e {
            assert!(
                at != NONE,
                "the pointer does not reach {what:?} at {position:?}, but {}",
                hit.map_or("nothing".into(), |e| self.line(e))
            );
            at = tree.links[at as usize].parent;
        }
        self.window().pointer_moved(position);
        self.settle();
    }
    /// Presses the primary button in the middle of the visible part of an element, moves the pointer
    /// by this many logical pixels in two steps, and releases the button.
    ///
    /// # Panics
    /// As [`Self::click`].
    #[track_caller]
    pub fn drag(&mut self, what: impl Into<Find>, by: [f32; 2]) {
        let what = what.into();
        self.hover(what.clone());
        let [x, y] = self.find(what).center();
        self.window().press = Press::default();
        self.window().pointer_pressed(PointerButton::Primary);
        self.settle();
        for part in [0.5, 1.] {
            self.window()
                .pointer_moved([x + by[0] * part, y + by[1] * part]);
            self.settle();
        }
        self.window().pointer_released(PointerButton::Primary);
        self.settle();
    }
    /// Presses the primary button in the middle of an element and moves the pointer until a drag with
    /// data begins, as with [`Element::on_drag_start`](crate::Element::on_drag_start).
    ///
    /// # Panics
    /// As [`Self::click`], and if no drag begins.
    #[track_caller]
    pub fn grab(&mut self, what: impl Into<Find>) {
        let what = what.into();
        self.hover(what.clone());
        let [x, y] = self.window().pointer.position().expect("it is there");
        self.window().press = Press::default();
        self.window().pointer_pressed(PointerButton::Primary);
        self.settle();
        self.window().pointer_moved([x + 5., y + 5.]);
        self.settle();
        assert!(self.window().is_drag_source(), "{what:?} starts no drag");
    }
    /// Moves what is dragged to the middle of an element of the current window, which can be another
    /// one than at the start.
    ///
    /// # Panics
    /// As [`Self::find`].
    #[track_caller]
    pub fn drag_over(&mut self, what: impl Into<Find>) {
        let position = self.find(what).center();
        self.drag_to((self.current, position));
    }
    /// Moves what is dragged to a place in a window.
    pub fn drag_to(&mut self, to: (WindowId, [f32; 2])) {
        self.windows.move_drag(Some(to));
        self.settle();
    }
    /// Moves what is dragged out of all windows.
    pub fn drag_outside(&mut self) {
        self.windows.move_drag(None);
        self.settle();
    }
    /// Releases the button during a drag. Returns whether an element took what was dragged.
    pub fn release(&mut self) -> bool {
        let was_dropped = self.windows.drop_drag();
        self.settle();
        was_dropped
    }
    /// Drags an element onto another one in the same window. Returns whether that took it.
    ///
    /// # Panics
    /// As [`Self::grab`] and [`Self::find`].
    #[track_caller]
    pub fn drag_onto(&mut self, what: impl Into<Find>, target: impl Into<Find>) -> bool {
        self.grab(what);
        self.drag_over(target);
        self.release()
    }
    /// Drops files of the system onto an element. Returns whether something took them.
    ///
    /// # Panics
    /// As [`Self::find`].
    #[track_caller]
    pub fn drop_files(&mut self, paths: &[&str], target: impl Into<Find>) -> bool {
        let position = self.find(target).center();
        let paths = paths.iter().map(Into::into).collect();
        self.window().files_over(paths, Some(position));
        self.settle();
        self.release()
    }
    /// Sends one step of a trackpad pinch at the middle of an element. Returns
    /// whether a listener prevented the default action.
    ///
    /// # Panics
    /// As [`Self::click`].
    #[track_caller]
    pub fn pinch(&mut self, what: impl Into<Find>, phase: crate::PinchPhase, delta: f64) -> bool {
        self.hover(what);
        let used = self.window().pinch(phase, delta);
        self.settle();
        used
    }
    /// Moves the wheel above an element, by logical pixels to the right and down. Returns whether
    /// an area or a listener used it. Each call is a gesture of its own; see [`Window::wheel`].
    ///
    /// # Panics
    /// As [`Self::click`].
    #[track_caller]
    pub fn scroll(&mut self, what: impl Into<Find>, delta: [f32; 2]) -> bool {
        self.hover(what);
        let moved = self.window().wheel(delta);
        self.window().end_wheel();
        self.settle();
        moved
    }
    /// Gives one step of a gesture on a touchpad to an element. Returns whether an area or a listener
    /// used it.
    ///
    /// # Panics
    /// As [`Self::click`].
    #[track_caller]
    pub fn scroll_in(&mut self, what: impl Into<Find>, phase: WheelPhase, delta: [f32; 2]) -> bool {
        self.hover(what);
        let moved = self.window().wheel_in(phase, delta);
        self.settle();
        moved
    }
    /// Presses a key. Returns whether something used it.
    pub fn key(&mut self, key: impl Into<KeyEvent>) -> bool {
        let used = self.window().key_pressed(key);
        self.settle();
        used
    }
    /// A key went down or up, for [`Element::on_raw_key`](crate::Element::on_raw_key). Returns
    /// whether a listener used it. [`Self::key`] and [`Self::write`] do not send raw keys.
    pub fn raw_key(&mut self, event: RawKeyEvent) -> bool {
        let used = self.window().raw_key(event);
        self.settle();
        used
    }
    /// The mouse moved, for [`Element::on_raw_motion`](crate::Element::on_raw_motion). It needs a
    /// pointer lock, see [`Self::window_event`].
    pub fn raw_motion(&mut self, event: MotionEvent) {
        self.window().motion(event);
        self.settle();
    }
    /// Types a text into the input with the focus, one key after the other. Listeners get the
    /// keys first, as from a keyboard.
    ///
    /// # Panics
    /// If a letter goes nowhere, because no input has the focus.
    #[track_caller]
    pub fn write(&mut self, text: &str) {
        for c in text.chars() {
            if c == '\n' && self.key(Key::Enter) {
                continue;
            }
            let key = Key::Char(c.to_lowercase().next().unwrap_or(c));
            let used = match c.is_uppercase() {
                true => self.key(key.with_shift()),
                false => self.key(key),
            };
            if !used {
                let mut buffer = [0; 4];
                assert!(
                    self.window().text_committed(c.encode_utf8(&mut buffer)),
                    "no input has the focus, so {c:?} of {text:?} goes nowhere"
                );
                self.settle();
            }
        }
    }
    /// An input method shows an unfinished text, with its caret at the end. It replaces the
    /// unfinished text before, and an empty one ends that.
    ///
    /// # Panics
    /// If nothing with the focus takes text.
    #[track_caller]
    pub fn compose(&mut self, text: &str) {
        let caret = text.len();
        let took = self.window().compose_shown(None, text, caret..caret);
        assert!(took, "nothing with the focus composes {text:?}");
        self.settle();
    }
    /// An input method writes its result, in place of what it composed.
    ///
    /// # Panics
    /// If nothing with the focus takes text.
    #[track_caller]
    pub fn commit(&mut self, text: &str) {
        let took = self.window().text_committed(text);
        assert!(took, "nothing with the focus takes {text:?}");
        self.settle();
    }
    /// The system replaces a part of the text with the focus, as press and hold does with the
    /// letter before the caret. Input methods delete with an empty text.
    ///
    /// # Panics
    /// If nothing with the focus takes text.
    #[track_caller]
    pub fn replace_text(&mut self, range: std::ops::Range<usize>, text: &str) {
        let took = self.window().replace_shown(Some(range), text);
        assert!(took, "nothing with the focus takes {text:?}");
        self.settle();
    }
    /// The selection that the system finds in the text with the focus, or `None` if nothing takes
    /// text. This and the other answers count what is composed as a part of the text.
    pub fn selected_range(&self) -> Option<std::ops::Range<usize>> {
        let state = self.shown().text_state()?;
        Some(state.anchor.min(state.caret)..state.anchor.max(state.caret))
    }
    /// The text that the system finds in a range of the text with the focus. It knows only what is
    /// around the caret.
    pub fn text_in(&self, range: std::ops::Range<usize>) -> Option<String> {
        let state = self.shown().text_state()?;
        let from = range.start.checked_sub(state.start)?;
        let to = range.end.checked_sub(state.start)?;
        state.text.get(from..to).map(str::to_owned)
    }
    /// Where the system finds a range of the text with the focus: left, top, width and height in
    /// the window. A text input only tells where its caret is.
    pub fn text_rect(&self, range: std::ops::Range<usize>) -> Option<[f32; 4]> {
        self.shown().shown_rect(range)
    }
    /// The byte of the text with the focus that the system finds at a place in the window.
    pub fn text_position(&self, at: [f32; 2]) -> Option<usize> {
        self.shown().shown_position(at)
    }

    /// Visible elements in the order of drawing.
    fn visible(&self) -> Vec<u32> {
        let tree = &self.shown().tree;
        let [w, h] = tree.scene.size;
        let mut all = Vec::new();
        for root in [tree.root, tree.layer] {
            self.collect(root, [0., 0., w, h], 1., &mut all);
        }
        all
    }
    fn collect(&self, e: u32, clip: [f32; 4], opacity: f32, all: &mut Vec<u32>) {
        let tree = &self.shown().tree;
        let kind = tree.heads[e as usize].kind;
        let look = &tree.style(e).look;
        let opacity = opacity * look.shown_opacity(&tree.theme);
        if opacity <= 0. || tree.has_left(e) {
            return;
        }
        let visible = overlap(tree.window_rect(e), clip);
        if !matches!(kind, Kind::Group | Kind::Layer) && visible[2] > 0. && visible[3] > 0. {
            all.push(e);
        }
        let cuts = look.clip != 0 || kind.has_space();
        let clip = if cuts { visible } else { clip };
        let mut child = tree.first_child(e);
        while child != NONE {
            self.collect(child, clip, opacity, all);
            child = tree.next_child(child, e);
        }
    }
    /// What the user sees, without an ellipsis.
    fn own_text(&self, e: u32) -> Cow<'_, str> {
        let tree = &self.shown().tree;
        let text = tree.texts[e as usize].as_str();
        match tree.input(e).filter(|input| !input.is_composing()) {
            Some(input) => input.shown(text).0,
            None => text.into(),
        }
    }
    fn placeholder(&self, e: u32) -> &str {
        let input = self.shown().tree.input(e);
        input.map_or("", |i| &i.spec.placeholder)
    }
    fn fits(&self, e: u32, what: &Find) -> bool {
        let tree = &self.shown().tree;
        let has_text = |wanted: &String| {
            let own = self.own_text(e);
            let shown = match &*own {
                "" => self.placeholder(e),
                text => text,
            };
            let is_wanted = |text: &str| match what.is_part {
                true => text.contains(wanted.as_str()),
                false => text == wanted,
            };
            // Without a role, a label and the button around it would both fit.
            is_wanted(shown)
                || what.role.is_some()
                    && is_wanted(&self.shown().name_now(e, &self.shown().facts_now(e)))
        };
        let is_inside = |other: &Find| {
            let around = tree.path(e).into_iter().skip(1);
            around.into_iter().any(|(e, _)| self.fits(e, other))
        };
        let named = |r: &ElementRef| r.place_in(tree.window).is_some_and(|place| place.0 == e);
        what.role.is_none_or(|r| r == self.shown().role(e))
            && what.text.as_ref().is_none_or(has_text)
            && what
                .key
                .is_none_or(|key| tree.extra(e).and_then(|x| x.key) == Some(key))
            && what.reference.as_ref().is_none_or(named)
            && what.inside.as_deref().is_none_or(is_inside)
    }
    fn all(&self, what: &Find) -> Vec<u32> {
        let mut all = self.visible();
        all.retain(|e| self.fits(*e, what));
        match what.nth {
            Some(n) => all.get(n).copied().into_iter().collect(),
            None => all,
        }
    }
    #[track_caller]
    fn one(&self, what: &Find) -> u32 {
        let list = |all: &[u32]| all.iter().map(|e| self.line(*e)).collect::<String>();
        match self.all(what)[..] {
            [e] => e,
            [] => {
                let mut all = self.visible();
                all.retain(|e| self.shown().role(*e) != Role::Container);
                panic!(
                    "no {what:?} is visible.{} There are:{}",
                    self.advice(what, &all),
                    list(&all)
                )
            }
            ref several => panic!(
                "{} elements fit {what:?}. `inside`, a role or `nth` choose one:{}",
                several.len(),
                list(several)
            ),
        }
    }
    /// Tells how to find an element that has a name but not the text.
    fn advice(&self, what: &Find, all: &[u32]) -> String {
        let (Some(text), None) = (&what.text, what.role) else {
            return String::new();
        };
        let mut named = all.iter().map(|e| self.describe(*e));
        named
            .find(|e| e.name == *text)
            .map_or_else(String::new, |e| {
                let role = e.role;
                format!(" But `(Role::{role:?}, {text:?})` finds one with this name.")
            })
    }
    /// One line about an element, for a message.
    fn line(&self, e: u32) -> String {
        let found = self.describe(e);
        let text = match (&*found.text, &*found.placeholder) {
            ("", "") => &found.name,
            ("", placeholder) => placeholder,
            (text, _) => text,
        };
        format!("\n  {:?} {text:?} at {:?}", found.role, found.rect)
    }
    fn describe(&self, e: u32) -> TestElement {
        let tree = &self.shown().tree;
        let style = tree.style(e);
        let rect = tree.window_rect(e);
        let [w, h] = tree.scene.size;
        let mut visible = overlap(rect, [0., 0., w, h]);
        let mut opacity = style.look.shown_opacity(&tree.theme);
        let mut at = tree.links[e as usize].parent;
        while at != NONE {
            let look = &tree.style(at).look;
            opacity *= look.shown_opacity(&tree.theme);
            if look.clip != 0 || tree.heads[at as usize].kind.has_space() {
                visible = overlap(visible, tree.window_rect(at));
            }
            at = tree.links[at as usize].parent;
        }
        let facts = self.shown().facts_now(e);
        TestElement {
            text: self.own_text(e).into_owned(),
            placeholder: self.placeholder(e).to_owned(),
            role: self.shown().role(e),
            name: self.shown().name_now(e, &facts),
            description: facts.description.unwrap_or_default(),
            value: facts.value.unwrap_or_default(),
            number: facts.number.map(|n| n as f32),
            checked: facts.checked,
            selected: facts.selected,
            expanded: facts.expanded,
            is_active: facts.active,
            is_invalid: facts.is_invalid,
            rect,
            visible,
            opacity,
            is_disabled: tree.looks_disabled(e),
            has_focus: self.shown().focused() == Some(e),
            color: style.look.color,
            background: style.look.background,
            border_color: style.look.border_color,
            font_size: style.layout.font_size,
        }
    }
}

/// The common part of two areas with left, top, width and height.
fn overlap(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let [x, y] = [0, 1].map(|i| a[i].max(b[i]));
    let [w, h] = [0, 1].map(|i| ((a[i] + a[i + 2]).min(b[i] + b[i + 2]) - [x, y][i]).max(0.));
    [x, y, w, h]
}
