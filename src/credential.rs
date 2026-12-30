//! What is stored about a sign-in, and the tokens got from it (`docs/SPEC.md`
//! sections 5.2, 5.3 and 5.5).
//!
//! One item in the credential store holds one account through one app
//! registration: the refresh token, the last token for each service, and what
//! became of each service at sign-in. `config.json` names the accounts and
//! holds no secret.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::auth::{IdentityClient, TokenAnswer};
use crate::cloud::Cloud;
use crate::env::Clock;
use crate::error::{OAuthKind, PaflowError, Result};
use crate::http::TOKEN_VALIDITY;
use crate::ids::Guid;
use crate::redact::Redactor;
use crate::secrets::{self, CredentialLock, CredentialStore};
use crate::token::{AccessToken, Caller, Resource, SecretString, TokenProvider};

const VERSION: u32 = 1;
/// How long a command waits while another one writes.
const LOCK_WAIT: Duration = Duration::from_secs(10);

/// The services a sign-in can be for, in the order they are asked for.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, clap::ValueEnum,
)]
#[serde(rename_all = "kebab-case")]
pub enum ResourceName {
    FlowService,
    PowerPlatformApi,
    Dataverse,
}

impl ResourceName {
    pub const ALL: [Self; 3] = [Self::FlowService, Self::PowerPlatformApi, Self::Dataverse];

    pub fn of(resource: &Resource) -> Self {
        match resource {
            Resource::FlowService => Self::FlowService,
            Resource::PowerPlatformApi => Self::PowerPlatformApi,
            Resource::Dataverse(_) => Self::Dataverse,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::FlowService => "flow-service",
            Self::PowerPlatformApi => "power-platform-api",
            Self::Dataverse => "dataverse",
        }
    }
}

/// How much the tool may do for this sign-in. It limits this tool, and is not
/// containment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Access {
    Read,
    /// `read`, and the administrative reads.
    AdminRead,
    /// `read`, and changes to the caller's own flows.
    Write,
    /// All of these, and changes to other people's flows.
    AdminWrite,
}

impl Access {
    /// Whether the administrative reads are used.
    pub fn reads_as_administrator(self) -> bool {
        matches!(self, Self::AdminRead | Self::AdminWrite)
    }

    pub fn writes(self) -> bool {
        matches!(self, Self::Write | Self::AdminWrite)
    }
}

impl Access {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::AdminRead => "admin-read",
            Self::Write => "write",
            Self::AdminWrite => "admin-write",
        }
    }
}

/// What became of a service at sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// A token was issued. What the service then allows is another matter.
    Have,
    /// Nobody consented to it.
    Declined,
    NotOnRegistration,
    NotInTenant,
    /// Not chosen at sign-in.
    Untried,
    /// Conditional Access wants a new sign-in.
    Challenged,
    /// Dataverse, before an organisation is known.
    Deferred,
    /// The sign-in is of an application, and the service wants a person.
    PersonOnly,
}

impl State {
    /// What a refusal means for the service it was about. `None` when the
    /// refusal was not about the service: the sign-in was cancelled, say.
    pub fn from_refusal(error: &PaflowError) -> Option<Self> {
        match error.oauth()?.kind() {
            OAuthKind::ConsentRequired => Some(Self::Declined),
            OAuthKind::ResourceNotOnRegistration => Some(Self::NotOnRegistration),
            OAuthKind::ResourceNotInTenant => Some(Self::NotInTenant),
            OAuthKind::ClaimsChallenge => Some(Self::Challenged),
            OAuthKind::Refused => None,
        }
    }

