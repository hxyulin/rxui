//! Questions about a window that winit does not answer.
#![allow(unsafe_code)]
use std::{ptr, sync::Arc};
use windows_sys::Win32::{
    Foundation::{HWND, POINT},
    Graphics::{
        Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        Gdi::ScreenToClient,
    },
    System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
    UI::WindowsAndMessaging::{
        GetCursorPos, GetSystemMetrics, SM_REMOTESESSION, SPI_GETWHEELSCROLLCHARS,
        SPI_GETWHEELSCROLLLINES, SystemParametersInfoW,
    },
};
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

/// Seconds on the clock of the window manager.
pub fn now() -> f64 {
    let (mut count, mut frequency) = (0, 0);
    // SAFETY: Both only write the number that they get. They cannot fail since Windows XP.
    unsafe {
        QueryPerformanceCounter(&mut count);
        QueryPerformanceFrequency(&mut frequency);
    }
    // The parts keep the digits that one division would lose after weeks.
    let frequency = frequency.max(1);
    (count / frequency) as f64 + (count % frequency) as f64 / frequency as f64
}

/// The number of a window for the system. It keeps the window, and stays on its thread.
pub(super) struct Handle {
    window: Arc<Window>,
    raw: HWND,
}
impl Handle {
    pub fn new(window: &Arc<Window>) -> Option<Self> {
        match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(Self {
                window: window.clone(),
                raw: ptr::with_exposed_provenance_mut(handle.hwnd.get() as usize),
            }),
            _ => None,
        }
    }
    pub fn window(&self) -> &Window {
        &self.window
    }
    pub fn raw(&self) -> HWND {
        self.raw
    }
    /// Where the pointer is, in physical pixels from the top left of the content.
    pub fn pointer(&self) -> Option<[f32; 2]> {
        let mut at = POINT::default();
        // SAFETY: Both only write to `at`, and the window lives.
        let is_known =
            unsafe { GetCursorPos(&mut at) != 0 && ScreenToClient(self.raw, &mut at) != 0 };
        is_known.then_some([at.x as f32, at.y as f32])
    }
    /// Whether the window manager does not show the window, for example because it is on another
    /// virtual desktop.
    pub fn is_cloaked(&self) -> bool {
        let mut reason = 0u32;
        // SAFETY: The attribute has 32 bits, and `reason` lives through the call.
        let result = unsafe {
            DwmGetWindowAttribute(
                self.raw,
                DWMWA_CLOAKED as u32,
                (&raw mut reason).cast(),
                size_of::<u32>() as u32,
            )
        };
        result >= 0 && reason != 0
    }
}
/// Whether the screen is at another computer.
pub(super) fn is_remote() -> bool {
    // SAFETY: It only returns a number.
    unsafe { GetSystemMetrics(SM_REMOTESESSION) != 0 }
}
/// The characters and lines that the user wants per notch of a wheel.
pub(super) fn wheel() -> [u32; 2] {
    [SPI_GETWHEELSCROLLCHARS, SPI_GETWHEELSCROLLLINES].map(|setting| {
        let mut lines = 3u32;
        // SAFETY: Both settings are a number of 32 bits, and `lines` lives through the call. The
        // system does not write it if it fails.
        unsafe { SystemParametersInfoW(setting, 0, (&raw mut lines).cast(), 0) };
        lines
    })
}
