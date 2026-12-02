//! Cadrage des trames du protocole (spec K.2).
//!
//! Une trame : 1 octet de type, 4 octets de longueur (`len`, big-endian), puis `len` octets
//! de charge utile. La longueur est comparée à la borne du sens de la trame avant
//! d'allouer quoi que ce soit (journal D-009).

use std::io::{self, Read, Write};

use thiserror::Error;

/// Borne de `len` pour une trame envoyée par le client : la taille du plus gros `.pbc`,
/// `8 + 8 × 4095 + 4 + 65535` octets (K.2).
pub const MAX_CLIENT_LEN: u32 = 98_307;

/// Borne de `len` pour une trame envoyée par le serveur : assez pour un `RESULT` complet
/// en JSON (K.2).
pub const MAX_SERVER_LEN: u32 = 4_194_304;

/// Le type d'une trame : son premier octet (K.3).
///
/// La valeur de chaque variante est l'octet envoyé sur le fil.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MessageType {
    /// Client vers serveur : ouvre la conversation.
    Open = 0x11,
    /// Serveur vers client : répond à `OPEN`.
    Ready = 0x12,
    /// Client vers serveur : les octets bruts d'un fichier `.pbc`.
    Submit = 0x13,
    /// Serveur vers client : répond à `SUBMIT`.
    Session = 0x14,
    /// Client vers serveur : lance une exécution.
    Exec = 0x15,
    /// Serveur vers client : demande la valeur d'un capteur.
    Sense = 0x16,
    /// Client vers serveur : répond à `SENSE`.
    Sensed = 0x17,
    /// Serveur vers client : demande une action.
    Act = 0x18,
    /// Client vers serveur : répond à `ACT`.
    Acted = 0x19,
    /// Serveur vers client : demande un nombre au hasard.
    Rand = 0x1A,
    /// Client vers serveur : répond à `RAND`.
    Drew = 0x1B,
    /// Serveur vers client : le résultat d'une exécution.
    Result = 0x1C,
    /// Serveur vers client : une erreur (K.8).
    Error = 0x1D,
}

impl MessageType {
    /// Les 13 types, dans l'ordre de leurs octets.
    pub const ALL: [MessageType; 13] = [
        Self::Open,
        Self::Ready,
        Self::Submit,
        Self::Session,
        Self::Exec,
        Self::Sense,
        Self::Sensed,
        Self::Act,
        Self::Acted,
        Self::Rand,
        Self::Drew,
        Self::Result,
        Self::Error,
    ];

    /// L'octet de ce type sur le fil.
    pub fn byte(self) -> u8 {
        self as u8
    }

    /// Le type qui correspond à cet octet, ou `None` s'il est hors de `0x11..=0x1D`.
    pub fn from_byte(byte: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.byte() == byte)
    }
}

/// Une trame complète : son type et sa charge utile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// Le type de la trame.
    pub kind: MessageType,
    /// La charge utile : du JSON, ou les octets bruts d'un `.pbc` pour `SUBMIT`.
    pub payload: Vec<u8>,
}

/// Pourquoi une trame n'a pas pu être lue.
#[derive(Debug, Error)]
pub enum FrameError {
    /// L'autre côté a fermé la connexion entre deux trames : c'est une fin normale.
    #[error("la connexion est fermée")]
    Closed,
    /// La connexion s'est coupée au milieu d'une trame : on ferme sans envoyer d'`ERROR`
    /// (K.8).
    #[error("la connexion s'est coupée au milieu d'une trame")]
    Cut,
    /// L'octet de type est hors de `0x11..=0x1D` : `bad_frame` (K.2).
    #[error("type de trame inconnu : {0:#04x}")]
    UnknownType(u8),
    /// `len` dépasse la borne du sens de la trame : `bad_frame` (K.2).
    #[error("trame trop longue : {len} octets annoncés, {max} au plus")]
    TooLong {
        /// La longueur annoncée par l'en-tête.
        len: u32,
        /// La borne du sens de la trame.
        max: u32,
    },
    /// Une autre erreur de lecture.
    #[error("erreur de lecture : {0}")]
    Io(io::Error),
}

impl FrameError {
    /// Vrai si l'erreur se signale par `ERROR bad_frame` avant de fermer la connexion (K.8).
    /// Les autres erreurs ferment la connexion sans rien envoyer.
    pub fn is_bad_frame(&self) -> bool {
        matches!(self, Self::UnknownType(_) | Self::TooLong { .. })
    }
}

