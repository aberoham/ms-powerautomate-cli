//! `PaflowError`: every failure a command can return, and the classifier for
//! refusals from a service (`docs/SPEC.md` section 4.6).
//!
//! Adapted from `ms-spo-cli` (`src/error.rs`).

use std::time::Duration;

use thiserror::Error;

use crate::routes::{Route, Service, Support};

/// A command that fails returns `Err(PaflowError)`; the top-level printer in
/// `cli` turns it into exit 1 and, under `--json`, into
/// `{"error": {"code", "status", "message"}}`.
///
/// Control flow must use the variants and the predicates below, never the
/// rendered message.
#[derive(Debug, Error)]
pub enum PaflowError {
    #[error("{0}")]
    Message(String),

    #[error("{context}: {source}")]
    Context {
        context: String,
        #[source]
        source: Box<PaflowError>,
    },

    #[error("I/O operation failed: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON operation failed: {0}")]
    Json(#[from] serde_json::Error),

    /// The local file exists.
    #[error("{0} already exists; pass --force to replace it")]
    TargetExists(String),

    /// A file that would pass its size limit. Nothing was kept.
    #[error("{what} was not saved: the content is larger than the limit of {limit} bytes")]
    TooLarge { what: String, limit: u64 },

    /// A service answered, and it was a refusal.
    #[error("{0}")]
    Api(Box<ApiError>),

    /// No whole answer came, after every attempt.
    #[error("{host} could not be reached: {reason} ({attempts} attempt(s))")]
    Unreachable {
        host: String,
        reason: String,
        attempts: u32,
    },

    /// A success whose body is not the JSON it should be, such as the page of
    /// a proxy or a sign-in. The body is never quoted.
    #[error(
        "{host} answered HTTP {status} with {what} instead of JSON (route {route}{}). A proxy or a \
         sign-in page can do that",
        ids_shown(request_ids)
    )]
    NotJson {
        host: String,
        status: u16,
        what: String,
        route: &'static str,
        request_ids: Vec<(String, String)>,
    },

    /// An address that is not on the host its route belongs to.
    #[error("refusing to send a request to {0}, which is not the host of its route")]
    ForeignOrigin(String),

    /// The route does not take a token of this kind (R-04).
    #[error("this needs {needed}, and this sign-in is {given} (route {route})")]
    CallerNotAccepted {
        needed: &'static str,
        given: &'static str,
        route: &'static str,
    },

    #[error("interrupted")]
    Interrupted,

    /// A credential-store failure, kept as its rendered message only:
    /// `keyring::Error`'s `Debug` form can hold the stored bytes (as in
    /// `BadEncoding`), and this enum derives `Debug`.
    #[error("credential store operation failed: {0}")]
    Keyring(String),

    /// A stored password entry that its backend cannot decode (on Windows,
    /// a blob that is not UTF-16LE). Kept apart from access failures, so
    /// that a repair the ownership check authorised can replace it.
    #[error("a stored credential entry could not be decoded: {0}")]
    CredentialEncoding(String),

    #[error(
        "another paflow process kept the credential lock {path} busy for over {seconds} seconds; \
         wait for it to finish and try again"
    )]
    CredentialLockBusy { path: String, seconds: u64 },

    #[error("could not {action} the credential lock file {path}: {source}")]
    CredentialLockFailed {
        action: &'static str,
        path: String,
        #[source]
        source: std::io::Error,
    },
}

impl PaflowError {
    pub fn message(value: impl Into<String>) -> Self {
        Self::Message(value.into())
    }

    pub fn context(self, context: impl Into<String>) -> Self {
        Self::Context {
            context: context.into(),
            source: Box::new(self),
        }
    }

    /// The machine-readable error code and HTTP status for JSON output.
    /// Failures with no code of their own, including argument errors, are
    /// `CommandFailed`. The status is 0 when no server answered. Context
    /// never changes the code.
    pub fn metadata(&self) -> (&str, u16) {
        match self {
            Self::Context { source, .. } => source.metadata(),
            Self::TargetExists(_) => ("TargetExists", 0),
            Self::TooLarge { .. } => ("TooLarge", 0),
            Self::Api(error) => (error.kind.name(), error.status),
            Self::Unreachable { .. } => ("Unreachable", 0),
            Self::NotJson { status, .. } => ("NotJson", *status),
            Self::ForeignOrigin(_) => ("ForeignOrigin", 0),
            Self::CallerNotAccepted { .. } => ("CallerNotAccepted", 0),
            Self::Interrupted => ("Interrupted", 0),
            Self::CredentialLockBusy { .. } => ("CredentialLockBusy", 0),
            Self::CredentialLockFailed { .. } => ("CredentialLockFailed", 0),
            Self::Message(_)
            | Self::Io(_)
            | Self::Json(_)
            | Self::Keyring(_)
            | Self::CredentialEncoding(_) => ("CommandFailed", 0),
        }
    }

