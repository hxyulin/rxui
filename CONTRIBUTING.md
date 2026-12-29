# Contributing to RXUI

Read the [guide](docs/guide.md) and the [design](docs/design-0.3.md) first, then
the design page of the area you are changing. Small fixes, new examples and clear
bug reports are all useful contributions.

## Set up

- Rust stable with `rustfmt` and `clippy`. `rust-toolchain.toml` selects these.
  The minimum supported version is the `rust-version` in [Cargo.toml](Cargo.toml),
  currently 1.98.1, and CI checks it.
- [prek](https://prek.j178.dev) for Git hooks. It reads [prek.toml](prek.toml).
  [typos](https://github.com/crate-ci/typos) runs through prek, so you don't
  need to install it separately.
- A GPU is needed only to run the windowed examples and the opt-in GPU tests.
  The default test suite runs headless.

```sh
git clone https://github.com/hxyulin/rxui.git
cd rxui
prek install
cargo test --workspace --all-features
cargo run -p rxui --example tasks
```

`prek install` sets up the hooks for both commit and push. On commit, they fix
whitespace and line endings, check TOML, YAML and JSON syntax, check spelling,
and run `cargo fmt`. On push, they run clippy with warnings denied.
`prek run --all-files` runs the commit hooks over the whole tree.

## Check a release candidate

Run the [workspace checks](#validate-a-change) from a complete checkout. The core tests
use fonts from `crates/rxui/tests/fonts`. The guide tests compile pages from `docs`.
An individual crate archive omits some of these inputs.

On an unlocked Windows test machine, run the [native desktop checks](docs/design-0.3-windows.md#run-the-native-windows-checks)
in PowerShell. These checks take real mouse capture and exercise Direct3D 12.

On Linux or macOS with `jq`, run `crates/rxui-cli/tests/packaged.sh` from a clean checkout
to check a release. It installs the CLI into a temporary directory, creates a counter from the
four RXUI packages, tests it and extracts the distribution archive. The rehearsal resolves
`draglet` from crates.io so it checks the dependency that downstream apps will use.
Use `--allow-dirty` to try local edits. This check does not publish anything.

To rehearse a candidate without changing a development checkout, export the committed tree to
a temporary directory. Set the workspace version, both exact workspace requirements and the four
local entries in `Cargo.lock` to the candidate version, for example `0.3.0-rc.1`.
Run `crates/rxui-cli/tests/packaged.sh` there. It checks the installed CLI version.
For an RC it also checks that `rxui new` writes the exact version without `--path` before
patching in the unpacked crates.

Before publishing, check that the public `main` branch contains the candidate's
[guide](docs/guide.md) and [migration notes](docs/migrating-to-0.3.md). The crate READMEs
and API documentation link there. Follow those links from the package preview.

Make sure the required `draglet` version is already on crates.io. From the clean candidate
checkout, check all four RXUI archives without uploading them.

```sh
cargo publish --dry-run --locked -p rxui-text -p rxui-core -p rxui -p rxui-cli
```

For the release, publish `rxui-text`, then `rxui-core`, then `rxui`. Wait for each version to
appear in the registry before releasing its dependent. **Publish `rxui-cli` separately and last.**
The CLI writes an exact RXUI version into new applications but has no Cargo dependency on RXUI.
A combined publish can upload the CLI first and leave new applications unable to build.

## Crates

`crates/rxui-core` has the state, layout, text, drawing and windows. `crates/rxui` has the ready-made controls on top of
it, and is what applications use. `crates/draglet` has native drags between
windows and its own version. It does not depend on RXUI. `crates/rxui-cli` speaks to applications with RXUI 0.3.

## Find the right source

| Location | Purpose |
| --- | --- |
| `crates/rxui-core/src/` | State, elements, layout, text and drawing, with most of the tests in `src/tests/` |
| `crates/rxui-core/src/host/` | Desktop windows on macOS, Linux and Windows, and the browser canvas |
| `crates/rxui/src/controls/` | The ready-made controls, which use only the public API. Their tests are in `src/tests/` |
| `crates/rxui/examples/` | Programs for users. Each has a test |
| `crates/rxui/tools/` | Programs that measure (`*_cost`), make pictures or check windows by hand. Cargo runs them as examples too |
| `crates/rxui/tests/` | Tests that use the crate from outside, also those that compare the backends |
| `crates/rxui/tests/fonts/` | The licensed test fonts |
| `docs/` | The guide and a page for each topic, for users. Their code runs as doc tests of `rxui` |
| `docs/design-0.3*.md` | The design, for people who work on RXUI: reasons, costs and what was not chosen |
| `docs/performance/` | Reports of measurements |
| `docs/images/` | Screenshots that the documentation references |

## Validate a change

Run these before opening a pull request. CI runs the same checks:

```sh
prek run --all-files                                                  # formatting, typos, file checks
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo test --workspace --no-default-features
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --all-features --no-deps
```

If you change the browser host, also run its browser check with
`npm test --prefix crates/rxui/tests/browser`.

Public items need documentation (`missing_docs` is on). The
workspace denies unsafe code with these exceptions: the Metal backend, some loops of the CPU backend, and the
layers, surfaces, notices, menus and quitting of windows in `rxui`, the loading of code for hot reload, and the AppKit,
Win32 and Wayland modules of draglet.
RXUI is unstable, so prefer a breaking release over forcing fallback arms on
applications. Use `#[non_exhaustive]` only on enums that grow regularly: error enums
and open vocabularies such as semantic roles, element types, keys, cursors and theme
tokens. Leave events, actions, reasons, axes, encodings, layout choices and policies
exhaustive, so a new variant shows up as a compile error where it needs handling.
Review new enums against this distinction before release.
Mark public structs that applications only receive, such as events, snapshots and
counters, `#[non_exhaustive]`, so that they can gain fields in any release. Leave a
struct exhaustive if an application, a custom host or a test has a reason to build it, or
if it is a complete small value such as `Bounds` or `TextPosition`.
When you fix a bug, add a test that fails without the fix.

Test interaction, layout, focus and names for screen readers with `TestUi`, so the tests run without a GPU and
without a window. Add a font from `crates/rxui/tests/fonts/` where wrapping or carets matter. Use a GPU and `#[ignore]`
only to compare the pixels of the backends.

Tests with a GPU are opt-in because hosted CI has none. The manually dispatched `gpu.yml` workflow needs an isolated
self-hosted runner labelled `rxui-gpu` with a working graphics driver. If you change drawing, run them yourself:

```sh
cargo test -p rxui --all-features --test metal_webgpu -- --include-ignored
```

On a desktop with a GPU, test a live change in two windows with
`RXUI_TEST_SWITCH=gpu cargo test -p rxui --features wgpu --test switching`.
On a CPU-only build of Linux or Windows use `RXUI_TEST_SWITCH=cpu` and omit `--features wgpu`.

CI tests all features on Linux, macOS and Windows, and single features on Linux.
Windows and native interaction still need a manual check on the affected system. Report those checks in the pull
request.

## Performance changes

Run `crates/rxui/tests/release_budget.sh` on an idle Apple Silicon Mac with `jq` before tagging a release.
It checks [core and whole-frame instructions, live heap and executable size](docs/performance/frames-0.3.md#release-budgets).
Investigate a failure on the same machine and toolchain before changing the limits.

The tools whose names end with `_cost` count instructions, for example:

```sh
CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 cargo run --release -p rxui --example core_cost
```

One codegen unit is important, because otherwise any change moves the numbers by 2 to 5%.

When a change touches a measured path, rerun its benchmark and update the
matching report under `docs/performance/`. Say how to repeat it. Name the machine, compare against
the previous result, and keep the measurement boundaries unchanged unless the
change is about the measurement itself.

## Examples and documentation

The programs for users use only the public API, and someone can copy them into their own project. Declare the
`required-features` in `crates/rxui/Cargo.toml`. Draglet demos share a small software-rendering helper
in their own crate.

Update the page in `docs/` when the behavior it describes changes.
`crates/rxui/src/documents.rs` lists the pages whose code runs as doc tests. When a picture in `docs/images/` no
longer matches, make it again. This writes the pictures of the examples into a folder, without a window:

```sh
cargo run -p rxui --example example_pictures -- target/pictures
```

## Issues and pull requests

Use the issue forms for bugs and feature requests. For a bug, include the
smallest reproducing view, the expected and actual result, a screenshot for
anything visible, your OS, and the enabled features.

Keep pull requests focused. Describe the problem and the resulting behavior, list
the checks you ran, and attach before and after screenshots for visible changes.
Explain any tradeoff a reviewer has to weigh. The pull request template gives
the structure; delete sections that don't apply.

## Licensing

RXUI is dual licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
Unless you explicitly state otherwise, any contribution you intentionally submit
for inclusion, as defined in the Apache-2.0 license, is dual licensed under both,
without any additional terms or conditions. Third-party material keeps its own
license; the OFL test font is an example.
