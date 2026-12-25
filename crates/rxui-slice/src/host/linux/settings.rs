//! The settings of the desktop, from the settings portal of the session.
use crate::{ColorScheme, SystemState, Value, scene::Color};
use std::{sync::mpsc, thread, time::Duration};
use zbus::{
    blocking::{Connection, Proxy},
    zvariant::{OwnedValue, Value as Variant},
};

const APPEARANCE: &str = "org.freedesktop.appearance";
const GNOME: &str = "org.gnome.desktop.interface";
/// How long the first use of a setting waits. The desktop usually answers within a few
/// milliseconds, and then the first frame is right.
const PATIENCE: Duration = Duration::from_millis(100);

/// Reads the settings, and follows their changes in a thread. Without a portal, the thread ends.
pub(super) fn follow(state: &Value<SystemState>, can_wait: bool) {
    let writer = state.writer();
    let (sender, first) = mpsc::channel();
    let thread = thread::Builder::new().name("rxui settings".into());
    let result = thread.spawn(move || {
        let watch = watch(move |state| {
            writer.set(state);
            // Only the first one has a receiver.
            sender.send(state).ok();
        });
        if let Err(error) = watch {
            log::info!("the desktop does not tell its settings: {error}");
        }
    });
    match result {
        Ok(_) => {
            if can_wait && let Ok(first) = first.recv_timeout(PATIENCE) {
                state.set(first);
            }
        }
        Err(error) => log::warn!("no thread for the settings of the desktop: {error}"),
    }
}
fn watch(set: impl Fn(SystemState)) -> zbus::Result<()> {
    let connection = Connection::session()?;
    let portal = Proxy::new(
        &connection,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Settings",
    )?;
    // Before the first look, so that no change is lost.
    let changes = portal.receive_signal("SettingChanged")?;
    let mut state = SystemState::default();
    // The setting of the portal is stronger than the one of GNOME, so it comes later.
    for (group, key) in [
        (GNOME, "enable-animations"),
        (APPEARANCE, "color-scheme"),
        (APPEARANCE, "contrast"),
        (APPEARANCE, "reduced-motion"),
        (APPEARANCE, "accent-color"),
    ] {
        // `Read` is for portals before version 2, and has one more wrapper.
        let value = (portal.call::<_, _, OwnedValue>("ReadOne", &(group, key)))
            .or_else(|_| portal.call("Read", &(group, key)));
        if let Ok(value) = value {
            apply(&mut state, group, key, &value);
        }
    }
    set(state);
    for change in changes {
        let body = change.body();
        if let Ok((group, key, value)) = body.deserialize::<(&str, &str, Variant<'_>)>()
            && apply(&mut state, group, key, &value)
        {
            set(state);
        }
    }
    Ok(())
}
fn unwrap<'v, 'a>(value: &'v Variant<'a>) -> &'v Variant<'a> {
    match value {
        Variant::Value(inner) => unwrap(inner),
        value => value,
    }
}
/// Returns whether RXUI knows the setting.
fn apply(state: &mut SystemState, group: &str, key: &str, value: &Variant<'_>) -> bool {
    match (group, key, unwrap(value)) {
        (APPEARANCE, "color-scheme", Variant::U32(value)) => {
            state.color_scheme = match value {
                1 => Some(ColorScheme::Dark),
                2 => Some(ColorScheme::Light),
                _ => None,
            };
        }
        (APPEARANCE, "contrast", Variant::U32(value)) => state.high_contrast = *value == 1,
        (APPEARANCE, "reduced-motion", Variant::U32(value)) => state.reduce_motion = *value == 1,
        (GNOME, "enable-animations", Variant::Bool(moves)) => state.reduce_motion = !moves,
        (APPEARANCE, "accent-color", Variant::Structure(color)) => {
            let channels = color
                .fields()
                .iter()
                .filter_map(|field| match unwrap(field) {
                    Variant::F64(channel) => Some(*channel),
                    _ => None,
                });
            let channels: Vec<_> = channels.collect();
            // Others mean that there is none.
            let is_color = channels.len() == 3 && channels.iter().all(|c| (0. ..=1.).contains(c));
            state.accent_color = is_color.then(|| {
                let byte = |at: usize| (channels[at] * 255.).round() as u8;
                Color::rgba(byte(0), byte(1), byte(2), 255)
            });
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_of_the_portal_and_of_gnome_are_known() {
        let mut state = SystemState::default();
        let mut apply = |group, key, value: Variant<'_>| {
            let is_known = apply(&mut state, group, key, &value);
            (is_known, state)
        };
        let wrapped = Variant::Value(Box::new(Variant::U32(1)));
        assert_eq!(
            apply(APPEARANCE, "color-scheme", wrapped).1.color_scheme,
            Some(ColorScheme::Dark)
        );
        assert_eq!(
            apply(APPEARANCE, "color-scheme", Variant::U32(0))
                .1
                .color_scheme,
            None
        );
        assert!(
            apply(APPEARANCE, "contrast", Variant::U32(1))
                .1
                .high_contrast
        );
        assert!(
            apply(GNOME, "enable-animations", Variant::Bool(false))
                .1
                .reduce_motion
        );
        assert!(
            !apply(APPEARANCE, "reduced-motion", Variant::U32(0))
                .1
                .reduce_motion
        );
        let red = apply(APPEARANCE, "accent-color", Variant::from((1., 0., 0.)))
            .1
            .accent_color;
        assert_eq!(red, Some(Color::rgba(255, 0, 0, 255)));
        let none = apply(APPEARANCE, "accent-color", Variant::from((-1., 0., 0.)))
            .1
            .accent_color;
        assert_eq!(none, None);
        assert!(!apply(GNOME, "font-name", Variant::from("Sans")).0);
    }
}
