//! Messages of the devtools connection; docs/devtools-cli.md describes them.
//!
//! A request is one line of JSON and so is its reply. A screenshot's pixels follow
//! their reply as raw bytes.
use crate::{
    Checked, ElementId, ElementType, FrameTimes, InspectedElement, Inspection, Key, LayoutProblem,
    SemanticNode, SemanticRole,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fmt::Debug, time::Duration};

pub(super) const VERSION: u32 = 1;
/// Longest request line.
pub(super) const MAX_REQUEST: usize = 64 * 1024;
/// Longest time a request may ask to spend on one action.
const MAX_SECONDS: f64 = 600.;
/// Coordinates and distances stay exact below this.
const MAX_LENGTH: f32 = 1e6;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    protocol: u32,
    window: Option<u64>,
    command: String,
    #[serde(default)]
    args: serde_json::Map<String, Value>,
}
pub(super) struct Request {
    /// None for the only window, or for all windows where a command reads them all.
    pub(super) window: Option<u64>,
    pub(super) command: Command,
}
#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub(super) enum Command {
    Windows {},
    Tree {
        /// Root of the listed part.
        element: Option<String>,
        /// Lists plain containers too.
        #[serde(default)]
        all: bool,
        #[serde(default)]
        values: bool,
    },
    Inspect {
        element: String,
        #[serde(default)]
        values: bool,
    },
    Problems {},
    Screenshot {
        element: Option<String>,
    },
    Click {
        element: String,
        #[serde(default)]
        button: Button,
        #[serde(default = "one")]
        count: u8,
    },
    Type {
        text: String,
        /// Clicked first.
        into: Option<String>,
        /// Replaces the value.
        #[serde(default)]
        clear: bool,
    },
    Key {
        keys: String,
    },
    Scroll {
        element: Option<String>,
        by: Option<[f32; 2]>,
        to: Option<ScrollTo>,
        #[serde(default)]
        seconds: f64,
        /// Adds the frames of the action to the reply.
        #[serde(default)]
        frames: bool,
    },
    Drag {
        element: String,
        to: Option<String>,
        by: Option<[f32; 2]>,
        #[serde(default = "drag_seconds")]
        seconds: f64,
        #[serde(default)]
        frames: bool,
    },
    Resize {
        width: f32,
        height: f32,
    },
    Wait {
        #[serde(default = "wait_seconds")]
        seconds: f64,
        /// Waits for running background tasks too.
        #[serde(default)]
        tasks: bool,
    },
    Frames {
        /// Measures this long instead of reading recent frames.
        seconds: Option<f64>,
        /// Lists each frame.
        #[serde(default)]
        all: bool,
    },
}
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub(super) enum ScrollTo {
    Top,
    Bottom,
    Left,
    Right,
    /// Far enough to see the element.
    Element,
}
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Button {
    #[default]
    Left,
    Middle,
    Right,
}
fn one() -> u8 {
    1
}
fn drag_seconds() -> f64 {
    0.3
}
fn wait_seconds() -> f64 {
    5.
}

