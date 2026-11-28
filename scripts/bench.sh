#!/bin/sh
# Renders each example page several times and prints the median time of
# each stage, as reported by `corbel render --time`.
# Usage: scripts/bench.sh [runs]
set -eu
runs="${1:-15}"
cargo build --release --quiet
bin=target/release/corbel
out="${TMPDIR:-/tmp}/corbel-bench.png"
for page in examples/*.html; do
  i=0
  : > "$out.times"
  while [ "$i" -lt "$runs" ]; do
    "$bin" render "$page" -o "$out" --width 800 --time 2>> "$out.times"
    i=$((i + 1))
  done
  python3 - "$page" "$out.times" <<'PY'
import re, statistics, sys
rows = [list(map(float, re.findall(r"([\d.]+) ms", l))) for l in open(sys.argv[2])]
size = re.search(r"(\d+x\d+)", open(sys.argv[2]).read()).group(1)
med = [statistics.median(c) for c in zip(*rows)]
print(f"{sys.argv[1]:28} {size:>9}  parse+style+layout {med[0]:6.1f} ms  paint {med[1]:6.1f} ms  png {med[2]:6.1f} ms")
PY
done
rm -f "$out" "$out.times"
