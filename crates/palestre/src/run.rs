//! `palestre run`: one turn of one agent, on this machine, without a world.
//!
//! The callbacks get fixed answers chosen on the command line, so the same command always
//! prints the same report. A real world is the arena's job (`palestre match`).

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::fmt::{self, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Args;
use vm::{ActRecord, Action, Fault, Host, MEMORY_CELLS, Memory, SenseAnswer, TurnResult, run_turn};

use crate::common::{load_program, print};

/// The last sensor of E.3. Any other number is `BadSensor`.
const LAST_SENSOR: u8 = 13;

#[derive(Args)]
pub struct RunArgs {
    /// The `.pbc` file to run.
    program: PathBuf,
    /// The gas budget of the turn, from 1 to 65535.
    #[arg(long, default_value_t = 1000, value_parser = clap::value_parser!(u16).range(1..))]
    budget: u16,
    /// Set a memory cell before the turn, for example `3=42`. Repeatable; the others are 0.
    #[arg(long, value_name = "CELL=VALUE", value_parser = numbered)]
    mem: Vec<(u8, i64)>,
    /// Set what a sensor returns, for example `5=1`. Repeatable; sensors 0 to 13 return 0
    /// by default, and the others raise BadSensor.
    #[arg(long, value_name = "K=VALUE", value_parser = numbered)]
    sense: Vec<(u8, i64)>,
    /// What every RAND returns.
    #[arg(
        long,
        value_name = "VALUE",
        default_value_t = 0,
        allow_negative_numbers = true
    )]
    rand: i64,
    /// Make the action fail. By default it succeeds, unless its argument makes it fail in
    /// any world (E.4).
    #[arg(long)]
    act_fails: bool,
}

/// Runs the command. Exits with 0 if the turn reached `HALT`, 1 if it faulted, 2 if it
/// could not run (unreadable file, or a program the loader refuses).
pub fn run(args: RunArgs) -> ExitCode {
    let program = match load_program(&args.program) {
        Ok(program) => program,
        Err(code) => return code,
    };

    let mut mem: Memory = [0; MEMORY_CELLS];
    for &(cell, value) in &args.mem {
        if let Some(slot) = mem.get_mut(usize::from(cell)) {
            *slot = value;
        }
    }
    let mut host = FixedHost {
        sensors: args.sense.into_iter().collect(),
        rand: args.rand,
        act_ok: !args.act_fails,
        calls: Vec::new(),
    };
    // `FixedHost` cannot fail, so there is no error to handle.
    let Ok(turn) = run_turn(&program, &mut mem, args.budget, &mut host);

    let report = Report {
        budget: args.budget,
        calls: &host.calls,
        turn: &turn,
        mem: &mem,
    };
    if let Err(code) = print(&report.to_string()) {
        return code;
    }
    if turn.fault.is_some() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Parses `N=VALUE`, with `N` a cell or sensor number.
fn numbered(text: &str) -> Result<(u8, i64), String> {
    let (number, value) = text
        .split_once('=')
        .ok_or("expected NUMBER=VALUE, for example 3=42")?;
    let number = number
        .parse()
        .map_err(|_| format!("`{number}` is not a number from 0 to 255"))?;
    let value = value
        .parse()
        .map_err(|_| format!("`{value}` is not a 64-bit integer"))?;
    Ok((number, value))
}

/// A callback the program made, with the answer it got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Call {
    Sense(u8, SenseAnswer),
    Act(ActRecord),
    Rand(i64),
}

/// A host that always gives the same answers, and remembers what it was asked.
struct FixedHost {
    sensors: BTreeMap<u8, i64>,
    rand: i64,
    act_ok: bool,
    calls: Vec<Call>,
}

impl Host for FixedHost {
    type Error = Infallible;

    fn sense(&mut self, k: u8) -> Result<SenseAnswer, Infallible> {
        let answer = match self.sensors.get(&k) {
            Some(&value) => SenseAnswer::Value(value),
            None if k <= LAST_SENSOR => SenseAnswer::Value(0),
            None => SenseAnswer::Fault(Fault::BadSensor),
        };
        self.calls.push(Call::Sense(k, answer));
        Ok(answer)
    }

    fn act(&mut self, action: Action, arg: i64) -> Result<bool, Infallible> {
        // These fail in any world (E.4), so they never succeed here either.
        let possible = match action {
            Action::Move => (0..=3).contains(&arg),
            Action::Take => true,
            Action::Drop | Action::Eat => arg >= 0,
        };
        let ok = self.act_ok && possible;
        self.calls.push(Call::Act(ActRecord { action, arg, ok }));
        Ok(ok)
    }

    fn rand(&mut self) -> Result<i64, Infallible> {
        self.calls.push(Call::Rand(self.rand));
        Ok(self.rand)
    }
}

/// What the command prints: the callbacks, then the fields of `RESULT` (K.3).
struct Report<'a> {
    budget: u16,
    calls: &'a [Call],
    turn: &'a TurnResult,
    mem: &'a Memory,
}

impl fmt::Display for Report<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for call in self.calls {
            match call {
                Call::Sense(k, SenseAnswer::Value(value)) => writeln!(f, "SENSE {k} -> {value}")?,
                Call::Sense(k, SenseAnswer::Fault(fault)) => writeln!(f, "SENSE {k} -> {fault}")?,
                Call::Act(record) => writeln!(f, "ACT {}", Act(record))?,
                Call::Rand(value) => writeln!(f, "RAND -> {value}")?,
            }
        }
        writeln!(f, "gas_used: {} of {}", self.turn.gas_used, self.budget)?;
        writeln!(
            f,
            "fault: {}",
            self.turn.fault.map_or("none", Fault::as_str)
        )?;
        match &self.turn.act {
            Some(record) => writeln!(f, "act: {}", Act(record))?,
            None => writeln!(f, "act: none")?,
        }
        writeln!(f, "trace: {:?}", self.turn.trace)?;
        let mut cells = String::new();
        for (cell, value) in self.mem.iter().enumerate().filter(|(_, v)| **v != 0) {
            write!(cells, " {cell}={value}")?;
        }
        if cells.is_empty() {
            cells.push_str(" all zero");
        }
        writeln!(f, "mem:{cells}")
    }
}

/// `MOVE 1 -> ok`.
struct Act<'a>(&'a ActRecord);

impl fmt::Display for Act<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let outcome = if self.0.ok { "ok" } else { "failed" };
        write!(f, "{} {} -> {outcome}", self.0.action.as_str(), self.0.arg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_numbered_values() {
        assert_eq!(numbered("3=42"), Ok((3, 42)));
        assert_eq!(numbered("255=-9223372036854775808"), Ok((255, i64::MIN)));
        for bad in [
            "", "3", "=1", "3=", "256=1", "-1=1", "3=x", "3=1=2", "3 = 1",
        ] {
            assert!(numbered(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn sensors_follow_e3_unless_set() {
        let mut host = FixedHost {
            sensors: BTreeMap::from([(5, 7), (200, 1)]),
            rand: 0,
            act_ok: true,
            calls: Vec::new(),
        };
        assert_eq!(host.sense(5), Ok(SenseAnswer::Value(7)));
        assert_eq!(host.sense(13), Ok(SenseAnswer::Value(0)));
        assert_eq!(host.sense(14), Ok(SenseAnswer::Fault(Fault::BadSensor)));
        assert_eq!(host.sense(200), Ok(SenseAnswer::Value(1)));
        assert_eq!(host.calls.len(), 4);
    }
}
