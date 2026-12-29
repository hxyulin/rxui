#!/bin/sh
# Run at the workspace root on Apple Silicon. See docs/performance/frames-0.3.md.
set -eu
if [ "$(uname -sm)" != "Darwin arm64" ]; then
    echo "The release budgets require an Apple Silicon Mac." >&2
    exit 2
fi
export LC_ALL=C CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
cargo build --release --locked -p rxui --example core_cost --example whole_frame --example counter
metadata=$(cargo metadata --no-deps --locked --format-version 1)
examples=$(printf '%s' "$metadata" | jq -er .target_directory)/release/examples
bytes=$(wc -c < "$examples/counter")
unset RXUI_FRAMES
cost=$("$examples/core_cost")
# Case 2 changes all 400 fixed-width labels. Each process prints its median.
for run in 1 2 3; do
    frame=$("$examples/whole_frame" 2 CPU)
    cost="$cost
$frame"
done
printf '%s\n' "$cost" | awk -v bytes="$bytes" '
    $1 == 400 && $2 == 520 && $3 == "high" && $4 == "one" { one = $5 }
    $1 == 400 && $2 == 520 && $3 == "high" && $4 == "all" { all = $5 }
    $1 == 25600 && $2 == "rows" && $3 == "create" && $6 == "bytes" { row = $5 }
    /^400 labels, all change +CPU / {
        print $0
        if ($9 ~ /^[0-9]+[.][0-9]+$/ && $9 > 0) {
            frames++
            if ($11 == "yes") passed++
        }
    }
    function check(label, value, limit) {
        if (value !~ /^[[:space:]]*[0-9]+([.][0-9]+)?$/ || value + 0 <= 0 || value + 0 > limit) {
            failed = 1
            printf "FAIL "
        }
        printf "%s %s (limit %s)\n", label, value, limit
    }
    END {
        check("One label, thousands of instructions", one, 12)
        check("400 labels, thousands of instructions", all, 760)
        check("Live heap bytes per row", row, 510)
        check("Counter executable bytes", bytes, 8000000)
        if (frames != 3 || passed < 2) {
            print "FAIL Expected three CPU frame medians and at least two within budget"
            failed = 1
        }
        exit failed
    }
'
