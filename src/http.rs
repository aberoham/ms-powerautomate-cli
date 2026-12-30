//! The one transport (`docs/SPEC.md` section 4.5). No other file sends an
//! HTTP request, which `tests/routes.rs` checks.
//!
//! - A request goes only to the exact origin of its route's service, with a
//!   token for that service. Redirects are disabled.
//! - A read is a `GET`, made at most `MAX_ATTEMPTS` times: again
//!   after a connection error, a cut-off body, or HTTP 429, 502, 503 or 504.
//! - A change is sent once, whatever comes back, and only from a plan that
//!   `safety.rs` had approved (R-29).
//! - The first 401 gets a new token, silently, unless it carries a claims
//!   challenge, which only a new sign-in can answer.
//! - A success is checked for its content type before it is parsed.
//! - What is kept about a request, for `--verbose`, holds no address, no
//!   identifier and no body (R-27).
//!
//! Adapted from `ms-spo-cli` (`src/http.rs`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use reqwest::header::{
    HeaderMap, ACCEPT, CONTENT_LENGTH, CONTENT_TYPE, IF_MATCH, RETRY_AFTER, WWW_AUTHENTICATE,
};
use serde_json::{json, Value};
use url::Url;

use crate::cloud::{Cloud, ContentLink};
use crate::env::Clock;
use crate::error::{is_plain_code, ApiError, ErrorKind, PaflowError, Result};
use crate::origin::Origin;
use crate::output::{sanitize, Source, SourceStatus};
use crate::paging::{Next, Pager};
use crate::redact::{message_for_people, Redactor};
use crate::routes::{
    Form, Method, Paging, Request, Route, Service, Shown, SizeParameter, WriteRequest, RUN_CONTENT,
};
use crate::safety::{Answer, ApprovedWrite, WritePlan};
use crate::token::{AccessToken, Caller, Resource, TokenProvider};

/// Attempts for one read, the first included.
pub const MAX_ATTEMPTS: u32 = 3;
/// The longest `Retry-After` that is waited for.
pub const MAX_RETRY_AFTER: Duration = Duration::from_secs(60);
/// A token must stay valid at least this long when a request is sent.
pub const TOKEN_VALIDITY: Duration = Duration::from_secs(120);
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);
pub const USER_AGENT: &str = concat!("ms-powerautomate-cli/", env!("CARGO_PKG_VERSION"));

/// Headers in which a service names a request.
const REQUEST_ID_HEADERS: &[&str] = &[
    "x-ms-request-id",
    "x-ms-service-request-id",
    "x-ms-correlation-id",
    "x-ms-correlation-request-id",
    "req_id",
    "traceparent",
];

/// The HTTP client, made once per run.
#[derive(Debug, Clone)]
pub struct HttpClient(reqwest::Client);

impl HttpClient {
    /// For `auth.rs`, whose requests are not routes.
    pub(crate) fn client(&self) -> &reqwest::Client {
        &self.0
    }

    /// `ca_bundle` is a PEM file of certificates to trust besides the
    /// system's. Nothing turns the check off.
    pub fn new(ca_bundle: Option<&Path>) -> Result<Self> {
        let mut builder = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            // Reads are tried again here, where it can be seen.
            .retry(reqwest::retry::never())
            .user_agent(USER_AGENT);
        if let Some(path) = ca_bundle {
            let refused = |why: String| PaflowError::message(format!("the --ca-bundle file {why}"));
            let pem = std::fs::read(path)
                .map_err(|error| refused(format!("could not be read: {error}")))?;
            let certificates = reqwest::Certificate::from_pem_bundle(&pem)
                .map_err(|_| refused("is not a PEM file of certificates".into()))?;
            if certificates.is_empty() {
                return Err(refused("holds no certificate".into()));
            }
            for certificate in certificates {
                builder = builder.add_root_certificate(certificate);
            }
        }
        builder
            .build()
            .map(Self)
            .map_err(|_| PaflowError::message("the HTTP client could not be set up"))
    }
}

/// How a transport is set up.
#[derive(Debug, Clone)]
pub struct Settings {
    pub cloud: &'static Cloud,
    /// For each request, its body included.
    pub timeout: Duration,
    /// Where each host's requests really go, for tests: a host name to the
    /// address of a mock server. Every rule is applied to the real address,
    /// and only the sending is moved. With a map, a host that is not in it
    /// cannot be reached. `None` in production.
    #[doc(hidden)]
    pub host_map: Option<BTreeMap<String, Url>>,
}

impl Settings {
    /// Where a request to `url` really goes. `None` when a map leaves its
    /// host out.
    pub(crate) fn wire(&self, url: &Url) -> Option<Url> {
        match &self.host_map {
            None => Some(url.clone()),
            Some(map) => moved(url, map),
        }
    }
}

