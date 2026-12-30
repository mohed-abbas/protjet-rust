//! The world as a program sees it: sensors (E.3), actions (E.4) and random numbers.

use std::convert::Infallible;

use vm::{Action, Fault, Host, SenseAnswer};

use crate::game::{Agent, Settings};
use crate::random::Random;
use crate::world::{DIRECTIONS, Position, World};

/// The most `TAKE` picks up in one turn (E.4).
pub const TAKE_LIMIT: i64 = 5;

/// The arena's [`Host`], for one turn of one agent.
///
/// It changes the state it borrows straight away. Undoing a faulted turn is the match's
/// job: it gives the host a copy.
pub(crate) struct ArenaHost<'a> {
    pub id: u8,
    pub me: &'a mut Agent,
    pub other: &'a Agent,
    pub world: &'a mut World,
    pub random: &'a mut Random,
    pub turn: u32,
    pub settings: &'a Settings,
}

impl ArenaHost<'_> {
    /// A neighbour mask: bit 0 north, 1 east, 2 south, 3 west, set where `test` holds.
    fn mask(&self, test: impl Fn(Position) -> bool) -> i64 {
        [1, 2, 4, 8]
            .into_iter()
            .zip(DIRECTIONS)
            .filter(|&(_, direction)| test(self.me.position.step(direction)))
            .map(|(bit, _)| bit)
            .sum()
    }

    /// Whether the other agent is alive on `position`. A dead agent blocks nothing.
    fn occupied(&self, position: Position) -> bool {
        self.other.alive && self.other.position == position
    }

    /// `MOVE`: fails on an unknown direction, the edge, a wall or a living agent.
    fn step(&mut self, direction: i64) -> bool {
        let target = usize::try_from(direction)
            .ok()
            .and_then(|index| DIRECTIONS.get(index))
            .map(|&direction| self.me.position.step(direction));
        match target {
            Some(target) if self.world.is_open(target) && !self.occupied(target) => {
                self.me.position = target;
                self.me.energy = self.me.energy.wrapping_sub(1);
                true
            }
            _ => false,
        }
    }

    /// Removes `min(amount, carried)` from what the agent carries and returns it, or
    /// `None` if `amount` is negative (`DROP` and `EAT`).
    fn unload(&mut self, amount: i64) -> Option<i64> {
        if amount < 0 {
            return None;
        }
        let unloaded = amount.min(self.me.carried);
        self.me.carried = self.me.carried.saturating_sub(unloaded);
        Some(unloaded)
    }
}

impl Host for ArenaHost<'_> {
    type Error = Infallible;

    fn sense(&mut self, k: u8) -> Result<SenseAnswer, Infallible> {
        let me = &*self.me;
        let value = match k {
            0 => me.position.x,
            1 => me.position.y,
            2 => me.energy,
            3 => me.carried,
            4 => self.world.resources(me.position),
            5 => i64::from(self.turn),
            6 => i64::from(self.id),
            7 if self.other.alive => me.position.distance(self.other.position),
            7 => -1,
            8 => self.mask(|cell| !self.world.is_open(cell)),
            9 => self.mask(|cell| self.world.resources(cell) > 0),
            10 => self.world.x_max(),
            11 => self.world.y_max(),
            12 => i64::from(self.settings.turns_max),
            13 => self.mask(|cell| self.occupied(cell)),
            _ => return Ok(SenseAnswer::Fault(Fault::BadSensor)),
        };
        Ok(SenseAnswer::Value(value))
    }

    fn act(&mut self, action: Action, arg: i64) -> Result<bool, Infallible> {
        let ok = match action {
            Action::Move => self.step(arg),
            Action::Take => {
                let taken = self.world.take(self.me.position, TAKE_LIMIT);
                self.me.carried = self.me.carried.saturating_add(taken);
                // Taking from an empty cell takes 0: E.4 gives `TAKE` no way to fail.
                true
            }
            Action::Drop => match self.unload(arg) {
                Some(dropped) => {
                    self.world.put(self.me.position, dropped);
                    true
                }
                None => false,
            },
            Action::Eat => match self.unload(arg) {
                Some(eaten) => {
                    let gained = self.settings.eat_rate.wrapping_mul(eaten);
                    self.me.energy = self.me.energy.wrapping_add(gained);
                    true
                }
                None => false,
            },
        };
        Ok(ok)
    }

    fn rand(&mut self) -> Result<i64, Infallible> {
        Ok(self.random.draw())
    }
}

