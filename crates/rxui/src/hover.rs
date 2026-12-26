//! Cards with content that show while the pointer is above an element.
use crate::{
    entity::Cx,
    input::On,
    popup::{Place, Side},
    record::{Call, Content, NodeListener, Site, report},
    seal::CORE,
    style::Align,
    timer::Task,
    tooltip::OPEN_DELAY,
    value::Value,
    view::{AnyUi, Control, Element, Ui, kinds},
};
use std::{cell::RefCell, rc::Rc, time::Duration};

/// How long a card stays after the pointer left it, so that the pointer can cross the gap.
const CLOSE_DELAY: Duration = Duration::from_millis(300);

/// The state of one card. The pointer can be on the element or in the card.
struct Card {
    open: Value<bool>,
    /// Kept by the place, because the struct is made again with each run of the part around it.
    wait: Rc<RefCell<Option<Task>>>,
}
impl Card {
    /// Opens or closes the card after a time, instead of what it waited for.
    fn later(&mut self, open: bool, cx: &mut Cx<'_, Self>) {
        let old = self.wait.take();
        drop(old);
        if self.open.get() == open {
            return;
        }
        let delay = if open { OPEN_DELAY } else { CLOSE_DELAY };
        let task = cx.after(delay, move |this, _| this.open.set(open));
        self.wait.replace(Some(task));
    }
}

impl<V: 'static> Ui<'_, V> {
    /// Shows content next to the element before this while the pointer is there. Without an element
    /// before it, the one around it counts.
    ///
    /// It opens after 600 ms. It stays while the pointer is in it, and for 300 ms outside, so the user
    /// can press something there. A press on the element, a press outside and Escape close it.
    /// `f` runs only while it is open. For a text alone, use
    /// [`Element::tooltip`](crate::Element::tooltip).
    #[track_caller]
    pub fn hover_card(
        &mut self,
        f: impl Fn(&V, &mut Ui<'_, V>) + 'static,
    ) -> Element<'_, Self, kinds::Popup> {
        let around = self.node_before();
        if around.is_none() {
            report(
                Site::here(),
                "`ui.hover_card` needs an element before it, or one around it, in the same part",
            );
        }
        let content = self.content(f);
        self.add(HoverCard { content, around });
        // The last node is the popup of the card.
        self.element()
    }
}
/// Where a popup or a hover card is. Without these, it is directly below the element and starts at the
/// same edge.
impl<V: 'static> Element<'_, Ui<'_, V>, kinds::Popup> {
    fn place(&mut self) -> &mut Place {
        let place = self.popup_spec().place.as_mut();
        place.expect("only a dialog has no place")
    }
    /// The side of the element. If there is no room, the popup takes the other one.
    pub fn side(mut self, side: Side) -> Self {
        self.place().side = side;
        self
    }
    /// Where the popup is along its side.
    pub fn align(mut self, align: Align) -> Self {
        self.place().align = align;
        self
    }
    /// Room between the element and the popup.
    pub fn distance(mut self, distance: f32) -> Self {
        self.place().distance = distance;
        self
    }
    /// The popup is next to a point in the window instead of the element, as a menu is at the
    /// pointer. The `position` of a [`PointerEvent`](crate::PointerEvent) is such a point.
    pub fn at(mut self, point: [f32; 2]) -> Self {
        self.place().at = Some(point);
        self
    }
    /// The popup is at least as wide as the element.
    pub fn match_width(mut self) -> Self {
        self.place().match_width = true;
        self
    }
}
struct HoverCard {
    content: Content,
    /// The number of the element in the recorder.
    around: Option<usize>,
}
impl<V: 'static> Control<V> for HoverCard {
    fn show(self, ui: &mut Ui<'_, V>) {
        let card = Card {
            open: ui.keep("open", || Value::new(false)),
            wait: ui.keep("wait", Rc::default),
        };
        let (content, around) = (self.content, self.around);
        ui.control(card, |card, ui| {
            let (hover, press) = (ui.entity().clone(), ui.entity().clone());
            let mut listen = |on, call| {
                let Some(around) = around else {
                    return;
                };
                ui.recorder(CORE).nodes[around]
                    .listeners
                    .push(NodeListener {
                        on,
                        capture: false,
                        of_control: false,
                        call: Call::View(call),
                        site: Site::here(),
                    });
            };
            listen(
                On::Hover,
                Rc::new(move |event| {
                    hover.update_for(None, |card, cx| card.later(event.inside(), cx));
                }),
            );
            listen(
                On::Down,
                Rc::new(move |_| {
                    press.update_for(None, |card, _| {
                        card.wait.take();
                        card.open.set(false);
                    });
                }),
            );
            ui.popup(&card.open, move |_, ui| ui.insert(&content))
                .on_hover(|card, inside, cx| card.later(inside, cx));
        });
    }
}
