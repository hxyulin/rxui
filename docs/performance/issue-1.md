# Issue #1 performance follow-up

Recorded 2026-10-25 on Apple M5 Max, macOS 27.0.1, Metal and Rust 1.99.1.
The baseline is `40125ea`; the new code is the commit containing this report.
[Metadata](issue-1/metadata.json) records source hashes and commands. The adjacent
CSVs contain three alternating before/after runs of the unchanged frame and text
benchmarks. The machine was shared, without load isolation. Numbers below are
the median of the three run medians, in microseconds.

With accessibility active and 1,000 rows, wheel scrolling went from 438.5 to
229.0 µs and typing from 435.1 to 222.2 µs. Opacity animation went from 416.1 to
212.8 µs. Per-node description revisions and retained-state keys let unchanged
nodes reuse their AccessKit encoding and text runs. A regression test changes a
leaf beside 1,000 retained labels, requires fewer than ten node encodings, and
compares the resulting tree against a fresh encoding. Semantic discovery and
publication-map maintenance still walk the tree.

Text measurement now shapes paragraphs directly at the requested width without
first building an unconstrained glyph snapshot. Measurement at a previously
rendered configured width prepares the snapshot for reuse by painting. Other
width probes preserve the prepared snapshot. Tests cover cold measurement,
edits, wrapping, font changes and retained snapshot identity.

The warm 1,000-line text benchmark did not show a typing speedup: middle edits
were 107.6 µs before and 111.5 µs after; end edits were 37.2 and 37.7 µs.
The change removes the cold extra glyph snapshot; these warm timings do not
measure that work separately.

Native mount ownership now refreshes only when `Ui::mount_revision` changes.
State and leaf updates preserve the revision. Replacing a component changes it
even when the mount count stays the same. Changed windows update only their own
ownership records, and timer/animation queries no longer allocate a vector of
every mount. The frame benchmark excludes native bookkeeping, so these CSVs do
not measure that change.

After native verification removed the Metal glyph-state workaround, the frame
benchmark was rerun with accessibility active. Its [raw run](issue-1/frame-accessibility-native.csv)
uses the same timing boundary. Native host and IME cancellation remain outside it.
