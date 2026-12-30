//! The remote executor (SPEC annex K).
//!
//! Frame encoding and decoding, the per-connection state machine
//! (`Greeting -> Idle <-> Executing`) and the TCP server behind
//! `palestre exec --listen <addr>`. The server holds no world: it forwards
//! `SENSE`, `ACT` and `RAND` to the client as callbacks.
#![forbid(unsafe_code)]

mod frame;
mod message;
mod remote_host;
mod server;
mod session;

pub use frame::{
    Frame, FrameError, MAX_CLIENT_LEN, MAX_SERVER_LEN, MessageType, read_frame, write_frame,
};
pub use message::{
    Act, Acted, BadPayload, BadSessionId, Drew, ErrorCode, ErrorMessage, Exec, ExecResult, Message,
    Open, Ready, Sense, Session, SessionId,
};
pub use remote_host::{HostError, RemoteHost};
pub use server::{BinaryLink, Link, PROTO, SPEC_NAME, Stop, listen, serve, serve_all};
pub use session::{SESSIONS_MAX, Sessions};
