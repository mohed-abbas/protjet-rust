//! What `run` and `match` share: reading files, printing a report and printing errors.

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::ExitCode;

use pbc::Program;

/// The exit code when a file is unreadable or refused, or when the report cannot be
/// written. The same as clap's usage errors, so that `1` always means "the turn ran and
/// faulted".
pub const COULD_NOT_RUN: u8 = 2;

/// Loads the program at `path`. On failure, explains why and returns the exit code.
pub fn load_program(path: &Path) -> Result<Program, ExitCode> {
    let bytes = read_up_to(path, pbc::MAX_FILE_LEN)
        .map_err(|error| fail(format_args!("cannot read {}: {error}", path.display())))?;
    pbc::load(&bytes).map_err(|error| {
        fail(format_args!(
            "{}: {}: {error}",
            path.display(),
            pbc::LoadError::FAULT_NAME
        ))
    })
}

/// Reads at most one byte more than `max`, the size of the largest valid file: enough to
/// refuse a longer one, without reading it whole.
pub fn read_up_to(path: &Path, max: usize) -> io::Result<Vec<u8>> {
    let limit = u64::try_from(max).unwrap_or(u64::MAX).saturating_add(1);
    let mut bytes = Vec::new();
    File::open(path)?.take(limit).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Prints `report`, and returns whether somebody still reads: `false` once the reader has
/// gone (`palestre match … | head`). Not `println!`, which panics in that case.
pub fn print(report: &str) -> Result<bool, ExitCode> {
    match io::stdout().write_all(report.as_bytes()) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(false),
        Err(error) => Err(fail(format_args!("cannot write the report: {error}"))),
    }
}

/// Prints an error and returns the exit code to use. Not `eprintln!`, which panics when
/// stderr cannot be written.
pub fn fail(message: fmt::Arguments) -> ExitCode {
    // If this fails too, nobody can be told: the exit code remains.
    let _ = writeln!(io::stderr(), "{message}");
    ExitCode::from(COULD_NOT_RUN)
}
