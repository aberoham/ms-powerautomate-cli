//! What a command needs, as data, and whether a sign-in has it (`docs/SPEC.md`
//! section 6). `doctor` prints it. A command states its need for the
//! invocation at hand, beside its definition.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::credential::{Credential, ResourceName, State};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    /// No service, or none in particular.
    Nothing,
    /// No service, and a sign-in of a person.
    Person,
    /// One of each group: the first that the sign-in has.
    All(&'static [&'static [ResourceName]]),
    /// The same, for a command that uses an administrative route.
    Admin(&'static [&'static [ResourceName]]),
    /// The same, for a command that changes something.
    Change(&'static [&'static [ResourceName]]),
    /// The same, for a command that changes what somebody else owns. Where the
    /// environment has a database it needs Dataverse too, which only the
    /// environment's record tells.
    AdminChange(&'static [&'static [ResourceName]]),
}

/// "Unknown" is not "missing".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    Have,
    Missing,
    Unknown,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Have => "have",
            Self::Missing => "missing",
            Self::Unknown => "unknown",
        }
    }
}

/// What reads showed about each service: now, or else at sign-in.
pub type Seen = BTreeMap<ResourceName, Status>;

/// A refusal at sign-in may be over by now, so it leaves things open.
fn seen(credential: &Credential, name: ResourceName, now: &Seen) -> Status {
    let at_sign_in = || {
        let record = credential.resources.get(&name)?;
        let read = record.read.as_deref()?;
        (read != "permitted").then_some(Status::Unknown)
    };
    let found = now.get(&name).copied().or_else(at_sign_in);
    found.unwrap_or(Status::Have)
}

impl Need {
    pub fn judge(self, credential: &Credential, now: &Seen) -> (Status, String) {
        let groups = match self {
            Self::Person | Self::Change(_) | Self::Admin(_) | Self::AdminChange(_)
                if credential.is_application() =>
            {
                let why = "needs a signed-in person, and this sign-in is an application";
                return (Status::Missing, why.to_owned());
            }
            Self::Nothing | Self::Person => return (Status::Have, "needs no service".to_owned()),
            Self::Change(_) if !credential.access.writes() => {
                let why = format!(
                    "needs the access level write, and this sign-in has {}",
                    credential.access.as_str()
                );
                return (Status::Missing, why);
            }
            Self::AdminChange(_) if !(credential.access.writes() && credential.administers()) => {
                let why = format!(
                    "needs a new sign-in at the access level admin-write, and this one has {}",
                    credential.access.as_str()
                );
                return (Status::Missing, why);
            }
            Self::Admin(_) if !credential.administers() => {
                let why = format!(
                    "needs a new sign-in at the access level admin-read, and this one has {}",
                    credential.access.as_str()
                );
                return (Status::Missing, why);
            }
            Self::All(groups)
            | Self::Change(groups)
            | Self::Admin(groups)
            | Self::AdminChange(groups) => groups,
        };
        let mut worst = Status::Have;
        let mut uses: Vec<String> = Vec::new();
        for names in groups {
            // The command would use this one, whatever the others can do.
            let first = names.iter().find_map(|name| {
                let state = credential.state(*name);
                matches!(state, State::Have | State::Deferred).then_some((*name, state))
            });
            let (status, told) = match first {
                None => return (Status::Missing, lacks(credential, names)),
                Some((name, State::Deferred)) => {
                    let why = State::Deferred.explanation();
                    (Status::Unknown, format!("{}, {why}", name.as_str()))
                }
                Some((name, _)) => {
                    let status = seen(credential, name, now);
                    let failed = match status {
                        Status::Have => "",
                        _ => ", where a read failed",
                    };
                    (status, format!("{}{failed}", name.as_str()))
                }
            };
            if worst == Status::Have || status == Status::Missing {
                worst = status;
            }
            if !uses.contains(&told) {
                uses.push(told);
            }
        }
        let mut told = format!("would use {}", uses.join(" and "));
        // Whether a flow has a row in Dataverse is known only once it is read.
        let depends = match self {
            Self::Change(groups) | Self::AdminChange(groups) => {
                !groups.contains(&&[ResourceName::Dataverse][..])
            }
            _ => false,
        };
        if depends {
            told.push_str(", and dataverse where the environment has it");
            let state = credential.state(ResourceName::Dataverse);
            let doubt = match state {
                State::Have if seen(credential, ResourceName::Dataverse, now) == Status::Have => {
                    None
                }
                State::Have => Some("a read there failed"),
                _ => Some(state.explanation()),
            };
            if let Some(why) = doubt {
                // Never better than what it needs in any environment.
                if worst == Status::Have {
                    worst = Status::Unknown;
                }
                told.push_str(&format!(": {why}"));
            }
        }
        (worst, told)
    }
}

fn lacks(credential: &Credential, names: &[ResourceName]) -> String {
    let states: Vec<String> = names
        .iter()
        .map(|name| {
            let state = credential.state(*name).explanation();
            format!("{}: {state}", name.as_str())
        })
        .collect();
    let what = if names.len() > 1 {
        "needs one of these. "
    } else {
        ""
    };
    format!("{what}{}", states.join("; "))
}
