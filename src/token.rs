//! Tokens at run time (`docs/SPEC.md` sections 5.2 and 5.3): what a token is
//! for, and who gives one to the transport. Getting them from the identity
//! platform arrives with sign-in.
//!
//! Adapted from `ms-spo-cli` (`src/token.rs`).

use std::fmt;
use std::time::Duration;

use async_trait::async_trait;

use crate::cloud::OrgHost;
use crate::error::Result;
use crate::redact::REDACTED;

/// The service a token is for. A Dataverse token is for one organisation's
/// host, so the host is part of it (R-03).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Resource {
    FlowService,
    PowerPlatformApi,
    Dataverse(OrgHost),
}

impl Resource {
    /// The name in output.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::FlowService => "flow-service",
            Self::PowerPlatformApi => "power-platform-api",
            Self::Dataverse(_) => "dataverse",
        }
    }
}

/// Who a token speaks for. A route says which it accepts (R-04).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Caller {
    /// A person, through the app.
    Delegated,
    /// The app itself.
    Application,
}

/// A secret string. Its `Debug` form is `[redacted]`, and it has no
/// `Display` and no `Serialize`.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(Box<str>);

impl SecretString {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into().into_boxed_str())
    }

    /// The secret itself, for the one request or store write that needs it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

/// Serialisation is left out on purpose: `credential.rs` alone writes one.
impl<'de> serde::Deserialize<'de> for SecretString {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::new)
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(REDACTED)
    }
}

/// An access token and what it is for. The transport refuses to send it
/// anywhere else.
#[derive(Debug, Clone)]
pub struct AccessToken {
    pub resource: Resource,
    pub secret: SecretString,
    /// The scopes that were given with it.
    pub scope: String,
}

/// Supplies tokens to the transport, which never holds one of its own.
#[async_trait]
pub trait TokenProvider: Send + Sync {
    /// Known before any token is asked for.
    fn caller(&self) -> Caller;
    /// Whether the administrative routes may be used with it (R-06).
    fn administers(&self) -> bool {
        false
    }
    /// A token for `resource`, valid for at least `min_validity`. It is got
    /// silently or not at all (R-39).
    async fn token(&self, resource: &Resource, min_validity: Duration) -> Result<AccessToken>;
    /// Forgets a token that the service refused, so that the next call gets
    /// another. False when there is no other to get.
    async fn invalidate(&self, resource: &Resource) -> bool;
}
