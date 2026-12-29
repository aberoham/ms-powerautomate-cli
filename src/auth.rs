//! The identity protocol (`docs/SPEC.md` sections 4.3 and 5.2): the device
//! code and browser sign-ins, and the redemption of a refresh token. This is
//! the second, smaller list of requests. They are `POST`s, they go only to
//! fixed paths of the cloud's authority, and they carry nothing that came from
//! a tenant's flows (R-40).
//!
//! Adapted from `ms-spo-cli` (`src/auth.rs`).

use std::fmt;
use std::io::Write;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use url::Url;

use crate::certificate::Certificate;
use crate::env::{BrowserOpener, Clock};
use crate::error::{OAuthError, PaflowError, Result};
use crate::http::{HttpClient, Settings};
use crate::ids::Guid;
use crate::output::sanitize;
use crate::redact::{message_for_people, Redactor};
use crate::token::SecretString;

const DEVICE_CODE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
const CLIENT_ASSERTION: &str = "urn:ietf:params:oauth:client-assertion-type:jwt-bearer";
/// The largest answer of the identity platform that is read.
const MAX_ANSWER: usize = 1024 * 1024;

/// How a person signs in.
#[derive(Clone)]
pub enum Interaction {
    DeviceCode,
    Browser(Arc<dyn BrowserOpener>),
}

impl fmt::Debug for Interaction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::DeviceCode => "DeviceCode",
            Self::Browser(_) => "Browser",
        })
    }
}

/// The answer of the token endpoint. Its secrets go straight into
/// `SecretString`, so `Debug` cannot print them.
#[derive(Debug, Clone, Deserialize)]
pub struct TokenAnswer {
    pub access_token: SecretString,
    #[serde(default)]
    pub refresh_token: Option<SecretString>,
    #[serde(default)]
    id_token: Option<SecretString>,
    #[serde(default)]
    expires_in: Value,
    /// The scopes that were given.
    #[serde(default)]
    pub scope: String,
}

impl TokenAnswer {
    /// One hour when the answer leaves it out, and never more than a day.
    pub fn lifetime(&self) -> Duration {
        Duration::from_secs(seconds(&self.expires_in).unwrap_or(3_600).min(86_400))
    }

    /// Whether it holds a token that can be used at all.
    fn is_usable(&self) -> bool {
        !self.access_token.expose().is_empty()
            && (self.expires_in.is_null() || seconds(&self.expires_in).is_some_and(|left| left > 0))
    }
}

#[derive(Debug, Deserialize)]
struct DeviceCode {
    device_code: SecretString,
    user_code: String,
    verification_uri: String,
    #[serde(default)]
    expires_in: Value,
    #[serde(default)]
    interval: Value,
}

/// Seconds as a JSON number or, as some endpoints send them, a string.
fn seconds(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str()?.trim().parse().ok())
}

/// The parts of an error body that are kept.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ErrorBody {
    error: String,
    error_description: String,
    error_codes: Vec<u32>,
    trace_id: String,
    correlation_id: String,
    claims: Value,
}

/// Who signed in, from the ID token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    /// `preferred_username`, else `upn`, else `email`, in lower case.
    pub account: String,
    pub tenant_id: Guid,
    pub oid: Guid,
}

/// What an interactive sign-in gives.
#[derive(Debug)]
pub struct SignedIn {
    pub answer: TokenAnswer,
    pub refresh_token: SecretString,
    pub person: Person,
}

/// One app registration in one tenant.
#[derive(Clone)]
pub struct IdentityClient {
    http: HttpClient,
    settings: Settings,
    client_id: Guid,
    tenant_id: Guid,
    redactor: Arc<Redactor>,
    clock: Arc<dyn Clock>,
}

impl fmt::Debug for IdentityClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IdentityClient")
            .field("client_id", &self.client_id)
            .field("tenant_id", &self.tenant_id)
            .finish_non_exhaustive()
    }
}

