//! The local arena (SPEC annex E).
//!
//! [`Map`] reads a board from text. [`Match`] plays two programs on it, turn by turn:
//! the turn loop and the undoing of faulted turns (E.2), sensors (E.3), actions (E.4) and
//! the end of the match (E.5). The same map, programs and [`Settings`] always give the
//! same match.
#![forbid(unsafe_code)]

mod game;
mod host;
mod random;
mod world;

pub use game::{Agent, AgentTurn, IDS, Match, Outcome, Settings};
pub use host::TAKE_LIMIT;
pub use random::Random;
pub use world::{Cell, DIRECTIONS, MAX_SIDE, Map, MapError, Position, World};
