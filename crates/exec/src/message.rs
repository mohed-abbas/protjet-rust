//! Les messages du protocole et leur charge utile JSON

use std::fmt;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use thiserror::Error;
use vm::{ActRecord, Action, Fault, Memory, SenseAnswer, TurnResult};

use crate::frame::{Frame, MessageType};

/// Un message du protocole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// `OPEN` : le client ouvre la conversation.
    Open(Open),
    /// `READY` : le serveur répond à `OPEN`.
    Ready(Ready),
    /// `SUBMIT` : les octets bruts d'un fichier `.pbc`.
    Submit(Vec<u8>),
    /// `SESSION` : le serveur répond à `SUBMIT`.
    Session(Session),
    /// `EXEC` : le client lance une exécution.
    Exec(Exec),
    /// `SENSE` : le serveur demande la valeur d'un capteur.
    Sense(Sense),
    /// `SENSED` : la valeur du capteur, ou une faute.
    Sensed(SenseAnswer),
    /// `ACT` : le serveur demande une action.
    Act(Act),
    /// `ACTED` : l'issue de l'action.
    Acted(Acted),
    /// `RAND` : le serveur demande un nombre au hasard.
    Rand,
    /// `DREW` : le nombre tiré par le client.
    Drew(Drew),
    /// `RESULT` : le résultat d'une exécution.
    Result(ExecResult),
    /// `ERROR` : une erreur.
    Error(ErrorMessage),
}

impl Message {
    /// Le type de trame de ce message.
    pub fn kind(&self) -> MessageType {
        match self {
            Self::Open(_) => MessageType::Open,
            Self::Ready(_) => MessageType::Ready,
            Self::Submit(_) => MessageType::Submit,
            Self::Session(_) => MessageType::Session,
            Self::Exec(_) => MessageType::Exec,
            Self::Sense(_) => MessageType::Sense,
            Self::Sensed(_) => MessageType::Sensed,
            Self::Act(_) => MessageType::Act,
            Self::Acted(_) => MessageType::Acted,
            Self::Rand => MessageType::Rand,
            Self::Drew(_) => MessageType::Drew,
            Self::Result(_) => MessageType::Result,
            Self::Error(_) => MessageType::Error,
        }
    }

    /// Transforme le message en trame.
    pub fn to_frame(&self) -> Result<Frame, serde_json::Error> {
        let payload = match self {
            Self::Open(open) => serde_json::to_vec(open)?,
            Self::Ready(ready) => serde_json::to_vec(ready)?,
            Self::Submit(bytes) => bytes.clone(),
            Self::Session(session) => serde_json::to_vec(session)?,
            Self::Exec(exec) => serde_json::to_vec(exec)?,
            Self::Sense(sense) => serde_json::to_vec(sense)?,
            Self::Sensed(answer) => serde_json::to_vec(&SensedWire::from_answer(*answer))?,
            Self::Act(act) => serde_json::to_vec(&ActWire::from_act(*act))?,
            Self::Acted(acted) => serde_json::to_vec(acted)?,
            Self::Rand => serde_json::to_vec(&Empty {})?,
            Self::Drew(drew) => serde_json::to_vec(drew)?,
            Self::Result(result) => serde_json::to_vec(&ResultWire::from_result(result))?,
            Self::Error(error) => serde_json::to_vec(&ErrorWire::from_error(error))?,
        };
        Ok(Frame {
            kind: self.kind(),
            payload,
        })
    }