impl IdentityClient {
    pub fn new(
        http: HttpClient,
        settings: Settings,
        client_id: Guid,
        tenant_id: Guid,
        redactor: Arc<Redactor>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            http,
            settings,
            client_id,
            tenant_id,
            redactor,
            clock,
        }
    }

    /// Signs a person in for the scopes of one resource. `purpose` names it
    /// for them. What is printed goes to `prompt`, the command's stderr.
    pub async fn sign_in(
        &self,
        how: &Interaction,
        scopes: &str,
        purpose: &str,
        prompt: &mut (dyn Write + Send),
    ) -> Result<SignedIn> {
        let scopes = format!("{scopes} openid profile offline_access");
        match how {
            Interaction::DeviceCode => self.device_code(&scopes, purpose, prompt).await,
            Interaction::Browser(opener) => {
                self.browser(opener.clone(), &scopes, purpose, prompt).await
            }
        }
    }

    /// Gets a token for one resource without asking anybody.
    pub async fn redeem(&self, refresh_token: &SecretString, scopes: &str) -> Result<TokenAnswer> {
        let scopes = format!("{scopes} offline_access");
        let form = [
            ("client_id", self.client_id.as_str()),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token.expose()),
            ("scope", &scopes),
        ];
        let step = "getting a token without asking you";
        let (status, body) = self.post("token", &form).await?;
        self.answer(step, status, &body)
    }

    /// Gets a token for the application itself, which its certificate proves.
    /// There is no refresh token: the next one is got the same way.
    pub async fn redeem_certificate(&self, file: &Path, scope: &str) -> Result<TokenAnswer> {
        let certificate = Certificate::read(file, &self.redactor)?;
        let now = self.clock.now();
        certificate.check_dates(now)?;
        let audience = self.endpoint("token")?;
        let assertion = certificate.assertion(self.client_id.as_str(), audience.as_str(), now)?;
        self.redactor.register(assertion.expose());
        let form = [
            ("client_id", self.client_id.as_str()),
            ("grant_type", "client_credentials"),
            ("client_assertion_type", CLIENT_ASSERTION),
            ("client_assertion", assertion.expose()),
            ("scope", scope),
        ];
        let (status, body) = self.post("token", &form).await?;
        let answer = self.answer("signing in as the application", status, &body);
        // It is stored, and the service has nothing to add to what was asked.
        let answer = answer.map(|answer| TokenAnswer {
            scope: scope.to_owned(),
            ..answer
        });
        answer.map_err(|error| {
            // The certificate is not on the registration, or its time is over.
            let unknown = error
                .oauth()
                .is_some_and(|refusal| refusal.codes.contains(&700_027));
            match unknown {
                true => error.context(format!(
                    "the app registration does not accept this certificate, whose SHA-256 \
                     thumbprint is {}; add it there",
                    certificate.thumbprint()
                )),
                false => error,
            }
        })
    }

    /// The deadline is on the monotonic clock and taken when the code
    /// arrives. It bounds every wait and every request.
    async fn device_code(
        &self,
        scopes: &str,
        purpose: &str,
        prompt: &mut (dyn Write + Send),
    ) -> Result<SignedIn> {
        let step = "asking for a device code";
        let form = [("client_id", self.client_id.as_str()), ("scope", scopes)];
        let (status, body) = self.post("devicecode", &form).await?;
        if status != 200 {
            return Err(self.refusal(step, status, &body));
        }
        let code: DeviceCode = serde_json::from_slice(&body).map_err(|_| unreadable(step))?;
        if code.device_code.expose().is_empty() || code.user_code.trim().is_empty() {
            return Err(unreadable(step));
        }
        let lifetime = seconds(&code.expires_in).unwrap_or(900).clamp(1, 3_600);
        let deadline = self.clock.elapsed() + Duration::from_secs(lifetime);
        writeln!(
            prompt,
            "To sign in for {purpose}, open {} in a browser and enter the code {}\nWaiting for \
             sign-in...",
            sanitize(&code.verification_uri),
            sanitize(&code.user_code)
        )?;
        prompt.flush()?;

        let step = "signing in with the device code";
        let expired = || {
            PaflowError::message(
                "the device code expired before the sign-in was finished; run the command again",
            )
        };
        let mut interval = seconds(&code.interval).unwrap_or(5).clamp(1, 120);
        let left = || deadline.saturating_sub(self.clock.elapsed());
        loop {
            self.clock
                .sleep(Duration::from_secs(interval).min(left()))
                .await;
            if left().is_zero() {
                return Err(expired());
            }
            let form = [
                ("client_id", self.client_id.as_str()),
                ("grant_type", DEVICE_CODE_GRANT),
                ("device_code", code.device_code.expose()),
            ];
            let (status, body) = tokio::time::timeout(left(), self.post("token", &form))
                .await
                .map_err(|_| expired())??;
            let reason = match status {
                200 => String::new(),
                _ => serde_json::from_slice::<ErrorBody>(&body)
                    .map(|parsed| parsed.error)
                    .unwrap_or_default(),
            };
            match reason.as_str() {
                "authorization_pending" => {}
                "slow_down" => interval = (interval + 5).min(120),
                _ => return self.signed_in(self.answer(step, status, &body)?, None),
            }
        }
    }

    /// The authorisation code flow with PKCE, on a loopback redirect.
    async fn browser(
        &self,
        opener: Arc<dyn BrowserOpener>,
        scopes: &str,
        purpose: &str,
        prompt: &mut (dyn Write + Send),
    ) -> Result<SignedIn> {
        let pkce = Pkce::generate()?;
        self.redactor.register(pkce.verifier.expose());
        let state = random_urlsafe(24)?;
        let nonce = random_urlsafe(24)?;
        let loopback = Loopback::bind().await?;
        let redirect = loopback.redirect_uri();
        let mut address = self.endpoint("authorize")?;
        address
            .query_pairs_mut()
            .append_pair("client_id", self.client_id.as_str())
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", &redirect)
            .append_pair("response_mode", "query")
            .append_pair("scope", scopes)
            .append_pair("state", &state)
            .append_pair("nonce", &nonce)
            .append_pair("code_challenge", &pkce.challenge)
            .append_pair("code_challenge_method", "S256")
            // So that a person can choose, and is not signed in as whoever
            // the browser knows.
            .append_pair("prompt", "select_account");
        writeln!(
            prompt,
            "Opening the browser to sign in for {purpose}. If it does not open, open this address \
             in a browser on this computer:\n{address}\nWaiting for sign-in..."
        )?;
        prompt.flush()?;
        // An opener can wait for the browser it starts (`xdg-open` can), so it
        // runs on a thread that nothing waits for.
        let (sender, mut opened) = tokio::sync::oneshot::channel();
        std::thread::Builder::new().spawn(move || {
            let _ = sender.send(opener.open(&address));
        })?;
        let received = {
            let receiving = tokio::time::timeout(
                BROWSER_TIMEOUT,
                receive_callback(&loopback, &state, &self.redactor),
            );
            tokio::pin!(receiving);
            let mut waiting = true;
            loop {
                tokio::select! {
                    biased;
                    result = &mut opened, if waiting => {
                        waiting = false;
                        warn_if_not_opened(result, prompt)?;
                    }
                    received = &mut receiving => break received,
                }
            }
        };
        let code = received.map_err(|_| {
            PaflowError::message(
                "the browser sign-in was not finished within 15 minutes; run the command again, \
                 or leave out --browser to sign in with a device code",
            )
        })??;
        // Nothing listens any more when the code is redeemed.
        drop(loopback);
        let form = [
            ("client_id", self.client_id.as_str()),
            ("grant_type", "authorization_code"),
            ("code", code.expose()),
            ("redirect_uri", &redirect),
            ("code_verifier", pkce.verifier.expose()),
            ("scope", scopes),
        ];
        let step = "finishing the browser sign-in";
        let (status, body) = self.post("token", &form).await?;
        self.signed_in(self.answer(step, status, &body)?, Some(&nonce))
    }

    fn signed_in(&self, answer: TokenAnswer, nonce: Option<&str>) -> Result<SignedIn> {
        let person = self.person(answer.id_token.as_ref(), nonce)?;
        let refresh_token = answer
            .refresh_token
            .clone()
            .filter(|token| !token.expose().is_empty())
            .ok_or_else(|| {
                PaflowError::message(
                    "the sign-in gave no refresh token; the app registration needs the \
                     offline_access permission",
                )
            })?;
        Ok(SignedIn {
            answer,
            refresh_token,
            person,
        })
    }

    /// Reads who signed in. The token comes straight from the token endpoint
    /// over TLS, for which OpenID Connect asks for no check of the signature.
    /// That it is current, and for this registration, this tenant and this
    /// sign-in, is checked.
    fn person(&self, id_token: Option<&SecretString>, nonce: Option<&str>) -> Result<Person> {
        let refused = |why: &str| {
            PaflowError::message(format!(
                "the sign-in was not accepted: its ID token {why}. Nothing was saved"
            ))
        };
        let claims: Value = id_token
            .and_then(|token| {
                let parts: Vec<&str> = token.expose().split('.').collect();
                let whole = parts.len() == 3 && parts.iter().all(|part| !part.is_empty());
                whole.then(|| parts[1])
            })
            .and_then(|payload| {
                base64::engine::general_purpose::URL_SAFE_NO_PAD
                    .decode(payload.trim_end_matches('='))
                    .ok()
            })
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .ok_or_else(|| refused("is missing or cannot be read"))?;
        let text = |name: &str| {
            claims[name]
                .as_str()
                .map(str::trim)
                .filter(|value| !value.is_empty())
        };
        let id = |name: &str| text(name).and_then(Guid::parse);
        if id("aud").as_ref() != Some(&self.client_id) {
            return Err(refused("is for another application"));
        }
        let tenant_id = id("tid").ok_or_else(|| refused("names no tenant"))?;
        if tenant_id != self.tenant_id {
            return Err(refused("is from another tenant"));
        }
        let issuer = format!(
            "{}/{}/v2.0",
            self.settings.cloud.authority,
            tenant_id.as_str()
        );
        if text("iss") != Some(issuer.as_str()) {
            return Err(refused("is from another issuer"));
        }
        // Some minutes for clocks that differ, as is usual.
        let now = self.clock.now().as_second();
        if claims["exp"]
            .as_i64()
            .is_none_or(|end| end.saturating_add(300) < now)
        {
            return Err(refused("has expired, or this computer's clock is wrong"));
        }
        if !claims["nbf"].is_null()
            && claims["nbf"]
                .as_i64()
                .is_none_or(|start| start.saturating_sub(300) > now)
        {
            return Err(refused(
                "is not valid yet, or this computer's clock is wrong",
            ));
        }
        if nonce.is_some() && text("nonce") != nonce {
            return Err(refused("belongs to another sign-in"));
        }
        let account = text("preferred_username")
            .or_else(|| text("upn"))
            .or_else(|| text("email"))
            .map(|name| sanitize(name).to_lowercase())
            .ok_or_else(|| refused("names no account"))?;
        Ok(Person {
            account,
            tenant_id,
            oid: id("oid").ok_or_else(|| refused("has no user id"))?,
        })
    }

    /// The one place that sends to the identity platform. Nothing is sent
    /// twice.
    async fn post(&self, leaf: &str, form: &[(&str, &str)]) -> Result<(u16, Vec<u8>)> {
        let unreachable = |reason: &str| {
            PaflowError::message(format!(
                "could not reach the sign-in service {}: {reason}",
                self.settings.cloud.authority
            ))
        };
        let address = self
            .settings
            .wire(&self.endpoint(leaf)?)
            .ok_or_else(|| unreachable("the connection failed"))?;
        let mut answer = self
            .http
            .client()
            .post(address)
            .timeout(self.settings.timeout)
            .form(form)
            .send()
            .await
            .map_err(|error| unreachable(crate::http::failure(&error)))?;
        let status = answer.status().as_u16();
        let mut body = Vec::new();
        while let Some(chunk) = answer
            .chunk()
            .await
            .map_err(|_| unreachable("the answer was cut off"))?
        {
            if body.len() + chunk.len() > MAX_ANSWER {
                return Err(unreachable("the answer was too large"));
            }
            body.extend_from_slice(&chunk);
        }
        // Before anything reads it: an error could quote a token it gives.
        if let Ok(Value::Object(fields)) = serde_json::from_slice(&body) {
            for name in ["access_token", "refresh_token", "id_token", "device_code"] {
                if let Some(secret) = fields.get(name).and_then(Value::as_str) {
                    self.redactor.register(secret);
                }
            }
        }
        Ok((status, body))
    }

    fn endpoint(&self, leaf: &str) -> Result<Url> {
        Url::parse(&format!(
            "{}/{}/oauth2/v2.0/{leaf}",
            self.settings.cloud.authority,
            self.tenant_id.as_str()
        ))
        .map_err(|_| PaflowError::message("internal error: the sign-in address is not valid"))
    }

    fn answer(&self, step: &str, status: u16, body: &[u8]) -> Result<TokenAnswer> {
        if status != 200 {
            return Err(self.refusal(step, status, body));
        }
        serde_json::from_slice::<TokenAnswer>(body)
            .ok()
            .filter(TokenAnswer::is_usable)
            .ok_or_else(|| unreadable(step))
    }

    fn refusal(&self, step: &str, status: u16, body: &[u8]) -> PaflowError {
        let parsed: ErrorBody = serde_json::from_slice(body).unwrap_or_default();
        let clean = |text: &str| message_for_people(&sanitize(text), &self.redactor);
        PaflowError::OAuth(Box::new(OAuthError {
            step: step.to_owned(),
            status,
            codes: match parsed.error_codes.is_empty() {
                true => aadsts(&parsed.error_description).into_iter().collect(),
                false => parsed.error_codes,
            },
            error: clean(&parsed.error),
            description: clean(&parsed.error_description),
            trace_id: clean(&parsed.trace_id),
            correlation_id: clean(&parsed.correlation_id),
            challenge: !parsed.claims.is_null(),
        }))
    }
}