/// One attempt, as `--verbose` and a trace show it. It has no place for an
/// address, an identifier, a value or a body, so none can get in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exchange {
    pub method: &'static str,
    pub route: &'static Route,
    pub attempt: u32,
    pub started: jiff::Timestamp,
    pub took: Duration,
    pub outcome: ExchangeOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExchangeOutcome {
    Answered {
        status: u16,
        bytes: usize,
        /// The service's names for the request, by header.
        request_ids: Vec<(String, String)>,
    },
    Failed(&'static str),
}

/// What was sent during a command, in order.
#[derive(Debug, Default)]
pub struct ExchangeLog(Mutex<Vec<Exchange>>);

impl ExchangeLog {
    fn push(&self, exchange: Exchange) {
        lock(&self.0).push(exchange);
    }

    pub fn take(&self) -> Vec<Exchange> {
        std::mem::take(&mut lock(&self.0))
    }
}

impl Exchange {
    /// The record of a trace: these fields and no others (R-27).
    pub fn record(&self) -> Value {
        let mut record = json!({
            "started": self.started.to_string(),
            "method": self.method,
            "route": self.route.name,
            "path": self.route.path,
            "attempt": self.attempt,
            "milliseconds": u64::try_from(self.took.as_millis()).unwrap_or(u64::MAX),
        });
        match &self.outcome {
            ExchangeOutcome::Answered {
                status,
                bytes,
                request_ids,
            } => {
                record["status"] = json!(status);
                record["bytes"] = json!(bytes);
                record["request_ids"] = request_ids
                    .iter()
                    .map(|(name, id)| (name.clone(), json!(id)))
                    .collect::<serde_json::Map<_, _>>()
                    .into();
            }
            ExchangeOutcome::Failed(reason) => record["failed"] = json!(reason),
        }
        record
    }
}

impl fmt::Display for Exchange {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let route = self.route;
        write!(
            formatter,
            "{} {} [{}, {:?}, {:?}, attempt {}]: ",
            self.method, route.path, route.name, route.support, route.evidence, self.attempt
        )?;
        match &self.outcome {
            ExchangeOutcome::Answered { status, bytes, .. } => {
                write!(formatter, "HTTP {status}, {bytes} bytes")?;
            }
            ExchangeOutcome::Failed(reason) => formatter.write_str(reason)?,
        }
        write!(formatter, ", {} ms", self.took.as_millis())
    }
}

/// The rows of a list, across its pages.
#[derive(Debug, Default)]
pub struct Listing {
    pub rows: Vec<Value>,
    pub pages: u64,
    /// Why it ended before its end, if it did. What was read is kept.
    pub stopped: Option<String>,
    /// `limit` left something out.
    pub limited: bool,
    /// What `limit` left out of a page that was read. A secret in it can stand in
    /// a row that is shown.
    pub beyond: Vec<Value>,
}

/// What a limit counts where several rows can be of one thing.
pub struct Things<'a> {
    pub name: fn(&Value) -> Option<String>,
    pub seen: &'a mut HashSet<String>,
}

impl Listing {
    /// What `read` makes of the rows. A row that cannot be read costs that row
    /// and the claim that the list is whole, and nothing else.
    pub fn read<T>(&mut self, read: impl Fn(&Value) -> Result<T>) -> Result<Vec<T>> {
        let mut found = Vec::new();
        for row in &self.rows {
            match read(row) {
                Ok(row) => found.push(row),
                Err(error) if self.stopped.is_none() => self.stopped = Some(error.to_string()),
                Err(_) => {}
            }
        }
        match &self.stopped {
            Some(why) if found.is_empty() && !self.rows.is_empty() => {
                Err(PaflowError::message(why.clone()))
            }
            _ => Ok(found),
        }
    }

    /// This list as one of the sources of a result. `covers` says what the
    /// source can hold for this caller.
    pub fn source(&self, covers: &str) -> Source {
        Source {
            status: match self.stopped {
                None => SourceStatus::Read,
                Some(_) => SourceStatus::StoppedEarly,
            },
            reason: self.stopped.clone(),
            pages: Some(self.pages),
            items: Some(self.rows.len() as u64),
            covers: Some(covers.to_owned()),
        }
    }
}

struct Reply {
    status: u16,
    headers: HeaderMap,
    body: Vec<u8>,
}

enum Failure {
    /// No connection, so nothing arrived. Tried again.
    Unsent(&'static str),
    /// No whole answer. Tried again.
    Transient(&'static str),
    Final(PaflowError),
}

pub struct Transport {
    http: HttpClient,
    settings: Settings,
    tokens: Arc<dyn TokenProvider>,
    redactor: Arc<Redactor>,
    clock: Arc<dyn Clock>,
    /// Until when nothing may be sent to a host that asked for a wait, by the
    /// clock's monotonic time.
    held: Mutex<HashMap<String, Duration>>,
    exchanges: Arc<ExchangeLog>,
}

impl fmt::Debug for Transport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Transport")
            .field("cloud", &self.settings.cloud.name)
            .finish_non_exhaustive()
    }
}

