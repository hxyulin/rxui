//! Finds the element that a command names. Several matches are an error, never a guess.
use super::{
    inspect::{Inspected, Inspection},
    protocol::{Element, Failure, id},
};
use crate::{Role, tree::Kind};
use std::collections::{BTreeSet, HashSet};

/// How a command names its target.
#[derive(Debug, PartialEq)]
pub(super) enum Target {
    /// Position in the window, written `120,40`.
    Point([f32; 2]),
    Element(Selector),
}
#[derive(Debug, Default, PartialEq)]
pub(super) struct Selector {
    /// Number from the `id` in the output, written `e12`.
    id: Option<u32>,
    /// Role or kind without case and hyphens.
    role: Option<String>,
    name: Option<String>,
    key: Option<String>,
}

fn plain(role: &str) -> String {
    let letters = role.chars().filter(|c| c.is_alphanumeric());
    letters.flat_map(char::to_lowercase).collect()
}
/// `text` without its quotes and with `\"` and `\\` resolved.
fn unquoted(text: &str) -> Result<String, Failure> {
    let inner = text
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'));
    let inner =
        inner.ok_or_else(|| Failure::invalid(format!("the quote in `{text}` is not closed")))?;
    let mut name = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => name.extend(chars.next()),
            '"' => {
                return Err(Failure::invalid(format!(
                    "`{text}` continues after its name"
                )));
            }
            c => name.push(c),
        }
    }
    Ok(name)
}

