//! Browser controls with CSS layout. Build a view once and update the elements that read a changed value.
//!
//! The DOM host is experimental. See `docs/web.md` for the supported subset.
mod css;
mod editor;
mod files;
pub(crate) mod items;
pub(crate) use editor::{Editor, string_editor};
pub use editor::{Highlights, TextArea, TextEdit};
pub use files::{ReadTextError, TextFile, download_text, text_reader};
pub(crate) mod rows;
use crate::{
    Checked, Entity, Role, Theme, Value, View,
    access::{Fact, FactRun, Live},
    entity::run_deferred,
    follow::{self, Follower, Track},
    input::{Data, EventState, On},
    record::{
        Around, Bound, Call, Fill, Hook, NO_PARENT, Node, NodeContent, OwnSpec, Recorder, Setting,
        State, Variant,
    },
    style::Look,
    tree::Kind,
    value, view,
    words::Out,
};
use rustc_hash::FxHashMap;
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    time::Duration,
};
use wasm_bindgen::prelude::*;

type Dispatch = dyn Fn(u32, String, String, f64, u32) -> bool;

#[wasm_bindgen(module = "/src/dom/host.js")]
extern "C" {
    #[wasm_bindgen(catch)]
    fn mount(id: &str, dispatch: &Closure<Dispatch>) -> Result<JsValue, JsValue>;
    fn unmount(root: &JsValue);
    pub(crate) fn wake();
    fn create(parent: &JsValue, id: u32, kind: &str) -> JsValue;
    fn roving(el: &JsValue);
    fn clear(el: &JsValue);
    fn set(el: &JsValue, name: &str, value: &str);
    fn text(el: &JsValue, value: &str);
    fn modal(el: &JsValue, open: bool);
    fn width(el: &JsValue) -> f32;
    fn height(el: &JsValue) -> f32;
    fn scale() -> f32;
    fn clock() -> f64;
    fn schedule(at: f64);
    fn focus(el: &JsValue);
    fn reveal_element(el: &JsValue);
    fn blur();
    fn prefers_dark() -> bool;
    fn mac_keys() -> bool;
    fn range(el: &JsValue, min: f64, max: f64, step: f64);
    fn number(el: &JsValue, value: f64);
    fn checked(el: &JsValue, value: bool, mixed: bool);
    fn connect(el: &JsValue, label: &JsValue);
}

/// Mounts an RXUI view under an HTML element.
#[derive(Debug)]
pub struct WebDom<'a> {
    id: &'a str,
    theme: Theme,
}
impl<'a> WebDom<'a> {
    /// The ID of an empty element in the page. Choose light or dark from the browser at startup.
    pub fn new(id: &'a str) -> Self {
        Self {
            id,
            theme: if prefers_dark() {
                Theme::dark()
            } else {
                Theme::light()
            },
        }
    }
    /// Use the sizes and colors of this theme.
    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
    /// Keeps the view for the lifetime of the page.
    pub fn spawn<V: View>(self, view: Entity<V>) {
        std::mem::forget(self.mount(view).unwrap_throw());
    }
    /// Mounts synchronously. Keep the returned handle while the view is visible.
    pub fn mount<V: View>(self, view: Entity<V>) -> Result<DomApp, JsValue> {
        crate::focus::set_mac_keys(mac_keys());
        tick();
        let page = Rc::new(Page {
            queue: follow::open_queue(),
            elements: RefCell::default(),
            around: Around {
                dom: true,
                size: Value::new([0.; 2]),
                scale_factor: Value::new(scale()),
                theme: Value::new(self.theme.clone()),
            },
            theme: self.theme,
        });
        let host = page.clone();
        let dispatch = Closure::new(move |id, action: String, data: String, n: f64, end| {
            crate::refs::in_window(host.queue, host.queue, || {
                host.dispatch(id, &action, data, n, end)
            })
        });
        let root = mount(self.id, &dispatch)?;
        css::root(&root, &page.theme);
        let mut app = DomApp {
            page: page.clone(),
            root,
            _dispatch: dispatch,
            block: Block::default(),
            view: view::build(&view),
        };
        page.around.size.set([width(&app.root), height(&app.root)]);
        value::settle_values();
        app.block = crate::refs::in_window(page.queue, page.queue, || {
            page.build(&app.root, &app.view, Block::default())
        })?;
        page.flush();
        Ok(app)
    }
}

