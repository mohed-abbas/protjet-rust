//! `palestre match`: a match between two agents, on this machine (SPEC annex E).
//!
//! The same command always prints the same match: `RAND` comes from the seed.

use std::fmt::{self, Write as _};
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use arena::{Agent, AgentTurn, Cell, Map, Match, Outcome, Position, Settings};
use clap::Args;
use vm::Fault;

use crate::common::{COULD_NOT_RUN, load_program, print};

/// What the agents are called on the map and in the report, in the order of their ids.
const NAMES: [char; 2] = ['A', 'B'];

#[derive(Args)]
pub struct MatchArgs {
    /// The `.pbc` file of agent A (id 0), which plays first.
    first: PathBuf,
    /// The `.pbc` file of agent B (id 1).
    second: PathBuf,
    /// The map: `#` wall, `.` empty, `1` to `9` resources, `A` and `B` the agents.
    /// Without it, the demo map.
    #[arg(long)]
    map: Option<PathBuf>,
    /// The last turn of the match.
    #[arg(long, default_value_t = 500, value_parser = clap::value_parser!(u32).range(1..))]
    turns: u32,
    /// The gas budget of each agent, for each turn.
    #[arg(long, default_value_t = 1000, value_parser = clap::value_parser!(u16).range(1..))]
    budget: u16,
    /// The energy of each agent at the start.
    #[arg(long, default_value_t = 100, value_parser = clap::value_parser!(i64).range(1..))]
    energy: i64,
    /// The energy gained per resource eaten.
    #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(i64).range(0..))]
    eat_rate: i64,
    /// The seed of RAND.
    #[arg(long, default_value_t = 0)]
    seed: u64,
    /// Draw the board every N turns, as well as at the start and at the end.
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
    board_every: Option<u32>,
    /// Print only the start and the end of the match, not every turn.
    #[arg(long, conflicts_with = "board_every")]
    quiet: bool,
}

/// Plays the match and prints it. Exits with 0 when the match was played, whoever won,
/// and 2 when it could not be.
pub fn run(args: &MatchArgs) -> ExitCode {
    match play(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(code) => code,
    }
}

fn play(args: &MatchArgs) -> Result<(), ExitCode> {
    let programs = [load_program(&args.first)?, load_program(&args.second)?];
    let settings = Settings {
        gas_budget: args.budget,
        turns_max: args.turns,
        eat_rate: args.eat_rate,
        energy: args.energy,
        seed: args.seed,
    };
    let mut game = Match::new(load_map(args)?, programs, settings);

    print(&format!(
        "A: {}\nB: {}\nat most {} turns, {} gas per turn, {} energy, seed {}\n\n{}\n",
        args.first.display(),
        args.second.display(),
        args.turns,
        args.budget,
        args.energy,
        args.seed,
        Board(&game),
    ))?;

    let mut gas = [0_u64; 2];
    let outcome = loop {
        if let Some(outcome) = game.outcome() {
            break outcome;
        }
        let turns = game.play_turn();
        let mut report = String::new();
        for turn in &turns {
            let id = usize::from(turn.id);
            if let Some(total) = gas.get_mut(id) {
                *total = total.saturating_add(u64::from(turn.result.gas_used));
            }
            // An agent's state only changes in its own turn: this is still what it was
            // when it finished.
            if let (Some(name), Some(agent)) = (NAMES.get(id), game.agents().get(id)) {
                // Writing to a `String` cannot fail.
                let _ = writeln!(report, "{}", Line(game.turn(), *name, turn, agent));
            }
        }
        let due = args
            .board_every
            .is_some_and(|every| game.turn().checked_rem(every) == Some(0));
        if due && game.outcome().is_none() {
            let _ = writeln!(report, "\n{}", Board(&game));
        }
        if !args.quiet {
            print(&report)?;
        }
    };
    print(&summary(&game, gas, outcome))
}

fn load_map(args: &MatchArgs) -> Result<Map, ExitCode> {
    let (name, text) = match &args.map {
        None => ("demo map".to_string(), Map::DEMO.to_string()),
        Some(path) => {
            let text = fs::read_to_string(path).map_err(|error| {
                eprintln!("cannot read {}: {error}", path.display());
                ExitCode::from(COULD_NOT_RUN)
            })?;
            (path.display().to_string(), text)
        }
    };
    Map::parse(&text).map_err(|error| {
        eprintln!("{name}: {error}");
        ExitCode::from(COULD_NOT_RUN)
    })
}

/// The end of the report: the last board, both agents and the winner.
fn summary(game: &Match, gas: [u64; 2], outcome: Outcome) -> String {
    let mut text = format!("\nend after turn {}\n\n{}\n", game.turn(), Board(game));
    for ((name, agent), gas) in NAMES.iter().zip(game.agents()).zip(gas) {
        let state = if agent.alive { "alive" } else { "dead" };
        // Writing to a `String` cannot fail.
        let _ = writeln!(
            text,
            "{name}: carried {}, energy {}, {state}, {gas} gas in total",
            agent.carried, agent.energy
        );
    }
    let winner = match outcome {
        Outcome::Winner(id) => NAMES.get(usize::from(id)),
        Outcome::Draw => None,
    };
    match winner {
        Some(name) => {
            let _ = writeln!(text, "winner: {name}");
        }
        None => text.push_str("winner: none, it is a draw\n"),
    }
    text
}

/// One agent's turn, on one line.
struct Line<'a>(u32, char, &'a AgentTurn, &'a Agent);

impl fmt::Display for Line<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self(turn, name, AgentTurn { result, .. }, agent) = self;
        let action = match &result.act {
            Some(act) => {
                let outcome = if act.ok { "ok" } else { "failed" };
                format!("{} {} {outcome}", act.action.as_str(), act.arg)
            }
            None => "no action".to_string(),
        };
        let Position { x, y } = agent.position;
        write!(
            f,
            "{turn:>4} {name} | gas {:>5} | {action:<14} | at {x:>2},{y:<2} | energy {:>4} | carried {:>3}",
            result.gas_used, agent.energy, agent.carried
        )?;
        if !result.trace.is_empty() {
            write!(f, " | trace {:?}", result.trace)?;
        }
        if let Some(fault) = result.fault {
            write!(f, " | {}, turn undone", Fault::as_str(fault))?;
        }
        if !agent.alive {
            write!(f, " | dies")?;
        }
        Ok(())
    }
}

/// The board, in the format of the maps. `+` is a cell with more than 9 resources, and a
/// living agent hides what it stands on.
struct Board<'a>(&'a Match);

impl fmt::Display for Board<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (y, row) in (0..).zip(self.0.world().rows()) {
            for (x, cell) in (0..).zip(row) {
                let here = Position { x, y };
                let agent = NAMES
                    .iter()
                    .zip(self.0.agents())
                    .find(|(_, agent)| agent.alive && agent.position == here);
                match (agent, cell) {
                    (Some((name, _)), _) => write!(f, "{name}")?,
                    (None, Cell::Wall) => f.write_str("#")?,
                    (None, Cell::Floor(0)) => f.write_str(".")?,
                    (None, Cell::Floor(amount @ 1..=9)) => write!(f, "{amount}")?,
                    (None, Cell::Floor(_)) => f.write_str("+")?,
                }
            }
            writeln!(f)?;
        }
        Ok(())
    }
}
