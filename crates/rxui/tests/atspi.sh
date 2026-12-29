#!/bin/sh
# Start an isolated compositor and accessibility bus before running the probe.
# Run from the workspace root after building the counter example.
set -eu
: "${AT_SPI_LIBEXECDIR:=/usr/lib}"
export AT_SPI_LIBEXECDIR
exec crates/rxui/tests/in_kwin.sh sh -ec '
    "$AT_SPI_LIBEXECDIR/at-spi-bus-launcher" --launch-immediately &
    bus=$!
    trap "kill $bus 2>/dev/null || true" EXIT
    gdbus wait --session --timeout 5 org.a11y.Bus
    gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus \
        --method org.freedesktop.DBus.Properties.Set org.a11y.Status IsEnabled "<true>"
    "$AT_SPI_LIBEXECDIR/at-spi2-registryd" &
    registry=$!
    trap "kill $registry $bus 2>/dev/null || true" EXIT
    timeout 25s python3 crates/rxui/tests/atspi.py "$1"
' atspi "${1:-target/debug/examples/counter}"
