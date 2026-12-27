//! Use the same functions in the RXUI view and its offline snapshot.
//! During capture, WebDom resolves the bindings by element reference.
use rxui::{AnyUi, Element, ElementRef};

// Introduce the callbacks as local names such as `click`. RXUI type checks
// their uses. The capture records the corresponding model export names.
macro_rules! bind {
    (init: $name:ident) => {
        (model::$name(), bindings::Plan::new(stringify!($name)))
    };
    ($view:ident, $target:ident, $($kind:ident: $name:ident),+ $(,)?) => {
        $(let $kind = model::$name;)+
        let $target = $view.plan.target(concat!($(stringify!($kind), "=", stringify!($name), " ",)+));
    };
}

pub(super) trait Bound {
    fn bound(self, target: Option<ElementRef>) -> Self;
}

impl<U: AnyUi, K> Bound for Element<'_, U, K> {
    fn bound(self, target: Option<ElementRef>) -> Self {
        match target {
            Some(target) => self.reference(&target),
            None => self,
        }
    }
}

pub(super) struct Plan {
    #[cfg(all(target_arch = "wasm32", feature = "dom"))]
    init: &'static str,
    targets: Option<std::cell::RefCell<Vec<(ElementRef, &'static str)>>>,
}

impl Plan {
    pub(super) fn new(_init: &'static str) -> Self {
        Self {
            #[cfg(all(target_arch = "wasm32", feature = "dom"))]
            init: _init,
            targets: None,
        }
    }

    pub(super) fn target(&self, bindings: &'static str) -> Option<ElementRef> {
        let targets = self.targets.as_ref()?;
        let element = ElementRef::new();
        targets.borrow_mut().push((element.clone(), bindings));
        Some(element)
    }
}

#[cfg(all(target_arch = "wasm32", feature = "dom"))]
impl Plan {
    pub(super) fn capture(&mut self) {
        self.targets = Some(Default::default());
    }

    pub(super) fn mark(&mut self, app: &rxui::dom::DomApp) {
        let Some(targets) = self.targets.take() else {
            return;
        };
        for (element, props) in targets.into_inner() {
            let node = app
                .element(&element)
                .expect("show all bound nodes for capture");
            assert!(!node.has_attribute("data-flux"), "duplicate binding target");
            node.set_attribute("data-flux", props).unwrap();
            node.set_attribute("data-init", self.init).unwrap();
        }
    }
}