/// Dropping the handle removes the nodes, listeners and subscriptions of one mount.
pub struct DomApp {
    page: Rc<Page>,
    root: JsValue,
    _dispatch: Closure<Dispatch>,
    block: Block,
    // Keep the root entity alive even when no listener or binding owns it.
    view: Fill,
}
impl DomApp {
    /// The current HTML element for a reference in this mount. For instance, a page can put
    /// its own canvas inside an empty block. Look it up again after its part is replaced.
    pub fn element(&self, reference: &crate::ElementRef) -> Option<web_sys::Element> {
        self.page
            .find(reference)
            .map(|item| item.el.clone().unchecked_into())
    }
}
impl<V: 'static> crate::Element<'_, crate::Ui<'_, V>, crate::kinds::Stack> {
    /// Called when a browser slider commits its edit, after the last proposal.
    pub fn on_dom_change(mut self, f: impl Fn(&mut V, &mut crate::Cx<'_, V>) + 'static) -> Self {
        let entity = self.view().clone();
        self.access().dom_commit = Some(Rc::new(move || entity.update_for(None, &f)));
        self
    }
}
impl std::fmt::Debug for DomApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DomApp").finish_non_exhaustive()
    }
}
impl Drop for DomApp {
    fn drop(&mut self) {
        unmount(&self.root);
    }
}

pub(crate) fn tick() {
    crate::timer::set_now(Duration::from_secs_f64(clock() / 1000.));
}

struct Page {
    queue: u16,
    elements: RefCell<FxHashMap<u32, Weak<Item>>>,
    around: Around,
    theme: Theme,
}
impl Drop for Page {
    fn drop(&mut self) {
        follow::close_queue(self.queue);
    }
}

