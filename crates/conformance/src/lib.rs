//! Replays the test cases of the subject (`palestre-spec/corpus/`) against [`pbc`] and
//! [`vm`]. `corpus/FORMAT.md` describes the cases.
//!
//! [`find_cases`] lists them and [`check_case`] replays one. The test in
//! `tests/corpus.rs` does it for the whole corpus.
#![forbid(unsafe_code)]

mod expected;
mod input;
mod replay;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

pub use replay::check;

/// Why a case does not pass.
#[derive(Debug, Error)]
pub enum CaseError {
    /// A file of the case cannot be read.
    #[error("cannot read {name}: {source}")]
    Read {
        /// The file.
        name: &'static str,
        /// The reason.
        source: io::Error,
    },
    /// `case.toml` is not written as `FORMAT.md` says.
    #[error("case.toml, line {line}: {reason}")]
    Input {
        /// The line, from 1.
        line: usize,
        /// What is wrong with it.
        reason: &'static str,
    },
    /// `expected.json` is not written as `FORMAT.md` says.
    #[error("expected.json: {0}")]
    Expected(#[from] serde_json::Error),
    /// The files of the case do not go together.
    #[error("the case contradicts itself: {0}")]
    Inconsistent(&'static str),
    /// `expected.json` follows other rules than ours, so comparing means nothing (H.1).
    #[error("cannot compare: the case follows spec {theirs}, this implementation {ours}")]
    Version {
        /// The version of the case.
        theirs: String,
        /// Ours.
        ours: &'static str,
    },
    /// We do not do what the case expects. Only the first difference is reported.
    #[error("clause {clause}, {place}: expected {expected}, got {actual}")]
    Mismatch {
        /// The clause of the spec to read.
        clause: String,
        /// The run and the field that differ.
        place: String,
        /// What the case expects.
        expected: String,
        /// What we did.
        actual: String,
    },
}

/// Every case under `dir`, sorted by path. `dir` can also be a single case.
pub fn find_cases(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut cases = Vec::new();
    let mut to_visit = vec![dir.to_path_buf()];
    while let Some(dir) = to_visit.pop() {
        // Either file is enough: a case that lacks the other one must fail, not vanish.
        if dir.join("case.toml").exists() || dir.join("program.pbc").exists() {
            cases.push(dir);
            continue;
        }
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.is_dir() {
                to_visit.push(path);
            }
        }
    }
    cases.sort();
    Ok(cases)
}

/// Replays the case in the folder `dir`.
pub fn check_case(dir: &Path) -> Result<(), CaseError> {
    let read = |name| fs::read(dir.join(name)).map_err(|source| CaseError::Read { name, source });
    let case = read("case.toml")?;
    let program = read("program.pbc")?;
    let expected = match read("expected.json") {
        Ok(bytes) => Some(bytes),
        // Normal for a program that must not load. `check` refuses it for the others.
        Err(CaseError::Read { source, .. }) if source.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    check(&case, &program, expected.as_deref())
}
