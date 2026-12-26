//! A control with a label above it, and what is wrong with it below.
use crate::{Binding, Control, Element, ElementRef, Icon, Live, Out, Text, Ui, kinds, theme};
use std::{fmt, rc::Rc};

/// Room between a label and the control beside it.
const GAP: f32 = 12.;
/// Writes the mistake, and returns whether there is one.
type Mistake = Rc<dyn Fn(&mut Out) -> Result<bool, fmt::Error>>;

/// A control with a label, from [`field`].
#[must_use = "`show` gives it its control"]
pub struct Field {
    label: Text,
    help: Option<Text>,
    error: Option<Mistake>,
    label_width: Option<f32>,
}
/// Shows a label above a control, and help or a mistake below it. The label names the control for
/// assistive technology, and the text below describes it.
///
/// ```
/// # use rxui::{Ui, Value, View, controls::{field, number_field}};
/// # struct Form { name: Value<String>, size: Value<f32>, mistake: Value<Option<String>> }
/// # impl View for Form {
/// #     fn build(&self, ui: &mut Ui<'_, Self>) {
/// field("Name").error(&self.mistake).show(ui, |ui| {
///     ui.text_input(&self.name);
/// });
/// field("Size").help("In points").show(ui, |ui| {
///     ui.add(number_field(&self.size));
/// });
/// #     }
/// # }
/// ```
pub fn field(label: impl Into<Text>) -> Field {
    Field {
        label: label.into(),
        help: None,
        error: None,
        label_width: None,
    }
}
impl Field {
    /// A text below the control, while there is no mistake.
    pub fn help(mut self, text: impl Into<Text>) -> Self {
        self.help = Some(text.into());
        self
    }
    /// What is wrong, or none. The border of an input gets the color of errors, and assistive
    /// technology reads the text when it appears. It also says that the input is wrong, for an input
    /// inside of a control such as [`number_field`](super::number_field) too.
    pub fn error<T: fmt::Display + 'static>(
        mut self,
        error: impl Into<Binding<Option<T>>>,
    ) -> Self {
        let error = error.into();
        self.error = Some(Rc::new(move |out| {
            error.with(|error| match error {
                Some(error) => write!(out, "{error}").map(|()| true),
                None => Ok(false),
            })
        }));
        self
    }
    /// The label is beside the control, and has this width.
    pub fn beside(mut self, label_width: f32) -> Self {
        self.label_width = Some(label_width);
        self
    }
    /// Shows it, with one control or input that `content` writes. As [`Ui::add`], this gives the
    /// builder of the whole.
    #[track_caller]
    pub fn show<'u, 'a, V: 'static>(
        self,
        ui: &'u mut Ui<'a, V>,
        content: impl FnOnce(&mut Ui<'_, V>),
    ) -> Element<'u, Ui<'a, V>, kinds::Control> {
        ui.add(Filled(self, content))
    }
}
/// Whether there is a mistake.
fn is_wrong(error: &Mistake) -> bool {
    // Writing into a `String` does not fail.
    error(&mut Out::default()).unwrap_or(true)
}
/// The content as a control, so that `ui.add` gives the builder of its first element.
struct Shown<F>(F);
impl<V: 'static, F: FnOnce(&mut Ui<'_, V>)> Control<V> for Shown<F> {
    fn show(self, ui: &mut Ui<'_, V>) {
        (self.0)(ui);
    }
}
/// A field with its control.
struct Filled<F>(Field, F);
impl<V: 'static, F: FnOnce(&mut Ui<'_, V>)> Control<V> for Filled<F> {
    fn show(self, ui: &mut Ui<'_, V>) {
        let Self(field, content) = self;
        let (label, name) = (field.label, ElementRef::new());
        let (help, error) = (field.help, field.error);
        // The control is directly after the label. So this also names an input that is the first one
        // in the control, as in a number field.
        let (describing, wrong) = (help.clone(), error.clone());
        let show_control = |ui: &mut Ui<'_, V>| {
            let control = ui.add(Shown(content)).accessibility_labelled_by(&name);
            if let Some(error) = wrong {
                let (color, text) = (error.clone(), error.clone());
                control
                    .bind_border_color(move |_| match is_wrong(&color) {
                        true => theme::DANGER,
                        false => theme::INPUT_BORDER,
                    })
                    .bind_accessibility_invalid(move |_| is_wrong(&error))
                    .bind_accessibility_description(move |_, out| text(out).map(|_| ()));
            } else if let Some(help) = describing {
                control.accessibility_description(help);
            }
        };
        ui.column().gap(4.).show(|ui| {
            match field.label_width {
                Some(width) => ui.row().gap(GAP).show(|ui| {
                    ui.label(label)
                        .reference(&name)
                        .width(width)
                        // As high as the text of an input in one line.
                        .margin_top(4.);
                    show_control(ui);
                }),
                None => {
                    ui.label(label).reference(&name).font_weight(500);
                    show_control(ui);
                }
            }
            if help.is_none() && error.is_none() {
                return;
            }
            let left = field.label_width.map_or(0., |width| width + GAP);
            ui.part(move |_, ui| {
                let text = match (&error, &help) {
                    (Some(error), _) if is_wrong(error) => {
                        let error = error.clone();
                        ui.text(move |_, out| error(out).map(|_| ()))
                            .leading_icon(Icon::CIRCLE_ALERT)
                            .icon_size(12.)
                            .color(theme::DANGER)
                            .accessibility_live(Live::Polite)
                    }
                    (_, Some(help)) => ui.label(help).color(theme::TEXT_MUTED),
                    _ => return,
                };
                text.font_size(theme::CAPTION).margin_left(left).wrap();
            });
        });
    }
}
