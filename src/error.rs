//! `PaflowError`: every failure a command can return, and the classifier for
//! refusals from a service (`docs/SPEC.md` section 4.6).
//!
//! Adapted from `ms-spo-cli` (`src/error.rs`).

use std::time::Duration;

use thiserror::Error;

use crate::credential::{ResourceName, State};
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

    /// The sign-in service refused.
    #[error("{0}")]
    OAuth(Box<OAuthError>),

    /// This sign-in has no token for a service, and only a person can change
    /// that.
    #[error("{}", state.refusal(*name))]
    SignInNeeded { name: ResourceName, state: State },

    #[error("nobody is signed in; run 'paflow auth login'")]
    NotSignedIn,

    #[error(
        "there is no such flow, or it is hidden from this account, or it is not on the service \
         that was asked"
    )]
    FlowNotFound,

    /// By an environment's record (R-25).
    #[error("this environment has no Dataverse database: its record names none")]
    NoDataverse,

    /// A binding is by the environment's record alone (R-37).
    #[error("the Dataverse organisation that answered is not the one in the environment's record")]
    OtherOrganisation,

    #[error("there is no such environment, or this account cannot open it")]
    /// With the refusal that showed it, unless a whole list did.
    EnvironmentNotFound(Option<Box<ApiError>>),

    #[error("interrupted")]
    Interrupted,

    #[error(
        "interrupted after the request was sent: the change may have been made. Look at the flow \
         before you repeat the command"
    )]
    InterruptedWrite,

    /// A change was refused here, before anything was sent.
    #[error("nothing was changed: {0}")]
    NotSent(String),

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
    /// The service's own code, where it gave one.
    pub fn service_code(&self) -> &str {
        match self {
            Self::Context { source, .. } => source.service_code(),
            Self::Api(error) => &error.code,
            _ => "",
        }
    }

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
            Self::OAuth(error) => (error.kind().name(), error.status),
            Self::SignInNeeded { .. } => ("SignInNeeded", 0),
            Self::NotSignedIn => ("NotSignedIn", 0),
            Self::NoDataverse => ("NoDataverse", 0),
            Self::FlowNotFound => (ErrorKind::NotFoundOrHidden.name(), 0),
            Self::OtherOrganisation => ("OtherOrganisation", 0),
            Self::EnvironmentNotFound(refusal) => (
                "EnvironmentNotFound",
                refusal.as_ref().map_or(0, |refusal| refusal.status),
            ),
            Self::Interrupted | Self::InterruptedWrite => ("Interrupted", 0),
            Self::NotSent(_) => ("NotSent", 0),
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
            Self::EnvironmentNotFound(refusal) => refusal.as_deref(),
            Self::Context { source, .. } => source.api(),
            _ => None,
        }
    }

    pub fn oauth(&self) -> Option<&OAuthError> {
        match self {
            Self::OAuth(error) => Some(error),
            Self::Context { source, .. } => source.oauth(),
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
            Self::EnvironmentNotFound(Some(error)) => Some((error.route.name, &error.request_ids)),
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

/// A refusal of the identity platform. Its texts have been cleaned.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OAuthError {
    pub step: String,
    /// 0 when the browser brought the refusal.
    pub status: u16,
    pub error: String,
    /// The numbers of `AADSTS…`.
    pub codes: Vec<u32>,
    pub description: String,
    pub trace_id: String,
    pub correlation_id: String,
    /// It asks for a sign-in with claims.
    pub challenge: bool,
}

/// The steps of a sign-in that a refusal is told apart by.
pub const SILENTLY: &str = "getting a token without asking you";
pub const ASKING_FOR_A_CODE: &str = "asking for a device code";
pub const WITH_A_CODE: &str = "signing in with the device code";

/// Where they are on, they block device codes (Docs).
const BY_SECURITY_DEFAULTS: u32 = 530_035;

/// What such a refusal means, by its number and never by its words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OAuthKind {
    ConsentRequired,
    ResourceNotOnRegistration,
    ResourceNotInTenant,
    ClaimsChallenge,
    /// Anything else, a sign-in that was cancelled included.
    Refused,
}

impl OAuthKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::ConsentRequired => "ConsentRequired",
            Self::ResourceNotOnRegistration => "ResourceNotOnRegistration",
            Self::ResourceNotInTenant => "ResourceNotInTenant",
            Self::ClaimsChallenge => "ClaimsChallenge",
            Self::Refused => "SignInFailed",
        }
    }
}

impl OAuthError {
    pub fn kind(&self) -> OAuthKind {
        self.known().unwrap_or(match self.challenge {
            true => OAuthKind::ClaimsChallenge,
            false => OAuthKind::Refused,
        })
    }