/// The number that a description starts with, `AADSTS65001: …`. The browser
/// brings it back in no other way.
fn aadsts(description: &str) -> Option<u32> {
    description
        .strip_prefix("AADSTS")?
        .split(':')
        .next()?
        .parse()
        .ok()
}

fn unreadable(step: &str) -> PaflowError {
    PaflowError::message(format!(
        "{step} failed: the answer of the sign-in service could not be read"
    ))
}

/// The path of the redirect the app registration lists,
/// `http://localhost/callback`. The identity
/// platform ignores the port of a loopback redirect when it compares it with
/// the registration (Docs), so the listener's port is added at run time.
const REDIRECT_PATH: &str = "/callback";
/// The most of one request to the loopback listener that is read.
const MAX_CALLBACK_REQUEST: usize = 16 * 1024;
/// How long one connection to the listener may take to send its request, so
/// that a connection that sends nothing cannot hold up the sign-in.
const CALLBACK_READ_TIMEOUT: Duration = Duration::from_secs(10);
/// How long `auth login --browser` waits for the browser to come back.
pub const BROWSER_TIMEOUT: Duration = Duration::from_secs(900);
/// How many connections to the listener are served at once.
const MAX_CALLBACK_CONNECTIONS: usize = 16;
/// How long a refusal's description from the browser may be when quoted.
const MAX_CALLBACK_DESCRIPTION: usize = 1_000;

