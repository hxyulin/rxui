//! A control with a label above it, and what is wrong with it below.
use crate::{Binding, Control, ElementRef, Icon, Live, Out, Text, Ui, theme};
use std::{fmt, marker::PhantomData, rc::Rc};

/// Room between a label and the control beside it.
const GAP: f32 = 12.;
/// Writes the mistake, and returns whether there is one.
type Mistake = Rc<dyn Fn(&mut Out) -> Result<bool, fmt::Error>>;

/// A control with a label, from [`field`].
pub struct Field<V, F> {
    label: Text,
    content: F,
    help: Option<Text>,
    error: Option<Mistake>,
    label_width: Option<f32>,
    view: PhantomData<fn(&V)>,
}
/// Shows a label above a control, and help or a mistake below it. The label names the control for
/// assistive technology, and the text below describes it.
///
/// ```
/// # use rxui_slice::{Ui, Value, View, controls::{field, number_field}};
/// # struct Form { name: Value<String>, size: Value<f32>, mistake: Value<Option<String>> }
/// # impl View for Form {
/// #     fn build(&self, ui: &mut Ui<'_, Self>) {
/// ui.add(field("Name", |ui| { ui.text_input(&self.name); }).error(&self.mistake));
/// ui.add(field("Size", |ui| { ui.add(number_field(&self.size)); }).help("In points"));
/// #     }
/// # }
/// ```
///
/// The content is one control or input. Rust does not know the type of the view in it, so make
/// listeners that use the view before the field.
pub fn field<V: 'static, F: FnOnce(&mut Ui<'_, V>)>(
    label: impl Into<Text>,
    content: F,
) -> Field<V, F> {
    Field {
        label: label.into(),
        content,
        help: None,
        error: None,
        label_width: None,
        view: PhantomData,
    }
}
impl<V, F> Field<V, F> {
    /// A text below the control, while there is no mistake.
    pub fn help(mut self, text: impl Into<Text>) -> Self {
        self.help = Some(text.into());
        self
    }
    /// What is wrong, or none. The border of an input gets the color of errors, and assistive
    /// technology reads the text when it appears.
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
impl<V: 'static, F: FnOnce(&mut Ui<'_, V>)> Control<V> for Field<V, F> {
    fn show(self, ui: &mut Ui<'_, V>) {
        let (label, name) = (self.label, ElementRef::new());
        let (content, help, error) = (self.content, self.help, self.error);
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
            match self.label_width {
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
            let left = self.label_width.map_or(0., |width| width + GAP);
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
