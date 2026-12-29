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
    /// The first of these that the sign-in has.
    FirstOf(&'static [ResourceName]),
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
        let Self::FirstOf(names) = self else {
            return (Status::Have, "needs no service".to_owned());
        };
        let have = |name: &&ResourceName| credential.state(**name) == State::Have;
        match names.iter().find(have) {
            // The command would use this one, whatever the others can do.
            Some(name) => {
                let status = seen(credential, *name, now);
                let failed = match status {
                    Status::Have => "",
                    _ => ", where a read failed",
                };
                (status, format!("uses {}{failed}", name.as_str()))
            }
            None => {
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
                (Status::Missing, format!("{what}{}", states.join("; ")))
            }
        }
    }
}
