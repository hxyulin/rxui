//! The menu bar.
//!
//! An element sees a key before the menus do, as on the other systems. So while a window of the
//! application has the keyboard, the menu bar only finds the item of a key and lets the key go on.
//! [`Window::key_pressed`](crate::Window::key_pressed) runs the item if no element used the key.
#![allow(unsafe_code)]
use crate::{
    Key, KeyEvent, MenuItem, MenuRole, StandardText,
    menu::{Menu, MenuBar, MenuEntry},
};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{NSObjectProtocol, Sel},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSControlStateValueOn, NSEvent, NSEventModifierFlags, NSMenu, NSMenuItem,
    NSPanel,
};
use objc2_foundation::{NSObject, NSProcessInfo, NSString, ns_string};
use std::cell::{Cell, RefCell};

/// What the user chose in a menu.
#[derive(Clone, Debug)]
pub(super) enum Choice {
    Item(MenuItem),
    Role(MenuRole),
    Quit,
}
impl Choice {
    /// Whether this is the key of an item that the user cannot choose now.
    fn is_off_with(&self, event: &NSEvent) -> bool {
        let Self::Item(item) = self else { return false };
        let key = item.shortcut().filter(|_| !item.is_enabled());
        let Some((key, held)) = key.and_then(equivalent) else {
            return false;
        };
        let all = NSEventModifierFlags::Shift
            | NSEventModifierFlags::Control
            | NSEventModifierFlags::Option
            | NSEventModifierFlags::Command;
        let pressed = event.charactersIgnoringModifiers();
        event.modifierFlags() & all == held
            && pressed.is_some_and(|pressed| pressed.to_string().to_lowercase() == key)
    }
}
/// What the items of a menu bar share.
struct Shared {
    /// The tag of an item is a place in this list.
    choices: RefCell<Vec<Choice>>,
    chosen: RefCell<Vec<Choice>>,
    /// The menu bar looks for the item of a key that a window should get first.
    only_looks: Cell<bool>,
    was_found: Cell<bool>,
    wake: Box<dyn Fn()>,
}
define_class!(
    // SAFETY: NSObject has no rules for subclasses, and Target does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Shared]
    /// Gets the items that the user chooses.
    struct Target;

    // SAFETY: NSObjectProtocol has no rules for a subclass of NSObject.
    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        // SAFETY: An action takes its sender and returns nothing. Only items of `Builder` have it.
        #[unsafe(method(rxuiChosen:))]
        fn chosen(&self, item: &NSMenuItem) {
            let shared = self.ivars();
            if shared.only_looks.get() {
                shared.was_found.set(true);
                return;
            }
            let choice = shared.choices.borrow().get(item.tag() as usize).cloned();
            let Some(choice) = choice else { return };
            if let Choice::Role(role) = choice
                && has_panel(self.mtm())
            {
                // Such as a dialog for files, which has text fields of the system.
                if let Some(action) = action(role) {
                    // SAFETY: The selectors are actions, which take their sender.
                    unsafe {
                        NSApplication::sharedApplication(self.mtm())
                            .sendAction_to_from(action, None, Some(item));
                    }
                }
                return;
            }
            shared.chosen.borrow_mut().push(choice);
            (shared.wake)();
        }
    }
);
define_class!(
    // SAFETY: NSMenu allows subclasses, and Bar does not implement Drop.
    #[unsafe(super(NSMenu))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Retained<Target>]
    struct Bar;

    impl Bar {
        // SAFETY: These are the types of the method of NSMenu.
        #[unsafe(method(performKeyEquivalent:))]
        fn key(&self, event: &NSEvent) -> bool {
            let window = NSApplication::sharedApplication(self.mtm()).keyWindow();
            self.find(event, window.is_some() && !has_panel(self.mtm()))
        }
    }
);
impl Bar {
    fn find(&self, event: &NSEvent, only_looks: bool) -> bool {
        let shared = self.ivars().ivars();
        // AppKit takes the key of a disabled item too, and no window would get it.
        if only_looks && shared.choices.borrow().iter().any(|c| c.is_off_with(event)) {
            return false;
        }
        shared.only_looks.set(only_looks);
        shared.was_found.set(false);
        // SAFETY: These are the types of the method of NSMenu.
        let is_used: bool = unsafe { msg_send![super(self), performKeyEquivalent: event] };
        shared.only_looks.set(false);
        is_used && !shared.was_found.get()
    }
}
/// Whether a panel of the system has the keyboard.
fn has_panel(mtm: MainThreadMarker) -> bool {
    let window = NSApplication::sharedApplication(mtm).keyWindow();
    window.is_some_and(|window| window.downcast_ref::<NSPanel>().is_some())
}
/// What a role is called by views of the system.
fn action(role: MenuRole) -> Option<Sel> {
    Some(match role {
        MenuRole::Undo => sel!(undo:),
        MenuRole::Redo => sel!(redo:),
        MenuRole::Cut => sel!(cut:),
        MenuRole::Copy => sel!(copy:),
        MenuRole::Paste => sel!(paste:),
        MenuRole::SelectAll => sel!(selectAll:),
        MenuRole::CloseWindow => sel!(performClose:),
        MenuRole::Minimize => sel!(performMiniaturize:),
        MenuRole::Zoom => sel!(performZoom:),
    })
}
/// How AppKit writes a key and its modifiers.
fn equivalent(event: KeyEvent) -> Option<(String, NSEventModifierFlags)> {
    let key = match event.key {
        Key::Char(c) => c,
        Key::Enter => '\r',
        Key::Escape => '\u{1b}',
        Key::Tab => '\t',
        Key::Backspace => '\u{8}',
        Key::Delete => '\u{f728}',
        Key::Left => '\u{f702}',
        Key::Right => '\u{f703}',
        Key::Up => '\u{f700}',
        Key::Down => '\u{f701}',
        Key::Home => '\u{f729}',
        Key::End => '\u{f72b}',
        Key::PageUp => '\u{f72c}',
        Key::PageDown => '\u{f72d}',
        _ => return None,
    };
    let held = event.modifiers;
    let flags = [
        (held.shift, NSEventModifierFlags::Shift),
        (held.control, NSEventModifierFlags::Control),
        (held.alt, NSEventModifierFlags::Option),
        (held.meta, NSEventModifierFlags::Command),
    ];
    let flags = flags.into_iter().filter(|(is_held, _)| *is_held);
    let flags = flags.fold(NSEventModifierFlags::empty(), |all, (_, flag)| all | flag);
    Some((key.to_string(), flags))
}

