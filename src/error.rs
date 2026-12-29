//! `PaflowError`: every failure a command can return. The classifier for
//! refusals from the service (`docs/SPEC.md` section 4.6) arrives with the
//! transport.
//!
//! Adapted from `ms-spo-cli` (`src/error.rs`).

use thiserror::Error;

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