/// Lit une trame complète sur `reader`.
///
/// `max_len` est la borne du sens de la trame : [`MAX_CLIENT_LEN`] quand le serveur lit un
/// client, [`MAX_SERVER_LEN`] quand un client lit le serveur. On lit d'abord les 5 octets
/// d'en-tête, puis on vérifie le type et la longueur. La charge utile n'est allouée et lue
/// qu'après ces vérifications.
pub fn read_frame(reader: &mut impl Read, max_len: u32) -> Result<Frame, FrameError> {
    // Le premier octet seul : s'il n'arrive pas, la connexion a été fermée proprement.
    let mut type_byte = [0u8; 1];
    loop {
        match reader.read(&mut type_byte) {
            Ok(0) => return Err(FrameError::Closed),
            Ok(_) => break,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(FrameError::Io(error)),
        }
    }
    let mut len_bytes = [0u8; 4];
    reader.read_exact(&mut len_bytes).map_err(cut_or_io)?;

    // K.2 : le type, puis la longueur, avant toute allocation.
    let [type_byte] = type_byte;
    let kind = MessageType::from_byte(type_byte).ok_or(FrameError::UnknownType(type_byte))?;
    let len = u32::from_be_bytes(len_bytes);
    if len > max_len {
        return Err(FrameError::TooLong { len, max: max_len });
    }

    // La longueur est sous la borne : on réserve la place exacte, sans la remplir de zéros,
    // puis on lit au plus `len` octets.
    let size = usize::try_from(len).map_err(|_| FrameError::TooLong { len, max: max_len })?;
    let mut payload = Vec::with_capacity(size);
    reader
        .by_ref()
        .take(u64::from(len))
        .read_to_end(&mut payload)
        .map_err(cut_or_io)?;
    // Moins de `len` octets reçus : la connexion s'est coupée en pleine trame.
    if payload.len() != size {
        return Err(FrameError::Cut);
    }
    Ok(Frame { kind, payload })
}

/// Écrit une trame sur `writer` : l'en-tête, la charge utile, puis vide le tampon.
///
/// La borne de taille n'est pas vérifiée ici : c'est à celui qui lit de la vérifier (K.2).
/// Seule une charge utile de plus de `u32::MAX` octets est refusée, car sa longueur ne
/// tient pas dans l'en-tête.
pub fn write_frame(writer: &mut impl Write, kind: MessageType, payload: &[u8]) -> io::Result<()> {
    let len = u32::try_from(payload.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "charge utile trop longue pour une trame",
        )
    })?;
    let [a, b, c, d] = len.to_be_bytes();
    writer.write_all(&[kind.byte(), a, b, c, d])?;
    writer.write_all(payload)?;
    writer.flush()
}

