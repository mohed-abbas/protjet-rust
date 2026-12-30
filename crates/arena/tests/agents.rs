//! The sources of the agents in `agents/`, and matches between them (journal D-012).
//!
//! After changing an agent, write its `.pbc` file again with:
//! `WRITE_AGENTS=1 cargo test -p arena --test agents`

// Test code (README §3), but clippy.toml only exempts `#[test]` functions, not helpers.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::path::{Path, PathBuf};

use arena::{Map, Match, Outcome, Position, Settings};
use pbc::{Instruction as I, Program, encode_all};
use vm::{Action, verify};

/// A line of an agent's source: an instruction, a label, or a jump to a label.
enum Line {
    Do(I),
    /// A `JUMPDEST` with a name.
    At(&'static str),
    Jmp(&'static str),
    Jz(&'static str),
    Jnz(&'static str),
}

use Line::{At, Do, Jmp, Jnz, Jz};

/// The code of `lines`. Jumps are relative to the instruction that follows them (B.4).
fn assemble(lines: &[Line]) -> Vec<u8> {
    let size = |line: &Line| match line {
        Do(instruction) => instruction.size(),
        At(_) => I::JumpDest.size(),
        Jmp(_) | Jz(_) | Jnz(_) => I::Jmp(0).size(),
    };
    let address_of = |label: &str| {
        let position = lines
            .iter()
            .position(|line| matches!(line, At(name) if *name == label))
            .unwrap_or_else(|| panic!("no label {label}"));
        lines.iter().take(position).map(size).sum::<usize>()
    };
    let mut next = 0;
    let mut code = Vec::new();
    for line in lines {
        next += size(line);
        let to = |label: &str| {
            let [target, next] = [address_of(label), next].map(|at| i32::try_from(at).unwrap());
            i16::try_from(target - next).unwrap()
        };
        code.push(match line {
            Do(instruction) => *instruction,
            At(_) => I::JumpDest,
            Jmp(label) => I::Jmp(to(label)),
            Jz(label) => I::Jz(to(label)),
            Jnz(label) => I::Jnz(to(label)),
        });
    }
    encode_all(&code)
}

/// The bytes of a `.pbc` file without constants (A.1).
fn file(lines: &[Line]) -> Vec<u8> {
    let code = assemble(lines);
    let mut bytes = b"PBC1\x01\x00\x00\x00".to_vec();
    bytes.extend(u32::try_from(code.len()).unwrap().to_be_bytes());
    bytes.extend(code);
    bytes
}

/// Does nothing, until it runs out of energy.
fn idler() -> Vec<u8> {
    file(&[Do(I::Halt)])
}

/// Eats when it is hungry, takes what it stands on, goes to a neighbouring resource, and
/// otherwise walks straight on, turning at walls and sometimes at random.
///
/// Memory: `mem[0]` the direction it walks in, kept between turns; `mem[1]` the blocked
/// neighbours; `mem[2]` the free neighbours with resources.
fn harvester() -> Vec<u8> {
    const HEADING: u8 = 0;
    const BLOCKED: u8 = 1;
    const TARGETS: u8 = 2;
    const HUNGRY: i16 = 10;
    file(&[
        // If energy < HUNGRY and something is carried: eat one.
        Do(I::Sense(2)),
        Do(I::PushI16(HUNGRY)),
        Do(I::Lt),
        Jz("take"),
        Do(I::Sense(3)),
        Jz("take"),
        Do(I::PushI16(1)),
        Do(I::Act(3)),
        Do(I::Halt),
        // If there are resources here: take them.
        At("take"),
        Do(I::Sense(4)),
        Jz("look"),
        Do(I::PushI16(0)),
        Do(I::Act(1)),
        Do(I::Halt),
        // Look around. If every neighbour is blocked, wait.
        At("look"),
        Do(I::Sense(8)),
        Do(I::Sense(13)),
        Do(I::Or),
        Do(I::Dup),
        Do(I::Store(BLOCKED)),
        Do(I::PushI16(15)),
        Do(I::Eq),
        Jnz("wait"),
        Do(I::Sense(9)),
        Do(I::Load(BLOCKED)),
        Do(I::BNot),
        Do(I::And),
        Do(I::Dup),
        Do(I::Store(TARGETS)),
        Jz("walk"),
        // Go to the first neighbour with resources. The stack holds the direction.
        Do(I::PushI16(0)),
        At("next target"),
        Do(I::Dup),
        Do(I::PushI16(1)),
        Do(I::Swap),
        Do(I::Shl),
        Do(I::Load(TARGETS)),
        Do(I::And),
        Jnz("go"),
        Do(I::PushI16(1)),
        Do(I::Add),
        Jmp("next target"),
        // One time in eight, pick a new direction.
        At("walk"),
        Do(I::Rand),
        Do(I::PushI16(7)),
        Do(I::And),
        Jnz("straight on"),
        Do(I::Rand),
        Do(I::PushI16(3)),
        Do(I::And),
        Do(I::Store(HEADING)),
        // Walk on, or turn until the way is free. The stack holds the direction.
        At("straight on"),
        Do(I::Load(HEADING)),
        At("next heading"),
        Do(I::Dup),
        Do(I::PushI16(1)),
        Do(I::Swap),
        Do(I::Shl),
        Do(I::Load(BLOCKED)),
        Do(I::And),
        Jz("go"),
        Do(I::PushI16(1)),
        Do(I::Add),
        Do(I::PushI16(3)),
        Do(I::And),
        Jmp("next heading"),
        // Move in the direction on the stack, and remember it.
        At("go"),
        Do(I::Dup),
        Do(I::Store(HEADING)),
        Do(I::Act(0)),
        At("wait"),
        Do(I::Halt),
    ])
}

fn agents() -> [(&'static str, Vec<u8>); 2] {
    [("idler.pbc", idler()), ("harvester.pbc", harvester())]
}

fn path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../agents")
        .join(name)
}

#[test]
fn the_files_match_their_sources() {
    let write = std::env::var_os("WRITE_AGENTS").is_some();
    for (name, bytes) in agents() {
        if write {
            std::fs::write(path(name), &bytes).unwrap();
        }
        assert_eq!(std::fs::read(path(name)).unwrap(), bytes, "{name}");
    }
}

#[test]
fn the_static_verifier_accepts_the_agents() {
    for (name, bytes) in agents() {
        let program = pbc::load(&bytes).unwrap();
        assert!(verify(&program).is_ok(), "{name}");
    }
}

fn game(programs: [Vec<u8>; 2], settings: Settings) -> Match {
    let programs: [Program; 2] = programs.map(|bytes| pbc::load(&bytes).unwrap());
    Match::new(Map::parse(Map::DEMO).unwrap(), programs, settings)
}

#[test]
fn the_harvester_beats_the_idler_for_every_seed() {
    let mut endings = std::collections::BTreeSet::new();
    for seed in 0..100 {
        let settings = Settings {
            seed,
            ..Settings::default()
        };
        let mut game = game([idler(), harvester()], settings);
        let mut harvested = false;
        while game.outcome().is_none() {
            for turn in game.play_turn() {
                assert_eq!(turn.result.fault, None, "seed {seed}");
                // It looks before it moves, so no move ever fails.
                if let Some(act) = turn.result.act {
                    assert!(act.ok, "seed {seed}: {act:?}");
                    harvested |= act.action == Action::Take;
                }
            }
        }
        // The idler loses one energy per turn and dies on turn 100.
        assert_eq!(game.turn(), 100);
        assert_eq!(game.outcome(), Some(Outcome::Winner(1)));
        assert!(harvested, "seed {seed}");
        let harvester = &game.agents()[1];
        let Position { x, y } = harvester.position;
        endings.insert((x, y, harvester.energy, harvester.carried));
    }
    assert!(endings.len() > 50, "the seeds must give different matches");
}

#[test]
fn two_harvesters_move_take_and_eat_without_faulting() {
    let mut seen = Vec::new();
    for seed in 0..100 {
        let settings = Settings {
            energy: 20,
            seed,
            ..Settings::default()
        };
        let mut game = game([harvester(), harvester()], settings);
        while game.outcome().is_none() {
            for turn in game.play_turn() {
                assert_eq!(turn.result.fault, None, "seed {seed}");
                seen.extend(turn.result.act.map(|act| act.action));
            }
        }
    }
    for action in [Action::Move, Action::Take, Action::Eat] {
        assert!(seen.contains(&action), "{action:?}");
    }
}