impl Transport {
    pub fn new(
        http: HttpClient,
        settings: Settings,
        tokens: Arc<dyn TokenProvider>,
        redactor: Arc<Redactor>,
        clock: Arc<dyn Clock>,
        exchanges: Arc<ExchangeLog>,
    ) -> Self {
        Self {
            http,
            settings,
            tokens,
            redactor,
            clock,
            held: Mutex::default(),
            exchanges,
        }
    }

    /// Where secrets that arrive in an answer are registered.
    pub fn redactor(&self) -> &Redactor {
        &self.redactor
    }

    pub fn cloud(&self) -> &'static Cloud {
        self.settings.cloud
    }

    /// One read whose answer is a JSON object.
    pub async fn get(&self, request: &Request) -> Result<Value> {
        Ok(self.get_with_bytes(request).await?.0)
    }

    /// The same, with the answer as it came.
    pub async fn get_with_bytes(&self, request: &Request) -> Result<(Value, Vec<u8>)> {
        let route = request.route();
        // Its first page would pass for the whole list.
        if route.paging != Paging::Single {
            return Err(PaflowError::message(format!(
                "internal error: the route {} is a list",
                route.name
            )));
        }
        let resource = Some(request.resource());
        let reply = self.fetch(route, resource, request.url(), None).await?;
        Ok((self.object(request, &reply)?, reply.body))
    }

    /// What a signed address leads to, as it came, and the type that the
    /// service gives it. No token goes there (R-10).
    pub async fn content(&self, link: &ContentLink) -> Result<(Vec<u8>, Option<String>)> {
        let reply = self
            .fetch(&RUN_CONTENT, None, link.url(), None)
            .await
            .map_err(|error| match error.api().map(|refusal| refusal.status) {
                Some(401 | 403) => error.context(
                    "the address that the service gave for this content was refused; each is good \
                     for some hours",
                ),
                _ => error,
            })?;
        // A part of it (206), or nothing (204), is a success too.
        if reply.status != 200 {
            return Err(PaflowError::message(format!(
                "the service answered HTTP {}, which is not the whole content",
                reply.status
            )));
        }
        let kind = header(&reply.headers, CONTENT_TYPE.as_str());
        Ok((reply.body, kind))
    }

    /// Every page of a list, or its first `limit` rows. A failure before the
    /// first page is an error. After it, what was read is kept and `stopped`
    /// says what happened (R-14).
    pub async fn list(
        &self,
        request: &Request,
        page_size: Option<u32>,
        limit: Option<usize>,
    ) -> Result<Listing> {
        self.list_of(request, page_size, limit, None).await
    }

    /// `list`, where `limit` counts things and not rows. `things` says which one a
    /// row is of, and has those of an earlier list, which count too. A row
    /// without a name is kept and not counted.
    pub async fn list_of(
        &self,
        request: &Request,
        page_size: Option<u32>,
        limit: Option<usize>,
        mut things: Option<Things<'_>>,
    ) -> Result<Listing> {
        let route = request.route();
        if route.paging == Paging::Single {
            return Err(PaflowError::message(format!(
                "internal error: the route {} is not a list",
                route.name
            )));
        }
        let size = self.page_size(route, page_size)?;
        let top = size.filter(|_| {
            route
                .page_size
                .is_some_and(|size| size.parameter == SizeParameter::Top)
        });
        let request = &match top {
            Some(size) => request.clone().with_top(size),
            None => request.clone(),
        };
        let mut pager = Pager::new(route.paging, request.url());
        let mut listing = Listing::default();
        let mut counted = things.as_ref().map_or(0, |things| things.seen.len());
        let mut url = request.url().clone();
        loop {
            let page = match self.page(request, &url, size).await {
                Ok(page) => page,
                Err(error) if listing.pages == 0 => return Err(slow_page(route, error)),
                Err(error) => {
                    let error = slow_page(route, error);
                    listing.stopped = Some(format!("page {} failed: {error}", listing.pages + 1));
                    return Ok(listing);
                }
            };
            let Page { rows, body } = page;
            let more = pager.has_more(&body);
            let next = pager.after(&body, &rows);
            listing.pages = pager.pages();
            for row in rows {
                let new = match &mut things {
                    Some(things) => {
                        (things.name)(&row).is_some_and(|name| things.seen.insert(name))
                    }
                    None => true,
                };
                if limit.is_some_and(|limit| counted == limit) && new {
                    listing.limited = true;
                }
                if listing.limited {
                    listing.beyond.push(row);
                    continue;
                }
                counted += usize::from(new);
                listing.rows.push(row);
            }
            listing.limited |= more && limit.is_some_and(|limit| counted == limit);
            if listing.limited {
                return Ok(listing);
            }
            match next {
                Next::End => return Ok(listing),
                Next::Page(next) => url = next,
                Next::Stop(why) => {
                    listing.stopped = Some(why);
                    return Ok(listing);
                }
            }
        }
    }

    fn page_size(&self, route: &Route, asked: Option<u32>) -> Result<Option<u32>> {
        match (asked, route.page_size) {
            (None, size) => Ok(size.map(|size| size.usual)),
            (Some(asked), Some(size)) if (1..=size.largest).contains(&asked) => Ok(Some(asked)),
            (Some(_), Some(size)) => Err(PaflowError::message(format!(
                "--page-size must be from 1 to {} here, the largest that the service is known to \
                 accept",
                size.largest
            ))),
            (Some(_), None) => Err(PaflowError::message(
                "--page-size cannot be used here: this list has no page size to set",
            )),
        }
    }

    async fn page(&self, request: &Request, url: &Url, size: Option<u32>) -> Result<Page> {
        let (route, resource) = (request.route(), Some(request.resource()));
        let reply = self.fetch(route, resource, url, size).await?;
        if reply.status == 204 && request.route().no_content_is_empty {
            return Ok(Page {
                rows: Vec::new(),
                body: Value::Null,
            });
        }
        let mut body = self.object(request, &reply)?;
        match body.get_mut("value").map(Value::take) {
            Some(Value::Array(rows)) if rows.iter().all(Value::is_object) => {
                Ok(Page { rows, body })
            }
            _ => Err(PaflowError::message(format!(
                "{} sent a list in a form that this tool does not know (route {})",
                host_of(url),
                request.route().name
            ))),
        }
    }

    /// The retry loop. What it returns is a 2xx. Without a `resource`, `url` is
    /// a signed address, and no token is asked for.
    async fn fetch(
        &self,
        route: &'static Route,
        resource: Option<&Resource>,
        url: &Url,
        size: Option<u32>,
    ) -> Result<Reply> {
        self.admit(route, resource, url)?;
        let host = host_of(url);
        let mut renewed = false;
        let mut attempt = 1;
        let mut waited = Duration::ZERO;
        loop {
            // The token first: the wait must be the last thing before sending.
            let token = match resource {
                Some(resource) => Some(self.token(resource).await?),
                None => None,
            };
            waited += self.wait_for_host(&host).await?;
            let outcome = self.recorded(route, url, token, size, None, attempt).await;
            let reply = match outcome {
                Ok(reply) if (200..300).contains(&reply.status) => return Ok(reply),
                Ok(reply) => reply,
                Err(Failure::Final(error)) => return Err(error),
                Err(Failure::Unsent(reason) | Failure::Transient(reason)) => {
                    if attempt >= MAX_ATTEMPTS {
                        return Err(PaflowError::Unreachable {
                            host,
                            reason: reason.to_owned(),
                            attempts: attempt,
                        });
                    }
                    let wait = backoff(attempt)?;
                    self.clock.sleep(wait).await;
                    waited += wait;
                    attempt += 1;
                    continue;
                }
            };
            let error = self.refusal(route, &host, &reply, waited);
            // Once, whatever the attempt: only a new token can tell whether
            // the old one was the trouble.
            if let Some(resource) =
                resource.filter(|_| error.kind == ErrorKind::Unauthorized && !renewed)
            {
                renewed = true;
                if self.tokens.invalidate(resource).await {
                    continue;
                }
            }
            let asked = header(&reply.headers, RETRY_AFTER.as_str())
                .and_then(|value| retry_after(&value, self.clock.now()));
            let again = matches!(reply.status, 429 | 502 | 503 | 504);
            if again {
                if let Some(asked) = asked {
                    let until = self.clock.elapsed().saturating_add(asked);
                    let mut held = lock(&self.held);
                    let longest = held.entry(host.clone()).or_default();
                    *longest = until.max(*longest);
                }
            }
            if !again || attempt >= MAX_ATTEMPTS {
                return Err(PaflowError::Api(Box::new(error)));
            }
            match asked {
                Some(asked) if asked > MAX_RETRY_AFTER => {
                    return Err(PaflowError::Api(Box::new(error)).context(too_long(asked)))
                }
                // Waited for at the top, as by every other request.
                Some(_) => {}
                None => {
                    let wait = backoff(attempt)?;
                    self.clock.sleep(wait).await;
                    waited += wait;
                }
            }
            attempt += 1;
        }
    }

    /// Sends an approved change, once, as it was shown. An error means that
    /// nothing arrived.
    ///
    /// A 4xx is a refusal, but for 408. Whatever else is no success leaves
    /// open whether it was carried out.
    pub async fn send(&self, write: ApprovedWrite) -> (WritePlan, Result<Answer>) {
        let plan = write.into_plan();
        let answer = self.deliver(plan.change()).await;
        (plan, answer)
    }

    async fn deliver(&self, request: &WriteRequest) -> Result<Answer> {
        let (route, url) = (&request.route.at, request.url());
        self.admit(route, Some(request.resource()), url)?;
        let host = host_of(url);
        // Nobody waits here: the plan was read a moment ago.
        let token = self.token(request.resource()).await?;
        // Whether a change is allowed is never found out by trying it.
        if let Some(needed) = request.route.scope {
            let has = |scope: &str| scope.rsplit('/').next() == Some(needed);
            if !token.scope.split_whitespace().any(has) {
                let level = match request.route.at.form {
                    Form::Admin => "admin-write",
                    Form::Maker => "write",
                };
                return Err(PaflowError::NotSent(format!(
                    "the saved sign-in has no {needed}. 'paflow auth login --access {level}' asks \
                     for it"
                )));
            }
        }
        let sent = self
            .recorded(route, url, Some(token), None, Some(request), 1)
            .await;
        let answer = match sent {
            Err(Failure::Final(error)) => return Err(error),
            Err(Failure::Unsent(reason)) => {
                return Err(PaflowError::Unreachable {
                    host,
                    reason: reason.to_owned(),
                    attempts: 1,
                })
            }
            Err(Failure::Transient(reason)) => Answer::None(reason.to_owned()),
            Ok(reply) => {
                // Nothing, or an object without an error: a web page that a
                // proxy put in its place says nothing of the change.
                let taken = reply.body.is_empty()
                    || serde_json::from_slice::<Value>(&reply.body).is_ok_and(|body| {
                        body.is_object() && body.get("error").is_none_or(Value::is_null)
                    });
                let refusal = || {
                    let mut refusal = self.refusal(route, &host, &reply, Duration::ZERO);
                    if request.shown == Shown::Not {
                        // One of Dataverse's own numbers, and nothing that
                        // could be the value.
                        let number = refusal.code.strip_prefix("0x");
                        if !number.is_some_and(|number| {
                            number.len() == 8 && number.bytes().all(|b| b.is_ascii_hexdigit())
                        }) {
                            refusal.code.clear();
                        }
                        refusal.message =
                            "its words are left out, because they could repeat the value"
                                .to_owned();
                    }
                    PaflowError::Api(Box::new(refusal))
                };
                match reply.status {
                    status if request.route.accepts.contains(&status) && taken => {
                        Answer::Accepted(status)
                    }
                    408 => Answer::None("HTTP 408".to_owned()),
                    400..=499 => Answer::Refused(refusal()),
                    status => Answer::None(format!("HTTP {status}")),
                }
            }
        };
        Ok(answer)
    }

    /// Only the exact origin of the route's service, and only the callers that
    /// it takes. For a content, any host that serves them.
    fn admit(&self, route: &'static Route, resource: Option<&Resource>, url: &Url) -> Result<()> {
        let cloud = self.settings.cloud;
        let fits = match resource {
            None => route.service == Service::RunContent && cloud.serves_content(url),
            Some(resource) => {
                let base = Url::parse(&resource.base(cloud)).ok();
                let origin = base.as_ref().and_then(Origin::of);
                origin.is_some() && Origin::of(url) == origin
            }
        };
        if !fits {
            return Err(PaflowError::ForeignOrigin(host_of(url)));
        }
        self.check_caller(route)
    }

    /// One attempt, kept for `--verbose` and a trace.
    async fn recorded(
        &self,
        route: &'static Route,
        url: &Url,
        token: Option<AccessToken>,
        size: Option<u32>,
        change: Option<&WriteRequest>,
        attempt: u32,
    ) -> std::result::Result<Reply, Failure> {
        let at = self.clock.now();
        let started = self.clock.elapsed();
        let outcome = self.attempt(route, url, token.as_ref(), size, change).await;
        drop(token);
        let took = self.clock.elapsed().saturating_sub(started);
        self.exchanges.push(Exchange {
            method: change.map_or("GET", |change| change.route.method.as_str()),
            route,
            attempt,
            started: at,
            took,
            outcome: match &outcome {
                Ok(reply) => ExchangeOutcome::Answered {
                    status: reply.status,
                    bytes: reply.body.len(),
                    request_ids: self.request_ids(&reply.headers),
                },
                Err(Failure::Unsent(reason) | Failure::Transient(reason)) => {
                    ExchangeOutcome::Failed(reason)
                }
                Err(Failure::Final(_)) => ExchangeOutcome::Failed("not kept"),
            },
        });
        outcome
    }

    fn check_caller(&self, route: &'static Route) -> Result<()> {
        if route.form == Form::Admin && !self.tokens.administers() {
            return Err(PaflowError::message(
                "this sign-in uses no administrative route. 'paflow auth login --access admin-read' \
                 allows them",
            ));
        }
        let caller = self.tokens.caller();
        if route.callers.contains(&caller) {
            return Ok(());
        }
        let name = |caller: Caller| match caller {
            Caller::Delegated => "a signed-in person",
            Caller::Application => "an application",
        };
        Err(PaflowError::CallerNotAccepted {
            needed: route.callers.first().copied().map_or("nobody", name),
            given: name(caller),
            route: route.name,
        })
    }

    /// Waits until `host` may be asked again, and says how long that was.
    async fn wait_for_host(&self, host: &str) -> Result<Duration> {
        let mut waited = Duration::ZERO;
        loop {
            let until = lock(&self.held).get(host).copied().unwrap_or_default();
            let left = until.saturating_sub(self.clock.elapsed());
            if left.is_zero() {
                return Ok(waited);
            }
            if left > MAX_RETRY_AFTER {
                return Err(PaflowError::message(format!(
                    "nothing was sent to {host}: {}",
                    too_long(left)
                )));
            }
            self.clock.sleep(left).await;
            waited += left;
        }
    }

    async fn token(&self, resource: &Resource) -> Result<AccessToken> {
        let token = self.tokens.token(resource, TOKEN_VALIDITY).await?;
        if token.resource != *resource {
            return Err(PaflowError::message(
                "internal error: refusing to send a token to a host it was not issued for",
            ));
        }
        self.redactor.register(token.secret.expose());
        Ok(token)
    }

    async fn attempt(
        &self,
        route: &Route,
        url: &Url,
        token: Option<&AccessToken>,
        size: Option<u32>,
        change: Option<&WriteRequest>,
    ) -> std::result::Result<Reply, Failure> {
        let wire = self
            .settings
            .wire(url)
            .ok_or(Failure::Unsent(NOT_CONNECTED))?;
        let id = client_request_id().map_err(Failure::Final)?;
        let client = &self.http.0;
        let request = match change.map(|change| change.route.method) {
            None => client.get(wire),
            Some(Method::Post) => client.post(wire),
            Some(Method::Patch) => client.patch(wire),
            Some(Method::Delete) => client.delete(wire),
        };
        let mut request = request
            .timeout(match route.service {
                // It can be a whole file.
                Service::RunContent => self.settings.timeout * 10,
                _ => self.settings.timeout,
            })
            .header("x-ms-client-request-id", id);
        if let Some(token) = token {
            request = request
                .header(ACCEPT, "application/json")
                .bearer_auth(token.secret.expose());
        }
        if route.service == Service::Dataverse {
            request = request
                .header("OData-Version", "4.0")
                .header("OData-MaxVersion", "4.0");
        }
        let prefers = route
            .page_size
            .is_some_and(|size| size.parameter == SizeParameter::Prefer);
        if let Some(size) = size.filter(|_| prefers) {
            request = request.header("Prefer", format!("odata.maxpagesize={size}"));
        }
        if let Some(change) = change {
            request = match change.body.as_slice() {
                [] => request.header(CONTENT_LENGTH, "0"),
                body => request
                    .header(CONTENT_TYPE, "application/json")
                    .body(body.to_vec()),
            };
            if let Some(tag) = &change.if_match {
                request = request.header(IF_MATCH, tag);
            }
        }
        let mut response = request.send().await.map_err(|error| {
            if error.is_builder() {
                Failure::Final(PaflowError::message(
                    "the request could not be built, because the saved token is damaged; sign in \
                     again",
                ))
            } else if error.is_connect() {
                Failure::Unsent(NOT_CONNECTED)
            } else {
                Failure::Transient(failure(&error))
            }
        })?;
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        // The status of a refusal is known without its body.
        let success = (200..300).contains(&status);
        let mut body = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) if body.len() + chunk.len() > route.largest_answer => {
                    // A change was carried out, or not, whatever its answer is.
                    if success && change.is_some() {
                        return Err(Failure::Transient("the answer was too long to read"));
                    }
                    if success && route.service == Service::RunContent {
                        return Err(Failure::Final(PaflowError::TooLarge {
                            what: "this content".to_owned(),
                            limit: route.largest_answer as u64,
                        }));
                    }
                    if success {
                        return Err(Failure::Final(PaflowError::message(format!(
                            "{} sent more than the {} bytes this tool reads as \
                             one answer; a smaller --page-size may help on a list",
                            host_of(url),
                            route.largest_answer
                        ))));
                    }
                    break;
                }
                Ok(Some(chunk)) => body.extend_from_slice(&chunk),
                Ok(None) => break,
                Err(_) if !success => break,
                Err(_) => return Err(Failure::Transient("the answer was cut off")),
            }
        }
        Ok(Reply {
            status,
            headers,
            body,
        })
    }

    /// The body of a success: status first, then the content type, then the
    /// text (R-13).
    fn object(&self, request: &Request, reply: &Reply) -> Result<Value> {
        let route = request.route();
        let host = host_of(request.url());
        if reply.status == 206 {
            return Err(PaflowError::message(format!(
                "{host} sent only a part of the answer (route {})",
                route.name
            )));
        }
        let refused = |what: &str| PaflowError::NotJson {
            host: host.clone(),
            status: reply.status,
            what: what.to_owned(),
            route: route.name,
            request_ids: self.request_ids(&reply.headers),
        };
        let kind = header(&reply.headers, CONTENT_TYPE.as_str()).unwrap_or_default();
        let kind = kind
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if kind != "application/json"
            && !(kind.starts_with("application/") && kind.ends_with("+json"))
        {
            return Err(refused(match kind.as_str() {
                "text/html" => "a web page",
                "" if reply.body.is_empty() => "nothing",
                _ => "another kind of content",
            }));
        }
        let body: Value = serde_json::from_slice(&reply.body)
            .map_err(|_| refused("text that is cut or damaged"))?;
        if !body.is_object() {
            return Err(refused("JSON of another form"));
        }
        // A success can hold a refusal.
        if body.get("error").is_some_and(|error| !error.is_null()) {
            let refusal = self.refusal(route, &host, reply, Duration::ZERO);
            return Err(PaflowError::Api(Box::new(refusal)));
        }
        Ok(body)
    }

    /// Every part of an error body is optional, and none is trusted (R-12).
    fn refusal(
        &self,
        route: &'static Route,
        host: &str,
        reply: &Reply,
        waited: Duration,
    ) -> ApiError {
        // What the host of the contents says can be a content, which is only
        // ever saved.
        let body: Value = match route.service {
            Service::RunContent => Value::Null,
            _ => serde_json::from_slice(&reply.body).unwrap_or_default(),
        };
        let error = body.get("error").unwrap_or(&body);
        let text = |names: &[&str]| {
            names
                .iter()
                .find_map(|name| error.get(name)?.as_str())
                .unwrap_or_default()
        };
        let code = ["code", "Code", "errorCode"]
            .iter()
            .find_map(|name| match error.get(name)? {
                Value::String(code) => Some(code.clone()),
                Value::Number(code) => Some(code.to_string()),
                _ => None,
            })
            .filter(|code| is_plain_code(code))
            .map(|code| self.shown(&code))
            .unwrap_or_default();
        // `{"error": "<sentence>"}` has been seen too (m365#5715).
        let message = match error {
            Value::String(message) => message,
            _ => text(&["message", "Message"]),
        };
        let challenge = reply
            .headers
            .get_all(WWW_AUTHENTICATE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .any(wants_claims);
        ApiError {
            kind: ErrorKind::classify(route.service, reply.status, &code, challenge),
            host: host.to_owned(),
            status: reply.status,
            route,
            code,
            message: self.shown(message).chars().take(500).collect(),
            request_ids: self.request_ids(&reply.headers),
            waited,
        }
    }

    fn request_ids(&self, headers: &HeaderMap) -> Vec<(String, String)> {
        REQUEST_ID_HEADERS
            .iter()
            .filter_map(|name| {
                // Anything that does not look like an id could be tenant data.
                let id = header(headers, name)?;
                let plain = (1..=128).contains(&id.len())
                    && id
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"-_.:|".contains(&byte));
                plain.then(|| ((*name).to_owned(), self.shown(&id)))
            })
            .collect()
    }

    /// A service's text, safe to print on one line.
    fn shown(&self, text: &str) -> String {
        // Addresses first: a part replaced earlier could hide where one starts.
        message_for_people(&sanitize(text), &self.redactor)
    }
}

