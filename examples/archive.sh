#!/usr/bin/env bash
# Archive a batch scenario and the exact executable used. Run at the repo root.
set -euo pipefail
if [[ $# != 2 ]]; then
    echo 'Usage: bash examples/archive.sh INPUT.qcs NEW_DIRECTORY' >&2
    exit 2
fi
out=$2
mkdir -- "$out"
cp -- "$1" "$out/input.qcs"
cp Cargo.lock "$out/"
{
    git rev-parse HEAD
    git status --short -- src Cargo.toml Cargo.lock
    rustc -Vv
    cargo -V
    uname -smr
    echo "RAYON_NUM_THREADS=${RAYON_NUM_THREADS:-auto}"
    echo 'cargo build --release --locked --no-default-features'
    echo './collider --scenario input.qcs --checkpoint final.qck --log-physics'
} > "$out/environment.txt"
cargo build --release --locked --no-default-features
cp target/release/collider "$out/"
cd -- "$out"
./collider --scenario input.qcs --checkpoint final.qck --log-physics > summary.txt
sha256sum Cargo.lock collider environment.txt input.qcs final.qck summary.txt data/logs/*.jsonl > SHA256SUMS
sha256sum -c SHA256SUMS