    /// Lit le message d'une trame. Les champs inconnus sont ignorés.
    /// Renvoie [`BadPayload`] si la charge utile est invalide.
    pub fn from_frame(frame: Frame) -> Result<Self, BadPayload> {
        let Frame { kind, payload } = frame;
        let bad = |reason: &str| BadPayload {
            kind,
            reason: reason.to_string(),
        };
        let message = match kind {
            MessageType::Open => Self::Open(json(kind, &payload)?),
            MessageType::Ready => Self::Ready(json(kind, &payload)?),
            MessageType::Submit => Self::Submit(payload),
            MessageType::Session => Self::Session(json(kind, &payload)?),
            MessageType::Exec => Self::Exec(json(kind, &payload)?),
            MessageType::Sense => Self::Sense(json(kind, &payload)?),
            MessageType::Sensed => {
                let wire: SensedWire = json(kind, &payload)?;
                Self::Sensed(wire.into_answer().map_err(bad)?)
            }
            MessageType::Act => {
                let wire: ActWire = json(kind, &payload)?;
                Self::Act(wire.into_act().map_err(bad)?)
            }
            MessageType::Acted => Self::Acted(json(kind, &payload)?),
            MessageType::Rand => {
                let Empty {} = json(kind, &payload)?;
                Self::Rand
            }
            MessageType::Drew => Self::Drew(json(kind, &payload)?),
            MessageType::Result => {
                let wire: ResultWire = json(kind, &payload)?;
                Self::Result(wire.into_result().map_err(bad)?)
            }
            MessageType::Error => {
                let wire: ErrorWire = json(kind, &payload)?;
                Self::Error(wire.into_error().map_err(bad)?)
            }
        };
        Ok(message)
    }
}

/// Lit une charge utile JSON du type attendu. Ce doit être un objet (K.3).
fn json<T: DeserializeOwned>(kind: MessageType, payload: &[u8]) -> Result<T, BadPayload> {
    // `serde` accepterait aussi un tableau : `[5]` pour `{"value":5}`.
    let first = payload
        .iter()
        .find(|byte| !matches!(byte, b' ' | b'\t' | b'\r' | b'\n'));
    if first != Some(&b'{') {
        return Err(BadPayload {
            kind,
            reason: "la charge utile doit être un objet JSON".to_string(),
        });
    }
    serde_json::from_slice(payload).map_err(|error| BadPayload {
        kind,
        reason: error.to_string(),
    })
}

/// Lit un entier. S'il dépasse un `i64`, il devient `i64::MIN` ou `i64::MAX` : il reste
/// hors bornes, et le serveur peut répondre `bad_budget` ou `bad_proto` (K.8).
fn clamped_i64<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    let number = serde_json::Number::deserialize(deserializer)?;
    if let Some(value) = number.as_i64() {
        return Ok(value);
    }
    // `serde_json` lit un entier trop grand comme un `u64` ou un `f64`.
    match number.as_f64() {
        Some(value) if value >= i64::MAX as f64 => Ok(i64::MAX),
        Some(value) if value <= i64::MIN as f64 => Ok(i64::MIN),
        _ => Err(serde::de::Error::custom("un entier est attendu")),
    }
}

/// Erreur : la charge utile est invalide (code `bad_frame`).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("charge utile de {kind:?} invalide : {reason}")]
pub struct BadPayload {
    /// Le type de la trame.
    pub kind: MessageType,
    /// La raison de l'erreur.
    pub reason: String,
}

/// Un identifiant de session : 1 à 64 caractères parmi `[A-Za-z0-9_-]` (K.4).
/// Il est vérifié à sa création, donc toujours valide.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SessionId(String);

impl SessionId {
    /// La longueur maximale d'un identifiant (K.4).
    pub const MAX_LEN: usize = 64;

    /// L'identifiant en texte.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// L'identifiant d'un numéro, en décimal : des chiffres, donc toujours valide.
    pub(crate) fn from_number(number: usize) -> Self {
        Self(number.to_string())
    }
}

/// Erreur : identifiant de session invalide.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("session invalide : 1 à 64 caractères pris dans [A-Za-z0-9_-]")]
pub struct BadSessionId;

impl TryFrom<String> for SessionId {
    type Error = BadSessionId;

    fn try_from(text: String) -> Result<Self, BadSessionId> {
        // Caractères ASCII seulement : la longueur en octets suffit.
        let allowed = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-';
        if text.is_empty() || text.len() > Self::MAX_LEN || !text.bytes().all(allowed) {
            return Err(BadSessionId);
        }
        Ok(Self(text))
    }
}