/// A gateway that gave up on a page may manage a smaller one (m365#5697).
fn slow_page(route: &Route, error: PaflowError) -> PaflowError {
    let timed_out = error.api().is_some_and(|refusal| refusal.status == 504);
    if timed_out && route.page_size.is_some() {
        return error.context("the service ran out of time; a smaller --page-size may help");
    }
    error
}

struct Page {
    rows: Vec<Value>,
    /// The answer without its rows.
    body: Value,
}

/// reqwest's own message names the address, which can hold a secret, so only
/// the kind of a failure is kept.
const NOT_CONNECTED: &str =
    "the connection failed (no network, a proxy, or a certificate that is not trusted)";

/// What kind of failure it was, in words that name no address.
pub(crate) fn failure(error: &reqwest::Error) -> &'static str {
    if error.is_timeout() {
        "the request timed out"
    } else if error.is_connect() {
        NOT_CONNECTED
    } else {
        "the request failed"
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Whether a challenge asks for a new sign-in with claims. Only the names of
/// its parameters and the error code count, not text inside quotes.
fn wants_claims(challenge: &str) -> bool {
    let mut quoted = false;
    let parts = challenge.split(|character| {
        quoted ^= character == '"';
        !quoted && matches!(character, ',' | ' ')
    });
    parts
        .filter_map(|part| part.split_once('='))
        .any(|(name, value)| {
            name.eq_ignore_ascii_case("claims")
                || (name.eq_ignore_ascii_case("error")
                    && value.trim_matches('"') == "insufficient_claims")
        })
}

/// `url` on the mock server that stands for its host. Only this computer can
/// stand for another.
fn moved(url: &Url, map: &BTreeMap<String, Url>) -> Option<Url> {
    let target = map.get(url.host_str()?)?;
    if target.host_str() != Some("127.0.0.1") {
        return None;
    }
    let mut moved = target.clone();
    moved.set_path(url.path());
    moved.set_query(url.query());
    Some(moved)
}

fn host_of(url: &Url) -> String {
    sanitize(url.host_str().unwrap_or("[no host]"))
}

fn header(headers: &HeaderMap, name: &str) -> Option<String> {
    headers.get(name)?.to_str().ok().map(str::to_owned)
}

fn too_long(asked: Duration) -> String {
    format!(
        "the service asked for a wait of {} s, longer than the {} s this tool waits",
        asked.as_secs(),
        MAX_RETRY_AFTER.as_secs()
    )
}

pub fn random(bytes: &mut [u8]) -> Result<()> {
    getrandom::fill(bytes)
        .map_err(|error| PaflowError::message(format!("no random numbers: {error}")))
}

/// A new id for each request, in the form of a version 4 GUID.
fn client_request_id() -> Result<String> {
    let mut bytes = [0_u8; 16];
    random(&mut bytes)?;
    bytes[6] = bytes[6] & 0x0f | 0x40;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    ))
}

