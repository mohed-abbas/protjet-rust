//! `palestre match`, tested through the real binary: what it prints and how it exits.

// Test code (README §3), but clippy.toml only exempts `#[test]` functions, not helpers.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

fn agent(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../agents");
    path.join(name).to_str().unwrap().to_string()
}

/// Writes a file in the tests' own folder, and returns its path.
fn file(name: &str, bytes: &[u8]) -> String {
    let path: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, bytes).unwrap();
    path.to_str().unwrap().to_string()
}

/// Runs `palestre match <args>`: exit code, stdout, stderr.
fn play(args: &[&str]) -> (Option<i32>, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_palestre"))
        .arg("match")
        .args(args)
        .output()
        .unwrap();
    (
        output.status.code(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn plays_the_demo_match_the_same_way_every_time() {
    let (idler, harvester) = (agent("idler.pbc"), agent("harvester.pbc"));
    let args = [&idler, &harvester, "--energy", "30", "--board-every", "10"];
    let (code, report, errors) = play(&args);
    assert_eq!((code, errors.as_str()), (Some(0), ""));
    assert!(report.contains("  30 A | gas     0 | no action      | at  1,1  | energy    0"));
    assert!(report.contains("end after turn 30\n"), "{report}");
    assert!(report.ends_with("winner: B\n"), "{report}");
    // The start, turns 10 and 20, and the end.
    assert_eq!(report.matches("\n##############\n#").count(), 4);
    assert_eq!(play(&args).1, report);
}

#[test]
fn quiet_prints_only_the_start_and_the_end() {
    let idler = agent("idler.pbc");
    let (code, report, _) = play(&[&idler, &idler, "--turns", "3", "--quiet"]);
    assert_eq!(code, Some(0));
    assert!(!report.contains(" | gas"), "{report}");
    assert!(report.contains("end after turn 3\n"));
    assert!(report.ends_with("winner: none, it is a draw\n"));
}

#[test]
fn shows_a_fault_as_an_undone_turn() {
    // PUSHI16 1, ACT MOVE, DROP, DROP: the move succeeds, then the stack is empty.
    let code = [0x02, 0, 1, 0x61, 0, 0x03, 0x03];
    let mut bytes = b"PBC1\x01\x00\x00\x00\x00\x00\x00\x07".to_vec();
    bytes.extend(code);
    let faulty = file("faulty.pbc", &bytes);
    let map = file("small.map", b"A..B\n");
    let (exit, report, _) = play(&[&faulty, &faulty, "--map", &map, "--turns", "1"]);
    assert_eq!(exit, Some(0));
    let line = "   1 A | gas    15 | MOVE 1 ok      | at  0,0  | energy   99 | carried   0 \
                | StackUnderflow, turn undone\n";
    assert!(report.contains(line), "{report}");
}

#[test]
fn a_match_that_cannot_start_exits_with_2() {
    let idler = agent("idler.pbc");
    let bad_program = file("bad.pbc", b"PBC2");
    let bad_map = file("bad.map", b"A.?B\n");
    for (args, reason) in [
        (vec![&*idler, "missing.pbc"], "cannot read missing.pbc"),
        (vec![&*idler, &*bad_program], "BadHeader"),
        (vec![&*idler, &*idler, "--map", "no.map"], "cannot read"),
        (
            vec![&*idler, &*idler, "--map", &*bad_map],
            "unknown character '?'",
        ),
        (vec![&*idler, &*idler, "--energy", "0"], "--energy"),
    ] {
        let (code, report, errors) = play(&args);
        assert_eq!((code, report.as_str()), (Some(2), ""), "{args:?}");
        assert!(errors.contains(reason), "{args:?}: {errors}");
    }
}