struct Builder {
    mtm: MainThreadMarker,
    target: Retained<Target>,
    has_shortcuts: bool,
}
impl Builder {
    fn menu(&self, title: &str) -> Retained<NSMenu> {
        let menu = NSMenu::initWithTitle(self.mtm.alloc(), &NSString::from_str(title));
        // The model says what is enabled.
        menu.setAutoenablesItems(false);
        menu
    }
    /// An item of the system, or without an action.
    fn native(
        &self,
        title: &str,
        action: Option<Sel>,
        key: Option<KeyEvent>,
    ) -> Retained<NSMenuItem> {
        let (key, held) = key
            .and_then(equivalent)
            .unwrap_or((String::new(), NSEventModifierFlags::empty()));
        // SAFETY: Each selector here is an action, which takes its sender.
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                self.mtm.alloc(),
                &NSString::from_str(title),
                action,
                &NSString::from_str(&key),
            )
        };
        item.setKeyEquivalentModifierMask(held);
        item
    }
    fn own(&self, title: &str, key: Option<KeyEvent>, choice: Choice) -> Retained<NSMenuItem> {
        let item = self.native(title, Some(sel!(rxuiChosen:)), key);
        let mut choices = self.target.ivars().choices.borrow_mut();
        item.setTag(choices.len() as isize);
        choices.push(choice);
        // SAFETY: `Target` has the action. The menu bar keeps it alive as long as its items.
        unsafe { item.setTarget(Some(&self.target)) };
        item
    }
    fn item(&self, item: &MenuItem) -> Retained<NSMenuItem> {
        let native = self.own(&item.title, item.shortcut(), Choice::Item(item.clone()));
        native.setEnabled(item.is_enabled());
        if item.is_checked() == Some(true) {
            native.setState(NSControlStateValueOn);
        }
        native
    }
    fn role(&self, role: MenuRole) -> Retained<NSMenuItem> {
        let system = |key| self.key(key);
        match role {
            MenuRole::Minimize => self.native(&role.title(), action(role), system('m')),
            MenuRole::Zoom => self.native(&role.title(), action(role), None),
            MenuRole::CloseWindow => self.own(&role.title(), system('w'), Choice::Role(role)),
            _ => self.own(&role.title(), role.edit_key(), Choice::Role(role)),
        }
    }
    /// A key of the application or of the window, unless a program steers with the keyboard.
    fn key(&self, key: char) -> Option<KeyEvent> {
        self.has_shortcuts.then(|| Key::Char(key).with_command())
    }
    fn submenu(&self, bar: &NSMenu, menu: &NSMenu) {
        let item = self.native(&menu.title().to_string(), None, None);
        item.setSubmenu(Some(menu));
        bar.addItem(&item);
    }
    fn fill(&self, menu: &Menu) -> Retained<NSMenu> {
        let native = self.menu(&menu.title);
        for entry in &menu.entries {
            match entry {
                MenuEntry::Item(item) => native.addItem(&self.item(item)),
                MenuEntry::Role(role) => native.addItem(&self.role(*role)),
                MenuEntry::Submenu(menu) => self.submenu(&native, &self.fill(menu)),
                MenuEntry::Separator => native.addItem(&NSMenuItem::separatorItem(self.mtm)),
                MenuEntry::Heading(text) => {
                    let title = NSString::from_str(text);
                    native.addItem(&NSMenuItem::sectionHeaderWithTitle(&title, self.mtm));
                }
            }
        }
        native
    }
    /// The menu with the name of the application, and the one that the system fills with services.
    fn application(&self, items: &[MenuItem]) -> [Retained<NSMenu>; 2] {
        let name = NSProcessInfo::processInfo().processName().to_string();
        let named = |text: StandardText| text.get().replace("{name}", &name);
        let menu = self.menu(&name);
        let separate = || menu.addItem(&NSMenuItem::separatorItem(self.mtm));
        let add = |title: &str, action, key| menu.addItem(&self.native(title, Some(action), key));
        add(
            &named(StandardText::About),
            sel!(orderFrontStandardAboutPanel:),
            None,
        );
        separate();
        if !items.is_empty() {
            for item in items {
                menu.addItem(&self.item(item));
            }
            separate();
        }
        let title = NSString::from_str(&StandardText::Services.get());
        let services = NSMenu::initWithTitle(self.mtm.alloc(), &title);
        self.submenu(&menu, &services);
        separate();
        let hide = self.key('h');
        let others = hide.map(|mut key| {
            key.modifiers.alt = true;
            key
        });
        add(&named(StandardText::Hide), sel!(hide:), hide);
        add(
            &StandardText::HideOthers.get(),
            sel!(hideOtherApplications:),
            others,
        );
        add(
            &StandardText::ShowAll.get(),
            sel!(unhideAllApplications:),
            None,
        );
        separate();
        menu.addItem(&self.own(&named(StandardText::Quit), self.key('q'), Choice::Quit));
        [menu, services]
    }
}