#[cfg(test)]
mod tests {
    use vm::MEMORY_CELLS;

    use super::*;
    use crate::world::Map;

    /// Everything a host borrows.
    struct Scene {
        me: Agent,
        other: Agent,
        world: World,
        random: Random,
        settings: Settings,
    }

    impl Scene {
        /// `A` is the agent that plays, with 20 energy and nothing carried.
        fn new(map: &str) -> Self {
            let Map {
                world,
                starts: [me, other],
            } = Map::parse(map).unwrap();
            let agent = |position| Agent {
                position,
                energy: 20,
                carried: 0,
                alive: true,
                memory: [0; MEMORY_CELLS],
            };
            Self {
                me: agent(me),
                other: agent(other),
                world,
                random: Random::new(1),
                settings: Settings::default(),
            }
        }

        fn host(&mut self) -> ArenaHost<'_> {
            ArenaHost {
                id: 1,
                me: &mut self.me,
                other: &self.other,
                world: &mut self.world,
                random: &mut self.random,
                turn: 7,
                settings: &self.settings,
            }
        }

        fn sense(&mut self, k: u8) -> i64 {
            match self.host().sense(k) {
                Ok(SenseAnswer::Value(value)) => value,
                Ok(SenseAnswer::Fault(fault)) => panic!("SENSE {k}: {fault}"),
            }
        }

        fn act(&mut self, action: Action, arg: i64) -> bool {
            let Ok(ok) = self.host().act(action, arg);
            ok
        }

