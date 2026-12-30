//! The match: turns, undoing of faulted turns, deaths and the winner (E.2, E.5).

use pbc::Program;
use vm::{MEMORY_CELLS, Memory, TurnResult, run_turn};

use crate::host::ArenaHost;
use crate::random::Random;
use crate::world::{Map, Position, World};

/// The two agents' identifiers, in the order they play (E.2).
pub const IDS: [u8; 2] = [0, 1];

/// What the spec leaves open or lets us change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Gas per agent and per turn (D.1).
    pub gas_budget: u16,
    /// The last turn of the match (E.5).
    pub turns_max: u32,
    /// Energy gained per resource eaten (E.4).
    pub eat_rate: i64,
    /// Energy of each agent at the start. The spec gives no value. At 0 or less, both
    /// agents are dead before the first turn. It wraps, like all arithmetic (section 0).
    pub energy: i64,
    /// The seed of `RAND`.
    pub seed: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            gas_budget: 1000,
            turns_max: 500,
            eat_rate: 10,
            energy: 100,
            seed: 0,
        }
    }
}

/// One agent's state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Agent {
    /// Where it is. A dead agent keeps its last position.
    pub position: Position,
    /// It dies when this reaches 0.
    pub energy: i64,
    /// Resources picked up and not yet eaten or dropped: the score.
    pub carried: i64,
    /// Whether it still plays.
    pub alive: bool,
    /// Its memory, kept from one turn to the next (B.1).
    pub memory: Memory,
}

/// Everything a turn can change, and that a fault undoes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct State {
    world: World,
    agents: [Agent; 2],
    random: Random,
}

impl State {
    /// Agent `id`, the other one, the board and the random numbers.
    fn seen_by(&mut self, id: u8) -> (&mut Agent, &mut Agent, &mut World, &mut Random) {
        let [first, second] = &mut self.agents;
        let (me, other) = if id == 0 {
            (first, second)
        } else {
            (second, first)
        };
        (me, other, &mut self.world, &mut self.random)
    }
}

/// What one agent did in one turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentTurn {
    /// The agent that played.
    pub id: u8,
    /// Gas, fault, action and trace. After a fault, the action is still the one the agent
    /// attempted, although its effects were undone (E.2).
    pub result: TurnResult,
    /// `Some` if the agent died at the end of this turn, with the resources it left on
    /// its cell (E.2, step 6).
    pub died: Option<i64>,
}

/// How a match ended (E.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// This agent won.
    Winner(u8),
    /// Same resources, same energy.
    Draw,
}

/// A match between two programs.
#[derive(Debug, Clone)]
pub struct Match {
    programs: [Program; 2],
    settings: Settings,
    state: State,
    /// The last turn played, 0 before the first.
    turn: u32,
}

impl Match {
    /// A match ready for its first turn. The first program plays from `A`, with the
    /// identifier 0.
    pub fn new(map: Map, programs: [Program; 2], settings: Settings) -> Self {
        let agents = map.starts.map(|position| Agent {
            position,
            energy: settings.energy,
            carried: 0,
            alive: settings.energy > 0,
            memory: [0; MEMORY_CELLS],
        });
        Self {
            programs,
            state: State {
                world: map.world,
                agents,
                random: Random::new(settings.seed),
            },
            settings,
            turn: 0,
        }
    }

    /// The board.
    pub fn world(&self) -> &World {
        &self.state.world
    }

    /// The agents, in the order of [`IDS`].
    pub fn agents(&self) -> &[Agent; 2] {
        &self.state.agents
    }

    /// The last turn played, 0 before the first.
    pub fn turn(&self) -> u32 {
        self.turn
    }

    /// The result, or `None` while the match goes on (E.5). It ends at `turns_max`, or
    /// when at most one agent is alive.
    pub fn outcome(&self) -> Option<Outcome> {
        let [first, second] = &self.state.agents;
        if self.turn < self.settings.turns_max && first.alive && second.alive {
            return None;
        }
        let score = |agent: &Agent| (agent.carried, agent.energy);
        Some(match score(first).cmp(&score(second)) {
            std::cmp::Ordering::Greater => Outcome::Winner(0),
            std::cmp::Ordering::Less => Outcome::Winner(1),
            std::cmp::Ordering::Equal => Outcome::Draw,
        })
    }

