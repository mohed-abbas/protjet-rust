//! Reads `expected.json`: what each run must ask and return.

use std::fmt;

use serde::{Deserialize, Deserializer, de::Error};
use vm::{ActRecord, Action, Fault, Memory, SenseAnswer};

use crate::CaseError;

/// What a run must do.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Execution {
    /// The questions the machine must ask, in order, with the answer to give.
    pub calls: Vec<Call>,
    pub result: Outcome,
}

/// The `RESULT` of K.3.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    #[serde(deserialize_with = "memory")]
    pub mem: Memory,
    pub gas_used: u16,
    #[serde(deserialize_with = "fault")]
    pub fault: Option<Fault>,
    #[serde(deserialize_with = "act")]
    pub act: Option<ActRecord>,
    pub trace: Vec<i64>,
}

/// A question of the machine and the answer to give.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(try_from = "CallJson")]
pub enum Call {
    Sense(u8, SenseAnswer),
    Act(ActRecord),
    Rand(i64),
}

/// Shows the question only.
impl fmt::Display for Call {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sense(k, _) => write!(f, "SENSE {k}"),
            Self::Act(act) => write!(f, "ACT {} {}", act.action.as_str(), act.arg),
            Self::Rand(_) => f.write_str("RAND"),
        }
    }
}

/// Reads an `expected.json`, unless it follows other rules than ours.
pub fn parse(json: &[u8]) -> Result<Vec<Execution>, CaseError> {
    #[derive(Deserialize)]
    struct Version {
        spec_version: String,
    }
    #[derive(Deserialize)]
    struct File {
        executions: Vec<Execution>,
    }

    // The version first: with other rules, the rest may have another shape.
    let Version { spec_version } = serde_json::from_slice(json)?;
    if major_minor(&spec_version) != major_minor(pbc::SPEC_VERSION) {
        return Err(CaseError::Version {
            theirs: spec_version,
            ours: pbc::SPEC_VERSION,
        });
    }
    Ok(serde_json::from_slice::<File>(json)?.executions)
}

/// `1.9` for `1.9.0`: the part that must be equal (H.1).
fn major_minor(version: &str) -> Option<&str> {
    version.rsplit_once('.').map(|(start, _)| start)
}

/// A call as it is written.
#[derive(Deserialize)]
#[serde(tag = "call", rename_all = "UPPERCASE", deny_unknown_fields)]
enum CallJson {
    Sense {
        k: u8,
        value: Option<i64>,
        fault: Option<String>,
    },
    Act {
        kind: String,
        arg: i64,
        ok: bool,
    },
    Rand {
        value: i64,
    },
}

impl TryFrom<CallJson> for Call {
    type Error = String;

    fn try_from(call: CallJson) -> Result<Self, String> {
        Ok(match call {
            CallJson::Sense { k, value, fault } => match (value, fault) {
                (Some(value), None) => Self::Sense(k, SenseAnswer::Value(value)),
                (None, Some(name)) => Self::Sense(k, SenseAnswer::Fault(fault_named(&name)?)),
                _ => return Err("a SENSE needs either a value or a fault".to_string()),
            },
            CallJson::Act { kind, arg, ok } => Self::Act(ActJson { kind, arg, ok }.try_into()?),
            CallJson::Rand { value } => Self::Rand(value),
        })
    }
}

/// An attempted action as it is written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ActJson {
    kind: String,
    arg: i64,
    ok: bool,
}

impl TryFrom<ActJson> for ActRecord {
    type Error = String;

    fn try_from(ActJson { kind, arg, ok }: ActJson) -> Result<Self, String> {
        let action = Action::from_name(&kind).ok_or_else(|| format!("unknown action {kind}"))?;
        Ok(Self { action, arg, ok })
    }
}

fn fault_named(name: &str) -> Result<Fault, String> {
    Fault::from_name(name).ok_or_else(|| format!("unknown fault {name}"))
}

fn fault<'de, D: Deserializer<'de>>(json: D) -> Result<Option<Fault>, D::Error> {
    let name = Option::<String>::deserialize(json)?;
    name.map(|name| fault_named(&name))
        .transpose()
        .map_err(D::Error::custom)
}

fn act<'de, D: Deserializer<'de>>(json: D) -> Result<Option<ActRecord>, D::Error> {
    let act = Option::<ActJson>::deserialize(json)?;
    act.map(ActRecord::try_from)
        .transpose()
        .map_err(D::Error::custom)
}

fn memory<'de, D: Deserializer<'de>>(json: D) -> Result<Memory, D::Error> {
    Memory::try_from(Vec::deserialize(json)?)
        .map_err(|cells| D::Error::invalid_length(cells.len(), &"256 cells"))
}