/// Why a command did not do its work.
#[derive(Debug, Serialize)]
pub(super) struct Failure {
    pub(super) code: &'static str,
    pub(super) message: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) matches: Vec<Element>,
}
impl Failure {
    pub(super) fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            matches: Vec::new(),
        }
    }
    pub(super) fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid-request", message)
    }
}
#[derive(Serialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Reply<'a> {
    Ok(&'a Value),
    Error(&'a Failure),
}

/// Reads a request from the socket. Nothing in it is trusted.
pub(super) fn parse(line: &[u8]) -> Result<Request, Failure> {
    let invalid = |error: serde_json::Error| Failure::invalid(error.to_string());
    let envelope: Envelope = serde_json::from_slice(line).map_err(invalid)?;
    if envelope.protocol != VERSION {
        return Err(Failure::new(
            "protocol",
            format!(
                "the application speaks devtools protocol {VERSION}, the request {}; \
                 use an rxui command of the same version as the application",
                envelope.protocol
            ),
        ));
    }
    let command = serde_json::Map::from_iter([(envelope.command, Value::Object(envelope.args))]);
    let command: Command = serde_json::from_value(Value::Object(command)).map_err(invalid)?;
    command.validate()?;
    Ok(Request {
        window: envelope.window,
        command,
    })
}
impl Command {
    fn validate(&self) -> Result<(), Failure> {
        let (lengths, seconds): (&[f32], f64) = match self {
            Self::Scroll {
                to, by, seconds, ..
            } => {
                if to.is_some() == by.is_some() {
                    return Err(Failure::invalid("a scroll needs either `to` or `by`"));
                }
                (by.as_ref().map_or(&[], |by| by.as_slice()), *seconds)
            }
            Self::Wait { seconds, .. } => (&[], *seconds),
            Self::Drag {
                to, by, seconds, ..
            } => {
                if to.is_some() == by.is_some() {
                    return Err(Failure::invalid("a drag needs either `to` or `by`"));
                }
                (by.as_ref().map_or(&[], |by| by.as_slice()), *seconds)
            }
            Self::Resize { width, height } => {
                let valid = |v: f32| (1. ..=16384.).contains(&v);
                if !valid(*width) || !valid(*height) {
                    return Err(Failure::invalid("a window size is from 1 to 16384"));
                }
                (&[], 0.)
            }
            Self::Click { count, .. } if !(1..=3).contains(count) => {
                return Err(Failure::invalid("`count` is from 1 to 3"));
            }
            Self::Frames { seconds, .. } => (&[], seconds.unwrap_or(0.)),
            _ => (&[], 0.),
        };
        if !(0. ..=MAX_SECONDS).contains(&seconds) {
            return Err(Failure::invalid(format!(
                "`seconds` is from 0 to {MAX_SECONDS}"
            )));
        }
        if !lengths.iter().all(|v| v.abs() <= MAX_LENGTH) {
            return Err(Failure::invalid(format!(
                "a distance is at most {MAX_LENGTH}"
            )));
        }
        Ok(())
    }
}

/// A role or kind as commands write it: `text-input` for `TextInput`.
pub(super) fn kebab(name: &impl Debug) -> String {
    let mut text = String::new();
    for c in format!("{name:?}").chars() {
        if c.is_uppercase() && !text.is_empty() {
            text.push('-');
        }
        text.extend(c.to_lowercase());
    }
    text
}
pub(super) fn id(id: ElementId) -> String {
    format!("e{}", id.serial())
}
fn is_false(value: &bool) -> bool {
    !value
}
/// Two decimals are enough for a length and keep the output short.
pub(super) fn round(value: f32) -> f64 {
    (f64::from(value) * 100.).round() / 100.
}

/// An element as `tree` lists it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(super) struct Element {
    pub(super) id: String,
    /// Role, or kind for containers and elements hidden from accessibility.
    pub(super) role: String,
    #[serde(skip_serializing_if = "is_false")]
    pub(super) hidden_from_accessibility: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) key: Option<String>,
    /// Type of the view that starts here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) view: Option<&'static str>,
    /// Position and size in the window.
    pub(super) bounds: [f64; 4],
    /// No part of it can be seen, because it is clipped or scrolled away.
    #[serde(skip_serializing_if = "is_false")]
    pub(super) out_of_view: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub(super) focused: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub(super) disabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) checked: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) selected: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) expanded: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) scroll: Option<ScrollState>,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(super) struct ScrollState {
    offset: [f64; 2],
    range: [f64; 2],
}
impl ScrollState {
    pub(super) fn new(offset: [f32; 2], range: [f32; 2]) -> Self {
        Self {
            offset: offset.map(round),
            range: range.map(round),
        }
    }
}
/// An element with its place in a tree.
#[derive(Debug, Serialize)]
pub(super) struct TreeEntry {
    pub(super) depth: usize,
    /// Closest listed parent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) parent: Option<String>,
    #[serde(flatten)]
    pub(super) element: Element,
}
/// Everything about one element. Edges are top, right, bottom, left.
#[derive(Serialize)]
pub(super) struct Details {
    #[serde(flatten)]
    pub(super) element: Element,
    pub(super) kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) visible_bounds: Option<[f64; 4]>,
    pub(super) padding: [f64; 4],
    pub(super) border: [f64; 4],
    pub(super) margin: [f64; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) container_builds: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) part_builds: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) placeholder: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) problems: Vec<String>,
    /// From the closest parent to the root.
    pub(super) parents: Vec<Element>,
}
impl Details {
    pub(super) fn new(element: &InspectedElement, listed: Element) -> Self {
        Self {
            element: listed,
            kind: kebab(&element.kind),
            visible_bounds: element.visible_bounds.map(rectangle),
            padding: element.padding.map(round),
            border: element.border.map(round),
            margin: element.margin.map(round),
            container_builds: element.container_builds,
            part_builds: element.part_builds,
            description: None,
            placeholder: None,
            problems: Vec::new(),
            parents: Vec::new(),
        }
    }
}
#[derive(Serialize)]
pub(super) struct Problem {
    /// Such as `cut-off`.
    pub(super) problem: String,
    pub(super) message: String,
    pub(super) element: Element,
}
fn rectangle(b: crate::Bounds) -> [f64; 4] {
    [b.x, b.y, b.width, b.height].map(round)
}
impl Element {
    pub(super) fn new(element: &InspectedElement, focus: Option<ElementId>) -> Self {
        let scrolls = element.scroll_range.iter().any(|range| *range > 0.);
        Self {
            id: id(element.id),
            role: super::select::role(element),
            hidden_from_accessibility: element.role.is_none(),
            name: element.name.clone(),
            key: element.key.as_ref().map(key),
            view: element.view,
            bounds: rectangle(element.bounds),
            out_of_view: element.visible_bounds.is_none(),
            focused: focus == Some(element.id),
            disabled: element.disabled,
            scroll: scrolls.then(|| ScrollState::new(element.scroll_offset, element.scroll_range)),
            ..Self::default()
        }
    }
    /// Adds the state from the accessibility tree. `input` is the value of a text input
    /// and whether it is a password input. A password never gets in, and another value
    /// that the user may have typed only with `values`.
    pub(super) fn describe(
        &mut self,
        kind: ElementType,
        node: &SemanticNode<'_>,
        input: Option<(&str, bool)>,
        values: bool,
    ) {
        self.checked = node.checked.map(|checked| match checked {
            Checked::False => "false",
            Checked::True => "true",
            Checked::Mixed => "mixed",
        });
        self.selected = node.selected;
        self.expanded = node.expanded;
        let password =
            node.role == SemanticRole::PasswordInput || input.is_some_and(|(_, password)| password);
        let typed = input.is_some()
            || matches!(
                node.role,
                SemanticRole::TextInput
                    | SemanticRole::MultilineTextInput
                    | SemanticRole::SpinButton
            );
        if password || (typed && !values) {
            return;
        }
        // The text of a label is its name.
        let value = node.value.filter(|_| kind != ElementType::Label);
        self.value = match (input, node.numeric_value) {
            (Some((value, _)), _) => Some(value.to_owned()),
            (None, Some(number)) => Some(number.value.to_string()),
            (None, None) => value.map(str::to_owned),
        };
    }
}
/// The text of a key, without the `#` that commands write before it.
fn key(key: &Key) -> String {
    match key {
        Key::String(text) => text.to_string(),
        Key::Integer(number) => number.to_string(),
    }
}
pub(super) fn problem(problem: LayoutProblem) -> (&'static str, String) {
    match problem {
        LayoutProblem::CutOff([width, height]) => {
            let mut hidden = Vec::new();
            for (length, side) in [(width, "width"), (height, "height")] {
                if round(length) > 0. {
                    hidden.push(format!("{} of its {side}", round(length)));
                }
            }
            let hidden = hidden.join(" and ");
            ("cut-off", format!("{hidden} is cut off and out of reach"))
        }
        LayoutProblem::CannotScroll => (
            "cannot-scroll",
            "it cannot scroll and reaches past an ancestor or the window".into(),
        ),
        LayoutProblem::NoWidth => (
            "no-width",
            "it has no width, so its content cannot be seen".into(),
        ),
        LayoutProblem::NoHeight => (
            "no-height",
            "it has no height, so its content cannot be seen".into(),
        ),
    }
}
/// Elements worth listing without `all`: decoration and plain containers say nothing.
pub(super) fn notable(element: &InspectedElement) -> bool {
    let structural = matches!(
        element.kind,
        ElementType::Row | ElementType::Column | ElementType::Stack | ElementType::Component
    );
    let speaks = match element.role {
        None => false,
        Some(SemanticRole::Container) => {
            !structural || element.key.is_some() || element.name.is_some() || element.view.is_some()
        }
        Some(_) => true,
    };
    speaks || element.parent.is_none() || element.scroll_range.iter().any(|range| *range > 0.)
}
/// The elements from `root` down in tree order.
pub(super) fn subtree(inspection: &Inspection, root: Option<ElementId>) -> Vec<&InspectedElement> {
    let Some(root) = root else {
        return inspection.elements.iter().collect();
    };
    let mut inside = std::collections::HashSet::from([root]);
    let elements = inspection.elements.iter();
    elements
        .filter(|e| {
            e.id == root || (e.parent.is_some_and(|p| inside.contains(&p)) && inside.insert(e.id))
        })
        .collect()
}

