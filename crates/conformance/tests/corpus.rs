//! Every case of the public corpus must pass.
//!
//! `PALESTRE_CORPUS` replays other cases: a folder of cases or a single one, from the
//! root of the repository.

use std::env;
use std::path::Path;

use conformance::{check_case, find_cases};

#[test]
fn the_corpus_passes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let corpus = env::var_os("PALESTRE_CORPUS").unwrap_or("palestre-spec/corpus".into());
    // An absolute path replaces `root`.
    let cases = find_cases(&root.join(&corpus)).unwrap_or_else(|error| {
        panic!("cannot read {corpus:?}: {error}. To download it: scripts/get-corpus.sh")
    });
    assert!(!cases.is_empty(), "no case in {corpus:?}");

    let mut failures = Vec::new();
    for case in &cases {
        if let Err(error) = check_case(case) {
            let name = case.file_name().unwrap_or_default().to_string_lossy();
            failures.push(format!("{name}: {error}"));
        }
    }
    let passed = cases.len() - failures.len();
    println!("corpus: {passed} of {} cases pass", cases.len());
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}
