#!/bin/sh
# Run the Windows wakes and switching executables in a disposable Wine desktop.
# Pass the two executables in that order. See docs/design-0.3-windows.md.
set -eu
if [ "$#" -ne 2 ]; then
    echo "usage: $0 wakes.exe switching.exe" >&2
    exit 2
fi
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
export WINEPREFIX="$scratch/prefix" WINEDLLOVERRIDES='mscoree,mshtml='
export WINEDEBUG="${WINEDEBUG:--all}" LIBGL_ALWAYS_SOFTWARE=1
export RXUI_TEST_NATIVE_WINDOW=1 RXUI_TEST_SWITCH=cpu RXUI_GPU=rxui-no-such-adapter
font=$(dirname "$0")/../../rxui-text/fonts/NotoSans-Regular.ttf
xvfb-run -a -s '-screen 0 1440x960x24' sh -ec '
    trap "wineserver -k >/dev/null 2>&1 || true; wineserver -w" EXIT
    timeout 60s wineboot -i
    # fontdb reads the Windows fonts directory directly. Without a font a
    # changing label has no glyphs and causes no damage.
    cp "$1" "$WINEPREFIX/drive_c/windows/Fonts/"
    timeout 60s wine "$2"
    timeout 60s wine "$3"
' sh "$font" "$1" "$2"
