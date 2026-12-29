#!/bin/sh
# Run from the workspace root. Pass --allow-dirty to try local changes.
set -eu
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

# Cargo uses a local registry under the package directory to verify workspace
# dependencies. Give each run a fresh registry so a second build of the same
# candidate version cannot reuse the previous unpacked sources.
cargo package --locked --target-dir "$scratch/verify" "$@" -p draglet -p rxui-text -p rxui-core -p rxui -p rxui-cli
packages="$scratch/verify/package"
metadata=$(cargo metadata --no-deps --locked --format-version 1)
version=$(printf '%s' "$metadata" | jq -er '.packages[] | select(.name == "rxui") | .version')
draglet=$(printf '%s' "$metadata" | jq -er '.packages[] | select(.name == "draglet") | .version')
tar -xzf "$packages/draglet-$draglet.crate" -C "$scratch"
for crate in rxui rxui-core rxui-text rxui-cli; do
    tar -xzf "$packages/$crate-$version.crate" -C "$scratch"
done

cd "$scratch"
cargo install --debug --locked --path "rxui-cli-$version" --root "$scratch"
bin="$scratch/bin/rxui"
test "$("$bin" --version)" = "rxui $version"
case "$version" in
    *-rc.*)
        "$bin" new counter
        grep -Fqx "rxui = \"=$version\"" counter/Cargo.toml
        ;;
    *) "$bin" new counter --path "rxui-$version" ;;
esac
cd counter
# The exact library dependencies are not on crates.io yet.
cat >>Cargo.toml <<PATCH

[patch.crates-io]
draglet = { path = "../draglet-$draglet" }
rxui = { path = "../rxui-$version" }
rxui-core = { path = "../rxui-core-$version" }
rxui-text = { path = "../rxui-text-$version" }
PATCH
cargo test
bundle=$("$bin" bundle)
case $(uname -s) in
    Darwin) codesign --verify --strict "$bundle" ;;
    Linux) test -x "$bundle/bin/counter" ;;
esac

archive=$("$bin" bundle --archive)
mkdir "$scratch/extracted"
case $(uname -s) in
    Darwin)
        ditto -x -k "$archive" "$scratch/extracted"
        codesign --verify --strict "$scratch/extracted/counter.app"
        ;;
    Linux)
        tar -xzf "$archive" -C "$scratch/extracted"
        test -x "$scratch/extracted/counter/bin/counter"
        test -f "$scratch/extracted/counter/share/applications/org.example.counter.desktop"
        ;;
esac
