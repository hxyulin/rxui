//! Commands of an open menu, resolved for the focus it took, and the menu bar's keys.
use super::*;
use crate::{
    CommandId, CommandInfo, CommandStatus, InputResult, KeyEvent, KeyboardKey, standard::OpenMenu,
};
use std::rc::Rc;

/// The menu that holds focus.
struct Scope {
    menu: Rc<OpenMenu>,
    /// Focus to return to.
    opener: Option<ElementId>,
    /// Where commands resolve from.
    origin: Option<ElementId>,
}
impl<T: View> Ui<T> {
    fn open_menu(&self) -> Option<Scope> {
        let mut id = self.focused?;
        let menu = loop {
            let node = &self.nodes[&id];
            if let Some(menu) = node.element.input.as_ref().and_then(|p| p.menu.as_ref()) {
                break menu.clone();
            }
            id = node.parent?;
        };
        let opener = self
            .overlay_opener(id)
            .filter(|id| self.nodes.contains_key(id));
        // A context menu acts on what it was opened over, wherever the focus was.
        let mut origin = opener;
        if menu.contextual {
            let mut root = id;
            while !self.is_overlay(root) {
                root = self.nodes[&root].parent?;
            }
            // The wrapper that owns the menu holds the target first.
            let owner = self.nodes[&root].parent?;
            let target = self.nodes[&owner].children.first().copied();
            origin = opener.filter(|id| self.within(*id, owner)).or(target);
        }
        Some(Scope {
            menu,
            opener,
            origin,
        })
    }
    /// Runs `f` as if `focus` were focused.
    fn with_focus<R>(&mut self, focus: Option<ElementId>, f: impl FnOnce(&Self) -> R) -> R {
        let focused = std::mem::replace(&mut self.focused, focus);
        let result = f(self);
        self.focused = focused;
        result
    }
    fn menu_command_info(&self, id: CommandId) -> Option<CommandInfo> {
        #[cfg(feature = "native")]
        return self.declared_command_info(id);
        #[cfg(not(feature = "native"))]
        return self.query_command_id(id);
    }
    /// Gives an open menu the current state of its commands, if that changed.
    pub(super) fn sync_open_menu(&mut self, runtime: &mut Runtime) -> Result<(), UiError> {
        let Some(scope) = self.open_menu() else {
            return Ok(());
        };
        let live: HashMap<_, _> = self.with_focus(scope.origin, |ui| {
            let ids = scope.menu.commands.iter();
            ids.filter_map(|id| Some((*id, ui.menu_command_info(*id)?)))
                .collect()
        });
        if live != scope.menu.live {
            runtime.update(|cx| scope.menu.update.dispatch(&live, cx))?;
        }
        Ok(())
    }
    /// Runs the command chosen in an open menu, with focus back where it was.
    pub(super) fn run_menu_command(&mut self, runtime: &mut Runtime) -> Result<bool, UiError> {
        let Some(id) = runtime.inner.menu_command.take() else {
            return Ok(false);
        };
        let scope = self.open_menu();
        let origin = scope.as_ref().map_or(self.focused, |s| s.origin);
        if let Some(scope) = scope {
            self.change_focus(scope.opener.filter(|id| self.enabled(*id)));
        }
        let status = self.with_focus(origin, |ui| ui.dispatch_command_id(runtime, id))?;
        #[cfg(feature = "native")]
        if status == CommandStatus::Unhandled {
            runtime.inner.menu_fallback.set(Some(id));
        }
        Ok(status == CommandStatus::Handled)
    }
    /// F10, and Alt pressed and released alone, open and close the menu bar. macOS
    /// uses Option for typing, so only F10 works there.
    pub(super) fn menu_bar_key(
        &mut self,
        runtime: &mut Runtime,
        event: &KeyEvent,
        prevented: bool,
    ) -> Result<InputResult, UiError> {
        let bare = event.modifiers == Default::default();
        let alt = event.key == KeyboardKey::Alt && cfg!(any(test, not(target_os = "macos")));
        let held = event.modifiers;
        let tap = alt && !(held.shift || held.control || held.meta);
        let tapped = self.input.alt_tap;
        self.input.alt_tap = event.pressed && tap && !prevented && (!event.repeat || tapped);
        let open = if event.pressed {
            event.key == KeyboardKey::Function(10) && bare && !event.repeat
        } else {
            tap && tapped
        };
        if !open || prevented {
            return Ok(InputResult::default());
        }
        let bar = self.order.iter().find_map(|id| {
            let listener = self.nodes[id].element.input.as_ref()?.menu_bar.clone()?;
            (self.nodes[id].visible && self.input_available(*id) && self.modal_allows(*id))
                .then_some(listener)
        });
        let Some(bar) = bar else {
            return Ok(InputResult::default());
        };
        Ok(InputResult {
            changed: runtime.update(|cx| bar.dispatch(&ClickEvent, cx))? == Dispatch::Handled,
            default_prevented: true,
        })
    }
    /// Forgets a held Alt, whose release will not mean a tap.
    #[cfg(feature = "native")]
    pub(crate) fn cancel_alt_tap(&mut self) {
        self.input.alt_tap = false;
    }
}
