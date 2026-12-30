//! The board: walls, resources, and the text format of maps (journal D-011).

use thiserror::Error;

/// The longest side of a map. It keeps the copy made at every turn small (E.2, step 1).
pub const MAX_SIDE: usize = 64;

/// What `(dx, dy)` each direction of `MOVE` adds, in the order of E.4: north, east,
/// south, west. The bits of the neighbour masks use the same order (E.3).
pub const DIRECTIONS: [(i64, i64); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

/// A cell's coordinates. `y` grows towards the south.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    /// The column, from 0.
    pub x: i64,
    /// The row, from 0 at the top.
    pub y: i64,
}

impl Position {
    /// The neighbour one `(dx, dy)` away. It may be outside the board.
    pub fn step(self, (dx, dy): (i64, i64)) -> Self {
        Self {
            x: self.x.saturating_add(dx),
            y: self.y.saturating_add(dy),
        }
    }

    /// The Manhattan distance to `other`, ignoring walls (`SENSE 7`).
    pub fn distance(self, other: Self) -> i64 {
        let dx = self.x.saturating_sub(other.x).saturating_abs();
        let dy = self.y.saturating_sub(other.y).saturating_abs();
        dx.saturating_add(dy)
    }
}

/// One cell. A wall cannot hold resources (E.3), so the type does not allow it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cell {
    /// Nobody can enter.
    Wall,
    /// An open cell, with its amount of resources (never negative).
    Floor(i64),
}

/// The board, without the agents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct World {
    width: usize,
    /// Row by row, from the top. Never empty, and its length is a multiple of `width`.
    cells: Vec<Cell>,
}

impl World {
    /// The largest `x` (`SENSE 10`): the width minus one.
    pub fn x_max(&self) -> i64 {
        to_i64(self.width.saturating_sub(1))
    }

    /// The largest `y` (`SENSE 11`): the height minus one.
    pub fn y_max(&self) -> i64 {
        to_i64(self.rows().count().saturating_sub(1))
    }

    /// The rows, from the top.
    pub fn rows(&self) -> impl Iterator<Item = &[Cell]> {
        // `max(1)`: `chunks` panics on 0, which `Map::parse` never builds.
        self.cells.chunks(self.width.max(1))
    }

    /// The cell at `position`, or `None` outside the board.
    pub fn cell(&self, position: Position) -> Option<Cell> {
        self.cells.get(self.index(position)?).copied()
    }

    /// Whether `position` is on the board and not a wall.
    pub fn is_open(&self, position: Position) -> bool {
        matches!(self.cell(position), Some(Cell::Floor(_)))
    }

    /// The resources at `position`: 0 on a wall or outside the board.
    pub fn resources(&self, position: Position) -> i64 {
        match self.cell(position) {
            Some(Cell::Floor(amount)) => amount,
            Some(Cell::Wall) | None => 0,
        }
    }

    /// Removes up to `limit` resources from `position`, and returns how many.
    pub(crate) fn take(&mut self, position: Position, limit: i64) -> i64 {
        let Some(Cell::Floor(amount)) = self.cell_mut(position) else {
            return 0;
        };
        let taken = limit.min(*amount);
        *amount = amount.saturating_sub(taken);
        taken
    }

    /// Adds `added` resources to `position`, which must be an open cell.
    pub(crate) fn put(&mut self, position: Position, added: i64) {
        if let Some(Cell::Floor(amount)) = self.cell_mut(position) {
            *amount = amount.saturating_add(added);
        }
    }

    fn cell_mut(&mut self, position: Position) -> Option<&mut Cell> {
        let index = self.index(position)?;
        self.cells.get_mut(index)
    }

    /// Where `position` is in `cells`. `None` if `x` is outside: without this check, it
    /// would name a cell of another row. A `y` too large gives an index past the end.
    fn index(&self, position: Position) -> Option<usize> {
        let x = usize::try_from(position.x).ok()?;
        let y = usize::try_from(position.y).ok()?;
        if x >= self.width {
            return None;
        }
        y.checked_mul(self.width)?.checked_add(x)
    }
}

/// Lengths here are at most `MAX_SIDE`, so this never saturates.
fn to_i64(length: usize) -> i64 {
    i64::try_from(length).unwrap_or(i64::MAX)
}

/// A board and where the two agents start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Map {
    /// The board.
    pub(crate) world: World,
    /// The starting cells of agents 0 (`A`) and 1 (`B`): two different open cells.
    pub(crate) starts: [Position; 2],
}

/// Why a map was refused. Lines are numbered from 1.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MapError {
    /// Nothing on the first line.
    #[error("the map is empty, or its first line is")]
    Empty,
    /// More than [`MAX_SIDE`] rows or columns.
    #[error("the map is larger than {MAX_SIDE} by {MAX_SIDE}")]
    TooLarge,
    /// A line shorter or longer than the first one.
    #[error("line {0} does not have the same length as line 1")]
    UnevenLine(usize),
    /// A character that means nothing.
    #[error("line {line}: unknown character {character:?}")]
    UnknownCharacter {
        /// The line it is on.
        line: usize,
        /// The character.
        character: char,
    },
    /// The map must have exactly one `A` and one `B`.
    #[error("the map must have exactly one {0}")]
    Start(char),
}

