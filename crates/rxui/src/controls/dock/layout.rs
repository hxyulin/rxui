//! Where the panels of a dock are, as plain data and as a text.
use super::super::split::SplitPosition;
use std::{fmt, str::FromStr};

/// Where all panels of a dock are. It is plain data that an application can store.
///
/// It can also be a text, which needs no other crate:
///
/// ```
/// use rxui_slice::controls::*;
///
/// let left = DockNode::tabs(["files", "search"]);
/// let layout = DockLayout::from(DockNode::row(
///     SplitPosition::Pixels(240.),
///     left,
///     DockNode::tabs(["editor"]),
/// ));
/// let text = layout.to_string();
/// assert_eq!(text.parse(), Ok(layout));
/// ```
///
/// A layout can name panels that do not exist, for example from an older version of the application.
/// They do not show, and keep their place for the case that they come back. [`Self::retain`] removes
/// them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DockLayout {
    /// The panels where [`dock`](super::dock) is.
    pub main: DockNode,
    /// Panels in windows of their own.
    pub windows: Vec<DockWindow>,
    /// Panels that are closed. They also are in one of the nodes, which is the place where they open
    /// again.
    pub closed: Vec<String>,
}
/// A window of a [`DockLayout`].
#[derive(Clone, Debug, PartialEq)]
pub struct DockWindow {
    /// Its panels.
    pub node: DockNode,
    /// Width and height of its content.
    pub size: [f32; 2],
    /// As in [`WindowOptions::position`](crate::WindowOptions::position). None where the system
    /// does not tell it, as on Wayland.
    pub position: Option<[f32; 2]>,
}
/// Tabs, or two areas with a bar between them.
#[derive(Clone, Debug, PartialEq)]
pub enum DockNode {
    /// Panels of which one is visible.
    Tabs {
        /// The names of the panels, from left to right.
        panels: Vec<String>,
        /// The index of the visible one.
        selected: usize,
    },
    /// Two areas.
    Split {
        /// They are side by side, and not below each other.
        is_row: bool,
        /// Where the bar is.
        position: SplitPosition,
        /// The left or upper one first.
        panes: Box<[DockNode; 2]>,
    },
}
impl Default for DockNode {
    fn default() -> Self {
        Self::Tabs {
            panels: Vec::new(),
            selected: 0,
        }
    }
}
impl From<DockNode> for DockLayout {
    fn from(main: DockNode) -> Self {
        Self {
            main,
            ..Self::default()
        }
    }
}
impl DockNode {
    /// Tabs with these panels, of which the first one is visible.
    pub fn tabs(panels: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self::Tabs {
            panels: panels.into_iter().map(Into::into).collect(),
            selected: 0,
        }
    }
    /// Two areas side by side.
    pub fn row(position: SplitPosition, first: Self, second: Self) -> Self {
        Self::Split {
            is_row: true,
            position,
            panes: Box::new([first, second]),
        }
    }
    /// Two areas below each other.
    pub fn column(position: SplitPosition, first: Self, second: Self) -> Self {
        Self::Split {
            is_row: false,
            position,
            panes: Box::new([first, second]),
        }
    }
    /// The names of all panels, from the left and the top.
    pub fn panels(&self) -> Vec<&str> {
        match self {
            Self::Tabs { panels, .. } => panels.iter().map(String::as_str).collect(),
            Self::Split { panes, .. } => panes.iter().flat_map(Self::panels).collect(),
        }
    }
    /// Keeps only some panels. A split with an empty side ends.
    pub fn retain(&mut self, mut keep: impl FnMut(&str) -> bool) {
        self.retain_with(&mut keep);
    }
    fn retain_with(&mut self, keep: &mut dyn FnMut(&str) -> bool) {
        match self {
            Self::Tabs { panels, selected } => {
                let mut at = 0;
                let mut before = 0;
                panels.retain(|panel| {
                    let stays = keep(panel);
                    before += usize::from(stays && at < *selected);
                    at += 1;
                    stays
                });
                *selected = before.min(panels.len().saturating_sub(1));
            }
            Self::Split { panes, .. } => {
                panes.iter_mut().for_each(|pane| pane.retain_with(keep));
                if let Some(empty) = panes.iter().position(|pane| pane.panels().is_empty()) {
                    *self = std::mem::take(&mut panes[1 - empty]);
                }
            }
        }
    }
}
impl DockLayout {
    /// The names of all panels, also of closed ones.
    pub fn panels(&self) -> Vec<&str> {
        let windows = self.windows.iter().map(|window| &window.node);
        let nodes = std::iter::once(&self.main).chain(windows);
        nodes.flat_map(DockNode::panels).collect()
    }
    /// Keeps only some panels.
    pub fn retain(&mut self, mut keep: impl FnMut(&str) -> bool) {
        self.main.retain(&mut keep);
        self.windows
            .iter_mut()
            .for_each(|window| window.node.retain(&mut keep));
        self.windows
            .retain(|window| !window.node.panels().is_empty());
        self.closed.retain(|panel| keep(panel));
    }
}

/// A text is not a [`DockLayout`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DockLayoutError {
    /// The byte where it goes wrong.
    at: usize,
}
impl fmt::Display for DockLayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "no layout of a dock, from byte {} on", self.at)
    }
}
impl std::error::Error for DockLayoutError {}

