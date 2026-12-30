# rxui-cli

The `rxui` command creates and bundles desktop applications. It also applies edits to a running
[RXUI](https://github.com/hxyulin/rxui) application and lets scripts inspect, drive and measure it.

## Starting an application

To use the crates.io release candidate, install the matching CLI. It pins the library to the
same candidate in the new application's `Cargo.toml`.

```sh
cargo install rxui-cli --version 0.3.0-rc.2 --locked
rxui new counter
cd counter
cargo test
cargo run
rxui bundle
```

For a source checkout, run `cargo install --locked --path crates/rxui-cli` from the repository
root, then `rxui new ../counter --path crates/rxui`. The application will use the local library.

`rxui bundle` builds a local release for the current system. With a committed `Cargo.lock`,
`rxui bundle --archive` creates a versioned native ZIP on macOS and Windows or a compressed
tarball on Linux. `rxui bundle --installer` builds a
[DMG, DEB or MSI](https://github.com/hxyulin/rxui/blob/main/docs/guide.md#create-an-installer)
using the host's packaging tools. See the
[guide](https://github.com/hxyulin/rxui/blob/main/docs/guide.md#build-a-local-release)
for the app ID, output paths and distribution steps. Copy the
[desktop workflow](https://github.com/hxyulin/rxui/blob/main/crates/rxui-cli/templates/desktop.yml)
into your app's `.github/workflows` directory to build all three archives on GitHub Actions.

## Building a standalone web page

The experimental Flux target takes a Rust view and the name of its zero-argument
constructor. Follow the [setup guide](https://github.com/hxyulin/rxui/blob/main/experiments/flux-js/README.md)
in a local RXUI checkout. With an installed CLI, set `RXUI_SOURCE` to the checkout root.

```sh
rxui web --flux crates/rxui/examples/tasks.rs Tasks new tasks.html
```

For a browser component, append `--host components.mjs`. Add
`--wasm engine_bg.wasm` to embed a Rust engine initialized by that module.
See the [component example](https://github.com/hxyulin/rxui/blob/main/experiments/flux-js/README.md#attach-a-browser-component).

## Developing

```sh
rxui dev
```

This builds the application in the current directory, runs it, and applies your edits when
you save. Windows stay open and entities keep their values. An edit that cannot apply
leads to a restart, with the reason. It works on macOS on Apple silicon, and on x86-64
Linux with glibc.
[Hot reload](https://github.com/hxyulin/rxui/blob/main/docs/hot-reload.md) lists what
each kind of edit does.

## Inspecting and driving

Build the application with the `devtools` feature of `rxui` and start it with
`RXUI_DEVTOOLS=1`. Then, from another shell:

```sh
rxui windows
rxui tree
rxui click button "Save"
rxui why label "3.7 V"
rxui screenshot -o window.png
```

`rxui mcp` offers the same commands to a coding agent as a Model Context Protocol server
over standard input and output.

[The guide](https://github.com/hxyulin/rxui/blob/main/docs/devtools-cli.md) lists every
command and explains who can connect. These commands work on macOS and Linux.

`rxui dev` follows the approach of the Dioxus CLI. [Its license](THIRD-PARTY.md) is
included.
