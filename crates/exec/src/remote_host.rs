//! The bridge between the machine and the client: each callback is one frame out and one
//! frame back (SPEC K.6).

use std::io::{self, Read, Write};

use thiserror::Error;
use vm::{Action, Host, SenseAnswer};

use crate::frame::{FrameError, MAX_CLIENT_LEN, MessageType, read_frame, write_frame};
use crate::message::{Act, Acted, BadPayload, Drew, ErrorCode, Message, Sense};

/// A [`Host`] whose world is the client at the other end of a connection.
///
/// It lives for one `EXEC`. `sense`, `act` and `rand` send `SENSE`, `ACT` or `RAND`, then
/// block until the client answers. Only the answer of that callback is accepted (K.4).
///
/// It never sends `ERROR` and never closes the connection. When a callback fails,
/// [`run_turn`](vm::run_turn) stops and returns the [`HostError`]: there is no `RESULT`
/// (K.6), and [`HostError::error_code`] tells the server what to send before closing.
///
/// A client that stays silent blocks the callback for as long as `reader` allows. The
/// server sets that limit, with `TcpStream::set_read_timeout`.
#[derive(Debug)]
pub struct RemoteHost<'a, R, W> {
    reader: &'a mut R,
    writer: &'a mut W,
}

impl<'a, R: Read, W: Write> RemoteHost<'a, R, W> {
    /// A host that reads the client's answers from `reader` and writes callbacks to
    /// `writer`. Both are borrowed, so the server can use them again after the turn.
    pub fn new(reader: &'a mut R, writer: &'a mut W) -> Self {
        Self { reader, writer }
    }

    /// Sends `request` and returns the client's answer, which must be of type `expected`.
    fn ask(&mut self, request: &Message, expected: MessageType) -> Result<Message, HostError> {
        let frame = request.to_frame().map_err(HostError::Encode)?;
        write_frame(self.writer, frame.kind, &frame.payload).map_err(HostError::Write)?;

        let reply = read_frame(self.reader, MAX_CLIENT_LEN)?;
        // The type before the JSON (K.3): a wrong answer is `unexpected_message`, even if
        // its payload is also invalid.
        if reply.kind != expected {
            return Err(HostError::UnexpectedReply {
                expected,
                got: reply.kind,
            });
        }
        Ok(Message::from_frame(reply)?)
    }
}

impl<R: Read, W: Write> Host for RemoteHost<'_, R, W> {
    type Error = HostError;

    fn sense(&mut self, k: u8) -> Result<SenseAnswer, HostError> {
        let expected = MessageType::Sensed;
        match self.ask(&Message::Sense(Sense { k }), expected)? {
            Message::Sensed(answer) => Ok(answer),
            other => Err(unexpected(expected, &other)),
        }
    }

    fn act(&mut self, action: Action, arg: i64) -> Result<bool, HostError> {
        let expected = MessageType::Acted;
        match self.ask(&Message::Act(Act { action, arg }), expected)? {
            Message::Acted(Acted { ok }) => Ok(ok),
            other => Err(unexpected(expected, &other)),
        }
    }

    fn rand(&mut self) -> Result<i64, HostError> {
        let expected = MessageType::Drew;
        match self.ask(&Message::Rand, expected)? {
            Message::Drew(Drew { value }) => Ok(value),
            other => Err(unexpected(expected, &other)),
        }
    }
}

/// `ask` already checked the type, so this never happens; the compiler cannot know it.
fn unexpected(expected: MessageType, got: &Message) -> HostError {
    HostError::UnexpectedReply {
        expected,
        got: got.kind(),
    }
}

