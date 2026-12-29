//! The transport against mock servers, one for each host. A request that no
//! mock expects is answered 418, which no rule tries again, so it fails the
//! test. The names begin with the rule of `docs/SPEC.md` section 9.2.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use ms_powerautomate_cli::cloud::{OrgHost, PUBLIC};
use ms_powerautomate_cli::env::{test_epoch, Clock, ManualClock};
use ms_powerautomate_cli::error::{ErrorKind, PaflowError};
use ms_powerautomate_cli::http::{ExchangeLog, HttpClient, Settings, Transport};
use ms_powerautomate_cli::odata::ODataLiteral;
use ms_powerautomate_cli::output::{error_value, Completeness, Reason, SourceStatus};
use ms_powerautomate_cli::redact::Redactor;
use ms_powerautomate_cli::routes::{
    Evidence, Form, PageSize, Paging, Request, Route, Service, SizeParameter, Support,
    MAX_RESPONSE_BYTES,
};
use ms_powerautomate_cli::token::{AccessToken, Caller, Resource, SecretString, TokenProvider};
use serde_json::{json, Value};
use url::Url;
use wiremock::matchers::{header, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

const FLOWS: Route = Route {
    name: "test.flows",
    service: Service::FlowService,
    path: "/environments/{env}/flows",
    api_version: Some("2016-11-01"),
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::NextLink,
    page_size: Some(PageSize {
        parameter: SizeParameter::Top,
        usual: 50,
        largest: 50,
    }),
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Unsupported,
    evidence: Evidence::Assumption,
};
static LIST: Route = FLOWS;
static ONE: Route = Route {
    name: "test.flow",
    path: "/environments/{env}/flows/{flow}",
    paging: Paging::Single,
    page_size: None,
    ..FLOWS
};
static PLATFORM: Route = Route {
    name: "test.platform",
    service: Service::PowerPlatformApi,
    page_size: None,
    no_content_is_empty: true,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    ..FLOWS
};
static ROWS: Route = Route {
    name: "test.rows",
    service: Service::Dataverse,
    path: "/api/data/v9.2/workflows",
    api_version: None,
    paging: Paging::Dataverse,
    page_size: Some(PageSize {
        parameter: SizeParameter::Prefer,
        usual: 250,
        largest: 5000,
    }),
    support: Support::Supported,
    ..FLOWS
};

const FLOW_HOST: &str = "api.flow.microsoft.com";
const PATH: &str = "/environments/env-a/flows";

struct Tokens {
    caller: Caller,
    renewals: AtomicUsize,
    /// Another service's token, to see that it is not sent.
    confused: bool,
}

#[async_trait]
impl TokenProvider for Tokens {
    fn caller(&self) -> Caller {
        self.caller
    }
    async fn token(&self, resource: &Resource, _: Duration) -> Result<AccessToken, PaflowError> {
        Ok(AccessToken {
            scope: String::new(),
            resource: if self.confused {
                Resource::PowerPlatformApi
            } else {
                resource.clone()
            },
            secret: SecretString::new(format!(
                "canary-{}-{}",
                resource.as_str(),
                self.renewals.load(Ordering::SeqCst)
            )),
        })
    }
    async fn invalidate(&self, _: &Resource) -> bool {
        self.renewals.fetch_add(1, Ordering::SeqCst);
        true
    }
}

struct World {
    exchanges: Arc<ExchangeLog>,
    server: MockServer,
    clock: Arc<ManualClock>,
    tokens: Arc<Tokens>,
    transport: Transport,
}

impl World {
    async fn new() -> Self {
        Self::with(Caller::Delegated, false).await
    }

    async fn with(caller: Caller, confused: bool) -> Self {
        let server = MockServer::start().await;
        Mock::given(wiremock::matchers::any())
            .respond_with(ResponseTemplate::new(418))
            .with_priority(200)
            .mount(&server)
            .await;
        let at = Url::parse(&server.uri()).unwrap();
        let hosts = [
            FLOW_HOST,
            "api.powerplatform.com",
            "contoso.crm.dynamics.com",
        ];
        let clock = Arc::new(ManualClock::new(test_epoch()));
        let exchanges = Arc::new(ExchangeLog::default());
        let tokens = Arc::new(Tokens {
            caller,
            renewals: AtomicUsize::new(0),
            confused,
        });
        let transport = Transport::new(
            HttpClient::new(None).unwrap(),
            Settings {
                cloud: &PUBLIC,
                timeout: Duration::from_secs(5),
                host_map: Some(BTreeMap::from(
                    hosts.map(|host| (host.to_owned(), at.clone())),
                )),
            },
            tokens.clone(),
            Arc::new(Redactor::new()),
            clock.clone(),
            exchanges.clone(),
        );
        Self {
            exchanges,
            server,
            clock,
            tokens,
            transport,
        }
    }

    async fn answer(&self, response: ResponseTemplate) {
        Mock::given(method("GET"))
            .respond_with(response)
            .mount(&self.server)
            .await;
    }

    /// Answers once, before anything mounted later.
    async fn once(&self, response: ResponseTemplate) {
        Mock::given(method("GET"))
            .respond_with(response)
            .up_to_n_times(1)
            .mount(&self.server)
            .await;
    }

    async fn sent(&self) -> Vec<wiremock::Request> {
        self.server.received_requests().await.unwrap()
    }
}

fn one() -> Request {
    let ids = ["env-a", "flow-a"];
    Request::new(&PUBLIC, &ONE, Resource::FlowService, &ids, &[]).unwrap()
}

fn list() -> Request {
    Request::new(&PUBLIC, &LIST, Resource::FlowService, &["env-a"], &[]).unwrap()
}

fn rows(query: &[(&str, &str)]) -> Request {
    let host = OrgHost::parse(&PUBLIC, "https://contoso.crm.dynamics.com").unwrap();
    Request::new(&PUBLIC, &ROWS, Resource::Dataverse(host), &[], query).unwrap()
}

fn link(host: &str, query: &str) -> String {
    format!("https://{host}{PATH}?{query}")
}

fn json(value: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(value)
}

fn kind(error: &PaflowError) -> ErrorKind {
    error.api().unwrap_or_else(|| panic!("{error}")).kind
}

#[tokio::test]
async fn r04_a_route_refuses_a_caller_it_does_not_accept_before_sending() {
    let world = World::with(Caller::Application, false).await;
    let error = world.transport.get(&one()).await.unwrap_err();
    assert!(
        matches!(error, PaflowError::CallerNotAccepted { .. }),
        "{error}"
    );
    assert!(world.sent().await.is_empty());
}

#[tokio::test]
async fn r05_the_route_decides_host_version_and_token() {
    let world = World::new().await;
    world.answer(json(json!({"name": "flow-a"}))).await;
    world.transport.get(&one()).await.unwrap();
    let sent = &world.sent().await[0];
    assert_eq!(
        sent.url.path(),
        "/environments/env-a/flows/flow-a",
        "{}",
        sent.url
    );
    assert_eq!(sent.url.query(), Some("api-version=2016-11-01"));
    let shown = |name: &str| sent.headers[name].to_str().unwrap();
    assert_eq!(shown("authorization"), "Bearer canary-flow-service-0");
    assert!(shown("user-agent").starts_with("ms-powerautomate-cli/"));
    assert_eq!(shown("x-ms-client-request-id").len(), 36);

    // Each service has its own host, and no other is asked.
    for (request, host) in [
        (list(), FLOW_HOST),
        (rows(&[]), "contoso.crm.dynamics.com"),
        (
            Request::new(&PUBLIC, &PLATFORM, Resource::PowerPlatformApi, &["a"], &[]).unwrap(),
            "api.powerplatform.com",
        ),
    ] {
        assert_eq!(request.url().host_str(), Some(host));
    }

    // A list is never taken for one record.
    assert!(world.transport.get(&list()).await.is_err());

    // A route cannot be pointed at another service, and a token for another
    // service is not sent.
    assert!(Request::new(&PUBLIC, &ONE, Resource::PowerPlatformApi, &["a", "b"], &[]).is_err());
    let world = World::with(Caller::Delegated, true).await;
    assert!(world.transport.get(&one()).await.is_err());
    assert!(world.sent().await.is_empty());
}

#[test]
fn r19_an_identifier_is_encoded_once_and_stays_one_segment() {
    let make = |ids: &[&str]| Request::new(&PUBLIC, &ONE, Resource::FlowService, ids, &[]);
    let request = make(&["a/../b", "c?d#e%2F"]).unwrap();
    assert!(request
        .url()
        .as_str()
        .ends_with("/environments/a%2F..%2Fb/flows/c%3Fd%23e%252F?api-version=2016-11-01"));
    for ids in [&["a"][..], &["a", "b", "c"], &["a", ".."], &["", "b"]] {
        assert!(make(ids).is_err(), "{ids:?}");
    }
}

/// The half about file names comes with the first command that writes one.
#[test]
fn r20_a_quote_in_a_name_survives_a_filter() {
    let name = "Ann's \"weekly\" & $top=1 +%27";
    let request = rows(&[("$filter", &format!("name eq {}", ODataLiteral::new(name)))]);
    let pairs: Vec<_> = request.url().query_pairs().into_owned().collect();
    assert_eq!(
        pairs,
        [(
            "$filter".to_owned(),
            "name eq 'Ann''s \"weekly\" & $top=1 +%27'".to_owned()
        )]
    );
}

#[tokio::test]
async fn r08_a_link_is_followed_unchanged_on_the_same_list_only() {
    let world = World::new().await;
    let next = "api-version=2016-11-01&$skiptoken=a%2fb+c%20d&x";
    Mock::given(query_param_is_missing("$skiptoken"))
        .respond_with(json(
            json!({"value": [{"n": 1}], "nextLink": link(FLOW_HOST, next)}),
        ))
        .mount(&world.server)
        .await;
    Mock::given(wiremock::matchers::query_param_contains(
        "$skiptoken",
        "a/b",
    ))
    .respond_with(json(json!({"value": [{"n": 2}]})))
    .mount(&world.server)
    .await;
    let listing = world.transport.list(&list(), None, None).await.unwrap();
    assert_eq!(listing.rows, [json!({"n": 1}), json!({"n": 2})]);
    assert_eq!((listing.pages, listing.stopped), (2, None));
    assert_eq!(world.sent().await[1].url.query(), Some(next));

    let regional = format!("emea.{FLOW_HOST}:11777");
    for (bad, why) in [
        (link(&regional, "x=1"), "another host"),
        (link("contoso.crm.dynamics.com", "x=1"), "another host"),
        (
            link(FLOW_HOST, "x=1").replace("https", "http"),
            "another host",
        ),
        (
            link(FLOW_HOST, "x=1").replace("env-a", "env-b"),
            "another list",
        ),
        ("not an address".to_owned(), "cannot be read"),
        (format!("{}&$top=50", list().url()), "repeated"),
    ] {
        let world = World::new().await;
        world
            .answer(json(json!({"value": [{"n": 1}], "nextLink": bad})))
            .await;
        let listing = world.transport.list(&list(), None, None).await.unwrap();
        assert_eq!(listing.rows.len(), 1);
        let stopped = listing.stopped.unwrap();
        assert!(stopped.contains(why), "{bad}: {stopped}");
        assert_eq!(world.sent().await.len(), 1, "{bad}");
    }
}

#[tokio::test]
async fn r11_a_refusal_is_classified_by_status_and_code_in_any_language() {
    let german = "Sie verfügen nicht über die erforderlichen Berechtigungen.";
    let body = |code: &str| {
        let code = match code {
            "number" => json!(-2_147_220_960),
            text => json!(text),
        };
        json!({"error": {"code": code, "message": german}})
    };
    for (status, code, expected) in [
        (403, "Verboten", ErrorKind::AccessDenied),
        (
            403,
            "ConnectionAuthorizationFailed",
            ErrorKind::NoFlowAccess,
        ),
        // A known code with a status it never comes with.
        (400, "ConnectionAuthorizationFailed", ErrorKind::Unknown),
        (
            410,
            "ArmEndpointDeprecatedForNewClients",
            ErrorKind::EndpointWithdrawn,
        ),
        (404, "FlowNotFound", ErrorKind::NotFoundOrHidden),
        (401, "", ErrorKind::Unauthorized),
        (418, "Teapot", ErrorKind::Unknown),
        // Dataverse's codes mean nothing on another service.
        (403, "0x80040220", ErrorKind::AccessDenied),
    ] {
        let world = World::new().await;
        world
            .answer(ResponseTemplate::new(status).set_body_json(body(code)))
            .await;
        let error = world.transport.get(&one()).await.unwrap_err();
        assert_eq!(kind(&error), expected, "{status} {code}");
        assert!(error.to_string().contains(german), "{error}");
        assert!(error.to_string().contains("test.flow"), "{error}");
    }
    for (status, code, expected) in [
        (403, "0x80040220", ErrorKind::PrivilegeDenied),
        (403, "-2147220960", ErrorKind::PrivilegeDenied),
        (403, "0x80042f09", ErrorKind::PrivilegeDenied),
        (403, "number", ErrorKind::PrivilegeDenied),
        (403, "PrincipalPrivilegeDenied", ErrorKind::PrivilegeDenied),
        (403, "0x80041d1f", ErrorKind::AccessDenied),
        (429, "0x80072322", ErrorKind::Throttled),
        (503, "0x80071151", ErrorKind::SolutionBusy),
    ] {
        let world = World::new().await;
        world
            .answer(ResponseTemplate::new(status).set_body_json(body(code)))
            .await;
        let error = world
            .transport
            .list(&rows(&[]), None, None)
            .await
            .unwrap_err();
        assert_eq!(kind(&error), expected, "{status} {code}");
    }
}

#[tokio::test]
async fn r12_an_error_body_of_any_form_is_an_error_with_its_request_id() {
    for body in [
        r#"{"error": "a sentence"}"#,
        "",
        "<html><body>canary-page</body></html>",
        r#"{"error": {"message": "no code"}}"#,
        r#"{"error": null}"#,
        "[1]",
        "\"text\"",
        r#"{"error": {"code": 7, "message": ["x"]}}"#,
    ] {
        let world = World::new().await;
        world
            .answer(
                ResponseTemplate::new(400)
                    .set_body_string(body)
                    .insert_header("x-ms-request-id", "id-0001"),
            )
            .await;
        let error = world.transport.get(&one()).await.unwrap_err();
        let shown = error.to_string();
        assert!(shown.contains("HTTP 400"), "{shown}");
        assert!(shown.contains("x-ms-request-id: id-0001"), "{shown}");
        assert!(!shown.contains("canary"), "{shown}");
        let document = error_value(&error, &shown);
        assert_eq!(document["error"]["status"], 400);
        assert_eq!(document["error"]["route"], "test.flow");
        assert_eq!(
            document["error"]["request_ids"]["x-ms-request-id"],
            "id-0001"
        );
    }
}

#[tokio::test]
async fn r13_a_success_that_is_not_json_is_an_error_and_is_not_quoted() {
    let page = "<html>canary-page</html>";
    for response in [
        ResponseTemplate::new(200)
            .set_body_raw(page, "text/html")
            .insert_header("x-ms-request-id", "id-0001"),
        // It says JSON and is not.
        ResponseTemplate::new(200).set_body_raw(page, "application/json"),
        ResponseTemplate::new(200).set_body_raw("{\"canary\": 1}", "text/plain"),
        ResponseTemplate::new(200).set_body_raw("[\"canary\"]", "application/json"),
        ResponseTemplate::new(200),
        ResponseTemplate::new(204),
        ResponseTemplate::new(302).insert_header("location", "https://canary.contoso.example/"),
    ] {
        let world = World::new().await;
        world.answer(response).await;
        let error = world.transport.get(&one()).await.unwrap_err().to_string();
        assert!(!error.contains("canary"), "{error}");
        assert_eq!(world.sent().await.len(), 1, "{error}");
    }
    let world = World::new().await;
    world
        .answer(json(json!({"error": {"code": "FlowNotFound"}})))
        .await;
    let error = world.transport.get(&one()).await.unwrap_err();
    assert_eq!(error.api().unwrap().code, "FlowNotFound");
}

#[tokio::test]
async fn r14_a_list_ends_is_limited_or_says_that_it_stopped() {
    // An empty list is a list.
    let world = World::new().await;
    world.answer(json(json!({"value": []}))).await;
    let listing = world.transport.list(&list(), None, None).await.unwrap();
    assert_eq!((listing.rows.len(), listing.stopped), (0, None));

    // The second page fails: the first is kept, and the exit code is 4.
    let world = World::new().await;
    world
        .once(json(
            json!({"value": [{"n": 1}], "nextLink": link(FLOW_HOST, "p=2")}),
        ))
        .await;
    world.answer(ResponseTemplate::new(403)).await;
    let listing = world.transport.list(&list(), None, None).await.unwrap();
    assert_eq!(listing.rows.len(), 1);
    let source = listing.source("flows");
    assert_eq!(source.status, SourceStatus::StoppedEarly);
    let sources = BTreeMap::from([("flow-service".to_owned(), source)]);
    let outcome = Completeness::of(sources, &["flow-service"], false);
    assert_eq!(outcome.reasons, [Reason::StoppedEarly]);
    assert_eq!((outcome.complete, outcome.exit_code()), (false, 4));

    // The first page fails: there is no list at all.
    let world = World::new().await;
    world.answer(ResponseTemplate::new(403)).await;
    assert!(world.transport.list(&list(), None, None).await.is_err());

    // A body without the list is not an empty list.
    for body in [
        json!({}),
        json!({"value": null}),
        json!({"value": {}}),
        json!({"value": [1]}),
    ] {
        let world = World::new().await;
        world.answer(json(body.clone())).await;
        let result = world.transport.list(&list(), None, None).await;
        assert!(result.is_err(), "{body}");
    }

    // 204 is an empty list where the route says so, and nowhere else.
    let world = World::new().await;
    world.answer(ResponseTemplate::new(204)).await;
    let ids = ["env-a"];
    let request = Request::new(&PUBLIC, &PLATFORM, Resource::PowerPlatformApi, &ids, &[]).unwrap();
    let listing = world.transport.list(&request, None, None).await.unwrap();
    assert_eq!((listing.rows.len(), listing.stopped), (0, None));
    assert!(world.transport.list(&list(), None, None).await.is_err());
}

#[tokio::test]
async fn r14_a_limit_says_so_only_when_it_left_something_out() {
    let two = json!([{"n": 1}, {"n": 2}]);
    for (limit, more, limited, kept) in [
        (1, false, true, 1),
        (2, false, false, 2),
        (2, true, true, 2),
        (3, false, false, 2),
        (0, false, true, 0),
    ] {
        let world = World::new().await;
        let mut body = json!({ "value": two });
        if more {
            body["nextLink"] = json!(link(FLOW_HOST, "p=2"));
        }
        world.answer(json(body)).await;
        let listing = world
            .transport
            .list(&list(), None, Some(limit))
            .await
            .unwrap();
        assert_eq!(listing.limited, limited, "{limit} {more}");
        assert_eq!(listing.rows.len(), kept, "{limit} {more}");
        assert_eq!(world.sent().await.len(), 1);
        let sources = BTreeMap::from([("flow-service".to_owned(), listing.source("flows"))]);
        let outcome = Completeness::of(sources, &["flow-service"], listing.limited);
        assert_eq!((outcome.complete, outcome.exit_code()), (!limited, 0));
    }
}

#[tokio::test]
async fn r16_a_count_from_the_service_does_not_replace_the_rows() {
    let world = World::new().await;
    world
        .answer(json(
            json!({"@odata.count": 5000, "count": 9, "value": [{"n": 1}]}),
        ))
        .await;
    let listing = world.transport.list(&rows(&[]), None, None).await.unwrap();
    assert_eq!(listing.rows.len(), 1);
    assert_eq!(listing.source("flows").items, Some(1));
}

#[tokio::test]
async fn r17_a_read_is_tried_three_times_and_no_more() {
    for status in [429, 502, 503, 504] {
        let world = World::new().await;
        world.answer(ResponseTemplate::new(status)).await;
        let error = world.transport.get(&one()).await.unwrap_err();
        assert_eq!(error.api().unwrap().status, status);
        assert_eq!(world.sent().await.len(), 3, "{status}");
        let waits = world.clock.sleeps();
        assert_eq!(waits.len(), 2);
        assert!(waits[0] <= Duration::from_millis(500) && waits[1] <= Duration::from_secs(1));
    }
    for status in [400, 403, 404, 500] {
        let world = World::new().await;
        world.answer(ResponseTemplate::new(status)).await;
        assert!(world.transport.get(&one()).await.is_err());
        assert_eq!(world.sent().await.len(), 1, "{status}");
    }
    // Then it works.
    let world = World::new().await;
    world.once(ResponseTemplate::new(503)).await;
    world.answer(json(json!({}))).await;
    assert!(world.transport.get(&one()).await.is_ok());
}

#[tokio::test]
async fn r17_both_forms_of_retry_after_are_waited_for_within_a_limit() {
    // The largest number there is must not end the program.
    let world = World::new().await;
    world.clock.advance(Duration::from_secs(1));
    let most = u64::MAX.to_string();
    world
        .answer(ResponseTemplate::new(429).insert_header("retry-after", most.as_str()))
        .await;
    assert!(world.transport.get(&one()).await.is_err());
    for (value, seconds) in [("7", 7), ("Mon, 05 Jan 2026 09:00:12 GMT", 12)] {
        let world = World::new().await;
        world
            .once(ResponseTemplate::new(429).insert_header("retry-after", value))
            .await;
        world.answer(json(json!({}))).await;
        world.transport.get(&one()).await.unwrap();
        assert_eq!(world.clock.sleeps(), [Duration::from_secs(seconds)]);
    }
    let world = World::new().await;
    world
        .answer(ResponseTemplate::new(429).insert_header("retry-after", "3600"))
        .await;
    let error = world.transport.get(&one()).await.unwrap_err();
    assert!(error.to_string().contains("3600 s"), "{error}");
    // Nothing else goes to that host either, and another host is not held.
    assert!(world.transport.get(&one()).await.is_err());
    assert_eq!(world.sent().await.len(), 1);
    assert!(world.clock.sleeps().is_empty());
    assert!(world.transport.list(&rows(&[]), None, None).await.is_err());
    assert_eq!(world.sent().await.len(), 2);
    // Until the time has passed.
    world.clock.advance(Duration::from_secs(3600));
    assert!(world.transport.get(&one()).await.is_err());
    assert_eq!(world.sent().await.len(), 3);
}

#[tokio::test]
async fn r17_a_wait_can_be_interrupted() {
    struct Stuck;
    #[async_trait]
    impl Clock for Stuck {
        fn now(&self) -> jiff::Timestamp {
            test_epoch()
        }
        fn elapsed(&self) -> Duration {
            Duration::ZERO
        }
        async fn sleep(&self, _: Duration) {
            std::future::pending().await
        }
    }
    let world = World::new().await;
    world
        .answer(ResponseTemplate::new(429).insert_header("retry-after", "30"))
        .await;
    let transport = Transport::new(
        HttpClient::new(None).unwrap(),
        Settings {
            cloud: &PUBLIC,
            timeout: Duration::from_secs(5),
            host_map: Some(BTreeMap::from([(
                FLOW_HOST.to_owned(),
                Url::parse(&world.server.uri()).unwrap(),
            )])),
        },
        world.tokens.clone(),
        Arc::new(Redactor::new()),
        Arc::new(Stuck),
        Arc::default(),
    );
    // As `cli::drive` does it: whatever ends first drops the other.
    let request = one();
    tokio::select! {
        _ = transport.get(&request) => panic!("the wait ended"),
        () = tokio::time::sleep(Duration::from_millis(300)) => {}
    }
    assert_eq!(world.sent().await.len(), 1);
}

#[tokio::test]
async fn a_refused_token_is_renewed_once() {
    let world = World::new().await;
    world.answer(ResponseTemplate::new(401)).await;
    let error = world.transport.get(&one()).await.unwrap_err();
    assert_eq!(kind(&error), ErrorKind::Unauthorized);
    let sent = world.sent().await;
    let tokens: Vec<_> = sent
        .iter()
        .map(|sent| &sent.headers["authorization"])
        .collect();
    assert_eq!(
        tokens,
        [
            "Bearer canary-flow-service-0",
            "Bearer canary-flow-service-1"
        ]
    );

    // Only a new sign-in answers a claims challenge.
    let world = World::new().await;
    world
        .answer(ResponseTemplate::new(401).insert_header(
            "www-authenticate",
            "Bearer error=\"insufficient_claims\", claims=\"canary\"",
        ))
        .await;
    let error = world.transport.get(&one()).await.unwrap_err();
    assert_eq!(kind(&error), ErrorKind::ClaimsChallenge);
    assert!(!error.to_string().contains("canary"));
    assert_eq!(world.sent().await.len(), 1);
}

#[tokio::test]
async fn r24_a_404_says_what_it_can_mean() {
    let world = World::new().await;
    world.answer(ResponseTemplate::new(404)).await;
    let error = world.transport.get(&one()).await.unwrap_err().to_string();
    assert!(
        error.contains("missing, hidden from this account, or not on this surface"),
        "{error}"
    );
}

#[tokio::test]
async fn r27_what_is_kept_of_a_request_names_nobody() {
    let world = World::new().await;
    let next = link(FLOW_HOST, "sig=canary-link").replace("env-a", "canary-env");
    world
        .once(
            json(json!({"value": [{"canary-key": "canary-value"}], "nextLink": next}))
                .insert_header("x-ms-request-id", "id-0001"),
        )
        .await;
    world
        .answer(
            ResponseTemplate::new(403)
                .set_body_string("canary-body")
                .insert_header("x-ms-request-id", "https://contoso.example/canary"),
        )
        .await;
    let ids = ["canary-env"];
    let query = [("$filter", "canary-filter")];
    let request = Request::new(&PUBLIC, &LIST, Resource::FlowService, &ids, &query).unwrap();
    let _ = world.transport.list(&request, None, None).await;
    let exchanges = world.exchanges.take();
    assert_eq!(exchanges.len(), 2);
    for exchange in &exchanges {
        for shown in [
            exchange.to_string(),
            exchange.record().to_string(),
            format!("{exchange:?}"),
        ] {
            assert!(!shown.contains("canary"), "{shown}");
            assert!(shown.contains("/environments/{env}/flows"), "{shown}");
        }
    }
    assert_eq!(
        exchanges[0].record()["request_ids"]["x-ms-request-id"],
        "id-0001"
    );
    assert!(world.exchanges.take().is_empty());
}

#[tokio::test]
async fn r30_a_page_size_is_asked_for_in_one_way() {
    let world = World::new().await;
    Mock::given(path("/api/data/v9.2/workflows"))
        .and(header("prefer", "odata.maxpagesize=1"))
        .and(header("odata-version", "4.0"))
        .and(query_param_is_missing("$top"))
        .respond_with(json(json!({"value": [{"n": 1}]})))
        .expect(1)
        .mount(&world.server)
        .await;
    let host = OrgHost::parse(&PUBLIC, "https://contoso.crm.dynamics.com").unwrap();
    let both = [("$top", "1")];
    assert!(Request::new(&PUBLIC, &ROWS, Resource::Dataverse(host), &[], &both).is_err());
    let request = rows(&[]);
    world.transport.list(&request, Some(1), None).await.unwrap();
    assert!(world
        .transport
        .list(&request, Some(5001), None)
        .await
        .is_err());
    assert!(world.transport.list(&request, Some(0), None).await.is_err());

    let world = World::new().await;
    Mock::given(query_param("$top", "50"))
        .respond_with(json(json!({"value": []})))
        .expect(1)
        .mount(&world.server)
        .await;
    world.transport.list(&list(), None, None).await.unwrap();
    assert!(!world.sent().await[0].headers.contains_key("prefer"));
}

#[tokio::test]
async fn an_answer_that_is_too_large_is_refused() {
    let world = World::new().await;
    let body = format!("{{\"a\": \"{}\"}}", "x".repeat(MAX_RESPONSE_BYTES));
    world
        .answer(ResponseTemplate::new(200).set_body_raw(body, "application/json"))
        .await;
    let error = world.transport.get(&one()).await.unwrap_err().to_string();
    assert!(error.contains("bytes"), "{error}");
    assert_eq!(world.sent().await.len(), 1);
}

#[tokio::test]
async fn a_host_that_cannot_be_reached_is_tried_three_times_and_named() {
    let world = World::new().await;
    let transport = Transport::new(
        HttpClient::new(None).unwrap(),
        Settings {
            cloud: &PUBLIC,
            timeout: Duration::from_secs(5),
            host_map: Some(BTreeMap::new()),
        },
        world.tokens.clone(),
        Arc::new(Redactor::new()),
        world.clock.clone(),
        Arc::default(),
    );
    let error = transport.get(&one()).await.unwrap_err();
    assert!(
        matches!(&error, PaflowError::Unreachable { attempts: 3, host, .. } if host == FLOW_HOST),
        "{error}"
    );
}

/// The outcome decides the exit code, whatever the output looks like (R-35).
#[test]
fn r35_the_exit_code_comes_from_the_outcome_alone() {
    let source = |status| ms_powerautomate_cli::output::Source {
        status,
        reason: None,
        pages: None,
        items: None,
        covers: None,
    };
    for (status, reasons) in [
        (SourceStatus::Read, vec![]),
        (SourceStatus::NotApplicable, vec![]),
        (SourceStatus::Failed, vec![Reason::SourceFailed]),
        (SourceStatus::StoppedEarly, vec![Reason::StoppedEarly]),
        (SourceStatus::NotConsented, vec![Reason::SourceUnavailable]),
        (SourceStatus::SignInNeeded, vec![Reason::SourceUnavailable]),
        (SourceStatus::NotRequested, vec![Reason::SourceUnavailable]),
    ] {
        let sources = BTreeMap::from([("a".to_owned(), source(status))]);
        let outcome = Completeness::of(sources.clone(), &["a"], false);
        assert_eq!(outcome.reasons, reasons, "{status:?}");
        assert_eq!(outcome.exit_code(), if reasons.is_empty() { 0 } else { 4 });
        // One that was not required decides nothing.
        assert_eq!(Completeness::of(sources, &[], false).exit_code(), 0);
    }
    assert_eq!(
        Completeness::of(BTreeMap::new(), &["a"], false).exit_code(),
        4
    );
}
