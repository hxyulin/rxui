# An editor of your own

`ui.text_input` and `ui.text_area` keep a `String` in one style. An editor for code, a terminal or a note with formatted text
keeps its text itself, in a type of its own. It draws the text on a [canvas](drawing.md), and gets the keyboard, input
methods, the pointer and screen readers from RXUI.

RXUI contains no such editor. The example [`code_editor`](../crates/rxui/examples/code_editor) is one with 400 lines of
code. It has colors, line numbers, a selection, undo and scroll bars, and stays fast with 100,000 lines.

![The example with colored code, line numbers and a selection](images/code-editor.png)

## The parts

```rust
use rxui::*;
use std::ops::Range;

struct Editor {
    text: Value<String>,
    /// Where the selection started, and the caret.
    ends: Value<[usize; 2]>,
    /// What an input method composes, its caret, and what it hides.
    composed: Value<(String, usize, Range<usize>)>,
}

const LINE: f32 = 18.;

impl Editor {
    fn draw(&self, c: &mut Canvas<'_>) {
        let (text, [_, caret]) = (self.text.get(), self.ends.get());
        let (new, new_caret, hidden) = self.composed.get();
        let caret = if new.is_empty() { caret } else { hidden.start };
        let mut start = 0;
        for (number, part) in text.split('\n').enumerate() {
            let (y, end) = (number as f32 * LINE, start + part.len());
            let has_caret = (start..=end).contains(&caret);
            let line = c.lay_out(TextStyle::new(13., theme::TEXT), |out| {
                if !has_caret || new.is_empty() {
                    return out.push(part);
                }
                out.push(&text[start..hidden.start])?;
                out.underline().push(&new)?;
                out.push(&text[hidden.end.min(end)..end])
            });
            c.document_line([0., y], &line, start);
            if has_caret {
                let x = line.x(caret - start + new_caret);
                c.fill_rect([x, y, 1.5, LINE], 0., theme::CARET);
            }
            start = end + 1;
        }
    }
    fn edit(&mut self, event: &TextEvent, _: &mut Cx<'_, Self>) {
        match event.clone() {
            TextEvent::Insert { text, range } => {
                self.composed.set(Default::default());
                self.ends.set([range.start + text.len(); 2]);
                self.text.update(|all| all.replace_range(range, &text));
            }
            TextEvent::Compose { text, selection, range } => {
                self.composed.set((text, selection.end, range));
            }
            TextEvent::Select { anchor, caret } => self.ends.set([anchor, caret]),
            _ => {}
        }
    }
    fn context(&self, context: &mut TextContext) {
        let [anchor, caret] = self.ends.get();
        self.text.with(|text| {
            let start = text[..caret].rfind('\n').map_or(0, |at| at + 1);
            let end = text[caret..].find('\n').map_or(text.len(), |at| caret + at);
            context.text(start, &text[start..end]).select(anchor, caret);
        });
    }
}

impl View for Editor {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.canvas(Self::draw)
            .cursor(Cursor::Text)
            .accessibility_label("Note")
            .on_text(Self::edit)
            .text_context(Self::context)
            .on_key(|this, e, cx| {
                if e.key == Key::Enter {
                    let [a, b] = this.ends.get();
                    let range = a.min(b)..a.max(b);
                    this.edit(&TextEvent::Insert { text: "\n".into(), range }, cx);
                    cx.prevent_default();
                }
            })
            .on_pointer_down(|this, e, _| {
                if let Some(at) = e.text {
                    this.ends.set([at, at]);
                }
            });
    }
}

let editor = Editor {
    text: Value::default(),
    ends: Value::default(),
    composed: Value::default(),
};
let mut t = TestUi::new(editor, [300., 200.]);
t.click(Role::TextArea);
t.write("one");
t.key(Key::Enter);
t.compose("ni");
assert_eq!(t.text_in(4..6).as_deref(), Some("ni"));
t.commit("你");
assert_eq!(t.read(|e| e.text.get()), "one\n你");
```

All positions are bytes of your document.

