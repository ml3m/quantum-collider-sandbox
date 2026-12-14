#!/usr/bin/env bash
set -euo pipefail

# Pass --allow-software only when intentionally checking on a CPU adapter.
cargo run --release --features desktop -- compute --validate --particles 100000,500000,1000000 --steps 100 --seed 7 "$@"
