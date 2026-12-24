//! Whether a placement would paint something else than before.
//!
//! Painting reads retained nodes and interaction state. Descriptions are compared in
//! `Element::paints_like` when a view is built, geometry where `update_bounds` writes it,
//! and the rest here. A change that is missed leaves old pixels on the screen, so
//! whatever cannot be compared counts as changed.
use super::{ElementId, Ui};
use crate::{Bounds, Color, DockDropPreview, TextSelection};

#[derive(Default)]
pub(super) struct State {
    revision: u64,
    /// Changes of descriptions and of the tree.
    content: u64,
    /// The elements whose description or geometry made the latest changes, one for each. A
    /// change of the tree or of what is visible clears it.
    changed: Vec<ElementId>,
    interaction: Interaction,
    editors: Vec<EditorLook>,
    #[cfg(feature = "devtools")]
    panel: Option<u64>,
}
impl State {
    pub(super) fn changed(&mut self) {
        self.revision += 1;
    }
    pub(super) fn tree_changed(&mut self) {
        self.content += 1;
        self.revision += 1;
        self.changed.clear();
    }
    /// Records that `id` got a description or geometry which paints something else.
    /// `elements` limits the record: preparing all of them is as good as following a longer
    /// one.
    pub(super) fn element_changed(&mut self, id: ElementId, elements: usize) {
        if self.changed.len() >= elements {
            self.changed.clear();
        }
        self.content += 1;
        self.revision += 1;
        self.changed.push(id);
    }
    #[cfg(feature = "rendering")]
    pub(super) fn content(&self) -> u64 {
        self.content
    }
    /// The elements that changed after `content`, possibly repeated, or
    /// `None` if the tree changed too or the record does not reach back that far.
    #[cfg(feature = "rendering")]
    pub(super) fn changed_since(&self, content: u64) -> Option<&[ElementId]> {
        let count = usize::try_from(self.content.checked_sub(content)?).ok()?;
        self.changed.get(self.changed.len().checked_sub(count)?..)
    }
}
/// Interaction state that painting reads.
#[derive(Default, PartialEq)]
struct Interaction {
    hovered: Option<ElementId>,
    pressed: Option<ElementId>,
    captured: Option<ElementId>,
    focused: Option<ElementId>,
    focus_visible: bool,
    active: bool,
    caret_visible: bool,
    links: super::link_dispatch::Look,
    dock: Option<(DockDropPreview, Bounds, Color)>,
    motion: u64,
    /// The frame after the last step shows the end values.
    animating: bool,
    fonts: u64,
}
/// Length, cursor and replaced text. A change of the composed text itself changes the
/// text revision.
type Composition = (usize, Option<(usize, usize)>, TextSelection);
#[derive(PartialEq)]
struct EditorLook {
    id: ElementId,
    selection: TextSelection,
    composition: Option<Composition>,
    text: u64,
    scroll_x: f32,
}
impl Ui {
    /// Changes when this placement would paint something else than before. Read it after
    /// [`Self::prepare`], and after input that needs no preparation, such as hover.
    ///
    /// A host can leave out a frame if this and everything it adds itself, such as the
    /// size, the scale and the clear color, are as in the last frame it presented. It
    /// changes with every call while something animates, and while the placement shows an
    /// image whose pixels the application can change.
    ///
    /// A [`crate::CustomElement`] counts as unchanged if `CustomElement::paint_eq` says
    /// so. Draw the frame anyway if you changed what it paints in another way.
    pub fn paint_revision(&mut self) -> u64 {
        let interaction = Interaction {
            hovered: self.hovered,
            pressed: self.pressed,
            captured: self.captured_pointer(),
            focused: self.focused,
            focus_visible: self.focused.is_some_and(|id| self.focus_visible(id)),
            active: self.active,
            caret_visible: self.caret_visible && self.has_text_focus(),
            links: self.link_look(),
            dock: self.dock_preview_paint(),
            motion: self.motion_revision(),
            animating: self.content_animating(),
            fonts: self.measurement_generation,
        };
        let mut changed = interaction != self.paint.interaction;
        self.paint.interaction = interaction;
        let mut editors = std::mem::take(&mut self.paint.editors);
        let looks = self.editor_nodes.iter().filter_map(|id| {
            let node = self.nodes.get(id)?;
            let editor = node.editor.as_ref()?;
            Some(EditorLook {
                id: *id,
                selection: editor.selection,
                composition: (editor.composition.as_ref())
                    .map(|c| (c.text.len(), c.cursor, c.replacement)),
                text: node.text_revision,
                scroll_x: editor.scroll_x,
            })
        });
        if !looks
            .clone()
            .eq(editors.iter().map(|look| EditorLook { ..*look }))
        {
            changed = true;
            editors.clear();
            editors.extend(looks);
        }
        self.paint.editors = editors;
        #[cfg(feature = "devtools")]
        {
            let panel = self.panel_revision();
            changed |= panel != self.paint.panel;
            self.paint.panel = panel;
        }
        if changed || self.paint.interaction.animating || self.shows_mutable_image() {
            self.paint.changed();
        }
        self.paint.revision
    }
    fn shows_mutable_image(&self) -> bool {
        self.image_nodes.iter().any(|id| {
            let node = self.nodes.get(id);
            node.and_then(|n| super::image_properties(&n.element))
                .is_some_and(|props| !props.source.is_constant())
        })
    }
}