/// Between half and all of 500 ms × 2^(attempt − 1), so that several clients
/// turned away together do not come back together.
fn backoff(attempt: u32) -> Result<Duration> {
    let full = 500_u64 << attempt.saturating_sub(1).min(6);
    let mut bytes = [0_u8; 4];
    random(&mut bytes)?;
    let half = full / 2;
    Ok(Duration::from_millis(
        half + u64::from(u32::from_le_bytes(bytes)) % (half + 1),
    ))
}

/// A `Retry-After` value: whole seconds, or an HTTP date, counted from `now`.
/// A date in the past means no wait. Anything else is ignored.
fn retry_after(value: &str, now: jiff::Timestamp) -> Option<Duration> {
    let value = value.trim();
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }
    let date = jiff::fmt::rfc2822::parse(value).ok()?;
    Some(Duration::try_from(date.timestamp().duration_since(now)).unwrap_or(Duration::ZERO))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_and_stays_within_its_jitter() {
        for attempt in 1..=3 {
            let full = 500 << (attempt - 1);
            for _ in 0..50 {
                let wait = backoff(attempt).unwrap().as_millis();
                assert!((full / 2..=full).contains(&wait), "{attempt}: {wait}");
            }
        }
        assert!(backoff(u32::MAX).is_ok());
    }

    #[test]
    fn retry_after_takes_seconds_or_an_http_date() {
        let now = crate::env::test_epoch();
        for (text, seconds) in [
            ("7", Some(7)),
            ("Mon, 05 Jan 2026 09:00:12 GMT", Some(12)),
            ("Mon, 05 Jan 2026 08:00:00 GMT", Some(0)),
            ("soon", None),
            ("-1", None),
        ] {
            assert_eq!(
                retry_after(text, now),
                seconds.map(Duration::from_secs),
                "{text}"
            );
        }
    }

    #[test]
    fn only_a_parameter_named_claims_asks_for_claims() {
        for (challenge, expected) in [
            ("Bearer realm=\"\", claims=\"eyJ9\"", true),
            ("Bearer Claims=\"eyJ9\"", true),
            ("Bearer error=\"insufficient_claims\"", true),
            ("Bearer error=\"invalid_token\"", false),
            (
                "Bearer error_description=\"no claims= given, claims=x\"",
                false,
            ),
        ] {
            assert_eq!(wants_claims(challenge), expected, "{challenge}");
        }
    }

    #[test]
    fn only_this_computer_can_stand_for_a_host() {
        let url = Url::parse("https://contoso.example/a?b").unwrap();
        let to = |target: &str| {
            let map = BTreeMap::from([("contoso.example".to_owned(), Url::parse(target).unwrap())]);
            moved(&url, &map).map(String::from)
        };
        assert_eq!(
            to("http://127.0.0.1:8080").unwrap(),
            "http://127.0.0.1:8080/a?b"
        );
        assert_eq!(to("http://fabrikam.example"), None);
    }

    #[test]
    fn a_ca_bundle_must_hold_certificates() {
        let file = tempfile::NamedTempFile::new().unwrap();
        for text in ["", "not a certificate"] {
            std::fs::write(file.path(), text).unwrap();
            let error = HttpClient::new(Some(file.path())).unwrap_err().to_string();
            assert!(error.contains("--ca-bundle"), "{error}");
        }
        assert!(HttpClient::new(Some(Path::new("/nonexistent"))).is_err());
        assert!(HttpClient::new(None).is_ok());
    }

    #[test]
    fn each_request_id_is_new_and_a_guid() {
        let id = client_request_id().unwrap();
        assert!(crate::ids::Guid::parse(&id).is_some(), "{id}");
        assert_ne!(id, client_request_id().unwrap());
    }
}
