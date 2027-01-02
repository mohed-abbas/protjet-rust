# Palestre

A deterministic stack VM for the PBC v1 bytecode, with a remote executor (ESGI 5IW/5IBC Rust project).
The specification is in `palestre-spec/` (see `SPECIFICATIONS.md` for a summary).

## Layout

| Path | Role |
|---|---|
| `crates/pbc` | `.pbc` format: loading, validation, decoding (SPEC annex A, B.3) |
| `crates/vm` | Execution engine: stack, memory, gas, faults (annex B, D) |
| `crates/exec` | Remote execution server (annex K) |
| `crates/arena` | Local world and match loop (annex E) |
| `crates/conformance` | Replays the public corpus of the subject |
| `crates/palestre` | The `palestre` binary |
| `agents/` | Sample agents; their sources are in `crates/arena/tests/agents.rs` |
| `scripts/demo.sh` | Runs all the tests, then the demo match |
| `scripts/get-corpus.sh` | Downloads the subject and its public corpus into `palestre-spec/` |
| `journal/` | Architecture decision records (`D-NNN-*.md`) |

## Commands

```bash
scripts/demo.sh         # all the tests, then the demo match
scripts/get-corpus.sh   # needed once before `cargo test`; demo.sh does it too

cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
cargo run -p palestre -- run agent.pbc --budget 1000 --mem 3=42 --sense 5=1
cargo run -p palestre -- match agents/idler.pbc agents/harvester.pbc --energy 30 --board-every 10
cargo run -p palestre -- exec --listen 127.0.0.1:9000

# The public corpus, with the number of cases that pass:
cargo test -p conformance -- --nocapture
# Other cases, or a single one:
PALESTRE_CORPUS=path/to/cases cargo test -p conformance -- --nocapture
# The same corpus through the server, with the script of the subject (Python 3.11 or later):
python3 palestre-spec/scripts/demo-exec.py --mode tcp check palestre-spec/corpus
```