    /// The refusal of a service behind this error, if there is one.
    pub fn api(&self) -> Option<&ApiError> {
        match self {
            Self::Api(error) => Some(error),
            Self::Context { source, .. } => source.api(),
            _ => None,
        }
    }

    /// The route and the request ids of an answer that is an error.
    pub fn answered(&self) -> Option<(&'static str, &[(String, String)])> {
        match self {
            Self::Api(error) => Some((error.route.name, &error.request_ids)),
            Self::NotJson {
                route, request_ids, ..
            } => Some((route, request_ids)),
            Self::Context { source, .. } => source.answered(),
            _ => None,
        }
    }

    /// Whether a stored entry could not be decoded, as opposed to the
    /// store failing to give access to it.
    pub fn is_credential_encoding(&self) -> bool {
        match self {
            Self::CredentialEncoding(_) => true,
            Self::Context { source, .. } => source.is_credential_encoding(),
            _ => false,
        }
    }

    pub fn is_credential_lock_busy(&self) -> bool {
        match self {
            Self::CredentialLockBusy { .. } => true,
            Self::Context { source, .. } => source.is_credential_lock_busy(),
            _ => false,
        }
    }
}

impl From<keyring::Error> for PaflowError {
    fn from(error: keyring::Error) -> Self {
        Self::Keyring(error.to_string())
    }
}

/// What a refusal means. Decided from the route, the status, the code and
/// the authentication challenge, and never from the words of a message:
/// tenants answer in their own language (R-11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    NotFoundOrHidden,
    AccessDenied,
    PrivilegeDenied,
    NotAnOwner,
    EndpointWithdrawn,
    Unauthorized,
    ClaimsChallenge,
    Throttled,
    SolutionBusy,
    /// Nothing known fits, or the evidence contradicts itself.
    Unknown,
}

/// Dataverse's codes that the tool acts on (Docs).
mod dataverse {
    pub const PRIVILEGE_DENIED: u32 = 0x8004_0220;
    pub const SOLUTION_BUSY: u32 = 0x8007_1151;
    pub const THROTTLED: [u32; 5] = [
        0x8007_2321,
        0x8007_2322,
        0x8007_2326,
        0x8007_2327,
        0x8007_2329,
    ];
}

/// Dataverse writes one number two ways: `0x80040220`, and as a signed
/// decimal, `-2147220960`.
fn dataverse_code(code: &str) -> Option<u32> {
    match code.strip_prefix("0x").or_else(|| code.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => code.parse::<i32>().ok().map(|number| number as u32),
    }
}

impl ErrorKind {
    /// The most specific evidence wins: a claims challenge, a known code, the
    /// status. A known code with a status it never comes with is `Unknown`.
    pub fn classify(service: Service, status: u16, code: &str, claims_challenge: bool) -> Self {
        if claims_challenge && matches!(status, 401 | 403) {
            return Self::ClaimsChallenge;
        }
        let number = dataverse_code(code).filter(|_| service == Service::Dataverse);
        let known = match (service, code, number) {
            (Service::Dataverse, "PrincipalPrivilegeDenied", _)
            | (_, _, Some(dataverse::PRIVILEGE_DENIED)) => Some((Self::PrivilegeDenied, 403)),
            (_, _, Some(dataverse::SOLUTION_BUSY)) => Some((Self::SolutionBusy, 503)),
            (_, _, Some(number)) if dataverse::THROTTLED.contains(&number) => {
                Some((Self::Throttled, 429))
            }
            (Service::FlowService, "ConnectionAuthorizationFailed", _) => {
                Some((Self::NotAnOwner, 403))
            }
            // Its status is not recorded anywhere.
            (Service::FlowService, "ArmEndpointDeprecatedForNewClients", _) => {
                Some((Self::EndpointWithdrawn, status))
            }
            _ => None,
        };
        match (known, status) {
            (Some((kind, expected)), _) if expected == status => kind,
            (Some(_), _) => Self::Unknown,
            (None, 401) => Self::Unauthorized,
            (None, 403) => Self::AccessDenied,
            (None, 404) => Self::NotFoundOrHidden,
            (None, 429) => Self::Throttled,
            _ => Self::Unknown,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::NotFoundOrHidden => "NotFoundOrHidden",
            Self::AccessDenied => "AccessDenied",
            Self::PrivilegeDenied => "PrivilegeDenied",
            Self::NotAnOwner => "NotAnOwner",
            Self::EndpointWithdrawn => "EndpointWithdrawn",
            Self::Unauthorized => "Unauthorized",
            Self::ClaimsChallenge => "ClaimsChallenge",
            Self::Throttled => "Throttled",
            Self::SolutionBusy => "SolutionBusy",
            Self::Unknown => "Unknown",
        }
    }

