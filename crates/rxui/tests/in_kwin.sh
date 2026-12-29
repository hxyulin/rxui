#!/bin/sh
# Runs a command in a Wayland session of KWin without a screen, and ends with its result.
#
#   RXUI_TEST_NATIVE_WINDOW=1 crates/rxui/tests/in_kwin.sh cargo test -p rxui --all-features --test wakes
set -eu
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
# KWin takes one program without arguments, and does not give back its result. Older versions
# also drop its output.
{
    echo '#!/bin/sh'
    echo "exec > '$scratch/output' 2>&1"
    for word in "$@"; do
        printf "'%s' " "$(printf %s "$word" | sed "s/'/'\\\\''/g")"
    done
    echo
    echo "echo \$? > '$scratch/result'"
} > "$scratch/run"
chmod +x "$scratch/run"
mkdir -m 700 "$scratch/runtime"
export XDG_RUNTIME_DIR="$scratch/runtime"
# Keep GIO from mounting gvfs under the temporary runtime directory.
# The mount can otherwise outlive the D-Bus session and break cleanup.
export GIO_USE_VFS=local
unset DISPLAY WAYLAND_DISPLAY
dbus-run-session -- kwin_wayland --virtual --width 1280 --height 800 --no-lockscreen --no-global-shortcuts \
    --socket rxui-test --exit-with-session "$scratch/run" 2> "$scratch/log" || true
if [ -f "$scratch/output" ]; then cat "$scratch/output"; fi
if [ ! -s "$scratch/result" ]; then
    cat "$scratch/log" >&2
    echo "KWin did not run the command" >&2
    exit 1
fi
exit "$(cat "$scratch/result")"
