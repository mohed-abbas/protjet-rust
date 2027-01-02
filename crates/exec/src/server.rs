//! Le serveur d'exécution distante

use std::io::{self, BufReader, BufWriter, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

use sha2::{Digest, Sha256};
use vm::{Host, MEMORY_CELLS, Memory};

use crate::frame::{MAX_CLIENT_LEN, read_frame, write_frame};
use crate::message::{ErrorCode, ErrorMessage, Exec, ExecResult, Message, Ready, Session};
use crate::remote_host::{HostError, RemoteHost};
use crate::session::{SESSIONS_MAX, Sessions};

/// La seule version du protocole gérée (K.3).
pub const PROTO: i64 = 1;

/// Le nom de la spécification, annoncé dans `READY`.
pub const SPEC_NAME: &str = "PBC1";

/// Un client muet pendant ce temps est considéré comme parti : sa connexion est fermée
/// sans `ERROR` (K.8, D-019).
const SILENCE_MAX: Duration = Duration::from_secs(300);

/// Pourquoi une connexion s'arrête.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// Envoyer cette erreur, puis fermer (K.8).
    Error(ErrorMessage),
    /// Fermer sans rien envoyer : fin du flux, trame coupée ou erreur d'entrée-sortie.
    Silently,
}

/// Un rappel sans réponse utilisable arrête la connexion, sans `RESULT` (K.6, D-019).
impl From<HostError> for Stop {
    fn from(failure: HostError) -> Self {
        match failure.error_code() {
            Some(code) => refuse(code, failure.to_string()),
            None => Self::Silently,
        }
    }
}

/// Le transport d'une connexion, vu du serveur.
pub trait Link {
    /// Reçoit le prochain message du client.
    fn receive(&mut self) -> Result<Message, Stop>;
    /// Envoie un message au client.
    fn send(&mut self, message: &Message) -> Result<(), Stop>;
    /// L'hôte d'une exécution : il pose les rappels au client, sur ce transport (K.6).
    fn host(&mut self) -> impl Host<Error = HostError>;
}

/// Un transport en trames binaires (K.2), par exemple une socket TCP.
#[derive(Debug)]
pub struct BinaryLink<R, W> {
    reader: R,
    writer: W,
}

impl<R: Read, W: Write> BinaryLink<R, W> {
    /// Un transport qui lit dans `reader` et écrit dans `writer`.
    pub fn new(reader: R, writer: W) -> Self {
        Self { reader, writer }
    }
}

impl<R: Read, W: Write> Link for BinaryLink<R, W> {
    fn receive(&mut self) -> Result<Message, Stop> {
        let frame = read_frame(&mut self.reader, MAX_CLIENT_LEN).map_err(|error| {
            if error.is_bad_frame() {
                refuse(ErrorCode::BadFrame, error.to_string())
            } else {
                Stop::Silently
            }
        })?;
        Message::from_frame(frame).map_err(|error| refuse(ErrorCode::BadFrame, error.to_string()))
    }

    fn send(&mut self, message: &Message) -> Result<(), Stop> {
        let frame = message.to_frame().map_err(|_| Stop::Silently)?;
        write_frame(&mut self.writer, frame.kind, &frame.payload).map_err(|_| Stop::Silently)
    }

    fn host(&mut self) -> impl Host<Error = HostError> {
        RemoteHost::new(&mut self.reader, &mut self.writer)
    }
}

/// Écoute sur `address` et sert les connexions, sans fin (D-013).
pub fn listen(address: &str) -> io::Result<()> {
    let listener = TcpListener::bind(address)?;
    serve_all(&listener);
    Ok(())
}

/// Sert chaque connexion de `listener` dans son propre fil d'exécution (D-013).
pub fn serve_all(listener: &TcpListener) {
    // Une connexion refusée par le système n'arrête pas le serveur.
    for stream in listener.incoming().flatten() {
        // `thread::spawn` paniquerait si le système refusait un fil de plus. Ici, seule
        // cette connexion est fermée.
        let _ = thread::Builder::new().spawn(move || serve_tcp(&stream, SILENCE_MAX));
    }
}

