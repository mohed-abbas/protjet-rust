#!/usr/bin/env bash
# Runs all the tests, then the demo match: `idler` (A) against `harvester` (B).
# Works without network once the dependencies are downloaded.
set -euo pipefail
cd "$(dirname "$0")/.."

echo "== Tests"
cargo test --workspace --locked --quiet

echo
echo "== Demo match"
cargo build --release --locked --quiet -p palestre
palestre="${CARGO_TARGET_DIR:-target}/release/palestre"
demo=("$palestre" match agents/idler.pbc agents/harvester.pbc --energy 30 --board-every 10)
"${demo[@]}"

echo
echo "== Same match again: the report must be identical"
if cmp <("${demo[@]}") <("${demo[@]}"); then
    echo "identical"
else
    exit 1
fi