impl From<SessionId> for String {
    fn from(id: SessionId) -> Self {
        id.0
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// La charge utile de `OPEN`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Open {
    /// La version du protocole (seul `1` est accepté).
    #[serde(deserialize_with = "clamped_i64")]
    pub proto: i64,
    /// Le nom du client, facultatif.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
}

/// La charge utile de `READY`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ready {
    /// La version du protocole.
    pub proto: i64,
    /// Le nom de la spécification : `"PBC1"`.
    pub spec: String,
    /// La version de la spec (`pbc::SPEC_VERSION`).
    pub spec_version: String,
    /// Le nombre maximal de sessions par connexion.
    pub sessions_max: u32,
}

/// La charge utile de `SESSION`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    /// L'identifiant de la session.
    pub session: SessionId,
    /// Le SHA-256 du `.pbc`, en hexadécimal minuscule.
    pub pbc_sha256: String,
    /// La taille du code du programme.
    pub code_len: u32,
}

/// La charge utile de `EXEC`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exec {
    /// La session à exécuter.
    pub session: SessionId,
    /// La mémoire de départ. Sa taille est vérifiée par le serveur.
    pub mem: Vec<i64>,
    /// Le budget de gaz. Il est vérifié par le serveur.
    #[serde(deserialize_with = "clamped_i64")]
    pub budget: i64,
}

/// La charge utile de `SENSE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sense {
    /// Le numéro du capteur (E.3).
    pub k: u8,
}

/// La charge utile de `ACT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Act {
    /// L'action demandée.
    pub action: Action,
    /// Son argument.
    pub arg: i64,
}

/// La charge utile de `ACTED`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Acted {
    /// Vrai si l'action a réussi.
    pub ok: bool,
}

/// La charge utile de `DREW`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drew {
    /// Le nombre tiré par le client.
    pub value: i64,
}

/// La charge utile de `RESULT`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecResult {
    /// La mémoire finale.
    pub mem: Vec<i64>,
    /// Le gaz consommé.
    pub gas_used: u16,
    /// La faute, ou `None` s'il n'y en a pas.
    pub fault: Option<Fault>,
    /// L'action tentée, ou `None` si aucune.
    pub act: Option<ActRecord>,
    /// Les valeurs écrites par `TRACE`.
    pub trace: Vec<i64>,
}

impl ExecResult {
    /// Construit le `RESULT` d'un tour de la machine.
    pub fn from_turn(mem: &Memory, turn: TurnResult) -> Self {
        Self {
            mem: mem.to_vec(),
            gas_used: turn.gas_used,
            fault: turn.fault,
            act: turn.act,
            trace: turn.trace,
        }
    }
}

/// La charge utile de `ERROR`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorMessage {
    /// Le code d'erreur.
    pub code: ErrorCode,
    /// Une explication pour un humain.
    pub message: String,
}

/// Les codes d'erreur de K.8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    /// Trame ou charge utile invalide.
    BadFrame,
    /// Version de protocole non gérée.
    BadProto,
    /// Le `.pbc` envoyé est refusé par le chargeur.
    BadProgram,
    /// Trop de sessions ouvertes.
    TooManySessions,
    /// Session inconnue.
    NoSuchSession,
    /// `mem` n'a pas 256 valeurs.
    BadMemory,
    /// `budget` hors de `1..=65535`.
    BadBudget,
    /// Message interdit à ce moment-là (K.4).
    UnexpectedMessage,
}

impl ErrorCode {
    /// Les 8 codes, dans l'ordre de K.8.
    pub const ALL: [ErrorCode; 8] = [
        Self::BadFrame,
        Self::BadProto,
        Self::BadProgram,
        Self::TooManySessions,
        Self::NoSuchSession,
        Self::BadMemory,
        Self::BadBudget,
        Self::UnexpectedMessage,
    ];

