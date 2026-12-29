//! Opens addresses and files with other programs.
use crate::{
    Task,
    app::{self, Request},
    entity::Cx,
    tasks::Reply,
};
use std::{io, path::PathBuf};

/// What the application gave to another program, see
/// [`TestUi::opened`](crate::TestUi::opened).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opened {
    /// [`Cx::open_url`] with this address.
    Url(String),
    /// [`Cx::open_file`] with this path.
    File(PathBuf),
    /// [`Cx::reveal_file`] with this path.
    Reveal(PathBuf),
}

/// Whether it starts with a scheme, such as `https:`, and has no control characters.
fn is_url(url: &str) -> bool {
    let Some((scheme, _)) = url.split_once(':') else {
        return false;
    };
    let is_allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.');
    scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.chars().all(is_allowed)
        && !url.contains(char::is_control)
}

/// The simple methods only log host errors.
#[derive(Default)]
pub(crate) struct OpenReply(Option<Reply<()>>);
impl OpenReply {
    pub fn finish(self, result: io::Result<()>) {
        if let Some(reply) = self.0 {
            reply.send(result);
        } else if let Err(error) = result {
            log::error!("no program opened an address or a file: {error}");
        }
    }
}

fn open_url(url: &str, reply: OpenReply) {
    if !is_url(url) {
        reply.finish(Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "an address needs a scheme such as `https:`, and no control characters",
        )));
        return;
    }
    // The browser permits it only during the event.
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    reply.finish(crate::web::open_url(url));
    #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
    app::request(Request::Show(Opened::Url(url.to_owned()), reply));
}

impl<V: 'static> Cx<'_, V> {
    /// Opens an address with the program that the user chose for it, which is the browser for
    /// `https:` and the mail program for `mailto:`. The address needs its scheme. RXUI logs one
    /// without, and one that nothing can open.
    ///
    /// Each scheme works, also `file:` and those of other applications. So look at an address first
    /// if it comes from somebody else.
    ///
    /// In a browser, this opens a new tab, and only works in a listener for a click or a key. An
    /// [`Embedded`](crate::embed::Embedded) view opens nothing.
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// use rxui::{Opened, TestUi, Ui, View};
    ///
    /// struct About;
    /// impl View for About {
    ///     fn build(&self, ui: &mut Ui<'_, Self>) {
    ///         ui.button("Manual")
    ///             .on_click(|_, cx| cx.open_url("https://example.org/manual"));
    ///     }
    /// }
    /// let mut t = TestUi::new(About, [400., 300.]);
    /// t.click("Manual");
    /// assert_eq!(t.opened(), [Opened::Url("https://example.org/manual".into())]);
    /// ```
    pub fn open_url(&mut self, url: &str) {
        open_url(url, OpenReply::default());
    }
    /// Like [`Self::open_url`], with the result the host can report. Invalid addresses
    /// return [`io::ErrorKind::InvalidInput`]. Success means the host accepted the request.
    /// A portal may still ask for permission and a browser may silently block the new tab.
    ///
    /// Keep the task or call [`Task::detach`]. Dropping it stops the callback only.
    pub fn try_open_url(
        &mut self,
        url: &str,
        done: impl FnOnce(&mut V, io::Result<()>, &mut Cx<'_, V>) + 'static,
    ) -> Task {
        let (reply, task) = Reply::new(self, done);
        open_url(url, OpenReply(Some(reply)));
        task
    }
    /// Opens a file or a folder with the program that the user chose for its kind. RXUI logs an
    /// error.
    ///
    /// This can also start a program or a script. So look at a path first if it comes from somebody
    /// else. A browser and an [`Embedded`](crate::embed::Embedded) view open nothing.
    pub fn open_file(&mut self, path: impl Into<PathBuf>) {
        app::request(Request::Show(
            Opened::File(path.into()),
            OpenReply::default(),
        ));
    }
    /// Opens a file or directory, with the same reply and task lifetime as
    /// [`Self::try_open_url`]. A browser or embedded view returns [`io::ErrorKind::Unsupported`].
    pub fn try_open_file(
        &mut self,
        path: impl Into<PathBuf>,
        done: impl FnOnce(&mut V, io::Result<()>, &mut Cx<'_, V>) + 'static,
    ) -> Task {
        let (reply, task) = Reply::new(self, done);
        app::request(Request::Show(
            Opened::File(path.into()),
            OpenReply(Some(reply)),
        ));
        task
    }
    /// Shows a file or a folder in the file manager, selected in the folder that has it. Some file
    /// managers on Linux only show the folder. RXUI logs an error.
    ///
    /// A browser and an [`Embedded`](crate::embed::Embedded) view show nothing.
    pub fn reveal_file(&mut self, path: impl Into<PathBuf>) {
        app::request(Request::Show(
            Opened::Reveal(path.into()),
            OpenReply::default(),
        ));
    }
    /// Asks the file manager to show a path, with the same reply and task lifetime as
    /// [`Self::try_open_url`]. A browser or embedded view returns [`io::ErrorKind::Unsupported`].
    pub fn try_reveal_file(
        &mut self,
        path: impl Into<PathBuf>,
        done: impl FnOnce(&mut V, io::Result<()>, &mut Cx<'_, V>) + 'static,
    ) -> Task {
        let (reply, task) = Reply::new(self, done);
        app::request(Request::Show(
            Opened::Reveal(path.into()),
            OpenReply(Some(reply)),
        ));
        task
    }
}

#[cfg(test)]
mod tests {
    use super::is_url;

    #[test]
    fn an_address_needs_a_scheme() {
        for url in [
            "https://example.org",
            "mailto:a@example.org",
            "x-my.app+1:open",
        ] {
            assert!(is_url(url), "{url}");
        }
        for url in [
            "",
            "example.org",
            "/etc/hosts",
            "1a:b",
            ":a",
            "a b:c",
            "https://a\nb",
        ] {
            assert!(!is_url(url), "{url}");
        }
    }
}