/// The menu bar of the application.
pub(super) struct Menus {
    mtm: MainThreadMarker,
    target: Retained<Target>,
}
impl Menus {
    /// `wake` runs after a choice, which then waits for [`Self::take_chosen`].
    pub fn new(mtm: MainThreadMarker, wake: impl Fn() + 'static) -> Self {
        let shared = Shared {
            choices: RefCell::default(),
            chosen: RefCell::default(),
            only_looks: Cell::new(false),
            was_found: Cell::new(false),
            wake: Box::new(wake),
        };
        let target = Target::alloc(mtm).set_ivars(shared);
        // SAFETY: `init` of NSObject has these types.
        let target = unsafe { msg_send![super(target), init] };
        Self { mtm, target }
    }
    /// Shows the menus instead of the last ones.
    pub fn show(&self, menus: &MenuBar, has_shortcuts: bool) {
        let [bar, services, window] = self.build(menus, has_shortcuts);
        let app = NSApplication::sharedApplication(self.mtm);
        app.setMainMenu(bar.as_deref());
        app.setServicesMenu(services.as_deref());
        app.setWindowsMenu(window.as_deref());
    }
    /// Makes the menu bar, the menu for services and the one for windows.
    fn build(&self, menus: &MenuBar, has_shortcuts: bool) -> [Option<Retained<NSMenu>>; 3] {
        // Listeners can hold values of the application.
        let old = self.target.ivars().choices.take();
        drop(old);
        let builder = Builder {
            mtm: self.mtm,
            target: self.target.clone(),
            has_shortcuts,
        };
        let bar = Bar::alloc(self.mtm).set_ivars(self.target.clone());
        // SAFETY: `initWithTitle:` of NSMenu has these types.
        let bar: Retained<Bar> = unsafe { msg_send![super(bar), initWithTitle: ns_string!("")] };
        let bar = Retained::into_super(bar);
        bar.setAutoenablesItems(false);
        let [application, services] = builder.application(&menus.app);
        builder.submenu(&bar, &application);
        let mut window = None;
        for menu in &menus.menus {
            let native = builder.fill(menu);
            builder.submenu(&bar, &native);
            if menu.title == StandardText::Window.get() {
                window = Some(native);
            }
        }
        [Some(bar), Some(services), window]
    }
    pub fn take_chosen(&self) -> Vec<Choice> {
        self.target.ivars().chosen.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_app_kit::NSEventType;
    use objc2_foundation::NSPoint;
    use std::rc::Rc;

    fn key(key: char, held: NSEventModifierFlags) -> Retained<NSEvent> {
        let key = NSString::from_str(&key.to_string());
        NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            NSEventType::KeyDown, NSPoint::ZERO, held, 0., 0, None, &key, &key, false, 0,
        )
        .unwrap()
    }
    #[test]
    fn items_and_their_keys_choose_and_a_window_gets_a_key_first() {
        // SAFETY: Nothing runs or shows this application, and this thread alone uses the menus.
        let mtm = unsafe { MainThreadMarker::new_unchecked() };
        // It sends the actions.
        let _app = NSApplication::sharedApplication(mtm);
        let woken = Rc::new(Cell::new(0));
        let count = woken.clone();
        let menus = Menus::new(mtm, move || count.set(count.get() + 1));
        let command = |name: &str, key| {
            crate::Command::new(name).with_shortcut(Key::Char(key).with_command())
        };
        let view = Menu::new("View")
            .item(
                MenuItem::command(&command("Grid", 'g'))
                    .on_click(crate::Entity::new(()).update(|(), cx| cx.listener(|_, (), _| {})))
                    .checked(true),
            )
            .item(
                // Nothing handles it.
                MenuItem::command(&command("Off", 'o')),
            )
            .heading("Layout");
        let model = MenuBar::standard()
            .app_item(MenuItem::new("Settings…"))
            .menu(view);
        let [bar, _, window] = menus.build(&model, true);
        let bar = bar.unwrap();
        let titles = |menu: &NSMenu| -> Vec<String> {
            let items = menu.itemArray();
            items.iter().map(|item| item.title().to_string()).collect()
        };
        assert_eq!(titles(&bar)[1..], ["Edit", "Window", "View"]);
        assert!(window.is_some());
        let app = bar.itemAtIndex(0).unwrap().submenu().unwrap();
        assert_eq!(titles(&app)[2], "Settings…");
        assert!(titles(&app).last().unwrap().starts_with("Quit "));
        let view = bar.itemAtIndex(3).unwrap().submenu().unwrap();
        assert_eq!(view.itemAtIndex(0).unwrap().state(), NSControlStateValueOn);
        assert!(!view.itemAtIndex(1).unwrap().isEnabled());
        assert!(view.itemAtIndex(2).unwrap().isSectionHeader());

        view.performActionForItemAtIndex(0);
        assert_eq!(woken.get(), 1);
        assert!(matches!(&menus.take_chosen()[..], [Choice::Item(item)] if item.title == "Grid"));

        let own = bar.downcast_ref::<Bar>().unwrap();
        let command = NSEventModifierFlags::Command;
        // No window has the keyboard.
        assert!(own.find(&key('q', command), false));
        assert!(matches!(menus.take_chosen()[..], [Choice::Quit]));
        // A window gets the key, and nothing happens here.
        for c in ['q', 'w', 'c', 'g', 'o'] {
            assert!(!own.find(&key(c, command), true), "{c}");
        }
        assert!(menus.take_chosen().is_empty());

        // A program that steers with the keyboard.
        let [bar, ..] = menus.build(&model, false);
        let bar = bar.unwrap();
        let own = bar.downcast_ref::<Bar>().unwrap();
        assert!(!own.find(&key('q', command), false) && !own.find(&key('h', command), false));
        assert!(own.find(&key('g', command), false));
    }
    #[test]
    fn keys_are_written_as_appkit_does() {
        let shift = Key::Char('s').with_command();
        let shift = KeyEvent {
            modifiers: crate::Modifiers {
                shift: true,
                ..shift.modifiers
            },
            ..shift
        };
        let both = NSEventModifierFlags::Command | NSEventModifierFlags::Shift;
        assert_eq!(equivalent(shift), Some(("s".to_owned(), both)));
        assert_eq!(equivalent(Key::Other.into()), None);
    }
}
