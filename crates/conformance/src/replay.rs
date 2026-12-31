//! Replays a case, following the steps of `FORMAT.md`.

use std::fmt::Debug;
use std::slice;

use pbc::{LoadError, Program};
use vm::{Action, Host, SenseAnswer, run_turn};

use crate::CaseError;
use crate::expected::{self, Call, Execution};
use crate::input::{Input, Run};

/// Replays a case from the content of its three files. `expected` is `None` when there
/// is no `expected.json`, which is only right for a program that must not load.
pub fn check(case: &[u8], program: &[u8], expected: Option<&[u8]>) -> Result<(), CaseError> {
    let case = std::str::from_utf8(case).map_err(|_| CaseError::Inconsistent("not UTF-8 text"))?;
    let input = Input::parse(case)?;
    // Before running anything: with other rules, a difference means nothing (H.1).
    let expected = expected.map(expected::parse).transpose()?;

    let program = pbc::load(program);
    let load_error = program.as_ref().err().map(|_| LoadError::FAULT_NAME);
    same(&input.load_error.as_deref(), &load_error)
        .map_err(|difference| difference.at(&input, "load_error"))?;

    match (program, expected) {
        (Ok(program), Some(expected)) => {
            if input.runs.is_empty() || input.runs.len() != expected.len() {
                return Err(CaseError::Inconsistent(
                    "case.toml and expected.json need the same number of runs, at least 1",
                ));
            }
            for (index, (run, expected)) in input.runs.iter().zip(&expected).enumerate() {
                check_run(&program, run, expected).map_err(|(field, difference)| {
                    difference.at(&input, &format!("run {}, {field}", index + 1))
                })?;
            }
            Ok(())
        }
        (Err(_), None) if input.runs.is_empty() => Ok(()),
        (Ok(_), None) => Err(CaseError::Inconsistent("expected.json is missing")),
        (Err(_), _) => Err(CaseError::Inconsistent(
            "a program that must not load has no runs",
        )),
    }
}

/// Runs the program once and compares, in the order of `FORMAT.md`: a wrong gas often
/// explains a wrong memory, never the other way round. Stops at the first difference and
/// returns the name of the field.
fn check_run(
    program: &Program,
    run: &Run,
    expected: &Execution,
) -> Result<(), (&'static str, Difference)> {
    let mut mem = run.mem;
    let mut script = Script(expected.calls.iter());
    let turn = run_turn(program, &mut mem, run.budget, &mut script)
        .map_err(|difference| ("calls", difference))?;
    if let Some(call) = script.0.next() {
        let end = match turn.fault {
            Some(fault) => format!("the end of the run ({fault})"),
            None => "the end of the run".to_string(),
        };
        return Err(("calls", Difference(call.to_string(), end)));
    }

    let expected = &expected.result;
    same(&expected.gas_used, &turn.gas_used).map_err(|d| ("gas_used", d))?;
    same(&expected.fault, &turn.fault).map_err(|d| ("fault", d))?;
    same(&expected.act, &turn.act).map_err(|d| ("act", d))?;
    same(&expected.trace, &turn.trace).map_err(|d| ("trace", d))?;
    // Only the cells that differ, as (cell, value): 256 values would be unreadable.
    let cells = || (0..).zip(expected.mem.iter().zip(&mem));
    let differ = || cells().filter(|(_, (expected, actual))| expected != actual);
    let expected: Vec<(u16, i64)> = differ().map(|(cell, (value, _))| (cell, *value)).collect();
    let actual: Vec<(u16, i64)> = differ().map(|(cell, (_, value))| (cell, *value)).collect();
    same(&expected, &actual).map_err(|d| ("mem", d))
}

/// What was expected, and what came instead.
struct Difference(String, String);

impl Difference {
    fn at(self, input: &Input, place: &str) -> CaseError {
        CaseError::Mismatch {
            clause: input.clause.clone(),
            place: place.to_string(),
            expected: self.0,
            actual: self.1,
        }
    }
}

fn same<T: PartialEq + Debug>(expected: &T, actual: &T) -> Result<(), Difference> {
    if expected == actual {
        Ok(())
    } else {
        Err(Difference(format!("{expected:?}"), format!("{actual:?}")))
    }
}

/// A [`Host`] that checks each question against the expected ones, and gives the answer
/// written next to it. Another question ends the run.
struct Script<'a>(slice::Iter<'a, Call>);