    /// Plays one turn: every living agent, lowest identifier first. The turn is always
    /// played whole, even if the first agent dies (E.5). Does nothing once the match is
    /// over.
    pub fn play_turn(&mut self) -> Vec<AgentTurn> {
        if self.outcome().is_some() {
            return Vec::new();
        }
        self.turn = self.turn.saturating_add(1);
        IDS.into_iter()
            .filter_map(|id| self.play_agent(id))
            .collect()
    }

    /// The six steps of E.2 for one agent, or `None` if it is dead.
    fn play_agent(&mut self, id: u8) -> Option<AgentTurn> {
        // Step 1: the turn works on a copy, and the original is the snapshot.
        let mut next = self.state.clone();
        let (me, other, world, random) = next.seen_by(id);
        if !me.alive {
            return None;
        }
        // Steps 2 and 3. `run_turn` starts from empty stacks and `pc = 0`.
        let [first, second] = &self.programs;
        let program = if id == 0 { first } else { second };
        let mut memory = me.memory;
        let mut host = ArenaHost {
            id,
            me: &mut *me,
            other,
            world,
            random,
            turn: self.turn,
            settings: &self.settings,
        };
        // This host cannot fail, so there is no error to handle.
        let Ok(result) = run_turn(program, &mut memory, self.settings.gas_budget, &mut host);

        // Step 4: the copy becomes the state, unless the turn faulted.
        if result.fault.is_none() {
            me.memory = memory;
            self.state = next;
        }
        // Steps 5 and 6, faulted or not.
        let (me, _, world, _) = self.state.seen_by(id);
        me.energy = me.energy.wrapping_sub(1);
        let mut died = None;
        if me.energy <= 0 {
            me.alive = false;
            let dropped = std::mem::take(&mut me.carried);
            world.put(me.position, dropped);
            died = Some(dropped);
        }
        Some(AgentTurn { id, result, died })
    }
}

#[cfg(test)]
mod tests {
    use pbc::{Instruction as I, encode_all};
    use vm::{ActRecord, Action, Fault};

    use super::*;
    use crate::world::Cell;

    const IDLE: &[I] = &[I::Halt];

    fn program(code: &[I]) -> Program {
        Program::from_parts(Vec::new(), encode_all(code)).unwrap()
    }

    fn game(map: &str, first: &[I], second: &[I], settings: Settings) -> Match {
        let programs = [program(first), program(second)];
        Match::new(Map::parse(map).unwrap(), programs, settings)
    }

    fn energy(energy: i64) -> Settings {
        Settings {
            energy,
            ..Settings::default()
        }
    }

    fn xy(agent: &Agent) -> (i64, i64) {
        (agent.position.x, agent.position.y)
    }