// A recording owns the handles and the state of the controls created by one build or part.
#[derive(Default)]
struct Block {
    items: Vec<Rc<Item>>,
    states: Vec<State>,
    hooks: Vec<Hook>,
    variant: Option<Variant>,
}
impl Drop for Block {
    fn drop(&mut self) {
        for hook in &self.hooks {
            if hook.leaves {
                (hook.call)();
            }
        }
        run_deferred();
    }
}
pub(crate) struct Item {
    page: Rc<Page>,
    id: u32,
    el: JsValue,
    node: Node,
    children: RefCell<Block>,
    row: Option<rows::Data>,
    rows: RefCell<Option<Box<rows::Rows>>>,
    applied: Cell<Option<crate::style::Style>>,
    props_birth: Cell<u32>,
    scope_birth: Cell<u32>,
    condition_birth: Cell<u32>,
}
impl Drop for Item {
    fn drop(&mut self) {
        self.page.elements.borrow_mut().remove(&self.id);
        if let Some(refs) = &self.node.references {
            for name in &refs.names {
                name.leave(self.page.queue, (self.id, self.id));
            }
        }
    }
}
impl Page {
    fn find(&self, reference: &crate::ElementRef) -> Option<Rc<Item>> {
        self.item(reference.place_in(self.queue)?.0)
    }
    fn item(&self, id: u32) -> Option<Rc<Item>> {
        self.elements.borrow().get(&id)?.upgrade()
    }
    fn build(
        self: &Rc<Self>,
        parent: &JsValue,
        fill: &Fill,
        mut old: Block,
    ) -> Result<Block, JsValue> {
        let mut rec = Recorder::new(
            std::mem::take(&mut old.states),
            self.around.clone(),
            self.queue,
        );
        rec.last_variant = old.variant.take();
        fill(&mut rec);
        rec.undo.forget();
        let mut next = Block {
            items: Vec::with_capacity(rec.nodes.len()),
            states: rec.take_states(),
            variant: rec.variant,
            hooks: Vec::new(),
        };
        drop(old);
        clear(parent);
        self.nodes(parent, rec.nodes, &mut next, None)?;
        next.hooks = rec.hooks;
        for hook in &next.hooks {
            if !hook.leaves {
                (hook.call)();
            }
        }
        run_deferred();
        Ok(next)
    }
    fn nodes(
        self: &Rc<Self>,
        parent: &JsValue,
        nodes: Vec<Node>,
        block: &mut Block,
        mut row: Option<rows::Data>,
    ) -> Result<(), JsValue> {
        for node in nodes {
            let parent = if node.parent == NO_PARENT {
                parent
            } else {
                &block.items[node.parent as usize].el
            };
            let role = node.access.as_deref().and_then(|a| a.role);
            let kind = match (&node.kind, &node.content) {
                (Kind::Row, _) if role == Some(Role::CheckBox) => "checkbox",
                (Kind::Row, _) if role == Some(Role::Switch) => "switch",
                (Kind::Row, _) if node.style.look.focusable & Look::PRESSABLE != 0 => "row-button",
                (Kind::Stack, _) if role == Some(Role::Slider) => "range",
                (Kind::Group, Some(NodeContent::Popup(spec))) if spec.is_dialog() => "dialog",
                (Kind::Group, _) => "group",
                (Kind::Row, _) => "row",
                (Kind::Column, _) => "column",
                (Kind::Wrap, _) => "wrap",
                (Kind::Stack, _) => "stack",
                (Kind::Scroll, _) => "scroll",
                (Kind::Label, _) => "label",
                (Kind::Button, _) => "button",
                (Kind::Spacer, _) => "spacer",
                (Kind::List, _) => "list",
                (Kind::Input, _) => match node.own.as_deref() {
                    Some(OwnSpec::Input(spec)) if spec.area.is_some() => "textarea",
                    _ => "input",
                },
                _ => return Err("WebDom does not support this element".into()),
            };
            let id = follow::new_birth();
            let el = create(parent, id, kind);
            let current = row.clone();
            if let Some(row) = &mut row {
                row.bind += node.binds.len() as u16;
            }
            let item = Rc::new(Item {
                row: current,
                rows: RefCell::default(),
                page: self.clone(),
                id,
                el,
                node,
                applied: Default::default(),
                props_birth: Cell::new(0),
                scope_birth: Cell::new(0),
                condition_birth: Cell::new(0),
                children: RefCell::default(),
            });
            self.elements.borrow_mut().insert(id, Rc::downgrade(&item));
            if let Some(refs) = &item.node.references {
                for name in &refs.names {
                    name.enter(self.queue, (id, id));
                }
            }
            block.items.push(item);
        }
        for item in &block.items {
            item.init();
            item.props();
            item.content()?;
        }
        // Determine the group's Tab stop after applying the buttons' initial disabled states.
        for item in &block.items {
            if item.node.style.look.focusable & Look::ROVING != 0 {
                roving(&item.el);
            }
        }
        Ok(())
    }
    fn flush(&self) {
        run_deferred();
        tick();
        value::receive(Duration::from_millis(8));
        let mut queue = Vec::new();
        follow::take_queue(self.queue, &mut queue);
        for f in queue {
            if f.element == follow::NOTIFIED {
                // A parent can release a row while handling this notification.
                // Look up each item only when it is its turn to run.
                let ids: Vec<_> = self.elements.borrow().keys().copied().collect();
                for id in ids {
                    let Some(item) = self.item(id) else { continue };
                    if item
                        .node
                        .binds
                        .iter()
                        .any(|(b, _, _)| matches!(b, Bound::View(run) if run.owner() == f.birth))
                        || item.row.as_ref().is_some_and(|r| r.rows.owner() == f.birth)
                    {
                        item.props();
                    }
                    if matches!(&item.node.content, Some(NodeContent::When(shows, _)) if shows.owner == f.birth)
                    {
                        item.content().unwrap_throw();
                    }
                }
            } else if let Some(item) = self.item(f.element)
                && item.live(f)
            {
                match f.binding {
                    follow::CONDITION => item.content().unwrap_throw(),
                    follow::SCOPE => {
                        if let Some(NodeContent::When(_, fill)) = &item.node.content {
                            item.track(follow::SCOPE, || item.replace(fill))
                                .unwrap_throw();
                        } else {
                            item.content().unwrap_throw();
                        }
                    }
                    _ => item.props(),
                }
            }
        }
        follow::sweep(
            |q| q == self.queue,
            |f| self.item(f.element).is_some_and(|item| item.live(f)),
        );
        crate::refs::resolve_waiting(self.queue, true);
        for request in crate::refs::take_requests(self.queue) {
            use crate::refs::Request;
            match request {
                Request::Focus((id, _)) => {
                    if let Some(item) = self.item(id) {
                        focus(&item.el)
                    }
                }
                Request::Blur => blur(),
                Request::Reveal((id, _), None) => {
                    if let Some(item) = self.item(id) {
                        reveal_element(&item.el)
                    }
                }
                _ => {}
            }
        }
        let next = crate::timer::next()
            .into_iter()
            .chain(crate::animation::next())
            .min();
        if let Some(at) = next {
            schedule(at.as_secs_f64() * 1000.);
        }
        if crate::send::is_waiting() {
            wake();
        }
    }
    fn dispatch(&self, id: u32, action: &str, data: String, n: f64, end: u32) -> bool {
        if action == "resize" {
            let mut size = self.around.size.now();
            size[id as usize] = n as f32;
            self.around.size.set(size);
            self.around.scale_factor.set(scale());
            return false;
        }
        let Some(item) = self.item(id) else {
            if id == 0 {
                self.flush();
            }
            return false;
        };
        let before = item.props_birth.get();
        let event = EventState::new(Data::None);
        let mut handled = false;
        match action {
            "parts" => item.props(),
            "press" => {
                if let Some(press) = item.node.access.as_ref().and_then(|a| a.press.as_ref()) {
                    press(end);
                }
            }
            "scroll" => item.content().unwrap_throw(),
            "select" | "arrow" => {
                if let Some(NodeContent::Each(_, rows)) = &item.node.content {
                    rows.dom_rows(&item, rows::Event::Choose(action, &data))
                        .unwrap_throw();
                }
            }
            "change" => {
                if let Some(commit) = item
                    .node
                    .access
                    .as_ref()
                    .and_then(|a| a.dom_commit.as_ref())
                {
                    commit()
                }
            }
            "range" => {
                if let Some(change) = item.node.access.as_ref().and_then(|a| a.change.as_ref())
                    && n.is_finite()
                {
                    change(n)
                }
            }
            "edit" => {
                if let Some(OwnSpec::Input(spec)) = item.node.own.as_deref()
                    && let Some(editor) = &spec.dom
                {
                    editor.edit(
                        &item.el,
                        TextEdit {
                            range: n as usize..end as usize,
                            text: data,
                        },
                    );
                }
            }
            "input" => {
                if let Some(OwnSpec::Input(spec)) = item.node.own.as_deref() {
                    if let Some(propose) = &spec.propose {
                        propose(data);
                    } else if let Some(write) = &spec.write {
                        write(&data);
                    }
                }
            }
            "cancel" => {
                if let Some(NodeContent::Popup(spec)) = &item.node.content {
                    if let Some(request) = &spec.request {
                        request(&event);
                    }
                    run_deferred();
                    if !event.prevented.get()
                        && let Some(close) = &spec.open.close
                    {
                        close();
                    }
                }
            }
            "click" | "submit" => {
                let on = if action == "click" {
                    On::Click
                } else {
                    On::Submit
                };
                for listener in &item.node.listeners {
                    if listener.on == on {
                        match &listener.call {
                            Call::View(call) => call(&event),
                            Call::Row(n) => {
                                if let Some(row) = &item.row {
                                    row.rows.call(*n, row.record, &event);
                                }
                            }
                        }
                        handled = true;
                    }
                }
            }
            _ => {}
        }
        // An action may remove its own row. Don't keep its bindings alive
        // after update_rows releases the record backing them.
        drop(item);
        self.flush();
        // A proposal can be rejected without a change, so no follower was queued.
        if let Some(item) = self.item(id)
            && item.props_birth.get() == before
            && (matches!(action, "input" | "range")
                || (action == "click"
                    && item
                        .node
                        .access
                        .as_ref()
                        .is_some_and(|a| matches!(a.role, Some(Role::CheckBox | Role::Switch)))))
        {
            item.props();
        }
        handled
    }
}