impl Script<'_> {
    /// Checks the question `asked` with `answer`, which gives the answer of the right
    /// call and `None` for another one.
    fn answer<T>(
        &mut self,
        asked: String,
        answer: impl FnOnce(&Call) -> Option<T>,
    ) -> Result<T, Difference> {
        let call = self.0.next();
        call.and_then(answer).ok_or_else(|| {
            let expected = call.map_or("no more calls".to_string(), Call::to_string);
            Difference(expected, asked)
        })
    }
}

impl Host for Script<'_> {
    type Error = Difference;

    fn sense(&mut self, k: u8) -> Result<SenseAnswer, Difference> {
        self.answer(format!("SENSE {k}"), |call| match call {
            Call::Sense(expected, answer) if *expected == k => Some(*answer),
            _ => None,
        })
    }

    fn act(&mut self, action: Action, arg: i64) -> Result<bool, Difference> {
        let asked = format!("ACT {} {arg}", action.as_str());
        self.answer(asked, |call| match call {
            Call::Act(expected) if (expected.action, expected.arg) == (action, arg) => {
                Some(expected.ok)
            }
            _ => None,
        })
    }

    fn rand(&mut self) -> Result<i64, Difference> {
        self.answer("RAND".to_string(), |call| match call {
            Call::Rand(value) => Some(*value),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pbc::{Instruction as I, encode_all};

    const CASE: &str = "clause = \"B.2\"\n[[exec]]\nmem = { 3 = 42 }\n";

    /// Asks the three questions, reads a cell, writes another one, and faults on the last
    /// question.
    const PROGRAM: [I; 11] = [
        I::Sense(6),
        I::Trace,
        I::Rand,
        I::Trace,
        I::PushI16(5),
        I::Act(1),
        I::Store(7),
        I::Load(3),
        I::Trace,
        I::Sense(200),
        I::Halt,
    ];

    fn file(code: &[I]) -> Vec<u8> {
        let code = encode_all(code);
        let mut file = b"PBC1\x01\x00\x00\x00".to_vec();
        file.extend(u32::try_from(code.len()).unwrap().to_be_bytes());
        file.extend(code);
        file
    }

    /// The `expected.json` of `PROGRAM`.
    fn expected() -> String {
        let mut mem = vec!["0"; 256];
        (mem[3], mem[7]) = ("42", "1");
        let calls = [
            r#"{"call": "SENSE", "k": 6, "value": -8}"#,
            r#"{"call": "RAND", "value": 9}"#,
            r#"{"call": "ACT", "kind": "TAKE", "arg": 5, "ok": true}"#,
            r#"{"call": "SENSE", "k": 200, "fault": "BadSensor"}"#,
        ];
        // 2 SENSE at 8, 3 TRACE at 1, RAND 5, PUSHI16 1, ACT 12, STORE 4, LOAD 3 (B.3).
        let result = r#""gas_used": 44, "fault": "BadSensor", "act": {"kind": "TAKE", "arg": 5, "ok": true}, "trace": [-8, 9, 42]"#;
        format!(
            r#"{{"spec_version": "1.9.4", "executions": [{{"calls": [{}], "result": {{"mem": [{}], {result}}}}}]}}"#,
            calls.join(", "),
            mem.join(", ")
        )
    }

    fn replay(code: &[I], case: &str, expected: Option<&str>) -> Result<(), String> {
        check(case.as_bytes(), &file(code), expected.map(str::as_bytes))
            .map_err(|error| error.to_string())
    }

    #[test]
    fn a_right_case_passes() {
        replay(&PROGRAM, CASE, Some(&expected())).unwrap();
    }

    /// Changes one thing in a right `expected.json`, and checks what is reported.
    #[test]
    fn each_difference_is_reported() {
        let rand = r#"{"call": "RAND", "value": 9}, "#;
        for (from, to, error) in [
            (
                r#""k": 6"#,
                r#""k": 4"#,
                "calls: expected SENSE 4, got SENSE 6",
            ),
            (rand, "", "calls: expected ACT TAKE 5, got RAND"),
            (
                rand,
                &rand.repeat(2),
                "calls: expected RAND, got ACT TAKE 5",
            ),
            (
                r#""arg": 5"#,
                r#""arg": 4"#,
                "calls: expected ACT TAKE 4, got ACT TAKE 5",
            ),
            (
                r#""TAKE""#,
                r#""DROP""#,
                "calls: expected ACT DROP 5, got ACT TAKE 5",
            ),
            // Too few calls, then too many.
            (
                r#", {"call": "SENSE", "k": 200, "fault": "BadSensor"}"#,
                "",
                "calls: expected no more calls, got SENSE 200",
            ),
            (
                r#""BadSensor"}"#,
                r#""BadSensor"}, {"call": "RAND", "value": 0}"#,
                "calls: expected RAND, got the end of the run (BadSensor)",
            ),
            (
                r#""gas_used": 44"#,
                r#""gas_used": 45"#,
                "gas_used: expected 45, got 44",
            ),
            (
                r#""fault": "BadSensor","#,
                r#""fault": null,"#,
                "fault: expected None, got Some(BadSensor)",
            ),
            ("9, 42]", "9]", "trace: expected [-8, 9], got [-8, 9, 42]"),
            (
                "42, 0, 0, 0, 1,",
                "42, 5, 0, 0, 0,",
                "mem: expected [(4, 5), (7, 0)], got [(4, 0), (7, 1)]",
            ),
        ] {
            let changed = expected().replacen(from, to, 1);
            assert_ne!(changed, expected(), "{from}");
            let error = Err(format!("clause B.2, run 1, {error}"));
            assert_eq!(replay(&PROGRAM, CASE, Some(&changed)), error);
        }
        let changed = expected().replace(r#""ok": true}, "trace""#, r#""ok": false}, "trace""#);
        let error = replay(&PROGRAM, CASE, Some(&changed)).unwrap_err();
        assert!(error.starts_with("clause B.2, run 1, act: "), "{error}");
    }

    #[test]
    fn the_starting_memory_and_budget_are_used() {
        let case = CASE.replace("42", "41");
        let error = "clause B.2, run 1, trace: expected [-8, 9, 42], got [-8, 9, 41]";
        let result = replay(&PROGRAM, &case, Some(&expected()));
        assert_eq!(result, Err(error.to_string()));

        let case = format!("{CASE}budget = 20\n");
        let error = replay(&PROGRAM, &case, Some(&expected())).unwrap_err();
        assert!(error.contains("(OutOfGas)"), "{error}");
    }

    #[test]
    fn refuses_to_compare_other_versions() {
        for theirs in ["1.8.0", "2.0.0", "1.90.0", "1"] {
            // Other rules can also come with another shape.
            let json = format!(r#"{{"spec_version": "{theirs}", "runs": 3}}"#);
            let error = replay(&PROGRAM, CASE, Some(&json)).unwrap_err();
            let ours = pbc::SPEC_VERSION;
            let expected = format!("follows spec {theirs}, this implementation {ours}");
            assert!(error.ends_with(&expected), "{error}");
        }
    }

    #[test]
    fn a_program_that_must_not_load() {
        let case = b"clause = \"A.1\"\nload_error = \"BadHeader\"\n";
        check(case, b"PBC2", None).unwrap();

        let error = |result: Result<(), CaseError>| result.unwrap_err().to_string();
        assert_eq!(
            error(check(case, &file(&[I::Halt]), None)),
            "clause A.1, load_error: expected Some(\"BadHeader\"), got None"
        );
        assert_eq!(
            error(check(CASE.as_bytes(), b"PBC2", Some(expected().as_bytes()))),
            "clause B.2, load_error: expected None, got Some(\"BadHeader\")"
        );
    }

    #[test]
    fn refuses_a_case_whose_files_do_not_go_together() {
        let json = expected();
        let refused = |code: &[I], case: &str, expected: Option<&str>| {
            let error = replay(code, case, expected).unwrap_err();
            assert!(error.starts_with("the case contradicts itself"), "{error}");
        };
        refused(&PROGRAM, CASE, None);
        refused(&PROGRAM, "clause = \"B.2\"", Some(&json));
        refused(&PROGRAM, &format!("{CASE}[[exec]]\n"), Some(&json));
        let empty = r#"{"spec_version": "1.9.0", "executions": []}"#;
        refused(&PROGRAM, "clause = \"B.2\"", Some(empty));
    }

    #[test]
    fn refuses_a_malformed_expected_json() {
        for (from, to) in [
            (r#""value": -8"#, r#""value": -8, "fault": "BadSensor""#),
            (r#", "value": -8"#, ""),
            (r#""BadSensor"}"#, r#""badsensor"}"#),
            (r#""TAKE""#, r#""take""#),
            (r#""gas_used": 44, "#, ""),
            (r#""gas_used": 44"#, r#""gas_used": 44, "gas": 44"#),
            ("[0, 0, 0, 42,", "[0, 0, 42,"),
        ] {
            let changed = expected().replacen(from, to, 1);
            assert_ne!(changed, expected(), "{from}");
            let error = replay(&PROGRAM, CASE, Some(&changed)).unwrap_err();
            assert!(error.starts_with("expected.json: "), "{error}");
        }
    }
}