/// A Proof Key for Code Exchange (PKCE, RFC 7636) pair with the `S256`
/// method: the verifier stays in this process, and the authorization
/// request carries only the challenge.
struct Pkce {
    verifier: SecretString,
    challenge: String,
}

impl Pkce {
    /// A verifier of 32 random bytes, which is 43 base64url characters
    /// (RFC 7636 allows 43 to 128).
    fn generate() -> Result<Self> {
        let verifier = random_urlsafe(32)?;
        Ok(Self {
            challenge: pkce_challenge(&verifier),
            verifier: SecretString::new(verifier),
        })
    }
}

/// `BASE64URL(SHA256(verifier))` without padding (RFC 7636 section 4.2).
fn pkce_challenge(verifier: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// `bytes` random bytes from the operating system, as base64url text.
pub fn random_urlsafe(bytes: usize) -> Result<String> {
    let mut buffer = vec![0_u8; bytes];
    getrandom::fill(&mut buffer).map_err(|error| {
        PaflowError::message(format!("could not generate a random value: {error}"))
    })?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(buffer))
}

/// The listener for the browser's redirect: `127.0.0.1` on a port the
/// system picks, and `::1` on the same port, because a browser may try
/// `localhost` over IPv6 first. A port whose IPv6 side another process
/// holds is given up for another, so that a redirect to `localhost` cannot
/// reach that process. Where IPv6 is unavailable, IPv4 alone is used.
struct Loopback {
    v4: TcpListener,
    v6: Option<TcpListener>,
    port: u16,
}

