//! `palestre run`, tested through the real binary: what it prints and how it exits.

// Test code (README §3), but clippy.toml only exempts `#[test]` functions, not helpers.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

use pbc::{Instruction as I, encode_all};

/// Writes a `.pbc` file without constants, and returns its path.
fn program(name: &str, code: &[I]) -> PathBuf {
    let code = encode_all(code);
    let mut bytes = b"PBC1\x01\x00\x00\x00".to_vec();
    bytes.extend(u32::try_from(code.len()).unwrap().to_be_bytes());
    bytes.extend(code);
    file(name, &bytes)
}

fn file(name: &str, bytes: &[u8]) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.pbc"));
    std::fs::write(&path, bytes).unwrap();
    path
}

/// Runs `palestre run <path> <options>`: exit code, stdout, stderr.
fn run(path: &Path, options: &[&str]) -> (Option<i32>, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_palestre"))
        .arg("run")
        .arg(path)
        .args(options)
        .output()
        .unwrap();
    (
        output.status.code(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn prints_callbacks_then_the_result() {
    let path = program(
        "everything",
        &[
            I::Sense(5),
            I::Trace,
            I::Rand,
            I::Store(9),
            I::PushI16(1),
            I::Act(0),
            I::Trace,
            I::Load(3),
            I::Trace,
            I::Halt,
        ],
    );
    let options = [
        "--sense",
        "5=8",
        "--rand",
        "-4",
        "--mem",
        "3=42",
        "--act-fails",
    ];
    let (code, stdout, stderr) = run(&path, &options);
    // Gas: 8 + 1 + 5 + 4 + 1 + 12 + 1 + 3 + 1 + 0 (annex D).
    assert_eq!(
        stdout,
        "SENSE 5 -> 8\n\
         RAND -> -4\n\
         ACT MOVE 1 -> failed\n\
         gas_used: 36 of 1000\n\
         fault: none\n\
         act: MOVE 1 -> failed\n\
         trace: [8, 0, 42]\n\
         mem: 3=42 9=-4\n"
    );
    assert_eq!(stderr, "");
    assert_eq!(code, Some(0));
}

#[test]
fn default_answers_are_zero_and_success() {
    let path = program("defaults", &[I::Sense(0), I::Act(1), I::Trace, I::Halt]);
    let (code, stdout, _) = run(&path, &[]);
    assert_eq!(
        stdout,
        "SENSE 0 -> 0\nACT TAKE 0 -> ok\ngas_used: 21 of 1000\nfault: none\n\
         act: TAKE 0 -> ok\ntrace: [1]\nmem: all zero\n"
    );
    assert_eq!(code, Some(0));
}

#[test]
fn a_fault_is_reported_and_exits_with_1() {
    let path = program("underflow", &[I::PushI16(1), I::Add, I::Halt]);
    let (code, stdout, _) = run(&path, &[]);
    assert!(stdout.contains("fault: StackUnderflow\n"), "{stdout}");
    assert_eq!(code, Some(1));

    let path = program("bad_sensor", &[I::Sense(200), I::Halt]);
    let (code, stdout, _) = run(&path, &[]);
    assert!(stdout.contains("SENSE 200 -> BadSensor\n"), "{stdout}");
    assert!(stdout.contains("fault: BadSensor\n"), "{stdout}");
    assert_eq!(code, Some(1));
}

#[test]
fn the_budget_stops_a_loop() {
    let path = program("forever", &[I::JumpDest, I::Jmp(-4)]);
    let (code, stdout, _) = run(&path, &["--budget", "10"]);
    assert!(
        stdout.contains("gas_used: 10 of 10\nfault: OutOfGas\n"),
        "{stdout}"
    );
    assert_eq!(code, Some(1));
}

#[test]
fn refuses_what_it_cannot_run_with_2() {
    let (code, stdout, stderr) = run(&file("not_pbc", b"hello, I am not a program"), &[]);
    assert!(stderr.contains("BadHeader"), "{stderr}");
    assert_eq!((code, stdout.as_str()), (Some(2), ""));

    // One byte over the largest valid file.
    let mut big = b"PBC1\x01\x00\x0F\xFF".to_vec();
    big.resize(8 + 8 * 4095, 0);
    big.extend(65_535u32.to_be_bytes());
    big.resize(pbc::MAX_FILE_LEN + 1, 0);
    let (code, _, stderr) = run(&file("too_long", &big), &[]);
    assert!(stderr.contains("BadHeader"), "{stderr}");
    assert_eq!(code, Some(2));

    let (code, _, stderr) = run(Path::new("no/such/file.pbc"), &[]);
    assert!(stderr.contains("cannot read"), "{stderr}");
    assert_eq!(code, Some(2));

    let path = program("halt", &[I::Halt]);
    for options in [["--budget", "0"], ["--budget", "65536"], ["--mem", "256=1"]] {
        assert_eq!(run(&path, &options).0, Some(2), "{options:?}");
    }
}

#[test]
fn actions_that_always_fail_are_never_ok() {
    // E.4: a direction outside 0..=3, and a negative amount, fail in any world.
    for (k, arg, line) in [
        (0, 4, "ACT MOVE 4 -> failed\n"),
        (0, -1, "ACT MOVE -1 -> failed\n"),
        (2, -1, "ACT DROP -1 -> failed\n"),
        (3, -1, "ACT EAT -1 -> failed\n"),
        (0, 3, "ACT MOVE 3 -> ok\n"),
        (1, -1, "ACT TAKE -1 -> ok\n"),
        (2, 0, "ACT DROP 0 -> ok\n"),
    ] {
        let path = program(
            &format!("act_{k}_{arg}"),
            &[I::PushI16(arg), I::Act(k), I::Halt],
        );
        let (code, stdout, _) = run(&path, &[]);
        assert!(stdout.starts_with(line), "{stdout}");
        assert_eq!(code, Some(0));
    }
}
