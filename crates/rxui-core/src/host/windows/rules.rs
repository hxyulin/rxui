//! What the host on Windows decides from numbers of the system. It calls nothing of the system, so
//! its tests run everywhere.
use crate::{cpu::Area, scene::Color};
use std::time::Duration;

/// What a message for a window means to the host. winit gets all of them too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// The system can handle it with a loop of its own, for a move, a resize or a menu.
    Loop,
    /// The user changed a setting.
    Settings,
    /// A screen came, went or has another rate.
    Displays,
    /// Alt and space, for the menu of the window.
    SystemMenu,
    /// The user logs out, restarts or shuts down, and the system asks whether it can.
    EndOfSession,
    Other,
}
/// The numbers of the messages, as in `winuser.h`.
pub(super) const QUERY_END_SESSION: u32 = 0x0011;
pub(super) const SYS_COLOR_CHANGE: u32 = 0x0015;
pub(super) const SETTING_CHANGE: u32 = 0x001A;
pub(super) const CONTEXT_MENU: u32 = 0x007B;
pub(super) const DISPLAY_CHANGE: u32 = 0x007E;
pub(super) const NC_LEFT_DOWN: u32 = 0x00A1;
pub(super) const NC_LEFT_DOUBLE: u32 = 0x00A3;
pub(super) const NC_RIGHT_DOWN: u32 = 0x00A4;
pub(super) const NC_RIGHT_UP: u32 = 0x00A5;
pub(super) const SYS_CHAR: u32 = 0x0106;
pub(super) const SYS_COMMAND: u32 = 0x0112;
pub(super) const THEME_CHANGED: u32 = 0x031A;
pub(super) const COLOR_CHANGED: u32 = 0x0320;

pub(super) fn kind(message: u32, first: usize) -> Kind {
    match message {
        NC_LEFT_DOWN | NC_LEFT_DOUBLE | NC_RIGHT_DOWN | NC_RIGHT_UP | CONTEXT_MENU
        | SYS_COMMAND => Kind::Loop,
        SETTING_CHANGE | SYS_COLOR_CHANGE | THEME_CHANGED | COLOR_CHANGED => Kind::Settings,
        DISPLAY_CHANGE => Kind::Displays,
        SYS_CHAR if first == usize::from(b' ') => Kind::SystemMenu,
        QUERY_END_SESSION => Kind::EndOfSession,
        _ => Kind::Other,
    }
}

/// The most copies for one frame. Each is a call of the system, and the screen can show a part of
/// them.
const MOST_COPIES: usize = 8;
/// What to copy to the window for a frame that changed `damage`. One copy around everything is the
/// best if it is not much larger than its parts.
pub(super) fn copies(damage: &[Area], size: [u32; 2]) -> Vec<Area> {
    let [width, height] = size.map(|side| side as i32);
    let inside = |Area([left, top, right, bottom]): &Area| {
        Area([
            (*left).max(0),
            (*top).max(0),
            (*right).min(width),
            (*bottom).min(height),
        ])
    };
    let mut parts: Vec<_> = damage.iter().map(inside).collect();
    parts.retain(|part| !part.is_empty());
    let Some(&first) = parts.first() else {
        return parts;
    };
    let around = parts.iter().fold(first, |Area(a), Area(b)| {
        Area([
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ])
    });
    let pixels: usize = parts.iter().map(|part| part.pixels()).sum();
    if parts.len() > MOST_COPIES || around.pixels() <= pixels * 2 {
        return vec![around];
    }
    parts
}

/// Logical pixels for one line of a wheel. Three lines are the default of Windows.
const LINE: f32 = 20.;
/// Lines for the setting "one screen at a time". Only the element knows how tall a screen is.
const PAGE: u32 = 15;
/// Logical pixels per notch of a wheel, from the lines or characters of the setting.
pub(super) fn notch(lines: u32) -> f32 {
    let lines = if lines == u32::MAX {
        PAGE
    } else {
        lines.min(100)
    };
    lines as f32 * LINE
}
/// The size of text from the setting, in percent.
pub(super) fn text_percent(setting: Option<u32>) -> u16 {
    setting.map_or(100, |percent| percent.clamp(100, 225) as u16)
}
/// The accent. Windows stores blue in the higher bits and red in the lowest.
pub(super) fn accent(setting: u32) -> Color {
    let [red, green, blue, _] = setting.to_le_bytes();
    Color::rgba(red, green, blue, 255)
}
/// Milliseconds for a timer of the system. It is never early.
pub(super) fn timer(delay: Duration) -> u32 {
    let millis = delay.as_nanos().div_ceil(1_000_000);
    millis.clamp(1, 0x7FFF_FFFF) as u32
}
/// How long the clock still sleeps after a tick at `now`, so that ticks have at least the time of a
/// refresh between them. Without this, a display that is off would make it spin.
pub(super) fn rest(last: f64, now: f64, interval: f64) -> f64 {
    let since = now - last;
    match (0. ..interval / 2.).contains(&since) {
        true => interval - since,
        false => 0.,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_messages_with_a_loop_count_as_one() {
        assert_eq!(kind(SYS_COMMAND, 0xF012), Kind::Loop);
        assert_eq!(kind(SYS_CHAR, b' '.into()), Kind::SystemMenu);
        assert_eq!(kind(SYS_CHAR, b'f'.into()), Kind::Other);
        assert_eq!(kind(SETTING_CHANGE, 0), Kind::Settings);
        assert_eq!(kind(QUERY_END_SESSION, 0), Kind::EndOfSession);
        // The size of a window.
        assert_eq!(kind(0x0005, 0), Kind::Other);
    }
    #[test]
    fn near_changes_go_in_one_copy() {
        let size = [100, 100];
        assert_eq!(copies(&[], size), []);
        let near = [Area([0, 0, 10, 10]), Area([0, 12, 10, 22])];
        assert_eq!(copies(&near, size), [Area([0, 0, 10, 22])]);
        let far = [Area([0, 0, 10, 10]), Area([90, 90, 100, 100])];
        assert_eq!(copies(&far, size), far);
        // Many parts would show one after the other.
        let many: Vec<_> = (0..9)
            .map(|i| Area([i * 11, i * 11, i * 11 + 1, i * 11 + 1]))
            .collect();
        assert_eq!(copies(&many, size), [Area([0, 0, 89, 89])]);
        let outside = [Area([-5, 90, 5, 120]), Area([100, 0, 130, 50])];
        assert_eq!(copies(&outside, size), [Area([0, 90, 5, 100])]);
    }
    #[test]
    fn settings_become_values() {
        assert_eq!(notch(3), 60.);
        assert_eq!(notch(u32::MAX), 300.);
        assert_eq!(notch(0), 0.);
        assert_eq!(text_percent(None), 100);
        assert_eq!(text_percent(Some(150)), 150);
        assert_eq!(text_percent(Some(9999)), 225);
        assert_eq!(accent(0xFFD7_7800), Color::rgba(0, 0x78, 0xD7, 255));
        assert_eq!(timer(Duration::from_micros(1)), 1);
        assert_eq!(timer(Duration::from_micros(15_001)), 16);
        assert_eq!(timer(Duration::MAX), 0x7FFF_FFFF);
    }
    #[test]
    fn the_clock_never_spins() {
        let step = 1. / 60.;
        assert_eq!(rest(0., 5., step), 0.);
        assert_eq!(rest(5., 5. + step, step), 0.);
        assert!((rest(5., 5.001, step) - (step - 0.001)).abs() < 1e-9);
        // The clock of the system went back, which it never should.
        assert_eq!(rest(5., 4., step), 0.);
    }
}
