//! `palestre match`, tested through the real binary: what it prints and how it exits.

// Test code (README §3), but clippy.toml only exempts `#[test]` functions, not helpers.
#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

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
    let start = "map: the demo map\n\
        at most 500 turns, 1000 gas per turn, 30 energy, eat rate 10, seed 0, spec 1.9.0\n\n\
        ##############\n\
        #A..2....3...#\n";
    assert!(report.contains(start), "{report}");
    // The idler is dead: it is no longer on the board.
    let end = "| energy    0 | carried   0 | dies\n  \
        30 B | gas    36 | EAT 1 ok       | at  5,6  | energy   17 | carried   6\n\n\
        end after turn 30\n\n\
        ##############\n\
        #...2........#\n\
        #.#....##....#\n\
        #..3.2.......#\n\
        #.......2.3..#\n\
        #.5..##....#.#\n\
        #...3B.......#\n\
        ##############\n\n\
        A: carried 0, energy 0, dead, 0 gas in total\n\
        B: carried 6, energy 17, alive, 3222 gas in total\n\
        winner: B\n";
    assert!(report.ends_with(end), "{report}");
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
fn the_options_change_the_match() {
    let (idler, harvester) = (agent("idler.pbc"), agent("harvester.pbc"));
    let with = |options: &[&str]| {
        let mut args = vec![&*idler, &*harvester, "--energy", "30"];
        args.extend(options);
        play(&args).1
    };
    // Eating gives nothing: the harvester dies first.
    assert!(with(&["--eat-rate", "0"]).ends_with("winner: A\n"));
    assert!(with(&["--budget", "9"]).contains(" B | gas     9 | no action      |"));
    // The same start, but another walk.
    let walk = |seed| {
        let report = with(&["--seed", seed]);
        report.split_once("   1 A").unwrap().1.to_string()
    };
    assert_ne!(walk("1"), walk("2"));
}

#[test]
fn a_death_shows_what_is_dropped() {
    // Turn 1: move east. Then take, every turn.
    let code = [
        0x60, 5, 0x02, 0, 1, 0x20, 0x41, 0, 6, // unless SENSE 5 == 1, jump to TAKE
        0x02, 0, 1, 0x61, 0, 0x00, // MOVE 1, HALT
        0x43, 0x02, 0, 0, 0x61, 1, 0x00, // TAKE, HALT
    ];
    let mut bytes = b"PBC1\x01\x00\x00\x00\x00\x00\x00\x16".to_vec();
    bytes.extend(code);
    let taker = file("taker.pbc", &bytes);
    let map = file("nine.map", b"A9#B\n");
    let (_, report, _) = play(&[&taker, &agent("idler.pbc"), "--map", &map, "--energy", "4"]);
    let line = "   3 A | gas    27 | TAKE 0 ok      | at  1,0  | energy    0 | carried   0 \
                | dies, drops 9\n";
    assert!(report.contains(line), "{report}");
}

#[test]
fn stops_when_nobody_reads_any_more() {
    let idler = agent("idler.pbc");
    let mut child = Command::new(env!("CARGO_BIN_EXE_palestre"))
        .args(["match", &idler, &idler, "--turns", "4294967295"])
        .args(["--energy", "9223372036854775807"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut first = String::new();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    stdout.read_line(&mut first).unwrap();
    assert!(first.starts_with("A: "));
    drop(stdout);

    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if start.elapsed() > Duration::from_secs(10) {
            child.kill().unwrap();
            break None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(status.map(|status| status.code()), Some(Some(0)));
}

/// `/dev/full` refuses every write.
#[cfg(target_os = "linux")]
#[test]
fn an_error_that_cannot_be_printed_is_not_a_panic() {
    let full = || std::fs::File::options().write(true).open("/dev/full");
    let idler = agent("idler.pbc");
    for second in ["missing.pbc", &idler] {
        let status = Command::new(env!("CARGO_BIN_EXE_palestre"))
            .args(["match", &idler, second])
            .stdout(full().unwrap())
            .stderr(full().unwrap())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(2), "{second}");
    }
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
    let huge_map = file("huge.map", &[b'.'; 70_000]);
    let binary_map = file("binary.map", b"A\xFFB\n");
    for (args, reason) in [
        (vec![&*idler, "missing.pbc"], "cannot read missing.pbc"),
        (vec![&*idler, &*bad_program], "BadHeader"),
        (vec![&*idler, &*idler, "--map", "no.map"], "cannot read"),
        (
            vec![&*idler, &*idler, "--map", &*bad_map],
            "unknown character '?'",
        ),
        (
            vec![&*idler, &*idler, "--map", &*huge_map],
            "larger than 64 by 64",
        ),
        (vec![&*idler, &*idler, "--map", &*binary_map], "not UTF-8"),
        (vec![&*idler, &*idler, "--energy", "0"], "0 is not in 1.."),
        (vec![&*idler, &*idler, "--energy", "-5"], "-5 is not in 1.."),
    ] {
        let (code, report, errors) = play(&args);
        assert_eq!((code, report.as_str()), (Some(2), ""), "{args:?}");
        assert!(errors.contains(reason), "{args:?}: {errors}");
    }
}
