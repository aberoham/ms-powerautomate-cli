//! What a command needs, as data, and whether a sign-in has it (`docs/SPEC.md`
//! section 6). `doctor` prints it. A command states its need for the
//! invocation at hand, beside its definition.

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

impl Need {
    pub fn judge(self, credential: &Credential) -> (Status, String) {
        let Self::FirstOf(names) = self else {
            return (Status::Have, "needs no service".to_owned());
        };
        let have = |name: &&ResourceName| credential.state(**name) == State::Have;
        match names.iter().find(have) {
            Some(name) => (Status::Have, format!("uses {}", name.as_str())),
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
