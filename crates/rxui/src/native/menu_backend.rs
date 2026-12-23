use super::*;
#[cfg(target_os = "macos")]
use crate::NativeMenuRole;
use crate::{
    CommandId, CommandInfo, MenuBar, MenuMark, Shortcut,
    menus::{Entry, Menu as Model, MenuItem as ItemModel},
};
use muda::{CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod windows;

fn install(proxy: rxui_host::winit::event_loop::EventLoopProxy<Wake>) {
    MenuEvent::set_event_handler(Some(Arc::new(move |event| {
        let _ = proxy.send_event(Wake::Menu(event));
    })));
}
fn literal(text: &str) -> String {
    text.replace('&', "&&")
}
/// Muda has a type of its own for items with a check mark. Neither platform's Muda
/// backend draws a radio dot, so a chosen radio item shows a check mark.
enum Native {
    Plain(MenuItem),
    Check(CheckMenuItem),
}
impl Native {
    fn new(info: &CommandInfo) -> Self {
        let text = literal(&info.label);
        match checked(info) {
            Some(on) => Self::Check(CheckMenuItem::new(text, info.enabled, on, None)),
            None => Self::Plain(MenuItem::new(text, info.enabled, None)),
        }
    }
    fn item(&self) -> &dyn IsMenuItem {
        match self {
            Self::Plain(item) => item,
            Self::Check(item) => item,
        }
    }
    fn id(&self) -> &muda::MenuId {
        match self {
            Self::Plain(item) => item.id(),
            Self::Check(item) => item.id(),
        }
    }
    fn set_text(&self, text: String) {
        match self {
            Self::Plain(item) => item.set_text(text),
            Self::Check(item) => item.set_text(text),
        }
    }
    fn set_enabled(&self, enabled: bool) {
        match self {
            Self::Plain(item) => item.set_enabled(enabled),
            Self::Check(item) => item.set_enabled(enabled),
        }
    }
    fn set_checked(&self, on: bool) {
        if let Self::Check(item) = self {
            item.set_checked(on);
        }
    }
    fn set_key_accelerator(
        &self,
        key: Option<muda::accelerator::KeyAccelerator>,
    ) -> muda::Result<()> {
        match self {
            Self::Plain(item) => item.set_key_accelerator(key),
            Self::Check(item) => item.set_key_accelerator(key),
        }
    }
}
fn checked(info: &CommandInfo) -> Option<bool> {
    info.mark
        .map(|(MenuMark::Check(on) | MenuMark::Radio(on))| on)
}
struct Item {
    parent: Submenu,
    position: usize,
    #[cfg(all(feature = "native-dialogs", target_os = "macos"))]
    native_edit: Option<PredefinedMenuItem>,
    native: Native,
    command: CommandId,
    model: Box<ItemModel>,
    current: Option<(CommandInfo, Option<Shortcut>)>,
}
pub(super) struct Backend {
    menu: Menu,
    items: Vec<Item>,
}
impl Backend {
    fn new(model: &MenuBar) -> Result<Self, ApplicationError> {
        let mut result = Self {
            menu: Menu::new(),
            items: Vec::new(),
        };
        let application = model
            .application
            .iter()
            .filter(|_| cfg!(target_os = "macos"));
        for menu in application.chain(&model.menus) {
            let submenu = result.submenu(menu)?;
            result.menu.append(&submenu).map_err(native_error)?;
        }
        Ok(result)
    }
    fn submenu(&mut self, model: &Model) -> Result<Submenu, ApplicationError> {
        let menu = Submenu::new(literal(&model.title), true);
        for entry in model.entries(cfg!(target_os = "macos")) {
            match entry {
                Entry::Item(item) => {
                    let position = menu.items().len();
                    let info = CommandInfo {
                        enabled: false,
                        ..item.info(&HashMap::new())
                    };
                    let native = Native::new(&info);
                    menu.append(native.item()).map_err(native_error)?;
                    // A view callback has no place in a menu that outlives its view.
                    let Some(command) = item.command_id() else {
                        continue;
                    };
                    self.items.push(Item {
                        parent: menu.clone(),
                        position,
                        #[cfg(all(feature = "native-dialogs", target_os = "macos"))]
                        native_edit: None,
                        native,
                        command,
                        model: item.clone(),
                        current: None,
                    });
                }
                Entry::Separator => menu
                    .append(&PredefinedMenuItem::separator())
                    .map_err(native_error)?,
                Entry::Section(title) => menu
                    .append(&MenuItem::new(literal(title), false, None))
                    .map_err(native_error)?,
                Entry::Submenu(model) => {
                    menu.append(&self.submenu(model)?).map_err(native_error)?
                }
                Entry::Role(role) => {
                    #[cfg(target_os = "macos")]
                    {
                        let item = match role {
                            NativeMenuRole::About => PredefinedMenuItem::about(None, None),
                            NativeMenuRole::Services => PredefinedMenuItem::services(None),
                            NativeMenuRole::Hide => PredefinedMenuItem::hide(None),
                            NativeMenuRole::HideOthers => PredefinedMenuItem::hide_others(None),
                            NativeMenuRole::ShowAll => PredefinedMenuItem::show_all(None),
                        };
                        menu.append(&item).map_err(native_error)?;
                    }
                    #[cfg(target_os = "windows")]
                    let _ = role;
                }
            }
        }
        Ok(menu)
    }
    fn update(
        &mut self,
        mut query: impl FnMut(CommandId) -> Option<CommandInfo>,
        mut winner: impl FnMut(&Shortcut) -> Option<CommandId>,
    ) -> Result<(), ApplicationError> {
        let mut installed: Vec<Shortcut> = Vec::new();
        for item in &mut self.items {
            let live = query(item.command);
            // Native items act on the shortcut they show, so a mere label is left out.
            let shortcut = live
                .iter()
                .flat_map(|info| &info.shortcuts)
                .find(|s| {
                    accelerator(s).is_some()
                        && !installed.contains(*s)
                        && winner(s).is_none_or(|id| id == item.command)
                })
                .cloned();
            let info = item.model.live_info(live);
            if let Some(s) = &shortcut {
                installed.push(s.clone());
            }
            let next = (info, shortcut);
            if item.current.as_ref() != Some(&next) {
                // Muda (as of 0.22.3) leaves the AppKit key equivalent installed when
                // set_key_accelerator(None) is called. Replace the native item.
                let stale_key = cfg!(target_os = "macos")
                    && next.1.is_none()
                    && item.current.as_ref().is_some_and(|c| c.1.is_some());
                // An item cannot gain or lose its check mark column either.
                let marked = matches!(item.native, Native::Check(_));
                if stale_key || marked != next.0.mark.is_some() {
                    let replacement = Native::new(&next.0);
                    #[cfg(all(feature = "native-dialogs", target_os = "macos"))]
                    let visible = item.native_edit.is_none();
                    #[cfg(not(all(feature = "native-dialogs", target_os = "macos")))]
                    let visible = true;
                    if visible {
                        item.parent
                            .remove(item.native.item())
                            .map_err(native_error)?;
                        item.parent
                            .insert(replacement.item(), item.position)
                            .map_err(native_error)?;
                    }
                    item.native = replacement;
                    item.current = None;
                }
                if item
                    .current
                    .as_ref()
                    .is_none_or(|c| c.0.label != next.0.label)
                {
                    item.native.set_text(literal(&next.0.label));
                }
                if item
                    .current
                    .as_ref()
                    .is_none_or(|c| c.0.enabled != next.0.enabled)
                {
                    item.native.set_enabled(next.0.enabled);
                }
                if item.current.as_ref().is_none_or(|c| c.1 != next.1) {
                    item.native
                        .set_key_accelerator(next.1.as_ref().and_then(accelerator))
                        .map_err(native_error)?;
                }
                if let Some(on) = checked(&next.0) {
                    item.native.set_checked(on);
                }
                item.current = Some(next);
            }
        }
        Ok(())
    }
    #[cfg(all(feature = "native-dialogs", target_os = "macos"))]
    fn native_editing(&mut self, active: bool) -> Result<(), ApplicationError> {
        use crate::standard_commands::*;
        for item in &mut self.items {
            if active && item.native_edit.is_none() {
                let native = if item.command == CommandId::of::<Copy>() {
                    Some(PredefinedMenuItem::copy(None))
                } else if item.command == CommandId::of::<Cut>() {
                    Some(PredefinedMenuItem::cut(None))
                } else if item.command == CommandId::of::<Paste>() {
                    Some(PredefinedMenuItem::paste(None))
                } else if item.command == CommandId::of::<SelectAll>() {
                    Some(PredefinedMenuItem::select_all(None))
                } else {
                    None
                };
                if let Some(native) = native {
                    item.parent
                        .remove(item.native.item())
                        .map_err(native_error)?;
                    item.parent
                        .insert(&native, item.position)
                        .map_err(native_error)?;
                    item.native_edit = Some(native);
                }
            } else if !active && let Some(native) = item.native_edit.take() {
                item.parent.remove(&native).map_err(native_error)?;
                item.parent
                    .insert(item.native.item(), item.position)
                    .map_err(native_error)?;
            }
        }
        Ok(())
    }
    fn command(&self, id: &muda::MenuId) -> Option<CommandId> {
        let item = self.items.iter().find(|i| i.native.id() == id)?;
        // The platform flipped the mark. The application decides whether it changes.
        if let Some(on) = item.current.as_ref().and_then(|c| checked(&c.0)) {
            item.native.set_checked(on);
        }
        Some(item.command)
    }
}
fn native_error(error: muda::Error) -> ApplicationError {
    ApplicationError::Native(Box::new(error))
}
fn accelerator(shortcut: &Shortcut) -> Option<muda::accelerator::KeyAccelerator> {
    use crate::KeyboardKey as K;
    use muda::accelerator::{Key, KeyAccelerator, Modifiers, NamedKey};
    // Menus cannot show or match key sequences.
    let [shortcut] = shortcut.chords() else {
        return None;
    };
    let key = match &shortcut.key {
        K::Character(s) if s.chars().count() == 1 => Key::Character(s.to_lowercase()),
        K::Space => Key::Character(" ".into()),
        K::Escape => Key::Named(NamedKey::Escape),
        K::Enter => Key::Named(NamedKey::Enter),
        K::Tab => Key::Named(NamedKey::Tab),
        K::Backspace => Key::Named(NamedKey::Backspace),
        K::Delete => Key::Named(NamedKey::Delete),
        K::ArrowLeft => Key::Named(NamedKey::ArrowLeft),
        K::ArrowRight => Key::Named(NamedKey::ArrowRight),
        K::ArrowUp => Key::Named(NamedKey::ArrowUp),
        K::ArrowDown => Key::Named(NamedKey::ArrowDown),
        K::Home => Key::Named(NamedKey::Home),
        K::End => Key::Named(NamedKey::End),
        K::PageUp => Key::Named(NamedKey::PageUp),
        K::PageDown => Key::Named(NamedKey::PageDown),
        _ => return None,
    };
    // Unmodified keys stay in RXUI: a menu equivalent must not intercept typing,
    // Tab navigation or arrow movement before routed input listeners see them.
    if !shortcut.modifiers.control && !shortcut.modifiers.meta && !shortcut.modifiers.alt {
        return None;
    }
    let mut modifiers = Modifiers::empty();
    if shortcut.modifiers.control {
        modifiers |= Modifiers::CONTROL;
    }
    if shortcut.modifiers.meta {
        modifiers |= Modifiers::META;
    }
    if shortcut.modifiers.shift {
        modifiers |= Modifiers::SHIFT;
    }
    if shortcut.modifiers.alt {
        modifiers |= Modifiers::ALT;
    }
    Some(KeyAccelerator::new(modifiers, key))
}

#[cfg(target_os = "windows")]
type WindowMenus = Rc<RefCell<HashMap<NativeWindowId, (Arc<Window>, Backend)>>>;

pub(super) struct Menus {
    model: MenuBar,
    #[cfg(target_os = "macos")]
    backend: Option<Backend>,
    #[cfg(target_os = "windows")]
    windows: WindowMenus,
}
impl Menus {
    pub(super) fn new(model: MenuBar) -> Self {
        Self {
            model,
            #[cfg(target_os = "macos")]
            backend: None,
            #[cfg(target_os = "windows")]
            windows: Rc::new(RefCell::new(HashMap::new())),
        }
    }
    pub(super) fn start(
        &mut self,
        proxy: rxui_host::winit::event_loop::EventLoopProxy<Wake>,
    ) -> Result<(), ApplicationError> {
        install(proxy);
        #[cfg(target_os = "macos")]
        if self.backend.is_none() {
            let backend = Backend::new(&self.model)?;
            backend.menu.init_for_nsapp();
            self.backend = Some(backend);
        }
        Ok(())
    }
    pub(super) fn attach(
        &mut self,
        id: NativeWindowId,
        window: Arc<Window>,
    ) -> Result<(), ApplicationError> {
        #[cfg(target_os = "windows")]
        {
            let backend = Backend::new(&self.model)?;
            windows::attach(&backend.menu, &window)?;
            self.windows.borrow_mut().insert(id, (window, backend));
        }
        #[cfg(target_os = "macos")]
        let _ = (id, window);
        Ok(())
    }
    pub(super) fn detach(&mut self, id: NativeWindowId) {
        #[cfg(target_os = "windows")]
        if let Some((window, backend)) = self.windows.borrow_mut().remove(&id) {
            windows::detach(&backend.menu, &window);
        }
        #[cfg(target_os = "macos")]
        let _ = id;
    }
    pub(super) fn update(
        &mut self,
        id: Option<NativeWindowId>,
        query: impl FnMut(CommandId) -> Option<CommandInfo>,
        winner: impl FnMut(&Shortcut) -> Option<CommandId>,
    ) -> Result<(), ApplicationError> {
        #[cfg(target_os = "macos")]
        {
            let _ = id;
            if let Some(backend) = &mut self.backend {
                backend.update(query, winner)?;
            }
        }
        #[cfg(target_os = "windows")]
        if let Some(id) = id
            && let Some((_, backend)) = self.windows.borrow_mut().get_mut(&id)
        {
            backend.update(query, winner)?;
        }
        Ok(())
    }
    #[cfg(all(feature = "native-dialogs", target_os = "macos"))]
    pub(super) fn native_editing(&mut self, active: bool) -> Result<(), ApplicationError> {
        if let Some(backend) = &mut self.backend {
            backend.native_editing(active)?;
        }
        Ok(())
    }
    pub(super) fn resolve(
        &self,
        event: &MenuEvent,
        focused: Option<NativeWindowId>,
    ) -> Option<(Option<NativeWindowId>, CommandId)> {
        #[cfg(target_os = "macos")]
        {
            self.backend
                .as_ref()?
                .command(&event.id)
                .map(|c| (focused, c))
        }
        #[cfg(target_os = "windows")]
        {
            let _ = focused;
            self.windows
                .borrow()
                .iter()
                .find_map(|(id, (_, backend))| backend.command(&event.id).map(|c| (Some(*id), c)))
        }
    }
    #[cfg(target_os = "windows")]
    pub(super) fn hook(&self, builder: &mut rxui_host::winit::event_loop::EventLoopBuilder<Wake>) {
        windows::hook(builder, self.windows.clone());
    }
}
impl Drop for Menus {
    fn drop(&mut self) {
        MenuEvent::set_event_handler(None);
        #[cfg(target_os = "macos")]
        if let Some(backend) = &self.backend {
            backend.menu.remove_for_nsapp();
        }
        #[cfg(target_os = "windows")]
        for (_, (window, backend)) in self.windows.borrow_mut().drain() {
            windows::detach(&backend.menu, &window);
        }
    }
}