/// Sert une connexion TCP, puis la ferme. `silence_max` borne chaque attente du client.
fn serve_tcp(stream: &TcpStream, silence_max: Duration) {
    // Ces deux réglages n'échouent que pour une durée nulle.
    let _ = stream.set_read_timeout(Some(silence_max));
    let _ = stream.set_write_timeout(Some(silence_max));
    serve(&mut BinaryLink::new(
        BufReader::new(stream),
        BufWriter::new(stream),
    ));
    // Le client voit la fin de la connexion juste après le dernier message.
    let _ = stream.shutdown(Shutdown::Both);
}

/// Sert une connexion de bout en bout (K.4), puis rend la main pour la fermer.
pub fn serve(link: &mut impl Link) {
    if let Err(Stop::Error(error)) = run(link) {
        // La connexion se ferme ensuite, même si cet envoi échoue.
        let _ = link.send(&Message::Error(error));
    }
}

/// La machine à états d'une connexion (K.4) : l'accueil, puis les demandes.
fn run(link: &mut impl Link) -> Result<(), Stop> {
    // Greeting : seul `OPEN` est permis.
    match link.receive()? {
        Message::Open(open) if open.proto == PROTO => link.send(&Message::Ready(ready()))?,
        Message::Open(open) => {
            let reason = format!("proto {} non géré, seul {PROTO} l'est", open.proto);
            return Err(refuse(ErrorCode::BadProto, reason));
        }
        other => return Err(unexpected(&other)),
    }
    // Idle : `SUBMIT` et `EXEC`, jusqu'à la fin de la connexion.
    let mut sessions = Sessions::new();
    loop {
        let reply = match link.receive()? {
            Message::Submit(bytes) => submit(&bytes, &mut sessions)?,
            Message::Exec(exec) => execute(exec, &sessions, link)?,
            other => return Err(unexpected(&other)),
        };
        link.send(&reply)?;
    }
}

/// La réponse à `OPEN`.
fn ready() -> Ready {
    Ready {
        proto: PROTO,
        spec: SPEC_NAME.to_string(),
        spec_version: pbc::SPEC_VERSION.to_string(),
        sessions_max: u32::from(SESSIONS_MAX),
    }
}

/// Charge le programme d'un `SUBMIT` et renvoie `SESSION`.
fn submit(bytes: &[u8], sessions: &mut Sessions) -> Result<Message, Stop> {
    let program =
        pbc::load(bytes).map_err(|error| refuse(ErrorCode::BadProgram, error.to_string()))?;
    // A.1 : la taille du code tient toujours dans un `u32`.
    let code_len = u32::try_from(program.code().len())
        .map_err(|_| refuse(ErrorCode::BadProgram, "code trop long"))?;
    let pbc_sha256 = sha256_hex(bytes);
    let reply = match sessions.add(program) {
        Some(session) => Message::Session(Session {
            session,
            pbc_sha256,
            code_len,
        }),
        // K.8 : ce refus ne ferme pas la connexion.
        None => Message::Error(error(
            ErrorCode::TooManySessions,
            format!("{SESSIONS_MAX} sessions déjà ouvertes"),
        )),
    };
    Ok(reply)
}

/// Lance le programme d'un `EXEC`, pose ses rappels sur `link`, et renvoie `RESULT`.
fn execute(exec: Exec, sessions: &Sessions, link: &mut impl Link) -> Result<Message, Stop> {
    let Some(program) = sessions.get(&exec.session) else {
        // K.8 : ce refus ne ferme pas la connexion.
        let reason = format!("session {} inconnue", exec.session);
        return Ok(Message::Error(error(ErrorCode::NoSuchSession, reason)));
    };
    let mut mem = Memory::try_from(exec.mem.as_slice()).map_err(|_| {
        let reason = format!("mem a {} valeurs au lieu de {MEMORY_CELLS}", exec.mem.len());
        refuse(ErrorCode::BadMemory, reason)
    })?;
    let budget = u16::try_from(exec.budget)
        .ok()
        .filter(|&budget| budget > 0)
        .ok_or_else(|| {
            let reason = format!("budget {} hors de 1..=65535", exec.budget);
            refuse(ErrorCode::BadBudget, reason)
        })?;
    let turn = vm::run_turn(program, &mut mem, budget, &mut link.host())?;
    Ok(Message::Result(ExecResult::from_turn(&mem, turn)))
}

/// Une erreur de K.8, avec son explication.
fn error(code: ErrorCode, message: impl Into<String>) -> ErrorMessage {
    ErrorMessage {
        code,
        message: message.into(),
    }
}