/// Une fin de flux en pleine lecture veut dire que la connexion s'est coupée en pleine
/// trame.
fn cut_or_io(error: io::Error) -> FrameError {
    if error.kind() == io::ErrorKind::UnexpectedEof {
        FrameError::Cut
    } else {
        FrameError::Io(error)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    /// Les octets d'une trame, écrits par `write_frame`.
    fn frame_bytes(kind: MessageType, payload: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, kind, payload).unwrap();
        bytes
    }

    /// Un en-tête seul : un octet de type et une longueur.
    fn header(type_byte: u8, len: u32) -> Vec<u8> {
        let mut bytes = vec![type_byte];
        bytes.extend_from_slice(&len.to_be_bytes());
        bytes
    }

    #[test]
    fn limits_match_the_spec() {
        assert_eq!(MAX_CLIENT_LEN, 8 + 8 * 4095 + 4 + 65_535);
        assert_eq!(MAX_SERVER_LEN, 4 * 1024 * 1024);
    }

    #[test]
    fn only_0x11_to_0x1d_are_types() {
        for byte in 0..=255u8 {
            let known = (0x11..=0x1D).contains(&byte);
            assert_eq!(MessageType::from_byte(byte).is_some(), known, "{byte:#04x}");
        }
    }

    #[test]
    fn every_type_survives_byte_and_back() {
        for kind in MessageType::ALL {
            assert_eq!(MessageType::from_byte(kind.byte()), Some(kind));
        }
    }

    #[test]
    fn writes_the_header_big_endian() {
        // RAND avec la charge utile `{}`.
        assert_eq!(
            frame_bytes(MessageType::Rand, b"{}"),
            [0x1A, 0x00, 0x00, 0x00, 0x02, b'{', b'}']
        );
        let bytes = frame_bytes(MessageType::Submit, &[0xAB; 258]);
        assert_eq!(bytes[..5], [0x13, 0x00, 0x00, 0x01, 0x02]);
    }

    #[test]
    fn every_type_survives_a_round_trip() {
        for kind in MessageType::ALL {
            for payload in [&b""[..], b"{}", &[0x42; 300]] {
                let bytes = frame_bytes(kind, payload);
                let frame = read_frame(&mut Cursor::new(bytes), MAX_SERVER_LEN).unwrap();
                assert_eq!(frame.kind, kind);
                assert_eq!(frame.payload, payload);
            }
        }
    }

    #[test]
    fn reads_several_frames_in_a_row_then_a_clean_close() {
        let mut bytes = frame_bytes(MessageType::Open, br#"{"proto":1}"#);
        bytes.extend(frame_bytes(MessageType::Submit, &[0x50, 0x42]));
        let mut reader = Cursor::new(bytes);

        let first = read_frame(&mut reader, MAX_CLIENT_LEN).unwrap();
        assert_eq!(first.kind, MessageType::Open);
        let second = read_frame(&mut reader, MAX_CLIENT_LEN).unwrap();
        assert_eq!(second.kind, MessageType::Submit);
        assert_eq!(second.payload, [0x50, 0x42]);
        assert!(matches!(
            read_frame(&mut reader, MAX_CLIENT_LEN),
            Err(FrameError::Closed)
        ));
    }

    #[test]
    fn accepts_a_payload_exactly_at_the_limit() {
        for max in [MAX_CLIENT_LEN, MAX_SERVER_LEN] {
            let payload = vec![0x00; usize::try_from(max).unwrap()];
            let bytes = frame_bytes(MessageType::Submit, &payload);
            let frame = read_frame(&mut Cursor::new(bytes), max).unwrap();
            assert_eq!(frame.payload.len(), payload.len());
        }
    }

    #[test]
    fn refuses_a_payload_over_the_limit_without_reading_it() {
        for (len, max) in [
            (MAX_CLIENT_LEN + 1, MAX_CLIENT_LEN),
            (MAX_SERVER_LEN + 1, MAX_SERVER_LEN),
            (u32::MAX, MAX_CLIENT_LEN),
        ] {
            // Seul l'en-tête est envoyé : si le code essayait de lire la charge utile,
            // il obtiendrait `Cut`, pas `TooLong`.
            let mut reader = Cursor::new(header(0x13, len));
            let error = read_frame(&mut reader, max).unwrap_err();
            assert!(
                matches!(error, FrameError::TooLong { len: l, max: m } if l == len && m == max),
                "{error:?}"
            );
            assert!(error.is_bad_frame());
            // Rien n'a été lu après les 5 octets d'en-tête.
            assert_eq!(reader.position(), 5);
        }
    }

    #[test]
    fn refuses_an_unknown_type() {
        for type_byte in [0x00, 0x10, 0x1E, 0xFF] {
            let mut bytes = header(type_byte, 2);
            bytes.extend_from_slice(b"{}");
            let error = read_frame(&mut Cursor::new(bytes), MAX_CLIENT_LEN).unwrap_err();
            assert!(
                matches!(error, FrameError::UnknownType(b) if b == type_byte),
                "{error:?}"
            );
            assert!(error.is_bad_frame());
        }
    }

    #[test]
    fn checks_the_type_before_the_length() {
        let bytes = header(0xFF, u32::MAX);
        let error = read_frame(&mut Cursor::new(bytes), MAX_CLIENT_LEN).unwrap_err();
        assert!(matches!(error, FrameError::UnknownType(0xFF)), "{error:?}");
    }

    #[test]
    fn an_empty_stream_is_a_clean_close() {
        let error = read_frame(&mut Cursor::new(Vec::new()), MAX_CLIENT_LEN).unwrap_err();
        assert!(matches!(error, FrameError::Closed), "{error:?}");
        assert!(!error.is_bad_frame());
    }

    #[test]
    fn a_frame_cut_anywhere_is_cut() {
        let bytes = frame_bytes(MessageType::Exec, br#"{"session":"1"}"#);
        for len in 1..bytes.len() {
            let error = read_frame(&mut Cursor::new(&bytes[..len]), MAX_CLIENT_LEN).unwrap_err();
            assert!(
                matches!(error, FrameError::Cut),
                "coupée après {len} octets"
            );
            assert!(!error.is_bad_frame());
        }
    }

    #[test]
    fn a_liar_announcing_the_maximum_is_cut() {
        // Annonce 98 307 octets, en envoie 10, puis la connexion se ferme.
        let mut bytes = header(0x13, MAX_CLIENT_LEN);
        bytes.extend_from_slice(&[0x00; 10]);
        let error = read_frame(&mut Cursor::new(bytes), MAX_CLIENT_LEN).unwrap_err();
        assert!(matches!(error, FrameError::Cut), "{error:?}");
    }

    /// Un lecteur qui renvoie d'abord une erreur choisie, puis les octets donnés.
    struct FailsFirst {
        error: Option<io::ErrorKind>,
        rest: Cursor<Vec<u8>>,
    }

    impl Read for FailsFirst {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match self.error.take() {
                Some(kind) => Err(io::Error::from(kind)),
                None => self.rest.read(buf),
            }
        }
    }

    #[test]
    fn retries_when_a_read_is_interrupted() {
        let mut reader = FailsFirst {
            error: Some(io::ErrorKind::Interrupted),
            rest: Cursor::new(frame_bytes(MessageType::Rand, b"{}")),
        };
        let frame = read_frame(&mut reader, MAX_SERVER_LEN).unwrap();
        assert_eq!(frame.kind, MessageType::Rand);
    }

    #[test]
    fn reports_other_read_errors() {
        let mut reader = FailsFirst {
            error: Some(io::ErrorKind::ConnectionReset),
            rest: Cursor::new(Vec::new()),
        };
        let error = read_frame(&mut reader, MAX_SERVER_LEN).unwrap_err();
        assert!(matches!(&error, FrameError::Io(e) if e.kind() == io::ErrorKind::ConnectionReset));
        assert!(!error.is_bad_frame());
    }
}