impl Target {
    pub(super) fn parse(text: &str) -> Result<Self, Failure> {
        let point = text.split_once(',').and_then(|(x, y)| {
            let point = [x.trim().parse::<f32>().ok()?, y.trim().parse::<f32>().ok()?];
            point.iter().all(|v| v.is_finite()).then_some(point)
        });
        match point {
            Some(point) => Ok(Self::Point(point)),
            None => Selector::parse(text).map(Self::Element),
        }
    }
}
impl Selector {
    /// Reads `button "Save"`, `button`, `"Save"`, `#key`, `button #key` or `e12`. Text
    /// that is none of these is a name.
    pub(super) fn parse(text: &str) -> Result<Self, Failure> {
        let text = text.trim();
        if text.is_empty() {
            return Err(Failure::invalid(
                "an element is named by role, name, key or id",
            ));
        }
        if let Some(number) = text.strip_prefix('e')
            && let Ok(number) = number.parse()
        {
            return Ok(Self {
                id: Some(number),
                ..Self::default()
            });
        }
        let end = text.find(|c: char| c.is_whitespace() || c == '"' || c == '#');
        let (first, rest) = text.split_at(end.unwrap_or(text.len()));
        let role = plain(first);
        let (role, rest) = if known_roles().contains(&role) {
            (Some(role), rest.trim())
        } else {
            (None, text)
        };
        let mut selector = Self {
            role,
            ..Self::default()
        };
        if let Some(key) = rest.strip_prefix('#') {
            selector.key = Some(if key.starts_with('"') {
                unquoted(key)?
            } else {
                key.to_owned()
            });
        } else if rest.starts_with('"') {
            selector.name = Some(unquoted(rest)?);
        } else if !rest.is_empty() {
            selector.name = Some(rest.to_owned());
        }
        Ok(selector)
    }
    fn matches(&self, element: &Inspected) -> bool {
        self.id.is_none_or(|id| element.id == id)
            && self
                .role
                .as_ref()
                .is_none_or(|wanted| plain(&element.label()) == *wanted)
            && self.name.as_ref().is_none_or(|wanted| {
                let name = element.name.as_deref().unwrap_or_default();
                name.trim() == wanted.trim()
            })
            && (self.key.as_ref()).is_none_or(|wanted| element.key.as_ref() == Some(wanted))
    }
    /// The only match in `inspection`.
    pub(super) fn find<'a>(
        &self,
        text: &str,
        inspection: &'a Inspection,
    ) -> Result<&'a Inspected, Failure> {
        let mut found: Vec<_> = inspection
            .elements
            .iter()
            .filter(|element| self.matches(element))
            .collect();
        if found.len() > 1 && self.role.is_none() {
            // The caption inside a button is the button.
            let all: HashSet<_> = found.iter().map(|e| e.id).collect();
            found.retain(|element| {
                element.kind != Kind::Label
                    || !inspection
                        .parents(element.id)
                        .any(|parent| all.contains(&parent.id))
            });
        }
        match found[..] {
            [element] => Ok(element),
            [] => Err(self.missing(text, inspection)),
            _ => Err(ambiguous(
                format!("{} elements match {text}", found.len()),
                &found,
                inspection.focus,
            )),
        }
    }
    /// Says what is there instead.
    fn missing(&self, text: &str, inspection: &Inspection) -> Failure {
        let mut message = format!("no element matches {text}");
        if self.id.is_some() {
            message += "; it may have been removed, so read the tree again";
        }
        if let Some(wanted) = &self.name {
            let wanted = wanted.to_lowercase();
            let near = |element: &&Inspected| {
                let name = element.name.as_ref().map(|name| name.to_lowercase());
                name.is_some_and(|name| {
                    !name.is_empty() && (name.contains(&wanted) || wanted.contains(&name))
                })
            };
            let near: Vec<_> = inspection.elements.iter().filter(near).take(5).collect();
            if !near.is_empty() {
                message += "; similar names are listed";
                return Failure {
                    matches: list(&near, inspection.focus),
                    ..Failure::new("not-found", message)
                };
            }
        }
        if self.role.is_none() && self.key.is_none() && self.id.is_none() {
            let present: BTreeSet<_> = inspection.elements.iter().map(Inspected::label).collect();
            let present: Vec<_> = present.into_iter().collect();
            message += &format!("; the roles in this window are {}", present.join(", "));
        }
        Failure::new("not-found", message)
    }
}
fn list(elements: &[&Inspected], focus: Option<u32>) -> Vec<Element> {
    elements.iter().map(|e| Element::new(e, focus)).collect()
}
pub(super) fn ambiguous(message: String, elements: &[&Inspected], focus: Option<u32>) -> Failure {
    const LISTED: usize = 20;
    let more = match elements.len() {
        0..=LISTED => "",
        _ => "; the first are listed",
    };
    Failure {
        matches: list(&elements[..elements.len().min(LISTED)], focus),
        ..Failure::new("ambiguous", message + "; use an id" + more)
    }
}
/// Whether `inner` is `outer` or inside it.
pub(super) fn within(inspection: &Inspection, inner: u32, outer: u32) -> bool {
    inner == outer || inspection.parents(inner).any(|parent| parent.id == outer)
}
/// How a message names an element.
pub(super) fn describe(element: &Inspected) -> String {
    let name = element.name.as_ref().map(|name| {
        let short: String = name.chars().take(40).collect();
        format!(" {short:?}")
    });
    format!(
        "{}{} ({})",
        element.label(),
        name.unwrap_or_default(),
        id(element.id)
    )
}
/// Every role and kind, without case.
fn known_roles() -> &'static HashSet<String> {
    static ROLES: std::sync::OnceLock<HashSet<String>> = std::sync::OnceLock::new();
    ROLES.get_or_init(|| {
        use Role as R;
        let roles = [
            R::Container,
            R::Group,
            R::Form,
            R::Heading,
            R::Label,
            R::Link,
            R::Image,
            R::Video,
            R::Canvas,
            R::Button,
            R::CheckBox,
            R::Switch,
            R::RadioButton,
            R::RadioGroup,
            R::Slider,
            R::Splitter,
            R::Progress,
            R::TextInput,
            R::TextArea,
            R::PasswordInput,
            R::ComboBox,
            R::ScrollArea,
            R::List,
            R::ListItem,
            R::ListBox,
            R::Option,
            R::Tree,
            R::TreeItem,
            R::Table,
            R::TableRow,
            R::TableCell,
            R::ColumnHeader,
            R::TabList,
            R::Tab,
            R::TabPanel,
            R::Toolbar,
            R::Menu,
            R::MenuItem,
            R::Popup,
            R::Dialog,
            R::Status,
            R::Alert,
        ];
        let kinds = [
            Kind::Row,
            Kind::Column,
            Kind::Wrap,
            Kind::Stack,
            Kind::Spacer,
            Kind::Fit,
            Kind::Sized,
            Kind::Movable,
        ];
        let roles = roles.iter().map(|role| plain(&format!("{role:?}")));
        roles
            .chain(kinds.iter().map(|kind| plain(&format!("{kind:?}"))))
            .collect()
    })
}
