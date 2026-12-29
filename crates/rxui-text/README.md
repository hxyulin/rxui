# rxui-text

This crate shapes paragraphs and breaks them into lines for [RXUI](https://github.com/hxyulin/rxui).
Applications can use the text controls and drawing APIs in [`rxui`](https://crates.io/crates/rxui).

`ShapeLine::new` shapes a paragraph using the fonts in a `FontSystem` and the styles in an
`AttrsList`. When the available width changes, `ShapeLine::layout_to_buffer` can wrap the same
glyphs again without reshaping the paragraph.

The implementation is derived from [cosmic-text 0.19.0](https://github.com/pop-os/cosmic-text/tree/c24886c2471e5606587c46090cd25dbbf209186b).
[CHANGES.md](CHANGES.md) describes the differences and credits the original authors.
The code is available under either the MIT or Apache 2.0 license.
