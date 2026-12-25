//! Cards with content that show while the pointer is above an element.
use crate::{
    entity::Cx,
    input::On,
    popup::Place,
    record::{Call, Listener, Site, Slot, report},
    timer::Task,
    tooltip::OPEN_DELAY,
    value::Value,
    view::{Control, Surface, Ui},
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
    pub fn hover_card(&mut self, place: Place, f: impl Fn(&V, &mut Ui<'_, V>) + 'static) {
        let Some(around) = self.node_before() else {
            return report(
                Site::here(),
                "`ui.hover_card` needs an element before it, or one around it, in the same part",
            );
        };
        let content = self.content(f);
        self.add(HoverCard {
            place,
            content,
            around,
        });
    }
}
struct HoverCard {
    place: Place,
    content: Slot,
    /// The number of the element in the recorder.
    around: usize,
}
impl<V: 'static> Control<V> for HoverCard {
    fn show(self, ui: &mut Ui<'_, V>) {
        let card = Card {
            open: ui.keep("open", || Value::new(false)),
            wait: ui.keep("wait", Rc::default),
        };
        let (place, content, around) = (self.place, self.content, self.around);
        ui.control(card, |card, ui| {
            let (hover, press) = (ui.entity().clone(), ui.entity().clone());
            let mut listen = |on, call| {
                ui.recorder().nodes[around].listeners.push(Listener {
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
            ui.popup(&card.open, place, move |_, ui| ui.insert(&content))
                .on_hover(|card, inside, cx| card.later(*inside, cx));
        });
    }
}