impl Loopback {
    async fn bind() -> Result<Self> {
        let unavailable = |error: std::io::Error| {
            PaflowError::Io(error).context(
                "could not listen on the loopback address for the browser sign-in; run \
                 'paflow auth login' without --browser to use a device code",
            )
        };
        // Ports given up are held until binding ends, so that the system
        // cannot hand the same one out again.
        let mut given_up = Vec::new();
        for _ in 0..8 {
            let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
                .await
                .map_err(unavailable)?;
            let port = v4.local_addr().map_err(unavailable)?.port();
            match TcpListener::bind((Ipv6Addr::LOCALHOST, port)).await {
                Ok(v6) => {
                    return Ok(Self {
                        v4,
                        v6: Some(v6),
                        port,
                    })
                }
                Err(error) if ipv6_port_taken(error.kind()) => given_up.push(v4),
                Err(_) => return Ok(Self { v4, v6: None, port }),
            }
        }
        Err(PaflowError::message(
            "could not find a free loopback port for the browser sign-in; run 'paflow auth \
             login' without --browser to use a device code",
        ))
    }

    fn redirect_uri(&self) -> String {
        format!("http://localhost:{}{REDIRECT_PATH}", self.port)
    }

    async fn accept(&self) -> std::io::Result<TcpStream> {
        let accepted = match &self.v6 {
            Some(v6) => tokio::select! {
                accepted = self.v4.accept() => accepted,
                accepted = v6.accept() => accepted,
            },
            None => self.v4.accept().await,
        };
        accepted.map(|(stream, _)| stream)
    }
}

/// Whether a failure to bind `::1` means another socket holds the port, so
/// that another port must be tried. Windows reports an address held with
/// `SO_EXCLUSIVEADDRUSE` as `WSAEACCES`, which is `PermissionDenied`. Any
/// other failure is taken to mean IPv6 loopback is unavailable.
fn ipv6_port_taken(kind: std::io::ErrorKind) -> bool {
    matches!(
        kind,
        std::io::ErrorKind::AddrInUse | std::io::ErrorKind::PermissionDenied
    )
}

/// What one request to the loopback listener means for the sign-in.
#[derive(Debug)]
enum Callback {
    /// Not the redirect: another path, another method, or not HTTP. A
    /// browser asks for `/favicon.ico`, for instance. Answered 404.
    Unrelated,
    /// The redirect path without this sign-in's `state`: a response meant
    /// for another sign-in, or a request from something other than the
    /// identity platform. Answered 400; the sign-in keeps waiting.
    Foreign,
    /// The identity platform's answer to this sign-in.
    Answer(Result<SecretString>),
}