    /// Le nom du code dans le JSON.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BadFrame => "bad_frame",
            Self::BadProto => "bad_proto",
            Self::BadProgram => "bad_program",
            Self::TooManySessions => "too_many_sessions",
            Self::NoSuchSession => "no_such_session",
            Self::BadMemory => "bad_memory",
            Self::BadBudget => "bad_budget",
            Self::UnexpectedMessage => "unexpected_message",
        }
    }

    /// Le code qui porte ce nom, s'il existe.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|code| code.as_str() == name)
    }

    /// Vrai si le serveur ferme la connexion après cette erreur (K.8).
    pub fn closes_connection(self) -> bool {
        !matches!(self, Self::TooManySessions | Self::NoSuchSession)
    }
}

// Formes JSON internes : les fautes, les actions et les codes y sont écrits par leur nom.

/// `{}`, la charge utile de `RAND`.
#[derive(Serialize, Deserialize)]
struct Empty {}

/// Le JSON de `SENSED` : `value` ou `fault`, pas les deux.
#[derive(Serialize, Deserialize)]
struct SensedWire {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fault: Option<String>,
}

impl SensedWire {
    fn from_answer(answer: SenseAnswer) -> Self {
        match answer {
            SenseAnswer::Value(value) => Self {
                value: Some(value),
                fault: None,
            },
            SenseAnswer::Fault(fault) => Self {
                value: None,
                fault: Some(fault.as_str().to_string()),
            },
        }
    }

    fn into_answer(self) -> Result<SenseAnswer, &'static str> {
        match (self.value, self.fault) {
            (Some(value), None) => Ok(SenseAnswer::Value(value)),
            // `BadHeader` n'est pas dans `Fault`, il est donc refusé (K.3).
            (None, Some(name)) => Fault::from_name(&name)
                .map(SenseAnswer::Fault)
                .ok_or("fault doit nommer une faute d'exécution de B.5"),
            _ => Err("SENSED porte value ou fault, un seul des deux"),
        }
    }
}

/// Le JSON de `ACT`.
#[derive(Serialize, Deserialize)]
struct ActWire {
    kind: String,
    arg: i64,
}

impl ActWire {
    fn from_act(act: Act) -> Self {
        Self {
            kind: act.action.as_str().to_string(),
            arg: act.arg,
        }
    }

    fn into_act(self) -> Result<Act, &'static str> {
        let action = Action::from_name(&self.kind).ok_or("action inconnue")?;
        Ok(Act {
            action,
            arg: self.arg,
        })
    }
}

/// Le JSON de l'action tentée, dans `RESULT`.
#[derive(Serialize, Deserialize)]
struct ActRecordWire {
    kind: String,
    arg: i64,
    ok: bool,
}

/// Le JSON de `RESULT`. Une faute ou une action absente s'écrit `null`.
#[derive(Serialize, Deserialize)]
struct ResultWire {
    mem: Vec<i64>,
    gas_used: u16,
    fault: Option<String>,
    act: Option<ActRecordWire>,
    trace: Vec<i64>,
}

impl ResultWire {
    fn from_result(result: &ExecResult) -> Self {
        Self {
            mem: result.mem.clone(),
            gas_used: result.gas_used,
            fault: result.fault.map(|fault| fault.as_str().to_string()),
            act: result.act.map(|record| ActRecordWire {
                kind: record.action.as_str().to_string(),
                arg: record.arg,
                ok: record.ok,
            }),
            trace: result.trace.clone(),
        }
    }

    fn into_result(self) -> Result<ExecResult, &'static str> {
        let fault = match self.fault {
            Some(name) => Some(Fault::from_name(&name).ok_or("faute inconnue")?),
            None => None,
        };
        let act = match self.act {
            Some(record) => Some(ActRecord {
                action: Action::from_name(&record.kind).ok_or("action inconnue")?,
                arg: record.arg,
                ok: record.ok,
            }),
            None => None,
        };
        Ok(ExecResult {
            mem: self.mem,
            gas_used: self.gas_used,
            fault,
            act,
            trace: self.trace,
        })
    }
}

/// Le JSON de `ERROR`.
#[derive(Serialize, Deserialize)]
struct ErrorWire {
    code: String,
    #[serde(default)]
    message: String,
}

impl ErrorWire {
    fn from_error(error: &ErrorMessage) -> Self {
        Self {
            code: error.code.as_str().to_string(),
            message: error.message.clone(),
        }
    }