    /// The first code, if this table knows it. A later one is not the cause.
    fn known(&self) -> Option<OAuthKind> {
        let code = *self.codes.first()?;
        let kind = match code {
            // No consent, and consent that only an administrator can give.
            65001 | 90094 => OAuthKind::ConsentRequired,
            650_057 => OAuthKind::ResourceNotOnRegistration,
            // The second is for a resource named by its address.
            650_052 | 500_011 => OAuthKind::ResourceNotInTenant,
            // Multi-factor authentication, and the Conditional Access
            // refusals that a new sign-in can answer.
            50076 | 50079 | 50158 | 53000 | 53003 => OAuthKind::ClaimsChallenge,
            _ => return None,
        };
        Some(kind)
    }

    /// `AADSTS65001`, or the protocol's own word for it.
    pub fn code(&self) -> Option<String> {
        match self.codes.first() {
            Some(code) => Some(format!("AADSTS{code}")),
            None if is_plain_code(&self.error) => Some(self.error.clone()),
            None => None,
        }
    }
}

impl std::fmt::Display for OAuthError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} failed", self.step)?;
        if self.status != 0 {
            write!(formatter, " with HTTP {}", self.status)?;
        }
        if let Some(code) = self.code() {
            write!(formatter, " ({code})")?;
        }
        if !self.description.is_empty() {
            write!(formatter, ": {}", self.description)?;
        }
        for (name, id) in [
            ("trace id", &self.trace_id),
            ("correlation id", &self.correlation_id),
        ] {
            // The description usually holds them already.
            if !id.is_empty() && !self.description.contains(id.as_str()) {
                write!(formatter, "; {name} {id}")?;
            }
        }
        if self.codes.first() == Some(&BY_SECURITY_DEFAULTS) {
            formatter.write_str(match self.step.as_str() {
                ASKING_FOR_A_CODE | WITH_A_CODE => {
                    ". Security defaults refuse device codes. Run the same command with --browser"
                }
                SILENTLY => {
                    ". If this sign-in was made with a device code, make a new one with --browser: \
                     security defaults refuse device codes"
                }
                _ => "",
            })?;
        }
        Ok(())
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
    /// Said of a flow that does not exist too (Observed 2026-12-29).
    NoFlowAccess,
    EndpointWithdrawn,
    Unauthorized,
    ClaimsChallenge,
    Throttled,
    SolutionBusy,
    /// `If-Match` named a version that is no longer there.
    VersionChanged,
    /// Nothing known fits, or the evidence contradicts itself.
    Unknown,
}

/// Dataverse's codes that the tool acts on (Docs).
mod dataverse {
    pub const PRIVILEGE_DENIED: u32 = 0x8004_0220;
    /// The user has no role at all (Observed 2026-12-29).
    pub const NO_ROLE: u32 = 0x8004_2f09;
    pub const VERSION_CHANGED: u32 = 0x8006_0882;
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
        let refused = matches!(status, 401 | 403);
        // No sign-in is behind a signed address.
        if service == Service::RunContent && refused {
            return Self::Unknown;
        }
        if claims_challenge && refused {
            return Self::ClaimsChallenge;
        }
        let number = dataverse_code(code).filter(|_| service == Service::Dataverse);
        let known = match (service, code, number) {
            (Service::Dataverse, "PrincipalPrivilegeDenied", _)
            | (_, _, Some(dataverse::PRIVILEGE_DENIED | dataverse::NO_ROLE)) => {
                Some((Self::PrivilegeDenied, 403))
            }
            (_, _, Some(dataverse::VERSION_CHANGED)) => Some((Self::VersionChanged, 412)),
            (_, _, Some(dataverse::SOLUTION_BUSY)) => Some((Self::SolutionBusy, 503)),
            (_, _, Some(number)) if dataverse::THROTTLED.contains(&number) => {
                Some((Self::Throttled, 429))
            }
            (Service::FlowService, "ConnectionAuthorizationFailed", _) => {
                Some((Self::NoFlowAccess, 403))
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
            Self::NoFlowAccess => "NoFlowAccess",
            Self::EndpointWithdrawn => "EndpointWithdrawn",
            Self::Unauthorized => "Unauthorized",
            Self::ClaimsChallenge => "ClaimsChallenge",
            Self::Throttled => "Throttled",
            Self::SolutionBusy => "SolutionBusy",
            Self::VersionChanged => "VersionChanged",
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
            Self::NoFlowAccess => {
                "there is no such flow, or this account is not an owner of it or cannot use its \
                 connections"
            }
            Self::EndpointWithdrawn => "Microsoft may have withdrawn this route",
            Self::Unauthorized => {
                "the token was refused: sign in again, or this account is not a user of the \
                 environment"
            }
            Self::ClaimsChallenge => "Conditional Access wants a new sign-in",
            Self::Throttled => "too many requests",
            Self::SolutionBusy => "another solution operation is running in this environment",
            Self::VersionChanged => "it has changed since it was read",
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
        )?;
        // Observed 2026-12-30, on turning a flow on. That it is about a licence is
        // an assumption.
        if self.code == "NoActiveEntitlements" {
            write!(
                formatter,
                ". The account that asked probably has no licence for Power Automate. An owner or \
                 a co-owner of the flow who has one may be able to do this instead"
            )?;
        }
        Ok(())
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