/// Reads one request head: the request line, as the identity platform
/// puts the answer in the query string (`response_mode=query`). Only a
/// complete head whose request line is `GET /callback?… HTTP/1.x`, with the
/// path exactly as written, can be the redirect.
fn classify_callback(head: &str, expected_state: &str, redactor: &Redactor) -> Callback {
    if !head.ends_with("\r\n\r\n") && !head.ends_with("\n\n") {
        return Callback::Unrelated;
    }
    let line = head.lines().next().unwrap_or_default();
    let words: Vec<&str> = line.split(' ').collect();
    let [method, target, version] = words.as_slice() else {
        return Callback::Unrelated;
    };
    if *method != "GET" || !matches!(*version, "HTTP/1.1" | "HTTP/1.0") {
        return Callback::Unrelated;
    }
    let (raw_path, query) = target.split_once('?').unwrap_or((target, ""));
    if raw_path != REDIRECT_PATH {
        return Callback::Unrelated;
    }
    let Ok(url) = Url::parse(&format!("http://localhost{REDIRECT_PATH}?{query}")) else {
        return Callback::Unrelated;
    };
    let pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
    let values = |name: &str| -> Vec<&str> {
        pairs
            .iter()
            .filter(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
            .collect()
    };
    // The identity platform returns `state` with errors as well as codes, so
    // it is checked first, and exactly one copy is accepted. A foreign
    // request's values are dropped unread.
    if values("state") != [expected_state] {
        return Callback::Foreign;
    }
    let (codes, errors) = (values("code"), values("error"));
    // A code is a secret from the moment it is accepted.
    for code in &codes {
        redactor.register(code);
    }
    let answer = match (codes.as_slice(), errors.as_slice()) {
        ([], [error]) => {
            let clean = |text: &str| {
                let text = message_for_people(&sanitize(text), redactor);
                match text.char_indices().nth(MAX_CALLBACK_DESCRIPTION) {
                    Some((end, _)) => format!("{}…", &text[..end]),
                    None => text,
                }
            };
            let description = values("error_description")
                .first()
                .map(|text| clean(text))
                .unwrap_or_default();
            Err(PaflowError::OAuth(Box::new(OAuthError {
                step: "signing in with the browser".to_owned(),
                error: clean(error),
                codes: aadsts(values("error_description").first().unwrap_or(&""))
                    .into_iter()
                    .collect(),
                description,
                ..OAuthError::default()
            })))
        }
        ([code], []) if !code.is_empty() => Ok(SecretString::new(*code)),
        ([], []) => Err(PaflowError::message(
            "the browser came back without an authorization code",
        )),
        _ => Err(PaflowError::message(
            "the browser came back with an unreadable answer: it held more than one code or \
             error, or an empty code",
        )),
    };
    Callback::Answer(answer)
}

/// Reads a request head, up to the blank line that ends it, the size
/// limit, or the end of the stream.
async fn read_request_head(stream: &mut TcpStream) -> std::io::Result<String> {
    let mut head = Vec::new();
    let mut buffer = [0_u8; 2048];
    while head.len() < MAX_CALLBACK_REQUEST {
        let read = stream.read(&mut buffer).await?;
        if read == 0 {
            break;
        }
        head.extend_from_slice(&buffer[..read]);
        // Bytes after the blank line (a body, or a second request) are not
        // part of the head and are dropped.
        if let Some(end) = head_end(&head) {
            head.truncate(end);
            break;
        }
    }
    head.truncate(MAX_CALLBACK_REQUEST);
    Ok(String::from_utf8_lossy(&head).into_owned())
}

/// Where a request head ends: just after its first blank line, `\r\n\r\n`
/// or a bare `\n\n`, whichever comes first.
fn head_end(bytes: &[u8]) -> Option<usize> {
    let crlf = bytes
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|start| start + 4);
    let lf = bytes
        .windows(2)
        .position(|window| window == b"\n\n")
        .map(|start| start + 2);
    match (crlf, lf) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (found, None) | (None, found) => found,
    }
}

async fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n\
         {body}",
        body.len()
    );
    // The browser page is a courtesy; a failure to write it changes nothing.
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// Reads and answers one connection to the listener. It gives the sign-in's
/// answer if the request carried this sign-in's `state`, and nothing for
/// any other request, or for a connection that sent no complete request
/// within `CALLBACK_READ_TIMEOUT`.
async fn answer_connection(
    mut stream: TcpStream,
    expected_state: &str,
    redactor: &Redactor,
) -> Option<Result<SecretString>> {
    let head =
        match tokio::time::timeout(CALLBACK_READ_TIMEOUT, read_request_head(&mut stream)).await {
            Ok(Ok(head)) => head,
            _ => return None,
        };
    match classify_callback(&head, expected_state, redactor) {
        Callback::Unrelated => {
            respond(&mut stream, "404 Not Found", "Not found.").await;
            None
        }
        Callback::Foreign => {
            respond(
                &mut stream,
                "400 Bad Request",
                "This answer does not belong to the paflow sign-in in progress.",
            )
            .await;
            None
        }
        Callback::Answer(answer) => {
            let (status, body) = match &answer {
                Ok(_) => (
                    "200 OK",
                    "Answer received. Return to the terminal to see whether sign-in \
                     finished, then close this window.",
                ),
                Err(_) => (
                    "400 Bad Request",
                    "The sign-in did not finish. Return to the terminal for the reason.",
                ),
            };
            respond(&mut stream, status, body).await;
            Some(answer)
        }
    }
}

