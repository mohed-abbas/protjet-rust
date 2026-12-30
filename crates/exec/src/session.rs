//! Les programmes chargés sur une connexion

use pbc::Program;

use crate::message::SessionId;

/// Le nombre maximal de sessions sur une connexion, annoncé dans `READY` (K.7).
pub const SESSIONS_MAX: u8 = 16;

/// Les sessions d'une connexion : chaque programme chargé, avec son identifiant (D-010).
#[derive(Debug, Default)]
pub struct Sessions {
    loaded: Vec<(SessionId, Program)>,
}

impl Sessions {
    /// Une connexion sans session.
    pub fn new() -> Self {
        Self::default()
    }

    /// Ajoute un programme et renvoie son identifiant, ou `None` si `SESSIONS_MAX` est atteint.
    pub fn add(&mut self, program: Program) -> Option<SessionId> {
        if self.loaded.len() >= usize::from(SESSIONS_MAX) {
            return None;
        }
        // Les identifiants sont "1", "2", ... dans l'ordre des `SUBMIT`.
        let id = SessionId::from_number(self.loaded.len() + 1);
        self.loaded.push((id.clone(), program));
        Some(id)
    }

    /// Le programme de cette session, s'il existe.
    pub fn get(&self, id: &SessionId) -> Option<&Program> {
        self.loaded
            .iter()
            .find(|(known, _)| known == id)
            .map(|(_, program)| program)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(code: u8) -> Program {
        Program::from_parts(vec![], vec![code]).unwrap()
    }

    fn id(text: &str) -> SessionId {
        SessionId::try_from(text.to_string()).unwrap()
    }

    #[test]
    fn numbers_sessions_from_1() {
        let mut sessions = Sessions::new();
        assert_eq!(sessions.add(program(0x00)), Some(id("1")));
        assert_eq!(sessions.add(program(0x00)), Some(id("2")));
        assert_eq!(sessions.get(&id("1")), Some(&program(0x00)));
    }

    #[test]
    fn the_same_program_twice_gives_two_sessions() {
        let mut sessions = Sessions::new();
        let first = sessions.add(program(0x00));
        let second = sessions.add(program(0x00));
        assert_ne!(first, second);
    }

    #[test]
    fn refuses_a_17th_session_and_keeps_the_others() {
        let mut sessions = Sessions::new();
        for number in 1..=16 {
            assert_eq!(sessions.add(program(0x00)), Some(id(&number.to_string())));
        }
        assert_eq!(sessions.add(program(0x00)), None);
        assert!(sessions.get(&id("16")).is_some());
    }

    #[test]
    fn an_unknown_session_is_none() {
        let mut sessions = Sessions::new();
        sessions.add(program(0x00));
        for unknown in ["0", "2", "01", "a"] {
            assert_eq!(sessions.get(&id(unknown)), None, "{unknown}");
        }
    }
}
