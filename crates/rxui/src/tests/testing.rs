//! What the tests of the controls share.
use crate::{TestUi, Ui, View};
use std::{cell::RefCell, rc::Rc};

type Fill = Box<dyn Fn(&mut Ui<'_, Page>)>;
/// A view with a function in place of a type.
pub(super) struct Page(Fill);
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        // Alone, a control would fill the window, and a popup has no room.
        ui.column().show(|ui| (self.0)(ui));
    }
}
pub(super) fn page(f: impl Fn(&mut Ui<'_, Page>) + 'static) -> TestUi<Page> {
    TestUi::new(Page(Box::new(f)), [400., 400.])
}
/// What listeners got.
#[derive(Clone, Default)]
pub(super) struct Log(Rc<RefCell<Vec<String>>>);
impl Log {
    pub fn add(&self, what: impl ToString) {
        self.0.borrow_mut().push(what.to_string());
    }
    pub fn take(&self) -> String {
        self.0.take().join(" ")
    }
}
