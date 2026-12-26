//! Compiles the code of the pages in `docs`, and runs what is not marked with `no_run`.

macro_rules! pages {
    ($($(#[$condition:meta])* $page:literal,)*) => {
        $($(#[$condition])* #[doc = include_str!(concat!("../../../", $page))] const _: () = ();)*
    };
}

pages! {
    "docs/accessibility.md",
    "docs/animation.md",
    "docs/controls.md",
    "docs/docking.md",
    "docs/drawing.md",
    "docs/images.md",
    "docs/interaction.md",
    "docs/layout.md",
    "docs/lists.md",
    "docs/migrating-to-0.3.md",
    "docs/state.md",
    "docs/style.md",
    "docs/tasks.md",
    "docs/testing.md",
    "docs/text.md",
}

// These programs open windows.
#[cfg(all(any(target_os = "macos", target_os = "linux"), feature = "native"))]
pages! {
    "README.md",
    "crates/rxui/README.md",
    "docs/application.md",
    "docs/guide.md",
}

#[cfg(feature = "wgpu")]
pages! {
    "docs/embedding.md",
}