/// Une erreur qui ferme la connexion.
fn refuse(code: ErrorCode, message: impl Into<String>) -> Stop {
    Stop::Error(error(code, message))
}

/// Un message valide, mais interdit à ce moment-là (K.4).
fn unexpected(message: &Message) -> Stop {
    let reason = format!("{:?} n'est pas permis ici", message.kind());
    refuse(ErrorCode::UnexpectedMessage, reason)
}

/// L'empreinte SHA-256, en hexadécimal minuscule.
fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use pbc::Instruction as I;
    use vm::{ActRecord, Action, Fault, SenseAnswer};

    use super::*;
    use crate::frame::{FrameError, MAX_SERVER_LEN, MessageType};
    use crate::message::{Act, Acted, Drew, Open, Sense, SessionId};

    /// Sert les messages donnés, et renvoie les réponses et le nombre de messages restés
    /// sans lecture.
    fn run_script(incoming: Vec<Message>) -> (Vec<Message>, usize) {
        let input = frames(&incoming);
        let mut unread = input.as_slice();
        let mut output = Vec::new();
        serve(&mut BinaryLink::new(&mut unread, &mut output));
        (read_all(&output), read_all(unread).len())
    }

    /// Les réponses du serveur, après un `OPEN` et son `READY`.
    fn replies_after_open(messages: Vec<Message>) -> (Vec<Message>, usize) {
        let mut incoming = vec![open(PROTO)];
        incoming.extend(messages);
        let (mut sent, left) = run_script(incoming);
        assert_eq!(sent.remove(0), Message::Ready(ready()));
        (sent, left)
    }

    fn open(proto: i64) -> Message {
        Message::Open(Open {
            proto,
            client: None,
        })
    }

    /// Les octets d'un fichier `.pbc` sans constante.
    fn pbc_file(code: &[I]) -> Vec<u8> {
        let code = pbc::encode_all(code);
        let mut bytes = b"PBC1".to_vec();
        bytes.extend_from_slice(&[0x01, 0x00, 0x00, 0x00]);
        bytes.extend_from_slice(&u32::try_from(code.len()).unwrap().to_be_bytes());
        bytes.extend_from_slice(&code);
        bytes
    }

    fn session(text: &str) -> SessionId {
        SessionId::try_from(text.to_string()).unwrap()
    }

    fn exec(id: &str, mem: Vec<i64>, budget: i64) -> Message {
        Message::Exec(Exec {
            session: session(id),
            mem,
            budget,
        })
    }

    /// Le code d'erreur d'un message, s'il en est une.
    fn code(message: &Message) -> Option<ErrorCode> {
        match message {
            Message::Error(error) => Some(error.code),
            _ => None,
        }
    }

    /// Un programme qui écrit `42` en `mem[3]`, trace `7`, puis s'arrête.
    fn writer() -> Vec<u8> {
        pbc_file(&[
            I::PushI16(42),
            I::Store(3),
            I::PushI16(7),
            I::Trace,
            I::Halt,
        ])
    }

    #[test]
    fn open_gets_ready_with_the_spec_version() {
        let (sent, _) = run_script(vec![open(PROTO)]);
        assert_eq!(
            sent,
            [Message::Ready(Ready {
                proto: 1,
                spec: "PBC1".to_string(),
                spec_version: pbc::SPEC_VERSION.to_string(),
                sessions_max: 16,
            })]
        );
    }

    #[test]
    fn another_proto_is_bad_proto_and_closes() {
        let (sent, left) = run_script(vec![open(2), open(PROTO)]);
        assert_eq!(sent.len(), 1);
        assert_eq!(code(&sent[0]), Some(ErrorCode::BadProto));
        assert_eq!(left, 1, "rien n'est lu après l'erreur");
    }

    #[test]
    fn greeting_accepts_only_open() {
        for first in [
            Message::Submit(writer()),
            exec("1", vec![0; 256], 10),
            Message::Rand,
        ] {
            let (sent, left) = run_script(vec![first.clone(), open(PROTO)]);
            assert_eq!(sent.len(), 1, "{first:?}");
            assert_eq!(code(&sent[0]), Some(ErrorCode::UnexpectedMessage));
            assert_eq!(left, 1);
        }
    }

    #[test]
    fn idle_refuses_what_is_not_submit_or_exec() {
        for message in [
            open(PROTO),
            Message::Rand,
            Message::Sensed(SenseAnswer::Value(1)),
            Message::Ready(ready()),
        ] {
            let (sent, left) = replies_after_open(vec![message.clone(), Message::Submit(writer())]);
            assert_eq!(sent.len(), 1, "{message:?}");
            assert_eq!(code(&sent[0]), Some(ErrorCode::UnexpectedMessage));
            assert_eq!(left, 1);
        }
    }

    #[test]
    fn submit_gets_a_session_with_the_checksum_and_code_len() {
        let bytes = writer();
        let (sent, _) = replies_after_open(vec![Message::Submit(bytes.clone())]);
        let Message::Session(reply) = &sent[0] else {
            panic!("SESSION attendu : {sent:?}");
        };
        assert_eq!(reply.session, session("1"));
        assert_eq!(reply.pbc_sha256, sha256_hex(&bytes));
        assert_eq!(reply.code_len, 10);
    }

    #[test]
    fn a_bad_program_is_bad_program_and_closes() {
        let mut bytes = writer();
        bytes.push(0x00);
        let (sent, left) =
            replies_after_open(vec![Message::Submit(bytes), Message::Submit(writer())]);
        assert_eq!(sent.len(), 1);
        assert_eq!(code(&sent[0]), Some(ErrorCode::BadProgram));
        assert_eq!(left, 1);
    }

    #[test]
    fn a_17th_submit_is_refused_but_the_connection_stays_open() {
        let mut messages = vec![Message::Submit(writer()); 17];
        messages.push(exec("16", vec![0; 256], 100));
        let (sent, left) = replies_after_open(messages);
        assert_eq!(sent.len(), 18);
        assert!(matches!(&sent[15], Message::Session(s) if s.session == session("16")));
        assert_eq!(code(&sent[16]), Some(ErrorCode::TooManySessions));
        assert!(matches!(sent[17], Message::Result(_)));
        assert_eq!(left, 0);
    }

    #[test]
    fn exec_runs_the_program_and_keeps_the_session() {
        let mut mem = vec![0; 256];
        mem[0] = -5;
        let run = exec("1", mem.clone(), 1000);
        let (sent, _) = replies_after_open(vec![Message::Submit(writer()), run.clone(), run]);

        assert_eq!(sent[1], sent[2], "un EXEC ne détruit pas la session");
        let Message::Result(result) = &sent[1] else {
            panic!("RESULT attendu");
        };
        assert_eq!((result.mem[0], result.mem[3]), (-5, 42));
        assert_eq!(result.trace, [7]);
        assert_eq!(result.fault, None);
        // 2 PUSHI16 à 1, STORE à 4, TRACE à 1 (B.3).
        assert_eq!(result.gas_used, 7);
    }

    #[test]
    fn an_unknown_session_is_refused_but_the_connection_stays_open() {
        let (sent, left) = replies_after_open(vec![
            Message::Submit(writer()),
            exec("2", vec![0; 256], 100),
            exec("1", vec![0; 256], 100),
        ]);
        assert_eq!(code(&sent[1]), Some(ErrorCode::NoSuchSession));
        assert!(matches!(sent[2], Message::Result(_)));
        assert_eq!(left, 0);
    }

    #[test]
    fn checks_memory_size_and_budget() {
        let cases = [
            (vec![0; 255], 100, ErrorCode::BadMemory),
            (vec![0; 257], 100, ErrorCode::BadMemory),
            (vec![0; 256], 0, ErrorCode::BadBudget),
            (vec![0; 256], -1, ErrorCode::BadBudget),
            (vec![0; 256], 65_536, ErrorCode::BadBudget),
        ];
        for (mem, budget, wanted) in cases {
            let (sent, left) = replies_after_open(vec![
                Message::Submit(writer()),
                exec("1", mem, budget),
                exec("1", vec![0; 256], 100),
            ]);
            assert_eq!(sent.len(), 2, "{wanted:?}");
            assert_eq!(code(&sent[1]), Some(wanted));
            assert_eq!(left, 1, "{wanted:?} ferme la connexion");
        }
    }

    #[test]
    fn accepts_the_extreme_budgets() {
        for budget in [1, 65_535] {
            let (sent, _) = replies_after_open(vec![
                Message::Submit(writer()),
                exec("1", vec![0; 256], budget),
            ]);
            assert!(matches!(sent[1], Message::Result(_)), "{budget}");
        }
    }

    /// Un programme qui pose les trois rappels, et trace les deux valeurs reçues.
    fn asker() -> Vec<u8> {
        pbc_file(&[
            I::Sense(7),
            I::Trace,
            I::Rand,
            I::Trace,
            I::PushI16(-3),
            I::Act(3),
            I::Halt,
        ])
    }

    #[test]
    fn callbacks_go_to_the_client_and_the_connection_stays_open() {
        let run = exec("1", vec![0; 256], 1000);
        let answers = [
            Message::Sensed(SenseAnswer::Value(-1)),
            Message::Drew(Drew { value: 42 }),
            Message::Acted(Acted { ok: false }),
        ];
        let mut messages = vec![Message::Submit(asker())];
        for _ in 0..2 {
            messages.push(run.clone());
            messages.extend(answers.clone());
        }
        let (sent, left) = replies_after_open(messages);

        let (action, arg) = (Action::Eat, -3);
        let callbacks = [
            Message::Sense(Sense { k: 7 }),
            Message::Rand,
            Message::Act(Act { action, arg }),
        ];
        assert_eq!(sent.len(), 9);
        assert_eq!(sent[1..4], callbacks);
        let Message::Result(result) = &sent[4] else {
            panic!("RESULT attendu : {sent:?}");
        };
        assert_eq!(result.trace, [-1, 42]);
        let ok = false;
        assert_eq!(result.act, Some(ActRecord { action, arg, ok }));
        assert_eq!(sent[5..], sent[1..5], "mêmes réponses, même suite (K.5)");
        assert_eq!(left, 0);
    }

    #[test]
    fn a_sensor_the_client_refuses_is_a_fault_in_the_result() {
        let (sent, left) = replies_after_open(vec![
            Message::Submit(asker()),
            exec("1", vec![0; 256], 1000),
            Message::Sensed(SenseAnswer::Fault(Fault::BadSensor)),
            Message::Submit(writer()),
        ]);
        assert!(
            matches!(&sent[2], Message::Result(result) if result.fault == Some(Fault::BadSensor))
        );
        assert!(matches!(sent[3], Message::Session(_)));
        assert_eq!(left, 0);
    }

    #[test]
    fn executing_accepts_only_the_answer_of_the_callback() {
        let run = exec("1", vec![0; 256], 1000);
        for wrong in [
            Message::Acted(Acted { ok: true }),
            Message::Submit(writer()),
            run.clone(),
            open(PROTO),
        ] {
            let (sent, left) = replies_after_open(vec![
                Message::Submit(asker()),
                run.clone(),
                wrong.clone(),
                run.clone(),
            ]);
            // SESSION, SENSE, puis un seul ERROR et jamais de RESULT.
            assert_eq!(sent.len(), 3, "{wrong:?}");
            assert_eq!(code(&sent[2]), Some(ErrorCode::UnexpectedMessage));
            assert_eq!(left, 1, "{wrong:?} ferme la connexion");
        }
    }

    #[test]
    fn an_invalid_answer_is_a_bad_frame_and_a_missing_one_closes_silently() {
        let start = frames(&[
            open(PROTO),
            Message::Submit(asker()),
            exec("1", vec![0; 256], 1000),
        ]);
        let mut invalid = start.clone();
        // K.3 : une faute de chargement n'est pas une réponse à `SENSE`.
        let payload = br#"{"fault":"BadHeader"}"#;
        write_frame(&mut invalid, MessageType::Sensed, payload).unwrap();
        let sent = serve_bytes(invalid);
        assert_eq!(sent.len(), 4);
        assert_eq!(code(&sent[3]), Some(ErrorCode::BadFrame));

        // Le client part pendant le rappel.
        let sent = serve_bytes(start);
        assert_eq!(sent.len(), 3, "ni RESULT ni ERROR : {sent:?}");
        assert_eq!(sent[2], Message::Sense(Sense { k: 7 }));
    }

    #[test]
    fn sha256_is_lowercase_hex() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    /// Les octets d'une suite de messages, comme le client les envoie.
    fn frames(messages: &[Message]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for message in messages {
            let frame = message.to_frame().unwrap();
            write_frame(&mut bytes, frame.kind, &frame.payload).unwrap();
        }
        bytes
    }

    /// Les messages écrits par le serveur.
    fn read_all(bytes: &[u8]) -> Vec<Message> {
        let mut reader = Cursor::new(bytes);
        let mut messages = Vec::new();
        while let Ok(frame) = read_frame(&mut reader, MAX_SERVER_LEN) {
            messages.push(Message::from_frame(frame).unwrap());
        }
        messages
    }

    /// Sert des octets bruts, et renvoie les messages du serveur.
    fn serve_bytes(input: Vec<u8>) -> Vec<Message> {
        let mut output = Vec::new();
        serve(&mut BinaryLink::new(Cursor::new(input), &mut output));
        read_all(&output)
    }

    #[test]
    fn serves_binary_frames() {
        let input = frames(&[
            open(PROTO),
            Message::Submit(writer()),
            exec("1", vec![0; 256], 50),
        ]);
        let sent = serve_bytes(input);
        assert_eq!(sent.len(), 3);
        assert!(matches!(sent[1], Message::Session(_)));
        assert!(matches!(sent[2], Message::Result(_)));
    }

    #[test]
    fn a_bad_frame_gets_bad_frame() {
        let mut unknown_type = frames(&[open(PROTO)]);
        unknown_type.extend_from_slice(&[0x10, 0, 0, 0, 0]);
        let mut too_long = frames(&[open(PROTO)]);
        too_long.extend_from_slice(&[0x13, 0xFF, 0xFF, 0xFF, 0xFF]);
        let mut bad_json = frames(&[open(PROTO)]);
        bad_json.extend_from_slice(&[0x15, 0, 0, 0, 1, b'{']);
        let mut bad_session = frames(&[open(PROTO)]);
        let payload = br#"{"session":"a b","mem":[],"budget":1}"#;
        write_frame(&mut bad_session, MessageType::Exec, payload).unwrap();

        for input in [unknown_type, too_long, bad_json, bad_session] {
            let sent = serve_bytes(input);
            assert_eq!(sent.len(), 2);
            assert_eq!(code(&sent[1]), Some(ErrorCode::BadFrame));
        }
    }

    #[test]
    fn a_cut_frame_closes_without_error() {
        let mut input = frames(&[open(PROTO), Message::Submit(writer())]);
        input.truncate(input.len() - 1);
        let sent = serve_bytes(input);
        assert_eq!(sent, [Message::Ready(ready())]);
    }

    /// Un client TCP : envoie des messages, puis lit une réponse par message.
    fn talk(stream: &mut TcpStream, messages: &[Message]) -> Vec<Message> {
        stream.write_all(&frames(messages)).unwrap();
        (0..messages.len())
            .map(|_| Message::from_frame(read_frame(stream, MAX_SERVER_LEN).unwrap()).unwrap())
            .collect()
    }

    #[test]
    fn serves_several_tcp_connections_at_once() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || serve_all(&listener));

        // Une connexion ouverte puis fermée tout de suite n'arrête pas le serveur.
        drop(TcpStream::connect(address).unwrap());
        // La première connexion reste ouverte pendant que la seconde travaille.
        let mut first = TcpStream::connect(address).unwrap();
        assert_eq!(talk(&mut first, &[open(PROTO)]), [Message::Ready(ready())]);
        let mut second = TcpStream::connect(address).unwrap();
        let sent = talk(
            &mut second,
            &[
                open(PROTO),
                Message::Submit(writer()),
                exec("1", vec![0; 256], 50),
            ],
        );
        assert!(matches!(sent[2], Message::Result(_)));
        assert!(matches!(
            talk(&mut first, &[Message::Submit(writer())])[0],
            Message::Session(_)
        ));
    }

    #[test]
    fn a_silent_client_is_closed_without_error() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        // Pour qu'une erreur fasse échouer le test au lieu de le bloquer.
        client
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let (server, _) = listener.accept().unwrap();
        let server = thread::spawn(move || serve_tcp(&server, Duration::from_millis(50)));

        let start = [
            open(PROTO),
            Message::Submit(asker()),
            exec("1", vec![0; 256], 1000),
        ];
        let sent = talk(&mut client, &start);
        assert_eq!(sent[2], Message::Sense(Sense { k: 7 }));
        // Le client ne répond pas, et garde la connexion ouverte.
        let end = read_frame(&mut client, MAX_SERVER_LEN);
        assert!(matches!(end, Err(FrameError::Closed)), "{end:?}");
        server.join().unwrap();
    }
}
