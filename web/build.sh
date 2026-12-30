#!/bin/sh
# Builds sic for the browser into web/dist: the program, its loader and worker, and the list of retracted works.
#   ./web/build.sh      needs Rust with `rustup target add wasm32-wasip1`, and `sic fetch` run once
set -eu
cd "$(dirname "$0")/.."
T="${CARGO_TARGET_DIR:-target}"; L="${XDG_CACHE_HOME:-$HOME/.cache}/sic/lexicons/retractions.tsv"; D=web/dist
[ -f "$L" ] || { echo "No list of retracted works at $L. Run: sic fetch" >&2; exit 1; }
cargo build --release --locked --target wasm32-wasip1
mkdir -p "$D"
gzip -9 -n -c "$T/wasm32-wasip1/release/sic.wasm" > "$D/sic.wasm.gz"
gzip -9 -n -c "$L" > "$D/retractions.tsv.gz"
cp web/sic.js web/worker.js "$D/"
ls -l "$D"