/// Answers connections to the listener until one carries this sign-in's
/// `state`, and returns its authorization code or refusal. Connections are
/// served side by side, because a browser can open a connection it never
/// uses, and that connection must not hold up the one that carries the
/// answer. Past `MAX_CALLBACK_CONNECTIONS` at once, a new connection is
/// closed unread.
async fn receive_callback(
    loopback: &Loopback,
    expected_state: &str,
    redactor: &Arc<Redactor>,
) -> Result<SecretString> {
    let expected_state: Arc<str> = Arc::from(expected_state);
    let mut connections = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            Some(served) = connections.join_next() => {
                if let Ok(Some(answer)) = served {
                    return answer;
                }
            }
            accepted = loopback.accept() => {
                let stream = match accepted {
                    Ok(stream) => stream,
                    // A connection that went away before it was accepted.
                    Err(error)
                        if matches!(
                            error.kind(),
                            std::io::ErrorKind::ConnectionAborted
                                | std::io::ErrorKind::ConnectionReset
                        ) =>
                    {
                        continue
                    }
                    Err(error) => {
                        return Err(PaflowError::Io(error)
                            .context("the loopback listener for the browser sign-in failed"))
                    }
                };
                if connections.len() >= MAX_CALLBACK_CONNECTIONS {
                    continue;
                }
                let (expected_state, redactor) = (expected_state.clone(), redactor.clone());
                connections.spawn(async move {
                    answer_connection(stream, &expected_state, &redactor).await
                });
            }
        }
    }
}