        fn at(&self) -> (i64, i64) {
            (self.me.position.x, self.me.position.y)
        }
    }

    #[test]
    fn simple_sensors() {
        let mut scene = Scene::new("....\n..A.\nB...");
        scene.me.carried = 3;
        scene.world.put(scene.me.position, 6);
        // x, y, energy, carried, resources here, turn, id, distance.
        let expected = [2, 1, 20, 3, 6, 7, 1, 3];
        for (k, value) in (0..).zip(expected) {
            assert_eq!(scene.sense(k), value, "SENSE {k}");
        }
        // Maximum indices, not sizes, then the length of the match.
        assert_eq!([10, 11, 12].map(|k| scene.sense(k)), [3, 2, 500]);
    }

    #[test]
    fn unknown_sensors_are_bad_sensor() {
        let mut scene = Scene::new("AB");
        for k in 14..=255 {
            let answer = scene.host().sense(k);
            assert_eq!(answer, Ok(SenseAnswer::Fault(Fault::BadSensor)), "{k}");
        }
    }

    #[test]
    fn a_dead_agent_is_at_distance_minus_one_and_blocks_nothing() {
        let mut scene = Scene::new("AB");
        assert_eq!((scene.sense(7), scene.sense(13)), (1, 2));
        scene.other.alive = false;
        assert_eq!((scene.sense(7), scene.sense(13)), (-1, 0));
        assert!(scene.act(Action::Move, 1));
    }

    #[test]
    fn the_wall_mask_counts_edges_and_walls() {
        // The example of E.3: the north-west corner without any wall reads 9.
        assert_eq!(Scene::new("A.\n.B").sense(8), 9);
        // One wall at a time, in the order north, east, south, west.
        for (map, mask) in [
            (".#.\n.A.\n..B", 1),
            ("...\n.A#\n..B", 2),
            ("...\n.A.\n.#B", 4),
            ("...\n#A.\n..B", 8),
        ] {
            assert_eq!(Scene::new(map).sense(8), mask, "{map}");
        }
        // It says nothing of the other agent.
        assert_eq!(Scene::new("...\n.AB\n...").sense(8), 0);
    }

    #[test]
    fn the_resource_mask_ignores_edges_and_walls() {
        for (map, mask) in [
            (".1.\n.A.\n..B", 1),
            ("...\n.A9\n..B", 2),
            ("...\n.A.\n.1B", 4),
            ("...\n1A.\n..B", 8),
            ("1#1\n#A#\n1B1", 0),
        ] {
            assert_eq!(Scene::new(map).sense(9), mask, "{map}");
        }
        assert_eq!(Scene::new("A1\n1B").sense(9), 6);
    }

    #[test]
    fn the_agent_mask_shows_the_other_agent() {
        for (map, mask) in [
            (".B.\n.A.", 1),
            (".AB", 2),
            (".A.\n.B.", 4),
            ("BA.", 8),
            ("A.B", 0),
        ] {
            assert_eq!(Scene::new(map).sense(13), mask, "{map}");
        }
    }

    #[test]
    fn move_goes_one_cell_and_costs_one_energy() {
        for (direction, target) in [(0, (1, 0)), (1, (2, 1)), (2, (1, 2)), (3, (0, 1))] {
            let mut scene = Scene::new("...\n.A.\n..B");
            assert!(scene.act(Action::Move, direction));
            assert_eq!(scene.at(), target);
            assert_eq!(scene.me.energy, 19);
        }
    }

    #[test]
    fn a_failed_move_changes_nothing() {
        // North is the edge, east the other agent, west a wall; the rest is no direction.
        for direction in [0, 1, 3, 4, -1, i64::MIN, i64::MAX] {
            let mut scene = Scene::new("#AB\n...");
            assert!(!scene.act(Action::Move, direction), "{direction}");
            assert_eq!(scene.at(), (1, 0));
            assert_eq!(scene.me.energy, 20);
        }
    }

    #[test]
    fn the_masks_predict_every_move() {
        for map in ["#AB\n...", "...\n.A.\n.B.", "A#\n#B", "BA#"] {
            for direction in 0..4 {
                let mut scene = Scene::new(map);
                let blocked = scene.sense(8) | scene.sense(13);
                let moved = scene.act(Action::Move, direction);
                assert_eq!(moved, blocked & (1 << direction) == 0, "{map} {direction}");
            }
        }
    }

    #[test]
    fn take_picks_up_at_most_five() {
        let mut scene = Scene::new("A.B");
        scene.world.put(scene.me.position, 7);
        // The argument is ignored.
        for (arg, carried, left) in [(-1, 5, 2), (100, 7, 0), (0, 7, 0)] {
            assert!(scene.act(Action::Take, arg));
            assert_eq!((scene.me.carried, scene.sense(4)), (carried, left));
        }
    }

    #[test]
    fn drop_puts_down_at_most_what_is_carried() {
        let mut scene = Scene::new("A.B");
        scene.me.carried = 5;
        assert!(!scene.act(Action::Drop, -1));
        for (arg, carried, here) in [(0, 5, 0), (2, 3, 2), (i64::MAX, 0, 5), (1, 0, 5)] {
            assert!(scene.act(Action::Drop, arg));
            assert_eq!((scene.me.carried, scene.sense(4)), (carried, here));
        }
    }

    #[test]
    fn energy_wraps_around() {
        // Section 0: all arithmetic wraps. Only extreme settings can show it.
        let mut scene = Scene::new("A.B");
        scene.me.carried = 1;
        scene.settings.eat_rate = i64::MAX;
        assert!(scene.act(Action::Eat, 1));
        assert_eq!(scene.me.energy, i64::MIN + 19);
    }

    #[test]
    fn eat_turns_what_is_carried_into_energy() {
        let mut scene = Scene::new("A.B");
        scene.me.carried = 5;
        assert!(!scene.act(Action::Eat, -1));
        for (arg, carried, energy) in [(0, 5, 20), (2, 3, 40), (i64::MAX, 0, 70), (1, 0, 70)] {
            assert!(scene.act(Action::Eat, arg));
            assert_eq!((scene.me.carried, scene.me.energy), (carried, energy));
        }
        assert_eq!(scene.sense(4), 0, "nothing goes back to the board");
    }
}
