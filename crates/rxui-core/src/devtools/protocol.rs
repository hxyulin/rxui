//! Messages of the connection. `docs/devtools-cli.md` describes them.
//!
//! A request is one line of JSON and so is its reply. A screenshot's pixels follow
//! their reply as raw bytes.
use super::inspect::{Details as Facts, Inspected, Inspection, Rect, round, short_type};
use crate::{
    Checked, FrameCounts,
    access::Facts as State,
    trace::{Record, Times},
    tree::Kind,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

/// 0.2 had 1.
pub(super) const VERSION: u32 = 2;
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
    /// Where an element comes from, and why it is as it is.
    Why {
        element: String,
        #[serde(default)]
        values: bool,
    },
    /// The values of the application.
    Values {
        /// A part of the name, the type or the place.
        name: Option<String>,
    },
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
    /// Frames with their causes.
    Updates {
        /// Waits this long for new ones instead of reading recent frames.
        seconds: Option<f64>,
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
            Self::Frames { seconds, .. } | Self::Updates { seconds } => {
                (&[], seconds.unwrap_or(0.))
            }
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

pub(super) fn id(id: u32) -> String {
    format!("e{id}")
}
fn is_false(value: &bool) -> bool {
    !value
}
/// An element as `tree` lists it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(super) struct Element {
    pub(super) id: String,
    /// Role, or kind for containers.
    pub(super) role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) key: Option<String>,
    /// Type of the view that starts here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) view: Option<String>,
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
/// Everything about one element. Edges are left, top, right, bottom.
#[derive(Serialize)]
pub(super) struct Details {
    #[serde(flatten)]
    pub(super) element: Element,
    pub(super) kind: String,
    /// Where the application wrote it.
    #[serde(skip_serializing_if = "Option::is_none")]
    place: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    visible_bounds: Option<[f64; 4]>,
    padding: [f64; 4],
    border: [f64; 4],
    margin: [f64; 4],
    /// How often something in it ran again.
    runs: u32,
    /// How often that made no difference.
    idle_runs: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) problems: Vec<String>,
    /// From the closest parent to the root.
    pub(super) parents: Vec<Element>,
}
impl Details {
    pub(super) fn new(element: &Inspected, listed: Element, facts: &Facts) -> Self {
        Self {
            element: listed,
            kind: element.kind_name(),
            place: element.place.clone(),
            visible_bounds: element.visible.map(rectangle),
            padding: element.padding.map(round),
            border: element.border.map(round),
            margin: element.margin.map(round),
            runs: element.runs,
            idle_runs: element.idle_runs,
            description: facts.description.clone(),
            problems: Vec::new(),
            parents: Vec::new(),
        }
    }
}
/// Why an element is as it is.
#[derive(Serialize)]
pub(super) struct Why {
    element: Element,
    #[serde(skip_serializing_if = "Option::is_none")]
    place: Option<String>,
    width: String,
    height: String,
    properties: Vec<Property>,
    /// The newest first.
    changes: Vec<Change>,
    runs: u32,
    idle_runs: u32,
    /// Elements inside, with itself.
    elements: usize,
    /// Entries in the scene that they draw.
    instances: u32,
}
#[derive(Serialize)]
struct Property {
    name: &'static str,
    value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<String>,
}
#[derive(Serialize)]
struct Change {
    seconds_ago: f64,
    change: String,
}
impl Why {
    pub(super) fn new(element: &Inspected, listed: Element, facts: Facts) -> Self {
        let [width, height] = facts.sizes;
        Self {
            element: listed,
            place: element.place.clone(),
            width,
            height,
            properties: (facts.properties.into_iter())
                .map(|p| Property {
                    name: p.name,
                    value: p.value,
                    source: p.source,
                })
                .collect(),
            changes: (facts.changes.into_iter())
                .map(|change| Change {
                    seconds_ago: milliseconds(change.ago) / 1e3,
                    change: change.text,
                })
                .collect(),
            runs: element.runs,
            idle_runs: element.idle_runs,
            elements: facts.elements,
            instances: facts.instances,
        }
    }
}
/// A value, or several that the same code made.
#[derive(Serialize)]
pub(super) struct Source {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    r#type: String,
    place: String,
    count: usize,
    followers: usize,
    sets: u64,
    /// In how many frames it changed.
    frames: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    set_at: Option<String>,
}
impl Source {
    /// Whether `part` is in what names it.
    pub(super) fn has(&self, part: &str) -> bool {
        let names = [
            self.name.as_deref(),
            Some(&*self.r#type),
            Some(&*self.place),
        ];
        names.into_iter().flatten().any(|name| name.contains(part))
    }
}
impl From<super::SourceInfo> for Source {
    fn from(source: super::SourceInfo) -> Self {
        Self {
            name: source.name,
            r#type: source.kind,
            place: source.place,
            count: source.count,
            followers: source.followers,
            sets: source.sets,
            frames: source.frames,
            set_at: source.set_at,
        }
    }
}
#[derive(Serialize)]
pub(super) struct Problem {
    /// Such as `cut-off`.
    pub(super) problem: &'static str,
    pub(super) message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) place: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) element: Option<Element>,
}
fn rectangle(rect: Rect) -> [f64; 4] {
    rect.map(round)
}
impl Element {
    pub(super) fn new(element: &Inspected, focus: Option<u32>) -> Self {
        Self {
            id: id(element.id),
            role: element.label(),
            name: element.name.clone(),
            key: element.key.clone(),
            view: element.view.map(short_type),
            bounds: rectangle(element.rect),
            out_of_view: element.visible.is_none(),
            focused: focus == Some(element.id),
            disabled: element.is_disabled,
            scroll: (element.scrolls()).then(|| ScrollState::new(element.offset, element.range)),
            ..Self::default()
        }
    }
    /// Adds the state. `input` is the value of a text input and whether it is a password. A
    /// password never gets in, and another value that the user may have typed only with `values`.
    pub(super) fn describe(&mut self, state: &State, input: Option<(&str, bool)>, values: bool) {
        self.checked = state.checked.map(|checked| match checked {
            Checked::No => "false",
            Checked::Yes => "true",
            Checked::Mixed => "mixed",
        });
        self.selected = state.selected;
        self.expanded = state.expanded;
        self.value = match (input, state.number) {
            (Some((_, is_password)), _) if is_password || !values => None,
            (Some((value, _)), _) => Some(value.to_owned()),
            (None, Some(number)) if state.value.is_none() => Some(shortest(number)),
            (None, _) => state.value.clone(),
        };
    }
}
/// Elements worth listing without `all`: containers and decoration say nothing.
pub(super) fn notable(element: &Inspected) -> bool {
    use crate::Role;
    let speaks = !matches!(element.role, Role::Container | Role::Image)
        || element.name.is_some()
        || element.key.is_some()
        || element.view.is_some();
    speaks || element.parent.is_none() || element.scrolls() || element.kind == Kind::Dialog
}
/// The elements from `root` down in the order of the tree.
pub(super) fn subtree(inspection: &Inspection, root: Option<u32>) -> Vec<&Inspected> {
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

/// What a connection gets of a frame. A [`Record`] cannot leave the thread of the windows.
#[derive(Debug)]
pub(super) struct Sample {
    times: Times,
    counts: FrameCounts,
    dropped: u32,
    /// Only if it is wanted, because it reads names from the source.
    pub(super) update: Option<Update>,
}
impl Sample {
    pub(super) fn new(frame: &Record, has_causes: bool) -> Self {
        Self {
            times: frame.times,
            counts: frame.counts,
            dropped: frame.dropped,
            update: has_causes.then(|| Update::from(frame)),
        }
    }
}
/// Times and counts of several frames. Times are in milliseconds.
#[derive(Debug, PartialEq, Serialize)]
pub(super) struct Frames {
    pub(super) count: usize,
    /// Length of a measured stretch.
    #[serde(skip_serializing_if = "Option::is_none")]
    seconds: Option<f64>,
    pub(super) dropped: u32,
    /// Time between two frames of the display.
    display_interval: f64,
    mean: Frame,
    p95_total: f64,
    slowest: Frame,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) frames: Vec<Frame>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub(super) struct Frame {
    total: f64,
    evaluation: f64,
    layout: f64,
    preparation: f64,
    painting: f64,
    #[serde(flatten)]
    counts: Counts,
    dropped: u32,
}
/// See [`crate::embed::FrameCounts`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub(super) struct Counts {
    values: u32,
    bindings: u32,
    parts: u32,
    canvases: u32,
    laid_out: u32,
    texts: u32,
    instances: u32,
    draws: u32,
}
impl From<&FrameCounts> for Counts {
    fn from(counts: &FrameCounts) -> Self {
        Self {
            values: counts.values,
            bindings: counts.bindings,
            parts: counts.parts,
            canvases: counts.canvases,
            laid_out: counts.laid_out,
            texts: counts.texts,
            instances: counts.instances,
            draws: counts.draws,
        }
    }
}
fn milliseconds(time: Duration) -> f64 {
    (time.as_secs_f64() * 1e6).round() / 1e3
}
impl From<&Sample> for Frame {
    fn from(frame: &Sample) -> Self {
        let times = &frame.times;
        Self {
            total: milliseconds(times.total()),
            evaluation: milliseconds(times.evaluation),
            layout: milliseconds(times.layout),
            preparation: milliseconds(times.preparation),
            painting: milliseconds(times.painting),
            counts: (&frame.counts).into(),
            dropped: frame.dropped,
        }
    }
}
impl Frames {
    pub(super) fn new(
        frames: &[Sample],
        interval: Duration,
        measured: Option<Duration>,
        all: bool,
    ) -> Self {
        let count = u32::try_from(frames.len()).unwrap_or(u32::MAX).max(1);
        let mean = |phase: fn(&Sample) -> Duration| {
            milliseconds(frames.iter().map(phase).sum::<Duration>() / count)
        };
        let counts = |of: fn(&Sample) -> u32| {
            (frames.iter().map(|f| u64::from(of(f))).sum::<u64>() / u64::from(count)) as u32
        };
        let mut totals: Vec<_> = frames.iter().map(|f| f.times.total()).collect();
        totals.sort_unstable();
        let p95 = (totals.len() * 95).div_ceil(100).max(1) - 1;
        let slowest = frames.iter().max_by_key(|frame| frame.times.total());
        Self {
            count: frames.len(),
            seconds: measured.map(|time| milliseconds(time) / 1e3),
            dropped: frames.iter().map(|frame| frame.dropped).sum(),
            display_interval: milliseconds(interval),
            mean: Frame {
                total: mean(|f| f.times.total()),
                evaluation: mean(|f| f.times.evaluation),
                layout: mean(|f| f.times.layout),
                preparation: mean(|f| f.times.preparation),
                painting: mean(|f| f.times.painting),
                counts: Counts {
                    values: counts(|f| f.counts.values),
                    bindings: counts(|f| f.counts.bindings),
                    parts: counts(|f| f.counts.parts),
                    canvases: counts(|f| f.counts.canvases),
                    laid_out: counts(|f| f.counts.laid_out),
                    texts: counts(|f| f.counts.texts),
                    instances: counts(|f| f.counts.instances),
                    draws: counts(|f| f.counts.draws),
                },
                dropped: 0,
            },
            p95_total: totals.get(p95).copied().map_or(0., milliseconds),
            slowest: slowest.map_or_else(Frame::default, Frame::from),
            frames: match all {
                true => frames.iter().map(Frame::from).collect(),
                false => Vec::new(),
            },
        }
    }
}
/// A frame with what caused it and what it did.
#[derive(Debug, Serialize)]
pub(super) struct Update {
    pub(super) number: u64,
    total: f64,
    /// What asked for the frame, beside values.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) reasons: Vec<&'static str>,
    pub(super) causes: Vec<String>,
    pub(super) effects: Vec<UpdateEffect>,
    /// Effects that are not listed.
    #[serde(skip_serializing_if = "is_zero")]
    more_effects: u32,
    #[serde(flatten)]
    counts: Counts,
}
#[derive(Debug, Serialize)]
pub(super) struct UpdateEffect {
    element: String,
    pub(super) change: String,
}
fn is_zero(n: &u32) -> bool {
    *n == 0
}
impl From<&Record> for Update {
    fn from(frame: &Record) -> Self {
        Self {
            number: frame.number,
            total: milliseconds(frame.times.total()),
            reasons: frame.reasons.clone(),
            causes: super::inspect::causes(frame),
            effects: (frame.effects.iter())
                .map(|effect| UpdateEffect {
                    element: id(effect.element),
                    change: super::inspect::effect(effect),
                })
                .collect(),
            more_effects: frame.more_effects,
            counts: (&frame.counts).into(),
        }
    }
}

/// A number as text. Many come from an `f32`, and are not longer than it.
pub(super) fn shortest(number: f64) -> String {
    match number as f32 {
        short if f64::from(short) == number => short.to_string(),
        _ => number.to_string(),
    }
}