/// Warns that the browser did not open. A closed channel means the opener
/// panicked.
fn warn_if_not_opened(
    opened: std::result::Result<std::io::Result<()>, tokio::sync::oneshot::error::RecvError>,
    prompt: &mut dyn Write,
) -> Result<()> {
    let failure = match opened {
        Ok(Ok(())) => return Ok(()),
        Ok(Err(error)) => error.to_string(),
        Err(_) => "the opener stopped without an answer".to_owned(),
    };
    writeln!(
        prompt,
        "warning: could not open the browser ({}); open the address above",
        sanitize(&failure)
    )?;
    prompt.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pkce_challenge_matches_the_rfc_7636_example() {
        // RFC 7636 appendix B.
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn a_pkce_verifier_is_43_unreserved_characters_and_never_repeats() {
        let first = Pkce::generate().unwrap();
        let second = Pkce::generate().unwrap();
        for pkce in [&first, &second] {
            let verifier = pkce.verifier.expose();
            assert_eq!(verifier.len(), 43, "{verifier}");
            assert!(verifier
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
            assert_eq!(pkce.challenge, pkce_challenge(verifier));
        }
        assert_ne!(first.verifier.expose(), second.verifier.expose());
        assert_ne!(random_urlsafe(24).unwrap(), random_urlsafe(24).unwrap());
    }

    fn callback(target: &str, redactor: &Redactor) -> Callback {
        classify_callback(
            &format!("GET {target} HTTP/1.1\r\nHost: localhost\r\n\r\n"),
            "expected",
            redactor,
        )
    }

    #[test]
    fn a_callback_with_this_state_gives_its_code_and_registers_it() {
        let redactor = Redactor::new();
        match callback("/callback?code=canary-code-0001&state=expected", &redactor) {
            Callback::Answer(Ok(code)) => assert_eq!(code.expose(), "canary-code-0001"),
            other => panic!("{other:?}"),
        }
        assert!(!redactor.redact("canary-code-0001").contains("canary"));
    }

    #[test]
    fn requests_that_are_not_the_redirect_are_unrelated() {
        let redactor = Redactor::new();
        for target in [
            "/favicon.ico",
            "/callback/extra?code=abc&state=expected",
            "/",
            "http://localhost/callback?state=expected",
            "//callback?code=abc&state=expected",
            "/./callback?code=abc&state=expected",
            "/callback%3F?code=abc&state=expected",
            "/CALLBACK?code=abc&state=expected",
        ] {
            assert!(
                matches!(callback(target, &redactor), Callback::Unrelated),
                "{target}"
            );
        }
        for head in [
            "POST /callback?code=abc&state=expected HTTP/1.1\r\n\r\n",
            "GET /callback?code=abc&state=expected\r\n\r\n",
            // Incomplete: no blank line ends the head.
            "GET /callback?code=abc&state=expected HTTP/1.1\r\nHost: localhost\r\n",
            "GET /callback?code=abc&state=expected HTTP/2\r\n\r\n",
            "GET /callback?code=abc&state=expected HTTP/1.1 extra\r\n\r\n",
            "GET  /callback?code=abc&state=expected HTTP/1.1\r\n\r\n",
            "",
            "\u{16}\u{3}\u{1}",
        ] {
            assert!(
                matches!(
                    classify_callback(head, "expected", &redactor),
                    Callback::Unrelated
                ),
                "{head:?}"
            );
        }
    }

    #[test]
    fn a_callback_without_exactly_this_state_is_foreign_whatever_it_holds() {
        let redactor = Redactor::new();
        for target in [
            "/callback?code=canary-code-0002&state=other",
            "/callback?code=abc",
            "/callback?error=access_denied&state=other",
            "/callback?code=abc&state=expected&state=other",
            "/callback?code=abc&state=expected&state=expected",
            "/callback?code=abc&state=Expected",
        ] {
            assert!(
                matches!(callback(target, &redactor), Callback::Foreign),
                "{target}"
            );
        }
        // A foreign request's values are not registered: nothing reads them,
        // and a registered value would make later writes that hold it fail.
        assert_eq!(redactor.redact("canary-code-0002"), "canary-code-0002");
    }

    #[test]
    fn a_refusal_with_this_state_reports_the_platforms_reason_cleaned() {
        let redactor = Redactor::new();
        redactor.register("canary-secret-0001");
        let target = "/callback?state=expected&error=access_denied\
            &error_description=AADSTS65004%3A+declined%1b%5B31m+canary-secret-0001";
        let message = match callback(target, &redactor) {
            Callback::Answer(Err(error)) => error.to_string(),
            other => panic!("{other:?}"),
        };
        assert!(
            message.starts_with("signing in with the browser failed (AADSTS65004): AADSTS65004"),
            "{message}"
        );
        assert!(!message.contains('\u{1b}'), "{message}");
        assert!(!message.contains("canary"), "{message}");

        let long = format!(
            "/callback?state=expected&error=x&error_description={}",
            "a".repeat(5_000)
        );
        let message = match callback(&long, &redactor) {
            Callback::Answer(Err(error)) => error.to_string(),
            other => panic!("{other:?}"),
        };
        assert!(
            message.len() < MAX_CALLBACK_DESCRIPTION + 100,
            "{}",
            message.len()
        );
    }

    #[test]
    fn a_head_ends_at_its_first_blank_line() {
        let request = b"GET /callback?state=x HTTP/1.1\r\nHost: localhost\r\n\r\nGET /other";
        let end = head_end(request).unwrap();
        assert!(request[..end].ends_with(b"\r\n\r\n"));
        assert_eq!(&request[end..], b"GET /other");
        assert_eq!(head_end(b"GET / HTTP/1.1\n\nrest"), Some(16));
        assert_eq!(head_end(b"GET / HTTP/1.1\r\nHost: x\r\n"), None);
    }

    #[test]
    fn a_callback_with_this_state_but_no_single_code_is_an_error() {
        let redactor = Redactor::new();
        for target in [
            "/callback?state=expected",
            "/callback?state=expected&code=",
            "/callback?state=expected&code=a&code=b",
            "/callback?state=expected&code=a&error=x",
            "/callback?state=expected&error=x&error=y",
        ] {
            assert!(
                matches!(callback(target, &redactor), Callback::Answer(Err(_))),
                "{target}"
            );
        }
    }

    #[test]
    fn an_ipv6_port_held_elsewhere_is_given_up_and_other_failures_fall_back() {
        use std::io::ErrorKind;
        assert!(ipv6_port_taken(ErrorKind::AddrInUse));
        // Windows: an address held with SO_EXCLUSIVEADDRUSE (WSAEACCES).
        assert!(ipv6_port_taken(ErrorKind::PermissionDenied));
        for unavailable in [
            ErrorKind::AddrNotAvailable,
            ErrorKind::Unsupported,
            ErrorKind::Other,
        ] {
            assert!(!ipv6_port_taken(unavailable), "{unavailable:?}");
        }
    }

    #[tokio::test]
    async fn the_loopback_listener_takes_one_port_on_both_loopback_addresses() {
        let loopback = Loopback::bind().await.unwrap();
        // macOS always has IPv6 loopback, so there the second listener must
        // exist; elsewhere it may not.
        if cfg!(target_os = "macos") {
            assert!(loopback.v6.is_some());
        }
        assert_eq!(loopback.v4.local_addr().unwrap().port(), loopback.port);
        if let Some(v6) = &loopback.v6 {
            let address = v6.local_addr().unwrap();
            assert!(address.ip().is_loopback());
            assert_eq!(address.port(), loopback.port);
        }
        assert_eq!(
            loopback.redirect_uri(),
            format!("http://localhost:{}/callback", loopback.port)
        );
    }
}
