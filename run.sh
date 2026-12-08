#!/bin/sh
# Builds the stone port and the Rust harness, makes the corpus, checks the port against
# miniz_oxide and zlib-rs, and times all three. Usage: sh run.sh [iterations] (default 5).
#
# STONE names the stone binary (default `stone` on PATH). The corpus's text and binary come
# from a stone checkout, STONE_SRC (default ../stone).
#
# On Linux the timings run pinned to one of the fastest cores (PIN overrides the core, and
# PIN=none turns pinning off). A hybrid processor otherwise starts a run on a slow core and
# moves it to a fast one tens of milliseconds later, so a best-of-N time mixes the two.
set -eu
cd "$(dirname "$0")"
stone="${STONE:-stone}"
src="${STONE_SRC:-../stone}"
iterations="${1:-5}"

mkdir -p corpus
if [ ! -f corpus/random.bin ]; then
    find "$src/src" -name '*.rs' | sort | xargs cat 2> /dev/null | head -c 2000000 > corpus/source.txt
    head -c 60000 corpus/source.txt > corpus/small.txt
    head -c 2000000 "$(command -v "$stone")" > corpus/binary.bin
    python3 -c 'import random, sys; random.seed(1); sys.stdout.buffer.write(random.randbytes(1000000))' > corpus/random.bin
    python3 -c 'import sys; sys.stdout.write("All work and no play makes Jack a dull boy.\n" * 45000)' > corpus/repeat.txt
fi

"$stone" build -o build/deflate bench/main.stn
cargo build --release --offline --quiet --manifest-path harness/Cargo.toml
harness=harness/target/release/deflate-harness
"$harness" verify build/deflate

pin=""
if [ "${PIN:-}" != none ] && command -v taskset > /dev/null; then
    core="${PIN:-}"
    if [ -z "$core" ]; then
        # the lowest-numbered core faster than the slowest kind, that is a performance core
        # rather than an efficiency one (the first core when every core is alike)
        core=$(for f in /sys/devices/system/cpu/cpu[0-9]*/cpufreq/cpuinfo_max_freq; do
            [ -r "$f" ] || continue
            n=${f#/sys/devices/system/cpu/cpu}
            echo "${n%%/*} $(cat "$f")"
        done | sort -n | awk 'NR == 1 || $2 < low { low = $2 } { core[NR] = $1; freq[NR] = $2 }
            END { for (i = 1; i <= NR; i++) if (freq[i] > low) { print core[i]; exit } print core[1] }')
    fi
    if [ -n "$core" ]; then
        echo "timing on core $core"
        pin="taskset -c $core"
    fi
fi
$pin "$harness" bench build/deflate "$iterations" corpus/small.txt corpus/source.txt corpus/binary.bin corpus/random.bin corpus/repeat.txt