    fn explanation(self) -> &'static str {
        match self {
            Self::NotFoundOrHidden => {
                "it is missing, hidden from this account, or not on this surface"
            }
            Self::AccessDenied => "access denied",
            Self::PrivilegeDenied => "this account lacks a Dataverse privilege",
            Self::NotAnOwner => {
                "this account is not an owner of the flow, or cannot use its connections"
            }
            Self::EndpointWithdrawn => "Microsoft may have withdrawn this route",
            Self::Unauthorized => {
                "the token was refused: sign in again, or this account is not a user of the \
                 environment"
            }
            Self::ClaimsChallenge => "Conditional Access wants a new sign-in",
            Self::Throttled => "too many requests",
            Self::SolutionBusy => "another solution operation is running in this environment",
            Self::Unknown => "",
        }
    }
}

/// A refusal. Only the fields named here are kept from the answer, and all of
/// them have been through the redactor and the sanitiser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub kind: ErrorKind,
    pub host: String,
    pub status: u16,
    pub route: &'static Route,
    /// Empty when the answer had none that is safe to show.
    pub code: String,
    /// The service's own words.
    pub message: String,
    /// The service's names for the request, by header, for a support case.
    pub request_ids: Vec<(String, String)>,
    /// How long the tool waited between its attempts.
    pub waited: Duration,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} answered HTTP {}", self.host, self.status)?;
        let explanation = self.kind.explanation();
        if !explanation.is_empty() {
            write!(formatter, ": {explanation}")?;
        }
        if !self.waited.is_zero() {
            write!(
                formatter,
                ", after waiting {:.1} s",
                self.waited.as_secs_f64()
            )?;
        }
        let mut details = vec![format!("route: {}", self.route.name)];
        if self.route.support == Support::Unsupported {
            details[0].push_str(", which Microsoft does not support");
        }
        if !self.code.is_empty() {
            details.push(format!("code: {}", self.code));
        }
        if !self.message.is_empty() {
            details.push(format!("the service said: {}", self.message));
        }
        write!(
            formatter,
            " ({}{})",
            details.join("; "),
            ids_shown(&self.request_ids)
        )
    }
}

fn ids_shown(ids: &[(String, String)]) -> String {
    ids.iter()
        .map(|(name, id)| format!("; {name}: {id}"))
        .collect()
}

/// Whether an error code is safe to show: an identifier such as
/// `FlowNotFound`, or a number. Any other text could hold tenant data.
pub fn is_plain_code(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= 64
        && code
            .strip_prefix('-')
            .unwrap_or(code)
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.'))
}

pub type Result<T> = std::result::Result<T, PaflowError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_failure_is_command_failed_with_status_zero() {
        assert_eq!(
            PaflowError::message("no such thing").metadata(),
            ("CommandFailed", 0)
        );
        let io = PaflowError::from(std::io::Error::other("disk full"));
        assert_eq!(io.metadata(), ("CommandFailed", 0));
    }

    #[test]
    fn a_keyring_error_keeps_no_stored_bytes() {
        let error = PaflowError::from(keyring::Error::BadEncoding(b"canary-bytes-0001".to_vec()));
        let message = keyring::Error::BadEncoding(Vec::new()).to_string();
        assert_eq!(format!("{error:?}"), format!("Keyring({message:?})"));
        // Neither form holds the bytes, as text or as the numbers a derived
        // Debug of a Vec<u8> would print.
        let numbers = format!("{:?}", b"canary-bytes-0001".to_vec());
        assert!(!format!("{error:?}").contains(numbers.trim_matches(['[', ']'])));
    }

    #[test]
    fn context_keeps_the_code_and_adds_to_the_message() {
        let error = PaflowError::TargetExists("a.json".into()).context("saving");
        assert_eq!(error.metadata(), ("TargetExists", 0));
        assert_eq!(
            error.to_string(),
            "saving: a.json already exists; pass --force to replace it"
        );
    }
}