    #[test]
    fn a_turn_costs_one_energy_and_a_move_one_more() {
        let east = [I::PushI16(1), I::Act(0), I::Halt];
        let mut game = game("A..B", &east, IDLE, energy(10));
        let turns = game.play_turn();
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[0].result.gas_used, 13);
        let [first, second] = game.agents();
        assert_eq!((xy(first), first.energy), ((1, 0), 8));
        assert_eq!((xy(second), second.energy), ((3, 0), 9));
    }

    #[test]
    fn agents_play_in_the_order_of_their_ids() {
        // Both want the middle cell: agent 0 gets it.
        let east = [I::PushI16(1), I::Act(0), I::Halt];
        let west = [I::PushI16(3), I::Act(0), I::Halt];
        let mut game = game("A.B", &east, &west, energy(10));
        let ok: Vec<bool> = game
            .play_turn()
            .iter()
            .map(|turn| turn.result.act.unwrap().ok)
            .collect();
        assert_eq!(ok, [true, false]);
        assert_eq!(xy(&game.agents()[0]), (1, 0));
    }

    #[test]
    fn memory_and_turn_number_carry_over() {
        // mem[0] += SENSE 5: after three turns, 1 + 2 + 3.
        let sum = [I::Load(0), I::Sense(5), I::Add, I::Store(0), I::Halt];
        let mut game = game("AB", &sum, IDLE, energy(10));
        for _ in 0..3 {
            game.play_turn();
        }
        assert_eq!(game.turn(), 3);
        assert_eq!(game.agents()[0].memory[0], 6);
    }

    #[test]
    fn a_fault_undoes_everything_but_the_energy_of_the_turn() {
        // Writes memory, draws, moves, traces, then faults on an empty stack.
        let faulty = [
            I::Rand,
            I::Store(0),
            I::PushI16(1),
            I::Act(0),
            I::Trace,
            I::Drop,
        ];
        let mut game = game("A..B", &faulty, IDLE, energy(10));
        let before = game.state.clone();
        let result = game.play_agent(0).unwrap().result;

        assert_eq!(result.fault, Some(Fault::StackUnderflow));
        // Not restored: the gas, the trace and the action (E.2).
        assert_eq!(result.gas_used, 5 + 4 + 1 + 12 + 1 + 1);
        assert_eq!(result.trace, [1]);
        let act = ActRecord {
            action: Action::Move,
            arg: 1,
            ok: true,
        };
        assert_eq!(result.act, Some(act));

        let mut expected = before;
        expected.agents[0].energy = 9;
        assert_eq!(game.state, expected);
    }

    #[test]
    fn a_fault_puts_resources_back_on_the_board() {
        let mut game = game("A.B", &[I::PushI16(0), I::Act(1)], IDLE, energy(10));
        let start = game.agents()[0].position;
        game.state.world.put(start, 4);
        let result = game.play_agent(0).unwrap().result;
        assert_eq!(result.fault, Some(Fault::PcOutOfRange));
        assert_eq!(game.agents()[0].carried, 0);
        assert_eq!(game.world().resources(start), 4);
    }

    #[test]
    fn a_dead_agent_drops_what_it_carries_and_stops_playing() {
        let mut game = game("A.B", IDLE, IDLE, energy(5));
        game.state.agents[0].energy = 1;
        game.state.agents[0].carried = 3;
        let turns = game.play_turn();
        assert_eq!(turns.len(), 2, "the turn is played whole");
        assert_eq!((turns[0].died, turns[1].died), (Some(3), None));
        let dead = &game.agents()[0];
        assert_eq!((dead.alive, dead.energy, dead.carried), (false, 0, 0));
        assert_eq!(game.world().resources(dead.position), 3);
        assert_eq!(game.play_agent(0), None);
    }

    #[test]
    fn a_fault_on_the_last_energy_undoes_the_turn_then_drops_the_load() {
        // Drops 1 of its 3 resources, then faults: the 3 are back in hand when it dies.
        let code = [I::PushI16(1), I::Act(2), I::Drop, I::Drop];
        let mut game = game("A.B", &code, IDLE, energy(1));
        game.state.agents[0].carried = 3;
        game.play_turn();
        let dead = &game.agents()[0];
        assert_eq!((dead.alive, dead.carried), (false, 0));
        assert_eq!(game.world().resources(dead.position), 3);
    }

    #[test]
    fn a_move_on_the_last_energy_kills_at_minus_one() {
        let east = [I::PushI16(1), I::Act(0), I::Halt];
        let mut game = game("A.B", &east, IDLE, energy(1));
        game.play_turn();
        let dead = &game.agents()[0];
        assert_eq!((xy(dead), dead.energy, dead.alive), ((1, 0), -1, false));
    }

    #[test]
    fn agents_without_energy_never_play() {
        for start in [0, -3] {
            let mut game = game("AB", IDLE, IDLE, energy(start));
            assert_eq!(game.play_turn(), []);
            assert_eq!(game.outcome(), Some(Outcome::Draw));
        }
    }

    #[test]
    fn the_settings_reach_the_program() {
        let settings = Settings {
            gas_budget: 50,
            turns_max: 7,
            eat_rate: 3,
            energy: 40,
            seed: 1_234_567,
        };
        let code = [
            I::Rand,
            I::Trace,
            I::Sense(12),
            I::Trace,
            I::PushI16(2),
            I::Act(3),
            I::Sense(2),
            I::Trace,
            I::Gas,
            I::Trace,
            I::Halt,
        ];
        let mut game = game("AB", &code, IDLE, settings);
        game.state.agents[0].carried = 2;
        let turns = game.play_turn();
        let drawn = Random::new(1_234_567).draw();
        // 40 energy and 2 resources at 3 each; 39 gas spent up to and including `GAS`.
        assert_eq!(turns[0].result.trace, [drawn, 7, 46, 11]);
        assert_ne!(drawn, Random::new(0).draw());
    }

    #[test]
    fn a_faulting_agent_still_dies() {
        let mut game = game("A.B", &[I::Drop], IDLE, energy(1));
        game.play_turn();
        assert!(!game.agents()[0].alive);
    }

    #[test]
    fn eating_can_save_an_agent_in_its_last_turn() {
        let eat = [I::PushI16(1), I::Act(3), I::Halt];
        let mut game = game("A.B", &eat, IDLE, energy(1));
        game.state.agents[0].carried = 1;
        game.play_turn();
        assert_eq!(game.agents()[0].energy, 10);
        assert!(game.agents()[0].alive);
    }

    #[test]
    fn the_match_ends_at_turns_max() {
        let settings = Settings {
            turns_max: 3,
            ..Settings::default()
        };
        let mut game = game("AB", IDLE, IDLE, settings);
        for turn in 1..=3 {
            assert_eq!(game.outcome(), None);
            assert_eq!(game.play_turn().len(), 2);
            assert_eq!(game.turn(), turn);
        }
        assert_eq!(game.outcome(), Some(Outcome::Draw));
        assert_eq!(game.play_turn(), [], "no turn after the end");
        assert_eq!(game.turn(), 3);
    }

    #[test]
    fn the_match_ends_when_one_agent_is_left() {
        let mut game = game("AB", IDLE, IDLE, energy(5));
        game.state.agents[1].energy = 1;
        assert_eq!(game.outcome(), None);
        game.play_turn();
        assert_eq!(game.outcome(), Some(Outcome::Winner(0)));
    }

    #[test]
    fn the_winner_carries_more_then_has_more_energy() {
        let settings = Settings {
            turns_max: 0,
            ..Settings::default()
        };
        for (first, second, outcome) in [
            ((2, 1), (1, 99), Outcome::Winner(0)),
            ((1, 99), (2, 1), Outcome::Winner(1)),
            ((3, 8), (3, 7), Outcome::Winner(0)),
            ((3, 7), (3, 8), Outcome::Winner(1)),
            ((3, 7), (3, 7), Outcome::Draw),
        ] {
            let mut game = game("AB", IDLE, IDLE, settings.clone());
            for (agent, score) in game.state.agents.iter_mut().zip([first, second]) {
                (agent.carried, agent.energy) = score;
            }
            assert_eq!(game.outcome(), Some(outcome), "{first:?} {second:?}");
        }
    }

    /// A program that does something different from one turn to the next: 2 to 5 random
    /// parts, chosen by the turn number.
    fn random_program(random: &mut Random) -> Program {
        let mut pick = |n: i64| random.draw().rem_euclid(n);
        let parts = 2 + pick(4);
        let mut code = Vec::new();
        for part in 0..parts {
            let mut body = Vec::new();
            // One action, or rarely two: the second one faults.
            for _ in 0..=(pick(8) / 7) {
                let small = i16::try_from(pick(5)).unwrap() - i16::from(pick(8) == 0);
                let action = u8::try_from(pick(4)).unwrap();
                body.extend([I::PushI16(small), I::Act(action), I::Trace]);
                body.push(I::Sense(u8::try_from(pick(14)).unwrap()));
                body.extend([I::Rand, I::Store(u8::try_from(pick(4)).unwrap())]);
            }
            // One part in four ends on a fault instead of `HALT`.
            body.push(if pick(4) == 0 { I::Act(9) } else { I::Halt });
            // If the turn number modulo `parts` is not `part`, skip the body.
            let skip = i16::try_from(encode_all(&body).len()).unwrap();
            let [parts, part] = [parts, part].map(|n| i16::try_from(n).unwrap());
            code.extend([I::Sense(5), I::PushI16(parts), I::Mod]);
            code.extend([I::PushI16(part), I::Eq, I::Jz(skip)]);
            code.extend(body);
            code.push(I::JumpDest);
        }
        program(&code)
    }

    /// Resources on the board and in the agents' hands.
    fn total(game: &Match) -> i64 {
        let board: i64 = game
            .world()
            .rows()
            .flatten()
            .map(|cell| match cell {
                Cell::Wall => 0,
                Cell::Floor(amount) => *amount,
            })
            .sum();
        board + game.agents().iter().map(|a| a.carried).sum::<i64>()
    }

    #[test]
    fn invariants_hold_for_random_programs() {
        let maps = [Map::DEMO, "A3B55\n95#29\n19994", "A9\n9B"];
        let mut random = Random::new(42);
        // How often each interesting case came up.
        let mut seen = std::collections::BTreeMap::new();
        for seed in 0..1200 {
            let programs = [random_program(&mut random), random_program(&mut random)];
            let settings = Settings {
                energy: 25,
                turns_max: 40,
                seed,
                ..Settings::default()
            };
            let map = maps[usize::try_from(seed).unwrap() % maps.len()];
            let mut game = Match::new(Map::parse(map).unwrap(), programs, settings);
            let mut replay = game.clone();
            while game.outcome().is_none() {
                game.turn += 1;
                let mut turns = Vec::new();
                for id in IDS {
                    let index = usize::from(id);
                    let before = game.state.clone();
                    let had = total(&game);
                    let Some(turn) = game.play_agent(id) else {
                        continue;
                    };
                    let (was, me) = (&before.agents[index], &game.agents()[index]);
                    let mut count = |case| *seen.entry(case).or_insert(0) += 1;
                    let act = turn.result.act;

                    if turn.result.fault.is_some() {
                        // Atomicity: the snapshot, then steps 5 and 6.
                        let mut expected = before.clone();
                        let agent = &mut expected.agents[index];
                        agent.energy -= 1;
                        if agent.energy <= 0 {
                            agent.alive = false;
                            expected.world.put(agent.position, agent.carried);
                            agent.carried = 0;
                        }
                        assert_eq!(game.state, expected);
                        if act.is_some_and(|act| act.ok) {
                            count("fault after an action");
                        }
                    } else if me.alive {
                        // What the agent holds changes by what the action says.
                        let gained = me.carried - was.carried;
                        match act.map(|act| (act.action, act.ok)) {
                            Some((Action::Move, true)) => count("move"),
                            Some((Action::Take, true)) if gained > 0 => count("take"),
                            Some((Action::Drop, true)) if gained < 0 => count("drop"),
                            Some((Action::Eat, true)) if gained < 0 => count("eat"),
                            _ => assert_eq!(gained, 0),
                        }
                    }
                    if !me.alive && was.carried > 0 {
                        count("death with resources");
                    }

                    // Only `EAT` removes resources, and nothing creates any.
                    let ate = act.is_some_and(|act| act.action == Action::Eat);
                    assert!(total(&game) == had || (ate && total(&game) < had));
                    assert!(game.world().is_open(me.position));
                    let [first, second] = game.agents();
                    if first.alive && second.alive {
                        assert_ne!(first.position, second.position);
                        if first.position.distance(second.position) == 1 {
                            count("neighbours");
                        }
                    }
                    turns.push(turn);
                }
                // Determinism: the same match gives the same turns.
                assert_eq!(replay.play_turn(), turns);
                assert_eq!(replay.state, game.state);
            }
        }
        // Each case came up often enough for the checks to mean something.
        assert_eq!(seen.len(), 7, "{seen:?}");
        assert!(seen.values().all(|&times| times >= 50), "{seen:?}");
    }
}