/// Times of several frames. Lengths are in milliseconds.
#[derive(Debug, PartialEq, Serialize)]
pub(super) struct Frames {
    pub(super) count: usize,
    /// Length of a measured stretch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) seconds: Option<f64>,
    pub(super) dropped: u32,
    /// Time between two frames of the display.
    pub(super) display_interval: f64,
    pub(super) mean: Frame,
    pub(super) p95_total: f64,
    pub(super) slowest: Frame,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) frames: Vec<Frame>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub(super) struct Frame {
    pub(super) total: f64,
    pub(super) evaluation: f64,
    pub(super) layout: f64,
    pub(super) preparation: f64,
    pub(super) painting: f64,
    /// Views evaluated.
    pub(super) views: u64,
    pub(super) dropped: u32,
}
fn milliseconds(time: Duration) -> f64 {
    (time.as_secs_f64() * 1e6).round() / 1e3
}
impl From<&FrameTimes> for Frame {
    fn from(frame: &FrameTimes) -> Self {
        Self {
            total: milliseconds(frame.total()),
            evaluation: milliseconds(frame.evaluation),
            layout: milliseconds(frame.layout),
            preparation: milliseconds(frame.preparation),
            painting: milliseconds(frame.painting),
            views: frame.evaluations,
            dropped: frame.dropped,
        }
    }
}
impl Frames {
    pub(super) fn new(
        frames: &[FrameTimes],
        interval: Duration,
        measured: Option<Duration>,
        all: bool,
    ) -> Self {
        let count = u32::try_from(frames.len()).unwrap_or(u32::MAX).max(1);
        let mean = |phase: fn(&FrameTimes) -> Duration| {
            milliseconds(frames.iter().map(phase).sum::<Duration>() / count)
        };
        let mut totals: Vec<_> = frames.iter().map(FrameTimes::total).collect();
        totals.sort_unstable();
        let p95 = (totals.len() * 95).div_ceil(100).max(1) - 1;
        let slowest = frames.iter().max_by_key(|frame| frame.total());
        Self {
            count: frames.len(),
            seconds: measured.map(|time| milliseconds(time) / 1e3),
            dropped: frames.iter().map(|frame| frame.dropped).sum(),
            display_interval: milliseconds(interval),
            mean: Frame {
                total: mean(FrameTimes::total),
                evaluation: mean(|f| f.evaluation),
                layout: mean(|f| f.layout),
                preparation: mean(|f| f.preparation),
                painting: mean(|f| f.painting),
                views: frames.iter().map(|f| f.evaluations).sum::<u64>() / u64::from(count),
                dropped: 0,
            },
            p95_total: totals.get(p95).copied().map_or(0., milliseconds),
            slowest: slowest.map_or_else(Frame::default, Frame::from),
            frames: if all {
                frames.iter().map(Frame::from).collect()
            } else {
                Vec::new()
            },
        }
    }
}
