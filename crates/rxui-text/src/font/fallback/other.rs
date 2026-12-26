// SPDX-License-Identifier: MIT OR Apache-2.0
// From cosmic-text 0.19.0, src/font/fallback/other.rs. Copyright (c) 2022 System76. Changed; see CHANGES.md.

use unicode_script::Script;

/// Fallbacks to use after any script specific fallbacks
pub(super) const fn common_fallback() -> &'static [&'static str] {
    &[]
}

/// Fallbacks to never use
pub(super) const fn forbidden_fallback() -> &'static [&'static str] {
    &[]
}

/// Fallbacks to use per script
pub(super) const fn script_fallback(_script: Script, _locale: &str) -> &'static [&'static str] {
    &[]
}
