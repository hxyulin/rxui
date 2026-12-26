//! The settings of the system, which AppKit knows.
#![allow(unsafe_code)]
use crate::{ColorScheme, SystemState, Value, scene::Color, value::Writer};
use block2::RcBlock;
use objc2::{MainThreadMarker, msg_send, rc::Retained, runtime::AnyObject};
use objc2_app_kit::{
    NSApplication, NSColor, NSColorSpace, NSSystemColorsDidChangeNotification, NSWorkspace,
    NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSString};
use std::ptr::NonNull;

pub(super) fn read() -> SystemState {
    let workspace = NSWorkspace::sharedWorkspace();
    let byte = |channel: f64| (channel.clamp(0., 1.) * 255.).round() as u8;
    let accent = NSColor::controlAccentColor();
    let accent = accent.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace());
    SystemState {
        color_scheme: Some(scheme()),
        high_contrast: workspace.accessibilityDisplayShouldIncreaseContrast(),
        reduce_motion: workspace.accessibilityDisplayShouldReduceMotion(),
        reduce_transparency: workspace.accessibilityDisplayShouldReduceTransparency(),
        accent_color: accent.map(|c| {
            let [r, g, b] = [c.redComponent(), c.greenComponent(), c.blueComponent()].map(byte);
            Color::rgba(r, g, b, 255)
        }),
        text_percent: 100,
    }
}
/// That of the application, which follows the system.
fn scheme() -> ColorScheme {
    let Some(mtm) = MainThreadMarker::new() else {
        return ColorScheme::Light;
    };
    let app = NSApplication::sharedApplication(mtm);
    // SAFETY: Both properties exist since macOS 10.14, and each one is an object that is never nil.
    let name: Retained<NSString> = unsafe {
        let appearance: Retained<AnyObject> = msg_send![&app, effectiveAppearance];
        msg_send![&appearance, name]
    };
    match name.to_string().contains("Dark") {
        true => ColorScheme::Dark,
        false => ColorScheme::Light,
    }
}
/// Reads the settings now and after each change of the colors or of the options for accessibility.
/// It ends with the process.
pub(super) fn follow(state: &Value<SystemState>, _: bool) {
    state.set(read());
    // SAFETY: AppKit defines the names, and they never change.
    let (options, colors) = unsafe {
        (
            NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
            NSSystemColorsDidChangeNotification,
        )
    };
    let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
    for (center, name) in [
        (workspace, options),
        (NSNotificationCenter::defaultCenter(), colors),
    ] {
        let writer: Writer<SystemState> = state.writer();
        let block = RcBlock::new(move |_: NonNull<NSNotification>| writer.set(read()));
        // SAFETY: The center copies the block, whose content is `Send` and `Sync`. AppKit posts both
        // on the main thread.
        unsafe {
            center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block)
        };
    }
}
