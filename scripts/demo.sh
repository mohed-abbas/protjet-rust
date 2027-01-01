#!/usr/bin/env bash
# Runs all the tests, then the demo match: `idler` (A) against `harvester` (B).
# Works without network once the dependencies and the public corpus are downloaded.
set -euo pipefail
CDPATH='' cd -- "$(dirname -- "$0")/.."

# `cargo run` builds the binary if needed, and knows where it is.
demo() {
    cargo run --release --locked --quiet -p palestre -- \
        match agents/idler.pbc agents/harvester.pbc --energy 30 --board-every 10
}

scripts/get-corpus.sh

echo
echo "== Tests"
cargo test --workspace --locked --quiet

echo
echo "== Public corpus"
cargo test --locked --quiet -p conformance --test corpus -- --nocapture

echo
echo "== Demo match"
report=$(demo)
echo "$report"

echo
echo "== Same match again: the report must be identical"
again=$(demo)
if [ "$report" = "$again" ]; then
    echo "identical"
else
    echo "different" >&2
    exit 1
fi
