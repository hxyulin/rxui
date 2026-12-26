//! What the user set in Windows.
#![allow(unsafe_code)]
use super::rules;
use crate::{ColorScheme, SystemState, Value};
use std::{cell::RefCell, ptr};
use windows_sys::{
    Win32::{
        System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            WindowsAndMessaging::{
                SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SystemParametersInfoW,
            },
        },
    },
    core::{PCWSTR, w},
};

thread_local! {
    /// What the application follows, once it does.
    static FOLLOWED: RefCell<Option<Value<SystemState>>> = const { RefCell::new(None) };
}
/// Reads the settings now, and again with [`changed`].
pub(super) fn follow(state: &Value<SystemState>, _can_wait: bool) {
    state.set(read());
    FOLLOWED.set(Some(state.clone()));
}
/// The system told a window that a setting changed.
pub(super) fn changed() {
    let followed = FOLLOWED.with_borrow(Clone::clone);
    if let Some(state) = followed {
        state.set(read());
    }
}
pub(super) fn forget() {
    let old = FOLLOWED.take();
    drop(old);
}
fn read() -> SystemState {
    let themes = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let is_light = number(themes, w!("AppsUseLightTheme"));
    let accent = number(w!(r"Software\Microsoft\Windows\DWM"), w!("AccentColor"));
    let text = number(
        w!(r"Software\Microsoft\Accessibility"),
        w!("TextScaleFactor"),
    );
    SystemState {
        color_scheme: is_light.map(|is_light| match is_light {
            0 => ColorScheme::Dark,
            _ => ColorScheme::Light,
        }),
        high_contrast: has_high_contrast(),
        reduce_motion: !has_animations(),
        reduce_transparency: number(themes, w!("EnableTransparency")) == Some(0),
        accent_color: accent.map(rules::accent),
        text_percent: rules::text_percent(text),
    }
}
/// A number of the registry of the user.
fn number(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: Both names end with a zero. The flag permits only numbers of 32 bits, and `value` has
    // room for one.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_DWORD,
            ptr::null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    (result == 0).then_some(value)
}
fn has_high_contrast() -> bool {
    let mut contrast = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..HIGHCONTRASTW::default()
    };
    // SAFETY: The structure has the size that it says, and lives through the call. The name that it
    // gets belongs to the system, and nobody here reads it.
    let worked = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            (&raw mut contrast).cast(),
            0,
        )
    };
    worked != 0 && contrast.dwFlags & HCF_HIGHCONTRASTON != 0
}
fn has_animations() -> bool {
    let mut is_on = 1i32;
    // SAFETY: The setting is a `BOOL`, and `is_on` lives through the call.
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut is_on).cast(), 0) };
    is_on != 0
}