/// Why a callback got no usable answer. The execution has no result.
#[derive(Debug, Error)]
pub enum HostError {
    /// The answer could not be read: closed connection, timeout or invalid frame.
    #[error(transparent)]
    Read(#[from] FrameError),
    /// The callback could not be sent.
    #[error("erreur d'écriture : {0}")]
    Write(io::Error),
    /// The callback could not be written as JSON.
    #[error("rappel impossible à écrire en JSON : {0}")]
    Encode(serde_json::Error),
    /// A valid frame, but not the answer of the pending callback.
    #[error("{expected:?} attendu, {got:?} reçu")]
    UnexpectedReply {
        /// The only type accepted at that moment.
        expected: MessageType,
        /// The type received.
        got: MessageType,
    },
    /// The right type, with an invalid payload.
    #[error(transparent)]
    BadPayload(#[from] BadPayload),
}

impl HostError {
    /// The code of the `ERROR` to send before closing the connection (K.8), or `None` to
    /// close it without a word: the client is gone, or never answered.
    pub fn error_code(&self) -> Option<ErrorCode> {
        match self {
            Self::Read(error) if error.is_bad_frame() => Some(ErrorCode::BadFrame),
            Self::Read(_) | Self::Write(_) | Self::Encode(_) => None,
            Self::UnexpectedReply { .. } => Some(ErrorCode::UnexpectedMessage),
            Self::BadPayload(_) => Some(ErrorCode::BadFrame),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufReader, Cursor};
    use std::net::{TcpListener, TcpStream};
    use std::thread;
    use std::time::Duration;

    use pbc::{Instruction as I, Program, encode_all};
    use vm::{ActRecord, Fault, MEMORY_CELLS, TurnResult, run_turn};

    use super::*;

    /// The bytes of one frame.
    fn frame(kind: MessageType, payload: &str) -> Vec<u8> {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, kind, payload.as_bytes()).unwrap();
        bytes
    }

    /// Runs `code` against a client that already sent `replies`. Returns the result, the
    /// bytes the client received, and how many bytes of `replies` were left unread.
    fn turn(code: &[I], replies: &[u8]) -> (Result<TurnResult, HostError>, Vec<u8>, usize) {
        let program = Program::from_parts(Vec::new(), encode_all(code)).unwrap();
        let mut reader = Cursor::new(replies);
        let mut sent = Vec::new();
        let mut host = RemoteHost::new(&mut reader, &mut sent);
        let result = run_turn(&program, &mut [0; MEMORY_CELLS], 1000, &mut host);
        let read = usize::try_from(reader.position()).unwrap();
        (result, sent, replies.len() - read)
    }

    /// The error of `RAND` when the client sends `reply`.
    fn rand_error(reply: &[u8]) -> HostError {
        turn(&[I::Rand, I::Halt], reply).0.unwrap_err()
    }

    #[test]
    fn each_callback_is_one_frame_out_and_one_back() {
        let replies = [
            frame(MessageType::Sensed, r#"{"value":-1}"#),
            frame(MessageType::Drew, r#"{"value":-9223372036854775808}"#),
            frame(MessageType::Acted, r#"{"ok":false}"#),
            // The client's next request: not the bridge's to read.
            frame(MessageType::Exec, "{}"),
        ]
        .concat();
        let code = [
            I::Sense(7),
            I::Trace,
            I::Rand,
            I::Trace,
            I::PushI16(-3),
            I::Act(3),
            I::Trace,
            I::Halt,
        ];
        let (result, sent, unread) = turn(&code, &replies);
        let result = result.unwrap();
        assert_eq!(result.trace, [-1, i64::MIN, 0]);
        assert_eq!(result.fault, None);
        let act = ActRecord {
            action: Action::Eat,
            arg: -3,
            ok: false,
        };
        assert_eq!(result.act, Some(act));
        let expected = [
            frame(MessageType::Sense, r#"{"k":7}"#),
            frame(MessageType::Rand, "{}"),
            frame(MessageType::Act, r#"{"kind":"EAT","arg":-3}"#),
        ]
        .concat();
        assert_eq!(sent, expected);
        assert_eq!(unread, frame(MessageType::Exec, "{}").len());
    }

    #[test]
    fn a_sensed_fault_ends_the_turn_with_a_result() {
        let reply = frame(MessageType::Sensed, r#"{"fault":"BadSensor"}"#);
        let (result, _, _) = turn(&[I::Sense(200), I::Halt], &reply);
        assert_eq!(result.unwrap().fault, Some(Fault::BadSensor));
    }

    #[test]
    fn a_load_fault_in_sensed_is_a_bad_frame() {
        // K.3 names this case.
        let reply = frame(MessageType::Sensed, r#"{"fault":"BadHeader"}"#);
        let (result, _, _) = turn(&[I::Sense(0), I::Halt], &reply);
        let error = result.unwrap_err();
        assert!(matches!(error, HostError::BadPayload(_)), "{error:?}");
        assert_eq!(error.error_code(), Some(ErrorCode::BadFrame));
    }

    #[test]
    fn only_the_answer_of_the_pending_callback_is_accepted() {
        let callbacks: [(&[I], MessageType); 3] = [
            (&[I::Sense(0), I::Halt], MessageType::Sensed),
            (&[I::PushI16(0), I::Act(0), I::Halt], MessageType::Acted),
            (&[I::Rand, I::Halt], MessageType::Drew),
        ];
        for (code, expected) in callbacks {
            for kind in MessageType::ALL {
                if kind == expected {
                    continue;
                }
                // Invalid JSON on purpose: the type is checked first.
                let error = turn(code, &frame(kind, "not json")).0.unwrap_err();
                assert_eq!(
                    error.error_code(),
                    Some(ErrorCode::UnexpectedMessage),
                    "{kind:?} for {expected:?}: {error:?}"
                );
            }
        }
    }

    #[test]
    fn an_invalid_answer_is_a_bad_frame() {
        for payload in ["", "not json", "{}", r#"{"value":"5"}"#, r#"{"value":1.5}"#] {
            let error = rand_error(&frame(MessageType::Drew, payload));
            assert_eq!(error.error_code(), Some(ErrorCode::BadFrame), "{payload}");
        }
        // Unknown type, then one byte over the client's limit (K.2).
        let too_long = [&[0x1B][..], &(MAX_CLIENT_LEN + 1).to_be_bytes()].concat();
        for bytes in [&[0x42, 0, 0, 0, 0][..], &too_long] {
            let error = rand_error(bytes);
            assert_eq!(error.error_code(), Some(ErrorCode::BadFrame), "{error:?}");
        }
    }

    #[test]
    fn a_client_that_leaves_gets_no_error() {
        let reply = frame(MessageType::Drew, r#"{"value":5}"#);
        for len in 0..reply.len() {
            let error = rand_error(&reply[..len]);
            assert_eq!(error.error_code(), None, "{len} bytes: {error:?}");
        }
    }

    #[test]
    fn a_callback_that_cannot_be_sent_stops_the_turn() {
        /// A connection the client has closed.
        struct Closed;
        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let reply = frame(MessageType::Drew, r#"{"value":5}"#);
        let mut reader = Cursor::new(&reply);
        let error = RemoteHost::new(&mut reader, &mut Closed)
            .rand()
            .unwrap_err();
        assert!(matches!(error, HostError::Write(_)), "{error:?}");
        assert_eq!(error.error_code(), None);
        assert_eq!(
            reader.position(),
            0,
            "nothing was asked, so nothing is read"
        );
    }

    /// Two connected sockets: the server's, then the client's.
    fn connected() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        // So that a bug fails the test instead of blocking it.
        for stream in [&server, &client] {
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
        }
        (server, client)
    }

    #[test]
    fn a_turn_runs_over_tcp() {
        let (server, mut client) = connected();
        let answers = thread::spawn(move || {
            for value in 1..=3 {
                let request = read_frame(&mut client, crate::MAX_SERVER_LEN).unwrap();
                assert_eq!(request.kind, MessageType::Rand);
                let reply = format!(r#"{{"value":{value}}}"#);
                write_frame(&mut client, MessageType::Drew, reply.as_bytes()).unwrap();
            }
        });
        let code = [
            I::Rand,
            I::Trace,
            I::Rand,
            I::Trace,
            I::Rand,
            I::Trace,
            I::Halt,
        ];
        let program = Program::from_parts(Vec::new(), encode_all(&code)).unwrap();
        let mut reader = BufReader::new(&server);
        let mut writer = &server;
        let mut host = RemoteHost::new(&mut reader, &mut writer);
        let result = run_turn(&program, &mut [0; MEMORY_CELLS], 1000, &mut host).unwrap();
        assert_eq!(result.trace, [1, 2, 3]);
        answers.join().unwrap();
    }

    #[test]
    fn a_silent_client_stops_the_turn_at_the_read_timeout() {
        let (server, _client) = connected();
        server
            .set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let error = RemoteHost::new(&mut &server, &mut &server)
            .rand()
            .unwrap_err();
        assert!(
            matches!(error, HostError::Read(FrameError::Io(_))),
            "{error:?}"
        );
        assert_eq!(error.error_code(), None);
    }
}