impl fmt::Display for DockLayout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.main)?;
        for DockWindow {
            node,
            size: [width, height],
            position,
        } in &self.windows
        {
            write!(f, " (window {width} {height} ")?;
            if let Some([x, y]) = position {
                write!(f, "{x} {y} ")?;
            }
            write!(f, "{node})")?;
        }
        if !self.closed.is_empty() {
            f.write_str(" (closed")?;
            for panel in &self.closed {
                f.write_str(" ")?;
                write_name(panel, f)?;
            }
            f.write_str(")")?;
        }
        Ok(())
    }
}
impl fmt::Display for DockNode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tabs { panels, selected } => {
                f.write_str("(tabs")?;
                for (at, panel) in panels.iter().enumerate() {
                    f.write_str(if at == *selected && at > 0 { " *" } else { " " })?;
                    write_name(panel, f)?;
                }
                f.write_str(")")
            }
            Self::Split {
                is_row,
                position,
                panes,
            } => {
                f.write_str(if *is_row { "(row " } else { "(column " })?;
                match position {
                    SplitPosition::Fraction(part) => write!(f, "{part}")?,
                    SplitPosition::Pixels(size) => write!(f, "{size}px")?,
                }
                write!(f, " {} {})", panes[0], panes[1])
            }
        }
    }
}
fn write_name(name: &str, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let name = name.replace('\\', "\\\\").replace('"', "\\\"");
    write!(f, "\"{name}\"")
}

/// More nodes inside of each other are no layout that a user made.
const MOST_LEVELS: usize = 64;
struct Reader<'a> {
    text: &'a str,
    at: usize,
}
type Read<T> = Result<T, DockLayoutError>;
impl Reader<'_> {
    fn error<T>(&self) -> Read<T> {
        Err(DockLayoutError { at: self.at })
    }
    /// What is left, without spaces before it.
    fn rest(&mut self) -> &str {
        let rest = self.text[self.at..].trim_start();
        self.at = self.text.len() - rest.len();
        rest
    }
    fn has(&mut self, sign: char) -> bool {
        let has = self.rest().starts_with(sign);
        self.at += if has { sign.len_utf8() } else { 0 };
        has
    }
    fn need(&mut self, sign: char) -> Read<()> {
        if self.has(sign) { Ok(()) } else { self.error() }
    }
    /// A word or a number, which can be empty.
    fn word(&mut self) -> String {
        let is_end = |c: char| c.is_whitespace() || "()\"*".contains(c);
        let rest = self.rest();
        let word = rest[..rest.find(is_end).unwrap_or(rest.len())].to_owned();
        self.at += word.len();
        word
    }
    fn name(&mut self) -> Read<String> {
        self.need('"')?;
        let mut name = String::new();
        let mut is_escaped = false;
        for (at, c) in self.text[self.at..].char_indices() {
            match c {
                '"' if !is_escaped => {
                    self.at += at + 1;
                    return Ok(name);
                }
                '\\' if !is_escaped => is_escaped = true,
                _ => {
                    name.push(c);
                    is_escaped = false;
                }
            }
        }
        self.error()
    }
    fn names(&mut self) -> Read<(Vec<String>, usize)> {
        let (mut names, mut selected) = (Vec::new(), 0);
        while !self.has(')') {
            if self.has('*') {
                selected = names.len();
            }
            names.push(self.name()?);
        }
        Ok((names, selected))
    }
    fn number(&self, word: &str) -> Read<f32> {
        match word.parse::<f32>() {
            Ok(number) if number.is_finite() => Ok(number),
            _ => self.error(),
        }
    }
    fn node(&mut self, level: usize) -> Read<DockNode> {
        self.need('(')?;
        let word = self.word();
        match word.as_str() {
            "tabs" => {
                let (panels, selected) = self.names()?;
                Ok(DockNode::Tabs { panels, selected })
            }
            "row" | "column" if level < MOST_LEVELS => {
                let position = self.word();
                let position = match position.strip_suffix("px") {
                    Some(size) => SplitPosition::Pixels(self.number(size)?),
                    None => SplitPosition::Fraction(self.number(&position)?),
                };
                let panes = Box::new([self.node(level + 1)?, self.node(level + 1)?]);
                self.need(')')?;
                Ok(DockNode::Split {
                    is_row: word == "row",
                    position,
                    panes,
                })
            }
            _ => self.error(),
        }
    }
    fn window(&mut self) -> Read<DockWindow> {
        let mut numbers = Vec::new();
        while !self.rest().starts_with('(') {
            let word = self.word();
            numbers.push(self.number(&word)?);
        }
        let (size, position) = match numbers[..] {
            [width, height] => ([width, height], None),
            [width, height, x, y] => ([width, height], Some([x, y])),
            _ => return self.error(),
        };
        let node = self.node(0)?;
        self.need(')')?;
        Ok(DockWindow {
            node,
            size,
            position,
        })
    }
}
impl FromStr for DockLayout {
    type Err = DockLayoutError;
    fn from_str(text: &str) -> Read<Self> {
        let mut reader = Reader { text, at: 0 };
        let mut layout = Self::from(reader.node(0)?);
        while !reader.rest().is_empty() {
            reader.need('(')?;
            match reader.word().as_str() {
                "window" => layout.windows.push(reader.window()?),
                "closed" => layout.closed = reader.names()?.0,
                _ => return reader.error(),
            }
        }
        Ok(layout)
    }
}