    pub fn explanation(self) -> &'static str {
        match self {
            Self::Have => "signed in",
            Self::Declined => "nobody has consented to it; an administrator may have to",
            Self::NotOnRegistration => "the app registration does not ask for it",
            Self::NotInTenant => "the tenant has no service principal for it",
            Self::Untried => "it was not chosen at sign-in",
            Self::Challenged => "Conditional Access wants a new sign-in",
            Self::Deferred => {
                "the first command that needs it asks for it, or do it now with 'paflow auth \
                 add-resource dataverse --env <environment>'"
            }
            Self::PersonOnly => "it needs a signed-in person, and this sign-in is an application",
        }
    }

    /// Why a command cannot go on without `name`, and what to do.
    pub fn refusal(self, name: ResourceName) -> String {
        let (what, why) = (name.as_str(), self.explanation());
        match self {
            Self::PersonOnly => format!(
                "this needs {what}: {why}. With an application, name the target as org:<host>, where \
                 a command takes that"
            ),
            _ => format!(
                "this sign-in does not cover {what}: {why}. Run 'paflow auth add-resource {what}'"
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceRecord {
    pub state: State,
    /// The code of a refusal, such as `AADSTS65001`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// What one named read answered at sign-in: `permitted`, or the kind of
    /// the refusal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read: Option<String>,
    /// For Dataverse, the organisation that was last signed in to, which
    /// `read` is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
}

impl ResourceRecord {
    pub fn new(state: State) -> Self {
        Self {
            state,
            code: None,
            read: None,
            host: None,
        }
    }

    pub fn refused(state: State, error: &PaflowError) -> Self {
        Self {
            code: error.oauth().and_then(|refusal| refusal.code()),
            ..Self::new(state)
        }
    }
}

fn exposed<S: serde::Serializer>(
    secret: &SecretString,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    serializer.serialize_str(secret.expose())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredToken {
    #[serde(serialize_with = "exposed")]
    pub secret: SecretString,
    /// Seconds since 1970.
    pub expires_at: i64,
    /// The scopes that were given.
    pub scope: String,
}

/// The stored item.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Credential {
    version: u32,
    pub account: String,
    pub cloud: String,
    pub tenant_id: Guid,
    /// Who signed in. For an application, its client id.
    pub oid: Guid,
    pub client_id: Guid,
    pub access: Access,
    /// For an application that signs in as itself: the file with its
    /// certificate and key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    certificate: Option<String>,
    /// Whether the sign-in told of the broad permission that the administrative
    /// routes need. One from a version that did not know of it never gets that
    /// permission by a renewal alone.
    #[serde(default)]
    administrative: bool,
    /// Made at each sign-in, and kept by refreshes, so that a command still
    /// running from an older sign-in cannot write over a newer one.
    sign_in: String,
    /// Empty for an application.
    #[serde(serialize_with = "exposed")]
    refresh_token: SecretString,
    pub resources: BTreeMap<ResourceName, ResourceRecord>,
    /// By service, and for Dataverse by the organisation's host too (R-03).
    pub tokens: BTreeMap<String, StoredToken>,
}

fn token_key(resource: &Resource) -> String {
    match resource {
        Resource::Dataverse(host) => format!("dataverse:{host}"),
        other => other.as_str().to_owned(),
    }
}

fn host_of(resource: &Resource) -> Option<String> {
    match resource {
        Resource::Dataverse(host) => Some(host.to_string()),
        _ => None,
    }
}

/// Whose credential it is. A hash of a fixed length, so that no key can look
/// like a chunk of another (`<key>:<n>`), and so that a name from the identity
/// platform never becomes a file name.
pub fn store_key(cloud: &str, tenant: &Guid, oid: &Guid, client: &Guid) -> String {
    key_of(&[
        "delegated",
        cloud,
        tenant.as_str(),
        oid.as_str(),
        client.as_str(),
    ])
}

/// The same for an application that signs in as itself.
pub fn application_key(cloud: &str, tenant: &Guid, client: &Guid) -> String {
    key_of(&["application", cloud, tenant.as_str(), client.as_str()])
}

fn key_of(parts: &[&str]) -> String {
    let whole = parts.join("\n");
    let digest = Sha256::digest(whole.as_bytes());
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("token-{hex}")
}

impl Credential {
    pub fn new(
        cloud: &Cloud,
        person: &crate::auth::Person,
        client_id: Guid,
        access: Access,
        refresh_token: SecretString,
    ) -> Result<Self> {
        Ok(Self {
            version: VERSION,
            account: person.account.clone(),
            cloud: cloud.name.to_owned(),
            tenant_id: person.tenant_id.clone(),
            oid: person.oid.clone(),
            client_id,
            access,
            certificate: None,
            administrative: access.reads_as_administrator(),
            sign_in: crate::auth::random_urlsafe(16)?,
            refresh_token,
            resources: ResourceName::ALL
                .map(|name| (name, ResourceRecord::new(State::Untried)))
                .into(),
            tokens: BTreeMap::new(),
        })
    }

    /// For an application, which reads one service and changes nothing.
    pub fn of_application(
        cloud: &Cloud,
        tenant_id: Guid,
        client_id: Guid,
        certificate: String,
    ) -> Result<Self> {
        Ok(Self {
            version: VERSION,
            account: client_id.as_str().to_owned(),
            cloud: cloud.name.to_owned(),
            tenant_id,
            oid: client_id.clone(),
            client_id,
            access: Access::Read,
            certificate: Some(certificate),
            administrative: false,
            sign_in: crate::auth::random_urlsafe(16)?,
            refresh_token: SecretString::new(""),
            resources: ResourceName::ALL
                .map(|name| (name, ResourceRecord::new(State::PersonOnly)))
                .into(),
            tokens: BTreeMap::new(),
        })
    }

    /// The file with the certificate of an application, or nothing when a
    /// person signed in.
    pub fn certificate(&self) -> Option<&Path> {
        self.certificate.as_deref().map(Path::new)
    }

    pub fn is_application(&self) -> bool {
        self.certificate.is_some()
    }

    fn caller(&self) -> Caller {
        match self.is_application() {
            true => Caller::Application,
            false => Caller::Delegated,
        }
    }

    pub fn key(&self) -> String {
        if self.is_application() {
            return application_key(&self.cloud, &self.tenant_id, &self.client_id);
        }
        store_key(&self.cloud, &self.tenant_id, &self.oid, &self.client_id)
    }

    /// Whether the administrative routes are used.
    pub fn administers(&self) -> bool {
        self.administrative && self.access.reads_as_administrator()
    }

    /// The permissions to ask for, as those of this level.
    pub fn asks_as(&self) -> Access {
        match (self.administers(), self.access) {
            (false, Access::AdminRead) => Access::Read,
            (false, Access::AdminWrite) => Access::Write,
            (_, access) => access,
        }
    }

    pub fn refresh_token(&self) -> &SecretString {
        &self.refresh_token
    }

    pub fn state(&self, name: ResourceName) -> State {
        self.resources
            .get(&name)
            .map_or(State::Untried, |record| record.state)
    }

    /// Whether both come from one run of `auth login`.
    pub fn is_same_sign_in(&self, other: &Self) -> bool {
        self.sign_in == other.sign_in
    }

    /// Takes the token and the record of one service from a copy of this sign-in.
    /// Another process may have renewed the others since it was copied.
    pub fn take_from(&mut self, mut copy: Self, resource: &Resource) {
        let name = ResourceName::of(resource);
        if let Some(record) = copy.resources.remove(&name) {
            self.resources.insert(name, record);
        }
        let key = token_key(resource);
        if let Some(token) = copy.tokens.remove(&key) {
            self.tokens.insert(key, token);
        }
    }

    /// Records what one named read answered with a service's token.
    pub fn set_read(&mut self, resource: &Resource, read: String) {
        if let Some(record) = self.resources.get_mut(&ResourceName::of(resource)) {
            if record.host == host_of(resource) {
                record.read = Some(read);
            }
        }
    }

    /// The services it has a token for.
    pub fn held(&self) -> Result<Vec<Resource>> {
        self.tokens
            .keys()
            .map(|key| match key.as_str() {
                "flow-service" => Ok(Resource::FlowService),
                "power-platform-api" => Ok(Resource::PowerPlatformApi),
                other => {
                    let host = other.strip_prefix("dataverse:").unwrap_or_default();
                    crate::cloud::OrgHost::parse(&crate::cloud::PUBLIC, &format!("https://{host}"))
                        .map(Resource::Dataverse)
                }
            })
            .collect()
    }

    /// Takes a token, and the refresh token that came with it. `redeemed` is
    /// the refresh token that was given for it, or `None` when a person signed
    /// in. If another process has replaced that one meanwhile, its newer one
    /// stays.
    pub fn accept(
        &mut self,
        resource: &Resource,
        answer: &TokenAnswer,
        redeemed: Option<&SecretString>,
        now: Timestamp,
    ) {
        let lifetime = i64::try_from(answer.lifetime().as_secs()).unwrap_or(0);
        self.tokens.insert(
            token_key(resource),
            StoredToken {
                secret: answer.access_token.clone(),
                expires_at: now.as_second().saturating_add(lifetime),
                scope: answer.scope.clone(),
            },
        );
        // What a first read once said about the same host stays.
        let name = ResourceName::of(resource);
        let host = host_of(resource);
        let read = self
            .resources
            .remove(&name)
            .filter(|record| record.state == State::Have && record.host == host)
            .and_then(|record| record.read);
        let record = ResourceRecord {
            host,
            read,
            ..ResourceRecord::new(State::Have)
        };
        self.resources.insert(name, record);
        if self.is_application() {
            return;
        }
        let current = redeemed.is_none_or(|token| *token == self.refresh_token);
        if let Some(token) = answer.refresh_token.as_ref().filter(|_| current) {
            if !token.expose().is_empty() {
                self.refresh_token = token.clone();
            }
        }
    }

    /// The stored credential, or `None` when there is none. Its secrets are
    /// registered with the redactor, and an error never quotes it.
    pub fn load(
        store: &dyn CredentialStore,
        key: &str,
        redactor: &Redactor,
    ) -> Result<Option<Self>> {
        let Some(text) = secrets::find_value(store, key)? else {
            return Ok(None);
        };
        let damaged = || {
            PaflowError::message(
                "the saved sign-in cannot be read; run 'paflow auth login' again, or 'paflow auth \
                 logout' to remove it",
            )
        };
        let credential: Self = serde_json::from_str(&text).map_err(|_| damaged())?;
        if !credential.is_application() {
            redactor.register(credential.refresh_token.expose());
        }
        for token in credential.tokens.values() {
            redactor.register(token.secret.expose());
        }
        if credential.version != VERSION || credential.key() != key {
            return Err(damaged());
        }
        Ok(Some(credential))
    }

    /// Stores it, replacing even an entry that cannot be read: the key says
    /// whose that was. Some stores report a failure after the new value is in
    /// place, so what is there afterwards decides.
    pub fn save(&self, store: &dyn CredentialStore) -> Result<()> {
        let text = serde_json::to_string(self)?;
        let key = self.key();
        match secrets::store_value_repairing(store, &key, &text) {
            Ok(()) => Ok(()),
            Err(error) => match secrets::find_value(store, &key) {
                Ok(Some(found)) if found == text => Ok(()),
                _ => Err(error.context(format!(
                    "the sign-in could not be saved in {}. On a computer without a credential \
                     store, PAFLOW_TOKEN_STORE=file keeps it in a file that is not encrypted",
                    store.kind()
                ))),
            },
        }
    }

    /// Removes the credential, and makes sure that it is gone: macOS can
    /// refuse a deletion without saying so.
    pub fn delete(store: &dyn CredentialStore, key: &str) -> Result<()> {
        secrets::delete_value(store, key)
            .map_err(|error| error.context("the sign-in could not be removed"))?;
        if secrets::entry_exists(store, key)? {
            return Err(PaflowError::message(
                "the credential store still holds the sign-in after it was removed; remove the \
                 paflow entry with the system's own tool",
            ));
        }
        Ok(())
    }
}

/// One lock for everything the tool keeps on this computer. Every change of
/// `config.json` or of a credential reads, changes and writes under it. No
/// request to the network is made while it is held.
#[derive(Debug, Clone)]
pub struct StateLock(Option<PathBuf>);

impl StateLock {
    /// Not under `PAFLOW_CONFIG_DIR`, which can differ between two processes
    /// that share a credential store.
    pub fn production() -> Self {
        let root = dirs::data_local_dir();
        Self(root.map(|root| root.join(crate::config::APP_DIR).join("state.lock")))
    }

    pub fn at(path: PathBuf) -> Self {
        Self(Some(path))
    }

    pub async fn take(&self) -> Result<CredentialLock> {
        // Without a lock nothing may be changed.
        let path = self.0.clone().ok_or_else(|| {
            PaflowError::message(
                "this account has no folder for local data, which the lock on the saved sign-ins \
                 needs; on Linux, set HOME or XDG_DATA_HOME",
            )
        })?;
        tokio::task::spawn_blocking(move || CredentialLock::acquire(&path, LOCK_WAIT))
            .await
            .map_err(|error| PaflowError::message(format!("waiting for the lock: {error}")))?
    }
}

fn too_short() -> PaflowError {
    PaflowError::message("the sign-in service gave a token that expires too soon to use")
}

struct Current {
    credential: Credential,
    /// Tokens that a host refused.
    refused: BTreeMap<String, SecretString>,
}

/// Gives the transport the tokens of a stored sign-in. It never asks anybody
/// (R-39). Callers wait for one another, so one redemption serves them all.
pub struct StoredTokens {
    identity: IdentityClient,
    cloud: &'static Cloud,
    store: Arc<dyn CredentialStore>,
    lock: Option<StateLock>,
    redactor: Arc<Redactor>,
    clock: Arc<dyn Clock>,
    administers: bool,
    caller: Caller,
    current: tokio::sync::Mutex<Current>,
}

impl fmt::Debug for StoredTokens {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StoredTokens")
            .field("identity", &self.identity)
            .finish_non_exhaustive()
    }
}

impl StoredTokens {
    /// `identity` must be for the registration that the credential records.
    pub fn new(
        identity: IdentityClient,
        cloud: &'static Cloud,
        env: &crate::env::Env,
        credential: Credential,
    ) -> Self {
        Self {
            identity,
            cloud,
            store: env.credentials.clone(),
            lock: env.state_lock.clone(),
            redactor: env.redactor.clone(),
            clock: env.clock.clone(),
            administers: credential.administers(),
            caller: credential.caller(),
            current: tokio::sync::Mutex::new(Current {
                credential,
                refused: BTreeMap::new(),
            }),
        }
    }

    pub async fn credential(&self) -> Credential {
        self.current.lock().await.credential.clone()
    }

    /// Gets a new token, whatever is stored.
    pub async fn refresh(&self, resource: &Resource) -> Result<()> {
        let mut current = self.current.lock().await;
        self.redeem(&mut current, resource).await?;
        // It is stored all the same: another one would hardly live longer.
        let ends = current.credential.tokens.get(&token_key(resource));
        let left = ends.map_or(0, |token| {
            token
                .expires_at
                .saturating_sub(self.clock.now().as_second())
        });
        match u64::try_from(left).is_ok_and(|left| left >= TOKEN_VALIDITY.as_secs()) {
            true => Ok(()),
            false => Err(too_short()),
        }
    }

    async fn redeem(&self, current: &mut Current, resource: &Resource) -> Result<()> {
        let name = ResourceName::of(resource);
        let state = current.credential.state(name);
        if !matches!(state, State::Have | State::Deferred) {
            return Err(PaflowError::SignInNeeded { name, state });
        }
        let redeemed = current.credential.refresh_token.clone();
        let answer = match (current.credential.certificate(), resource) {
            (Some(file), Resource::Dataverse(host)) => {
                let scope = self.cloud.application_scope(host);
                self.identity.redeem_certificate(file, &scope).await
            }
            (Some(_), _) => {
                let state = State::PersonOnly;
                return Err(PaflowError::SignInNeeded { name, state });
            }
            (None, _) => {
                let scopes = self.cloud.scopes(resource, current.credential.asks_as());
                self.identity.redeem(&redeemed, &scopes).await
            }
        };
        let answer = answer.map_err(|error| match State::from_refusal(&error) {
            // 'auth add-resource' would not help an application.
            Some(_) if self.caller == Caller::Application => error,
            Some(state) => error.context(PaflowError::SignInNeeded { name, state }.to_string()),
            None => error,
        })?;
        // The lifetime counts from now, not from after a wait for the lock.
        let now = self.clock.now();
        let _lock = match &self.lock {
            Some(lock) => Some(lock.take().await?),
            None => None,
        };
        // Another process may have added a token since this one was read.
        let mut stored = Credential::load(
            self.store.as_ref(),
            &current.credential.key(),
            &self.redactor,
        )?
        .filter(|stored| stored.sign_in == current.credential.sign_in)
        .ok_or_else(|| {
            PaflowError::message(
                "the sign-in was replaced or removed while this command ran; run it again",
            )
        })?;
        // Two processes can renew the token of one service at once. Of the two
        // new ones, the one that lasts longer stays.
        let key = token_key(resource);
        let before = current.credential.tokens.get(&key);
        let theirs = stored
            .tokens
            .get(&key)
            .filter(|theirs| before.is_none_or(|before| before.secret != theirs.secret))
            .cloned();
        stored.accept(resource, &answer, Some(&redeemed), now);
        if let Some(theirs) = theirs {
            let ours = stored.tokens.get(&key).map_or(0, |ours| ours.expires_at);
            if theirs.expires_at > ours {
                stored.tokens.insert(key, theirs);
            }
        }
        stored.save(self.store.as_ref())?;
        current.credential = stored;
        current.refused.remove(&token_key(resource));
        Ok(())
    }
}

#[async_trait]
impl TokenProvider for StoredTokens {
    fn caller(&self) -> Caller {
        self.caller
    }

    fn administers(&self) -> bool {
        self.administers
    }

    async fn token(&self, resource: &Resource, min_validity: Duration) -> Result<AccessToken> {
        let mut current = self.current.lock().await;
        let key = token_key(resource);
        let usable = |current: &Current| {
            let token = current.credential.tokens.get(&key)?;
            let left = token
                .expires_at
                .saturating_sub(self.clock.now().as_second());
            let fresh = u64::try_from(left).is_ok_and(|left| left >= min_validity.as_secs());
            (fresh && current.refused.get(&key) != Some(&token.secret)).then(|| AccessToken {
                resource: resource.clone(),
                secret: token.secret.clone(),
                scope: token.scope.clone(),
            })
        };
        if let Some(token) = usable(&current) {
            return Ok(token);
        }
        // Another process may have got one meanwhile.
        let stored = Credential::load(
            self.store.as_ref(),
            &current.credential.key(),
            &self.redactor,
        )?;
        if let Some(stored) = stored.filter(|new| new.is_same_sign_in(&current.credential)) {
            current.credential = stored;
            if let Some(token) = usable(&current) {
                return Ok(token);
            }
        }
        self.redeem(&mut current, resource).await?;
        usable(&current).ok_or_else(too_short)
    }

    async fn invalidate(&self, resource: &Resource) -> bool {
        let mut current = self.current.lock().await;
        let key = token_key(resource);
        if let Some(token) = current.credential.tokens.get(&key) {
            let secret = token.secret.clone();
            current.refused.insert(key, secret);
        }
        true
    }
}

/// Tokens that are not stored yet, for the reads that check a new sign-in.
#[derive(Debug)]
pub struct NewTokens(pub Credential);

#[async_trait]
impl TokenProvider for NewTokens {
    fn caller(&self) -> Caller {
        self.0.caller()
    }

    async fn token(&self, resource: &Resource, _: Duration) -> Result<AccessToken> {
        let token = self.0.tokens.get(&token_key(resource));
        token
            .map(|token| AccessToken {
                resource: resource.clone(),
                secret: token.secret.clone(),
                scope: token.scope.clone(),
            })
            .ok_or_else(|| PaflowError::message("internal error: no token for this service"))
    }

    async fn invalidate(&self, _: &Resource) -> bool {
        false
    }
}