| Call | For |
| --- | --- |
| `on_text(\|this, event, cx\| ..)` | Typed text. The element can have the focus by it |
| `text_context(\|this, context\| ..)` | Tells the line with the caret, and the selection. A few hundred bytes are enough |
| `accepts_text(\|this\| ..)` | Whether letters are text now |
| `c.lay_out(style, \|out\| ..)` | Makes a `TextLine`, with the styles of [`ui.text`](text.md) |
| `line.x(byte)`, `line.position(x)`, `line.bars(range)` | Places for a caret, the pointer and a selection |
| `c.line_baseline(&line)` | Distance from the top of the line to the shared baseline of its spans |
| `accessibility_document(\|this\| ..)` | Supplies the whole displayed document to screen readers, including unshaped lines |
| `c.offscreen_line(at, &line, start)` | Supplies a line to text input and screen readers without painting it |
| `c.document_line(at, &line, start)` | Draws a line of the document, and says where it starts in it |
| `e.text` in the events of the pointer | The byte of the document at the pointer |

`TextEvent` has three kinds:

- **`Insert`** replaces a range. It is mostly the selection. It is another range if the system chooses one, for
  example for an accent on the letter before the caret.
- **`Compose`** shows an unfinished text in place of a range. The document stays as it is. An empty text ends it.
- **`Select`** comes from a screen reader or an input method.

## Keys

Everything that is no text comes to `on_key`: arrows, Enter, Tab, Backspace and shortcuts. Undo and copy from the menu
arrive as their keys. [Commands](interaction.md#commands) work as everywhere.

- **Call `cx.prevent_default()` for each key that you use.** Otherwise Tab also moves the focus, and Page Down
  scrolls.
- `on_key` gets a letter before its text. After `cx.prevent_default()`, its text does not come.
- While an input method composes, its keys do not come to `on_key`. So Enter chooses a word, and makes no new line.
  `on_key_capture` still gets the keys that the system passes on.
- **For an editor with modes,** return `false` from `accepts_text` while letters are commands. No input method gets them
  then.

## Measuring a line outside a canvas

`TextLine::lay_out(&mut engine, style, |out| out.push(text))` gives you the width, height, caret positions
and selection rectangles before drawing. Reuse a `render::engine::Engine` with the same fonts and families
as the application. Tests can use `render::text::FixedText`. Inside a canvas, `c.lay_out` already uses the
window's engine.

## Long texts

Put the canvas into `ui.scroll()` with a [`ScrollHandle`](layout.md#scrolling), and give it the height of all lines.
Read the offset of the handle in `draw`, and draw only the visible lines.

- **Keep the `TextLine`s of the last drawing,** and lay out only lines whose text or style changed. In the example, the
  frame for a step of 3 pixels then needs 85,000 instructions in place of 2.4 million.
- Copying a `String` for each letter is slow with a large document. Use a tree of pieces, called a rope.
- Make the canvas at least as high as the view. Clicks below a short text miss it otherwise.
- `cx.capture_pointer()` lets a drag go on outside of the canvas. The example scrolls then with `cx.after`.
- Positions on the screen are `f32`. They are exact for about 200,000 lines. For more, make the canvas only as large as
  the view, and move the text yourself in `on_wheel`.

## What the systems do

| | macOS | Wayland | X11 | Browsers |
| --- | --- | --- | --- | --- |
| Unfinished text and its result | Yes | Yes | Yes | Yes |
| Dead keys and Compose | Yes | Yes | Yes | Yes |
| The input method knows the text around the caret | Yes | Yes | No | Yes |
| It can replace or delete there | Yes | Yes | No | Yes |

## Limits

- For virtualized text, use `accessibility_document` to return a `String` with the current composition and
  without inlay hints. RXUI reads this snapshot when building accessibility runs or resolving selections.
  A full snapshot costs time proportional to the document size while accessibility is active.
  Only measured lines have bounds. For an offscreen caret, supply its measured line with `offscreen_line`.
  Without a snapshot, screen readers get the lines supplied by `offscreen_line` and `document_line` in order.
- When testing Pinyin on macOS, switch input sources from the macOS input menu.
  Switching programmatically from another process can report Pinyin while the editor still receives Latin letters.
- `lay_out` always lays out a whole line. A line with many thousand characters is slow. RXUI does not break lines on a
  canvas, so an editor that wraps finds the places itself.
- An input method has one caret. An editor with several of them inserts the text at each one, if the range is the
  selection.
- After `cx.add_font`, lay out all lines again.
- On macOS, nobody has tried press and hold and dictation in a visible window, and the emoji picker only with a text
  area. The tests call the view as the system does.