    fn into_error(self) -> Result<ErrorMessage, &'static str> {
        let code = ErrorCode::from_name(&self.code).ok_or("code d'erreur inconnu")?;
        Ok(ErrorMessage {
            code,
            message: self.message,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(text: &str) -> SessionId {
        SessionId::try_from(text.to_string()).unwrap()
    }

    /// Lit une charge utile écrite à la main.
    fn decode(kind: MessageType, payload: &str) -> Result<Message, BadPayload> {
        Message::from_frame(Frame {
            kind,
            payload: payload.as_bytes().to_vec(),
        })
    }

    /// La charge utile JSON d'un message, en texte.
    fn encode(message: &Message) -> String {
        String::from_utf8(message.to_frame().unwrap().payload).unwrap()
    }

    /// Un exemple de chacun des 13 messages.
    fn samples() -> Vec<Message> {
        vec![
            Message::Open(Open {
                proto: 1,
                client: Some("demo".to_string()),
            }),
            Message::Ready(Ready {
                proto: 1,
                spec: "PBC1".to_string(),
                spec_version: "1.2.3".to_string(),
                sessions_max: 16,
            }),
            Message::Submit(vec![0x50, 0x42, 0x43, 0x31, 0xFF]),
            Message::Session(Session {
                session: session("1"),
                pbc_sha256: "ab".repeat(32),
                code_len: 42,
            }),
            Message::Exec(Exec {
                session: session("s-1_A"),
                mem: vec![-3; 256],
                budget: 1000,
            }),
            Message::Sense(Sense { k: 7 }),
            Message::Sensed(SenseAnswer::Value(-1)),
            Message::Sensed(SenseAnswer::Fault(Fault::BadSensor)),
            Message::Act(Act {
                action: Action::Move,
                arg: 0,
            }),
            Message::Acted(Acted { ok: true }),
            Message::Rand,
            Message::Drew(Drew { value: i64::MIN }),
            Message::Result(ExecResult {
                mem: vec![98; 256],
                gas_used: 137,
                fault: Some(Fault::OutOfGas),
                act: Some(ActRecord {
                    action: Action::Eat,
                    arg: 2,
                    ok: false,
                }),
                trace: vec![1, 7],
            }),
            Message::Error(ErrorMessage {
                code: ErrorCode::NoSuchSession,
                message: "session inconnue".to_string(),
            }),
        ]
    }

    #[test]
    fn every_message_survives_a_round_trip() {
        let samples = samples();
        for message in &samples {
            let frame = message.to_frame().unwrap();
            assert_eq!(frame.kind, message.kind());
            assert_eq!(&Message::from_frame(frame).unwrap(), message);
        }
        // Les 13 types sont couverts.
        for kind in MessageType::ALL {
            assert!(samples.iter().any(|m| m.kind() == kind), "{kind:?}");
        }
    }

    #[test]
    fn writes_the_json_of_the_spec() {
        let samples = samples();
        assert_eq!(
            encode(&samples[1]),
            r#"{"proto":1,"spec":"PBC1","spec_version":"1.2.3","sessions_max":16}"#
        );
        assert_eq!(encode(&Message::Sense(Sense { k: 7 })), r#"{"k":7}"#);
        assert_eq!(encode(&samples[6]), r#"{"value":-1}"#);
        assert_eq!(encode(&samples[7]), r#"{"fault":"BadSensor"}"#);
        assert_eq!(encode(&samples[8]), r#"{"kind":"MOVE","arg":0}"#);
        assert_eq!(encode(&Message::Rand), "{}");
        assert_eq!(
            encode(&samples[13]),
            r#"{"code":"no_such_session","message":"session inconnue"}"#
        );
    }

    #[test]
    fn writes_null_for_no_fault_and_no_action() {
        let result = Message::Result(ExecResult {
            mem: vec![0; 2],
            gas_used: 0,
            fault: None,
            act: None,
            trace: vec![],
        });
        assert_eq!(
            encode(&result),
            r#"{"mem":[0,0],"gas_used":0,"fault":null,"act":null,"trace":[]}"#
        );
    }

    #[test]
    fn submit_keeps_its_raw_bytes() {
        let bytes = vec![0x00, 0xFF, 0x7B, 0x0A];
        let frame = Message::Submit(bytes.clone()).to_frame().unwrap();
        assert_eq!(frame.payload, bytes);
        assert_eq!(Message::from_frame(frame), Ok(Message::Submit(bytes)));
    }

    #[test]
    fn open_without_a_client_name() {
        assert_eq!(
            decode(MessageType::Open, r#"{"proto":1}"#),
            Ok(Message::Open(Open {
                proto: 1,
                client: None
            }))
        );
    }

    #[test]
    fn ignores_unknown_fields() {
        assert_eq!(
            decode(MessageType::Drew, r#"{"value":5,"extra":[1,2]}"#),
            Ok(Message::Drew(Drew { value: 5 }))
        );
    }

    #[test]
    fn refuses_invalid_json() {
        for payload in ["", "{", r#"{"value":}"#, "[]", r#""text""#, "null", "42"] {
            let error = decode(MessageType::Drew, payload).unwrap_err();
            assert_eq!(error.kind, MessageType::Drew, "{payload}");
        }
    }

    #[test]
    fn refuses_a_payload_that_is_not_an_object() {
        // `serde` lit aussi une structure depuis un tableau : K.3 ne le permet pas.
        for (kind, payload) in [
            (MessageType::Open, "[1]"),
            (MessageType::Exec, r#"["1",[],1000]"#),
            (MessageType::Sensed, "[3]"),
            (MessageType::Acted, "[true]"),
            (MessageType::Rand, "[]"),
            (MessageType::Drew, " [5]"),
        ] {
            assert!(decode(kind, payload).is_err(), "{kind:?} {payload}");
        }
        // Des espaces autour de l'objet restent permis.
        assert_eq!(
            decode(MessageType::Drew, " \t\r\n{\"value\":5}\n"),
            Ok(Message::Drew(Drew { value: 5 }))
        );
    }

    #[test]
    fn numbers_too_big_for_an_i64_stay_out_of_range() {
        // Lisibles, pour que le serveur réponde `bad_budget` ou `bad_proto`.
        for (text, expected) in [
            ("9223372036854775807", i64::MAX),
            ("9223372036854775808", i64::MAX),
            ("99999999999999999999", i64::MAX),
            ("-99999999999999999999", i64::MIN),
        ] {
            let payload = format!(r#"{{"session":"1","mem":[],"budget":{text}}}"#);
            let Ok(Message::Exec(exec)) = decode(MessageType::Exec, &payload) else {
                panic!("EXEC illisible : {text}");
            };
            assert_eq!(exec.budget, expected, "{text}");

            let payload = format!(r#"{{"proto":{text}}}"#);
            let Ok(Message::Open(open)) = decode(MessageType::Open, &payload) else {
                panic!("OPEN illisible : {text}");
            };
            assert_eq!(open.proto, expected, "{text}");
        }
        // Ce qui n'est pas un entier reste une charge utile invalide.
        for text in ["1.5", "1000.0", r#""1000""#, "null", "[1000]"] {
            let payload = format!(r#"{{"session":"1","mem":[],"budget":{text}}}"#);
            assert!(decode(MessageType::Exec, &payload).is_err(), "{text}");
        }
    }

    #[test]
    fn refuses_a_missing_or_mistyped_field() {
        for payload in [
            r#"{}"#,
            r#"{"value":"5"}"#,
            r#"{"value":1.5}"#,
            r#"{"value":9223372036854775808}"#,
        ] {
            assert!(decode(MessageType::Drew, payload).is_err(), "{payload}");
        }
        assert!(decode(MessageType::Sense, r#"{"k":256}"#).is_err());
        assert!(decode(MessageType::Acted, r#"{"ok":1}"#).is_err());
    }

    #[test]
    fn session_ids_follow_k4() {
        let long = "a".repeat(SessionId::MAX_LEN);
        for good in ["1", "a-B_9", "-", long.as_str()] {
            assert!(SessionId::try_from(good.to_string()).is_ok(), "{good}");
        }
        let too_long = "a".repeat(SessionId::MAX_LEN + 1);
        for bad in ["", too_long.as_str(), "a b", "é", "1.0", "a/b", "1\n"] {
            assert_eq!(
                SessionId::try_from(bad.to_string()),
                Err(BadSessionId),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn a_malformed_session_is_a_bad_payload() {
        for payload in [
            r#"{"session":"","mem":[],"budget":1}"#,
            r#"{"session":"a b","mem":[],"budget":1}"#,
            r#"{"session":1,"mem":[],"budget":1}"#,
        ] {
            assert!(decode(MessageType::Exec, payload).is_err(), "{payload}");
        }
    }

    #[test]
    fn exec_keeps_memory_and_budget_for_the_server_to_check() {
        // Mauvaise taille et budget nul : le message reste lisible.
        let Ok(Message::Exec(exec)) = decode(
            MessageType::Exec,
            r#"{"session":"1","mem":[1,2,3],"budget":0}"#,
        ) else {
            panic!("EXEC illisible");
        };
        assert_eq!(exec.mem, [1, 2, 3]);
        assert_eq!(exec.budget, 0);
        // Un budget négatif ou trop grand reste lisible aussi.
        assert!(decode(MessageType::Exec, r#"{"session":"1","mem":[],"budget":-1}"#).is_ok());
        assert!(
            decode(
                MessageType::Exec,
                r#"{"session":"1","mem":[],"budget":70000}"#
            )
            .is_ok()
        );
    }

    #[test]
    fn sensed_carries_value_or_fault_never_both() {
        assert!(decode(MessageType::Sensed, r#"{"value":1,"fault":"BadSensor"}"#).is_err());
        assert!(decode(MessageType::Sensed, r#"{}"#).is_err());
        // `null` compte comme absent.
        assert_eq!(
            decode(MessageType::Sensed, r#"{"value":3,"fault":null}"#),
            Ok(Message::Sensed(SenseAnswer::Value(3)))
        );
    }

    #[test]
    fn sensed_accepts_every_runtime_fault_but_not_bad_header() {
        for fault in Fault::ALL {
            let payload = format!(r#"{{"fault":"{}"}}"#, fault.as_str());
            assert_eq!(
                decode(MessageType::Sensed, &payload),
                Ok(Message::Sensed(SenseAnswer::Fault(fault)))
            );
        }
        for name in ["BadHeader", "badsensor", "Nope"] {
            let payload = format!(r#"{{"fault":"{name}"}}"#);
            assert!(decode(MessageType::Sensed, &payload).is_err(), "{name}");
        }
    }

    #[test]
    fn refuses_unknown_action_fault_and_error_names() {
        assert!(decode(MessageType::Act, r#"{"kind":"FLY","arg":0}"#).is_err());
        assert!(
            decode(
                MessageType::Result,
                r#"{"mem":[],"gas_used":1,"fault":"BadHeader","act":null,"trace":[]}"#
            )
            .is_err()
        );
        assert!(decode(MessageType::Error, r#"{"code":"oops","message":""}"#).is_err());
    }

    #[test]
    fn only_two_error_codes_keep_the_connection_open() {
        for code in ErrorCode::ALL {
            let stays_open = matches!(code, ErrorCode::TooManySessions | ErrorCode::NoSuchSession);
            assert_eq!(code.closes_connection(), !stays_open, "{code:?}");
            assert_eq!(ErrorCode::from_name(code.as_str()), Some(code));
        }
    }

    #[test]
    fn result_from_a_turn() {
        let mut mem = [0; vm::MEMORY_CELLS];
        mem[2] = 98;
        let turn = TurnResult {
            gas_used: 137,
            fault: None,
            act: None,
            trace: vec![1, 7],
        };
        let result = ExecResult::from_turn(&mem, turn);
        assert_eq!(result.mem.len(), 256);
        assert_eq!(result.mem[2], 98);
        assert_eq!(result.gas_used, 137);
        assert_eq!(result.trace, [1, 7]);
    }
}