impl Item {
    fn birth(&self, binding: u16) -> &Cell<u32> {
        match binding {
            follow::SCOPE => &self.scope_birth,
            follow::CONDITION => &self.condition_birth,
            _ => &self.props_birth,
        }
    }
    fn live(&self, f: Follower) -> bool {
        self.birth(f.binding).get() == f.birth
    }
    // A conditional binding may read different sources each time. Only the newest reads count.
    fn track<T>(&self, binding: u16, run: impl FnOnce() -> T) -> T {
        let birth = follow::new_birth();
        self.birth(binding).set(birth);
        let me = Follower {
            element: self.id,
            binding,
            window: self.page.queue,
            birth,
        };
        follow::run(me, Follower::NOBODY, Track::Fresh, run).0
    }
    fn init(self: &Rc<Self>) {
        let el = &self.el;
        if self.node.kind == Kind::List {
            set(el, "role", "list");
            if let Some(OwnSpec::Area(area)) = self.node.own.as_deref()
                && area.selection.is_some()
            {
                set(el, "tabindex", "0");
            }
        }
        if let Some(NodeContent::Popup(spec)) = &self.node.content {
            css::color(el, &self.page.theme, "--rx-scrim", spec.backdrop);
        }
        if let Kind::Input = self.node.kind
            && let Some(OwnSpec::Input(spec)) = self.node.own.as_deref()
            && spec.area.is_some_and(|area| area.submits_with_enter)
        {
            set(el, "data-submit", "");
        }
        if self.node.listeners.iter().any(|l| l.on == On::Click) {
            set(el, "data-click", "");
        }
        if let Some(OwnSpec::Input(spec)) = self.node.own.as_deref() {
            set(el, "placeholder", &spec.placeholder);
            if spec.is_password {
                set(el, "type", "password");
            }
            if let Some(editor) = &spec.dom {
                editor.mount(self);
                set(el, "data-edit", "");
            } else if spec.is_read_only() {
                set(el, "readonly", "");
            }
        }
        if let Some(access) = self.node.access.as_deref() {
            match access.role {
                _ if access.items.is_some() => set(el, "role", "group"),
                Some(Role::Image) => set(el, "role", "img"),
                Some(Role::Canvas | Role::Group) => set(el, "role", "group"),
                Some(Role::Toolbar) => set(el, "role", "toolbar"),
                Some(Role::Menu) => set(el, "role", "menu"),
                Some(Role::MenuBar) => set(el, "role", "menubar"),
                Some(Role::MenuItem) => set(el, "role", "menuitem"),
                Some(Role::Heading) => {
                    set(el, "role", "heading");
                    set(el, "aria-level", "2");
                }
                _ => {}
            }
            if access.role == Some(Role::Slider)
                && let Some([min, max, step]) = access.range
            {
                range(el, min, max, step);
            }
            if let Some(live) = access.live {
                set(
                    el,
                    "aria-live",
                    if live == Live::Polite {
                        "polite"
                    } else {
                        "assertive"
                    },
                );
            }
            if let Some(name) = &access.labelled_by
                && let Some(label) = self.page.find(name)
            {
                connect(el, &label.el);
            }
        }
        if self.node.style.look.focusable & Look::DEFAULT_BUTTON != 0 {
            set(el, "data-default", "");
        }
        let flags = self.node.style.look.focusable;
        if (self.node.kind == Kind::Button || flags & Look::PRESSABLE != 0)
            && (flags & Look::NO_TAB != 0 || flags & Look::TAKES_FOCUS == 2)
        {
            set(el, "data-no-tab", "");
            set(el, "tabindex", "-1");
        }
    }
    fn props(&self) {
        self.track(0, || {
            let mut style = self.node.style;
            let mut out = Out::default();
            let mut bound = false;
            for (i, (bind, _, target)) in self.node.binds.iter().enumerate() {
                if matches!(target, crate::record::Target::Text)
                    && let Some(OwnSpec::Input(spec)) = self.node.own.as_deref()
                    && let Some(editor) = &spec.dom
                {
                    editor.sync(&self.el);
                    continue;
                }
                out.clear();
                let setting = match bind {
                    Bound::View(run) => run.run(&mut out),
                    Bound::Row => {
                        let row = self.row.as_ref().expect("row template");
                        row.rows.run(row.bind + i as u16, row.record, &mut out)
                    }
                };
                if matches!(setting, Setting::Text) {
                    text(&self.el, out.as_str());
                    bound = true;
                } else {
                    setting.apply(&mut style);
                }
            }
            if !bound && matches!(self.node.kind, Kind::Label | Kind::Button) {
                text(&self.el, self.node.text.as_str());
            }
            if self.applied.replace(Some(style)) != Some(style) {
                css::apply(&self.el, &style, &self.page.theme);
            }
            if let Some(access) = self.node.access.as_deref() {
                for (fact, _) in &access.facts {
                    let mut out = Out::default();
                    let fact = match fact {
                        FactRun::Shared(run) => run(&mut out),
                        FactRun::Row(index) => {
                            let row = self.row.as_ref().expect("row template");
                            row.rows.fact(*index, row.record, &mut out)
                        }
                    };
                    match fact {
                        Fact::Checked(v) => {
                            checked(&self.el, v == Checked::Yes, v == Checked::Mixed)
                        }
                        Fact::Number(v) => number(&self.el, v),
                        Fact::Invalid(v) => {
                            set(&self.el, "aria-invalid", if v { "true" } else { "false" })
                        }
                        Fact::Description => set(&self.el, "aria-description", out.as_str()),
                        Fact::Label => set(&self.el, "aria-label", out.as_str()),
                        Fact::Hidden(v) => {
                            set(&self.el, "aria-hidden", if v { "true" } else { "false" })
                        }
                        _ => {}
                    }
                }
                if let Some(update) = access.dom_items {
                    update(&self.el, access);
                }
            }
        });
    }
    fn replace(&self, fill: &Fill) -> Result<(), JsValue> {
        let old = self.children.take();
        let block = self.page.build(&self.el, fill, old)?;
        self.children.replace(block);
        Ok(())
    }
    fn content(&self) -> Result<(), JsValue> {
        let Some(content) = &self.node.content else {
            return Ok(());
        };
        match content {
            NodeContent::Each(_, rows) => {
                self.track(follow::SCOPE, || rows.dom_rows(self, rows::Event::Update))
            }
            NodeContent::Row(part) => self.track(follow::SCOPE, || {
                let row = self.row.as_ref().expect("row template");
                self.replace(&row.rows.part(*part, row.record))
            }),
            NodeContent::Build(fill) => self.replace(fill),
            NodeContent::Part(fill) => self.track(follow::SCOPE, || self.replace(fill)),
            NodeContent::When(shows, fill) => {
                // A condition can keep the same answer while its input changes.
                // Its children keep their focus and their separate subscriptions.
                let show = self.track(follow::CONDITION, || (shows.run)());
                let visible = self.scope_birth.get() != 0;
                if show != visible {
                    if show {
                        self.track(follow::SCOPE, || self.replace(fill))?;
                    } else {
                        self.scope_birth.set(0);
                        self.remove();
                    }
                }
                Ok(())
            }
            NodeContent::Popup(spec) if spec.is_dialog() => self.track(follow::SCOPE, || {
                let open = spec.is_open();
                if open {
                    self.replace(&spec.fill)?;
                }
                modal(&self.el, open);
                if !open {
                    self.remove();
                }
                Ok(())
            }),
            _ => Err("WebDom does not support this content".into()),
        }
    }
    fn remove(&self) {
        self.children.take();
        clear(&self.el);
    }
}