impl Map {
    /// The map of the demo match.
    pub const DEMO: &'static str = include_str!("../maps/demo.map");

    /// Reads a map: one line per row, one character per cell. `#` is a wall, `.` an empty
    /// cell, `1` to `9` a cell with that many resources, `A` and `B` the starting cells.
    pub fn parse(text: &str) -> Result<Self, MapError> {
        let text = text.trim_end();
        let width = match text.lines().next() {
            None | Some("") => return Err(MapError::Empty),
            Some(first) => first.chars().count(),
        };
        if width > MAX_SIDE || text.lines().count() > MAX_SIDE {
            return Err(MapError::TooLarge);
        }

        let mut cells = Vec::new();
        let (mut a, mut b) = (None, None);
        for (row, line) in text.lines().enumerate() {
            let number = row.saturating_add(1);
            if line.chars().count() != width {
                return Err(MapError::UnevenLine(number));
            }
            for (column, character) in line.chars().enumerate() {
                let here = Position {
                    x: to_i64(column),
                    y: to_i64(row),
                };
                cells.push(match character {
                    '#' => Cell::Wall,
                    '.' => Cell::Floor(0),
                    'A' => start(&mut a, 'A', here)?,
                    'B' => start(&mut b, 'B', here)?,
                    '1'..='9' => Cell::Floor(character.to_digit(10).map_or(0, i64::from)),
                    _ => {
                        return Err(MapError::UnknownCharacter {
                            line: number,
                            character,
                        });
                    }
                });
            }
        }
        Ok(Self {
            world: World { width, cells },
            starts: [
                a.ok_or(MapError::Start('A'))?,
                b.ok_or(MapError::Start('B'))?,
            ],
        })
    }
}

/// Records a starting cell, which is empty. A second one is an error.
fn start(slot: &mut Option<Position>, name: char, here: Position) -> Result<Cell, MapError> {
    match slot.replace(here) {
        None => Ok(Cell::Floor(0)),
        Some(_) => Err(MapError::Start(name)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: i64, y: i64) -> Position {
        Position { x, y }
    }

    #[test]
    fn reads_a_map() {
        let map = Map::parse("#A3\nB.#\n").unwrap();
        assert_eq!(map.starts, [at(1, 0), at(0, 1)]);
        assert_eq!((map.world.x_max(), map.world.y_max()), (2, 1));
        assert_eq!(map.world.cell(at(0, 0)), Some(Cell::Wall));
        assert_eq!(map.world.cell(at(1, 0)), Some(Cell::Floor(0)));
        assert_eq!(map.world.cell(at(2, 0)), Some(Cell::Floor(3)));
        assert_eq!(map.world.cell(at(2, 1)), Some(Cell::Wall));
    }

    #[test]
    fn a_cell_outside_the_board_is_none() {
        let world = Map::parse("A9\n9B").unwrap().world;
        // (2, 0) would be the index of (0, 1) without the check on `x`.
        for outside in [
            at(2, 0),
            at(-1, 1),
            at(0, -1),
            at(0, 2),
            at(i64::MAX, i64::MAX),
        ] {
            assert_eq!(world.cell(outside), None, "{outside:?}");
            assert_eq!(world.resources(outside), 0);
        }
    }

    #[test]
    fn refuses_bad_maps() {
        let wide = format!("AB{}", ".".repeat(MAX_SIDE - 1));
        let tall = format!("A\nB{}", "\n.".repeat(MAX_SIDE - 1));
        let unknown = MapError::UnknownCharacter {
            line: 2,
            character: '0',
        };
        for (text, error) in [
            ("", MapError::Empty),
            ("\n\n", MapError::Empty),
            ("\nAB", MapError::Empty),
            (&wide, MapError::TooLarge),
            (&tall, MapError::TooLarge),
            ("AB\n.", MapError::UnevenLine(2)),
            ("AB\n...", MapError::UnevenLine(2)),
            ("AB\n.0", unknown),
            ("A.", MapError::Start('B')),
            (".B", MapError::Start('A')),
            ("AAB", MapError::Start('A')),
        ] {
            assert_eq!(Map::parse(text), Err(error), "{text:?}");
        }
    }

    #[test]
    fn accepts_the_largest_map() {
        let row = ".".repeat(MAX_SIDE);
        let mut rows = vec![row.as_str(); MAX_SIDE];
        let first = format!("AB{}", ".".repeat(MAX_SIDE - 2));
        rows[0] = &first;
        let world = Map::parse(&rows.join("\n")).unwrap().world;
        assert_eq!((world.x_max(), world.y_max()), (63, 63));
    }

    #[test]
    fn the_demo_map_is_valid() {
        let map = Map::parse(Map::DEMO).unwrap();
        for start in map.starts {
            assert!(map.world.is_open(start));
        }
    }

    #[test]
    fn distance_is_manhattan() {
        assert_eq!(at(1, 5).distance(at(4, 1)), 7);
        assert_eq!(at(4, 1).distance(at(1, 5)), 7);
        assert_eq!(at(2, 2).distance(at(2, 2)), 0);
    }
}
