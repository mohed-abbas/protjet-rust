//! What `run` and `match` share: reading a program and printing a report.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::ExitCode;

use pbc::Program;

/// The exit code when nothing could be played: an unreadable or refused file. The same as
/// clap's usage errors.
pub const COULD_NOT_RUN: u8 = 2;

/// Loads the program at `path`. On failure, explains why and returns the exit code.
pub fn load_program(path: &Path) -> Result<Program, ExitCode> {
    let bytes = read_program(path).map_err(|error| {
        eprintln!("cannot read {}: {error}", path.display());
        ExitCode::from(COULD_NOT_RUN)
    })?;
    pbc::load(&bytes).map_err(|error| {
        eprintln!(
            "{}: {}: {error}",
            path.display(),
            pbc::LoadError::FAULT_NAME
        );
        ExitCode::from(COULD_NOT_RUN)
    })
}

/// Reads at most one byte more than the largest valid file: enough for the loader to
/// refuse a longer one, without reading it whole.
fn read_program(path: &Path) -> io::Result<Vec<u8>> {
    let limit = u64::try_from(pbc::MAX_FILE_LEN)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let mut bytes = Vec::new();
    File::open(path)?.take(limit).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Prints `report`. Not `println!`, which panics when the reader goes away
/// (`palestre run … | head`).
pub fn print(report: &str) -> Result<(), ExitCode> {
    match io::stdout().write_all(report.as_bytes()) {
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => {
            eprintln!("cannot write the report: {error}");
            Err(ExitCode::from(COULD_NOT_RUN))
        }
        _ => Ok(()),
    }
}
