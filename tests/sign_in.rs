//! Signing in, against a stand-in for the identity platform and the services.

mod support;

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use ms_powerautomate_cli::credential::StateLock;
use ms_powerautomate_cli::env::BrowserOpener;
use ms_powerautomate_cli::secrets::{self, CredentialStore, FileStore, MemoryStore};
use serde_json::{json, Value};
use support::{Harness, Run};
use url::Url;
use wiremock::{Match, Mock, MockServer, Request, Respond, ResponseTemplate};

const CLIENT: &str = "00000000-0000-4000-8000-000000000001";
const TENANT: &str = "00000000-0000-4000-8000-000000000002";
const PERSON: &str = "00000000-0000-4000-8000-000000000011";
const OTHER: &str = "00000000-0000-4000-8000-000000000012";
const ORGANISATION: &str = "https://contoso.crm.dynamics.com";
const AUTHORITY: &str = "login.microsoftonline.com";
const ACCOUNT: &str = "alex@contoso.example";

/// What the identity platform does, and what it was asked.
#[derive(Default)]
struct Platform {
    /// A refusal of a service, by a part of its scope: when a person signs
    /// in, and when a refresh token is redeemed.
    refuse_asking: BTreeMap<&'static str, u32>,
    refuse_silently: BTreeMap<&'static str, u32>,
    /// Who signs in, one after the other. The last one stays.
    people: Vec<&'static str>,
    pending: u32,
    issued: u32,
    /// The scope of a device code or of a browser's page.
    scopes: Vec<String>,
    nonce: Option<String>,
    log: Vec<String>,
    cancel: bool,
    tenant: Option<&'static str>,
    /// Laid over the claims of an ID token.
    /// Changes the ID token after it was made.
    reshape_token: Option<fn(&str) -> String>,
    claims: Value,
    /// Laid over a token answer.
    answer: Value,
    /// The challenge and redirect of the browser's page.
    challenge: Option<String>,
    redirect: Option<String>,
    account: Option<&'static str>,
}

fn lay_over(target: &mut Value, changes: &Value) {
    for (name, value) in changes.as_object().into_iter().flatten() {
        target[name] = value.clone();
    }
}

#[derive(Clone, Default)]
struct Fake(Arc<Mutex<Platform>>);

impl Fake {
    fn with(&self, change: impl FnOnce(&mut Platform)) {
        change(&mut self.0.lock().unwrap());
    }

    fn log(&self) -> Vec<String> {
        self.0.lock().unwrap().log.clone()
    }
}

/// The name of the service in a scope.
fn service(scope: &str) -> &'static str {
    // One service in each request, and never `.default`.
    let found: Vec<&'static str> = ["service.flow", "api.powerplatform", "crm.dynamics"]
        .into_iter()
        .filter(|part| scope.contains(part))
        .collect();
    assert_eq!(found.len(), 1, "{scope}");
    assert!(!scope.contains(".default"), "{scope}");
    found[0]
}

fn refusal(code: u32) -> ResponseTemplate {
    ResponseTemplate::new(400).set_body_json(json!({
        "error": "invalid_grant",
        "error_description": format!("AADSTS{code}: Zugriff verweigert."),
        "error_codes": [code],
        "correlation_id": "correlation-0001",
    }))
}

impl Respond for Fake {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let mut state = self.0.lock().unwrap();
        assert_eq!(request.method.as_str(), "POST");
        let form: BTreeMap<String, String> = url::form_urlencoded::parse(&request.body)
            .into_owned()
            .collect();
        assert_eq!(form["client_id"], CLIENT);
        if request.url.path().ends_with("/devicecode") {
            let scope = form["scope"].clone();
            state.log.push(format!("ask {}", service(&scope)));
            state.scopes.push(scope);
            return ResponseTemplate::new(200).set_body_json(json!({
                "device_code": "canary-device-code-0001",
                "user_code": "ABCD-EFGH",
                "verification_uri": "https://login.microsoftonline.com/common/oauth2/deviceauth",
                "expires_in": "900",
                "interval": 5,
            }));
        }
        assert!(request.url.path().ends_with("/oauth2/v2.0/token"));
        let interactive = form["grant_type"] != "refresh_token";
        let scope = match interactive {
            true => state.scopes.last().unwrap().clone(),
            false => {
                assert!(form["refresh_token"].starts_with("canary-refresh-"));
                form["scope"].clone()
            }
        };
        let name = service(&scope);
        if form["grant_type"] == "authorization_code" {
            // As RFC 7636 asks of a server.
            assert_eq!(form["code"], "canary-code-0001");
            let digest = <sha2::Sha256 as sha2::Digest>::digest(form["code_verifier"].as_bytes());
            let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest);
            assert_eq!(Some(challenge), state.challenge);
            assert_eq!(Some(&form["redirect_uri"]), state.redirect.as_ref());
        } else if interactive {
            assert_eq!(form["device_code"], "canary-device-code-0001");
        }
        if interactive {
            if state.pending > 0 {
                state.pending -= 1;
                return ResponseTemplate::new(400)
                    .set_body_json(json!({"error": "authorization_pending"}));
            }
            if state.cancel {
                return ResponseTemplate::new(400)
                    .set_body_json(json!({"error": "authorization_declined"}));
            }
        } else {
            state.log.push(format!("redeem {name}"));
        }
        let refused = match interactive {
            true => &state.refuse_asking,
            false => &state.refuse_silently,
        };
        if let Some(code) = refused.get(name) {
            return refusal(*code);
        }
        state.issued += 1;
        let number = state.issued;
        let mut answer = json!({
            "access_token": format!("canary-access-{name}-{number:04}"),
            "refresh_token": format!("canary-refresh-{number:04}"),
            "expires_in": 3600,
            "scope": scope,
        });
        if interactive {
            let person = match state.people.len() {
                0 => PERSON,
                1 => state.people[0],
                _ => state.people.remove(0),
            };
            let mut claims = json!({
                "iss": format!("https://{AUTHORITY}/{TENANT}/v2.0"),
                "exp": ms_powerautomate_cli::env::test_epoch().as_second() + 86_400,
                "aud": CLIENT,
                "tid": state.tenant.unwrap_or(TENANT),
                "oid": person,
                "preferred_username": state.account.unwrap_or("Alex@Contoso.Example"),
                "nonce": state.nonce,
            });
            lay_over(&mut claims, &state.claims);
            let encode = |value: &Value| {
                base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(value.to_string())
            };
            let mut token = format!("{}.{}.x", encode(&json!({"alg": "none"})), encode(&claims));
            if let Some(reshape) = state.reshape_token {
                token = reshape(&token);
            }
            answer["id_token"] = json!(token);
        }
        lay_over(&mut answer, &state.answer);
        ResponseTemplate::new(200).set_body_json(answer)
    }
}

/// Plays the browser: it comes back to the listener with a code, or with a
/// refusal.
struct Browser {
    fake: Fake,
    answer: &'static str,
}

impl BrowserOpener for Browser {
    fn open(&self, url: &Url) -> std::io::Result<()> {
        assert_eq!(url.host_str(), Some(AUTHORITY));
        assert_eq!(url.path(), format!("/{TENANT}/oauth2/v2.0/authorize"));
        let query: BTreeMap<String, String> = url.query_pairs().into_owned().collect();
        assert_eq!(query["code_challenge_method"], "S256");
        self.fake.with(|state| {
            state.log.push(format!("ask {}", service(&query["scope"])));
            state.scopes.push(query["scope"].clone());
            state.nonce = Some(query["nonce"].clone());
            state.challenge = Some(query["code_challenge"].clone());
            state.redirect = Some(query["redirect_uri"].clone());
        });
        let redirect = Url::parse(&query["redirect_uri"]).unwrap();
        let mut stream =
            std::net::TcpStream::connect(("127.0.0.1", redirect.port().unwrap())).unwrap();
        write!(
            stream,
            "GET /callback?{}&state={} HTTP/1.1\r\nHost: localhost\r\n\r\n",
            self.answer, query["state"]
        )?;
        let mut answer = String::new();
        stream.read_to_string(&mut answer)?;
        assert!(answer.starts_with("HTTP/1.1"), "{answer}");
        Ok(())
    }
}

async fn service_at(path: &str, answer: &Value) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(wiremock::matchers::path(path))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer))
        .mount(&server)
        .await;
    server
}

struct World {
    harness: Harness,
    identity: MockServer,
    flow: MockServer,
    platform: MockServer,
    dataverse: MockServer,
    fake: Fake,
    store: Arc<dyn CredentialStore>,
    browser: &'static str,
}

struct ToAuthority;
impl Match for ToAuthority {
    fn matches(&self, request: &Request) -> bool {
        request
            .url
            .path()
            .starts_with(&format!("/{TENANT}/oauth2/v2.0/"))
    }
}

impl World {
    async fn new() -> Self {
        Self::with(Arc::new(MemoryStore::default())).await
    }

    async fn with(store: Arc<dyn CredentialStore>) -> Self {
        let identity = MockServer::start().await;
        // One for each host, and each answers its own first read alone.
        let environments = json!({"value": []});
        let caller = json!({"OrganizationId": OTHER, "UserId": PERSON});
        let flow = service_at(
            "/providers/Microsoft.ProcessSimple/environments",
            &environments,
        );
        let platform = service_at("/environmentmanagement/environments", &environments);
        let dataverse = service_at("/api/data/v9.2/WhoAmI", &caller);
        let (flow, platform, dataverse) = (flow.await, platform.await, dataverse.await);
        let fake = Fake::default();
        Mock::given(ToAuthority)
            .respond_with(fake.clone())
            .mount(&identity)
            .await;
        Self {
            harness: Harness::new(),
            identity,
            flow,
            platform,
            dataverse,
            fake,
            store,
            browser: "code=canary-code-0001",
        }
    }

    async fn run(&self, args: &[&str]) -> Run {
        let run = self
            .harness
            .run_with(args, |env| {
                let at = |server: &MockServer| Url::parse(&server.uri()).unwrap();
                env.host_map = Some(BTreeMap::from([
                    (AUTHORITY.into(), at(&self.identity)),
                    ("api.flow.microsoft.com".into(), at(&self.flow)),
                    ("api.powerplatform.com".into(), at(&self.platform)),
                    ("contoso.crm.dynamics.com".into(), at(&self.dataverse)),
                ]));
                env.credentials = self.store.clone();
                env.state_lock = Some(StateLock::at(self.harness.root().join("state.lock")));
                env.browser = Arc::new(Browser {
                    fake: self.fake.clone(),
                    answer: self.browser,
                });
            })
            .await;
        // Whatever happens, no secret is printed.
        for text in [run.captured.stdout.text(), run.captured.stderr.text()] {
            assert!(!text.contains("canary"), "{text}");
        }
        run
    }

    async fn login(&self, more: &[&str]) -> Run {
        let mut args = vec!["auth", "login", "--json", "--client-id", CLIENT];
        args.extend(["--tenant-id", TENANT]);
        args.extend(more);
        self.run(&args).await
    }

    fn config(&self) -> Option<String> {
        std::fs::read_to_string(self.harness.config_dir().join("config.json")).ok()
    }
}

fn results(run: &Run) -> Value {
    assert_eq!(
        run.outcome.exit_code,
        0,
        "{}{}",
        run.captured.stdout.text(),
        run.captured.stderr.text()
    );
    let text = run.captured.stdout.text();
    serde_json::from_str::<Value>(&text).unwrap()["results"].clone()
}

fn failure(run: &Run) -> String {
    assert_eq!(run.outcome.exit_code, 1, "{}", run.captured.stdout.text());
    let text = run.captured.stdout.text();
    let document: Value = serde_json::from_str(&text).unwrap();
    document["error"]["message"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn one_device_code_signs_in_to_every_service() {
    let world = World::new().await;
    world.fake.with(|state| state.pending = 2);
    let run = world.login(&["--dataverse-org", ORGANISATION]).await;
    let results = results(&run);
    assert_eq!(results["account"], ACCOUNT);
    assert_eq!(results["default"], true);
    for name in ["flow-service", "power-platform-api", "dataverse"] {
        assert_eq!(results["resources"][name]["state"], "have", "{name}");
        assert_eq!(results["resources"][name]["read"], "permitted", "{name}");
    }
    assert_eq!(
        world.fake.log(),
        [
            "ask service.flow",
            "redeem api.powerplatform",
            "redeem crm.dynamics"
        ]
    );
    let prompt = run.captured.stderr.text();
    assert!(prompt.contains("ABCD-EFGH"), "{prompt}");
    let config = world.config().unwrap();
    assert!(
        config.contains(ACCOUNT) && !config.contains("canary"),
        "{config}"
    );

    // R-03: each host got the token of its own service and no other.
    for (server, name) in [
        (&world.flow, "service.flow"),
        (&world.platform, "api.powerplatform"),
        (&world.dataverse, "crm.dynamics"),
    ] {
        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 1, "{name}");
        let token = requests[0].headers["authorization"].to_str().unwrap();
        assert!(token.contains(name), "{token} to {name}");
    }
}

#[tokio::test]
async fn the_browser_signs_in_too() {
    let world = World::new().await;
    let shown = results(
        &world
            .login(&["--browser", "--resources", "flow-service"])
            .await,
    );
    assert_eq!(shown["resources"]["flow-service"]["state"], "have");
    assert_eq!(shown["resources"]["power-platform-api"]["state"], "untried");

    let mut world = World::new().await;
    world.browser = "error=access_denied&error_description=AADSTS65004%3A+nein";
    let message = failure(&world.login(&["--browser"]).await);
    assert!(message.contains("AADSTS65004"), "{message}");
    assert_eq!(world.fake.log().len(), 1);
    assert_eq!(world.config(), None);
}

#[tokio::test]
async fn a_refused_service_leaves_the_others() {
    // The first is not on the registration: the next is asked for instead.
    let world = World::new().await;
    world.fake.with(|state| {
        state.refuse_asking.insert("service.flow", 650_057);
    });
    let shown = results(&world.login(&[]).await);
    let flow = &shown["resources"]["flow-service"];
    assert_eq!(flow["state"], "not-on-registration");
    assert_eq!(flow["code"], "AADSTS650057");
    assert_eq!(shown["resources"]["power-platform-api"]["state"], "have");
    // No organisation is known yet.
    assert_eq!(shown["resources"]["dataverse"]["state"], "deferred");

    // A later one wants consent: one more prompt, and then it is recorded.
    let world = World::new().await;
    world.fake.with(|state| {
        state.refuse_silently.insert("api.powerplatform", 65001);
        state.refuse_asking.insert("api.powerplatform", 65001);
    });
    let shown = results(&world.login(&[]).await);
    assert_eq!(
        shown["resources"]["power-platform-api"]["state"],
        "declined"
    );
    assert_eq!(
        world.fake.log(),
        [
            "ask service.flow",
            "redeem api.powerplatform",
            "ask api.powerplatform"
        ]
    );

    // The tenant does not have it: a prompt could not help.
    let world = World::new().await;
    world.fake.with(|state| {
        state.refuse_silently.insert("api.powerplatform", 650_052);
    });
    let shown = results(&world.login(&[]).await);
    assert_eq!(
        shown["resources"]["power-platform-api"]["state"],
        "not-in-tenant"
    );
    assert_eq!(world.fake.log().len(), 2);
}

#[tokio::test]
async fn r01_a_failed_sign_in_never_looks_like_success() {
    // Every service is refused.
    let world = World::new().await;
    world.fake.with(|state| {
        state.refuse_asking.insert("service.flow", 65001);
        state.refuse_asking.insert("api.powerplatform", 650_057);
    });
    let run = world.login(&[]).await;
    let message = failure(&run);
    assert!(message.contains("Nothing was saved"), "{message}");
    assert!(message.contains("AADSTS65001"), "{message}");
    let told = run.captured.stderr.text();
    assert!(
        told.contains("AADSTS65001") && told.contains("AADSTS650057"),
        "{told}"
    );
    assert_eq!(world.config(), None);

    // Cancelled, or refused for a reason that is not about the service.
    let world = World::new().await;
    world.fake.with(|state| state.cancel = true);
    let message = failure(&world.login(&[]).await);
    assert!(message.contains("authorization_declined"), "{message}");
    assert_eq!(world.fake.log(), ["ask service.flow"]);
    let world = World::new().await;
    world.fake.with(|state| {
        state.refuse_asking.insert("service.flow", 50_105);
    });
    let message = failure(&world.login(&[]).await);
    assert!(message.contains("AADSTS50105"), "{message}");
    assert!(!message.contains("--browser"), "{message}");
    // Security defaults block device codes, and another way is there.
    let world = World::new().await;
    world.fake.with(|state| {
        state.refuse_asking.insert("service.flow", 530_035);
    });
    let message = failure(&world.login(&[]).await);
    assert!(
        message.contains("the same command with --browser"),
        "{message}"
    );
    // One who came with the browser is not sent there again.
    let mut world = World::new().await;
    world.browser = "error=access_denied&error_description=AADSTS530035%3A+nein";
    let message = failure(&world.login(&["--browser"]).await);
    assert!(message.contains("AADSTS530035"), "{message}");
    assert!(!message.contains("--browser"), "{message}");
    // Nobody knows how a saved sign-in was made.
    let world = World::new().await;
    results(&world.login(&[]).await);
    world.fake.with(|state| {
        state.refuse_silently.insert("service.flow", 530_035);
    });
    let message = failure(&world.run(&["auth", "refresh", "--json"]).await);
    assert!(message.contains("was made with a device code"), "{message}");

    // The same for a later service, once the first is signed in to.
    for silently in [true, false] {
        let world = World::new().await;
        world.fake.with(|state| {
            let code = if silently { 50_105 } else { 65001 };
            state.refuse_silently.insert("api.powerplatform", code);
            state.refuse_asking.insert("api.powerplatform", 65004);
        });
        let message = failure(&world.login(&[]).await);
        let code = if silently {
            "AADSTS50105"
        } else {
            "AADSTS65004"
        };
        assert!(message.contains(code), "{message}");
        assert_eq!(world.config(), None);
    }

    // The identity platform is out of reach.
    let world = World::new().await;
    let args = [
        "auth",
        "login",
        "--json",
        "--client-id",
        CLIENT,
        "--tenant-id",
        TENANT,
    ];
    let run = world.harness.run_with(&args, |_| {}).await;
    assert!(failure(&run).contains("could not reach the sign-in service"));

    // The code runs out.
    let world = World::new().await;
    world.fake.with(|state| state.pending = 1000);
    assert!(failure(&world.login(&[]).await).contains("expired"));

    // The store refuses, and the configuration is as before.
    let store = Arc::new(MemoryStore::default());
    store.fail_writes(true);
    let world = World::with(store).await;
    failure(&world.login(&[]).await);
    let config = world.config().unwrap_or_default();
    assert!(!config.contains(ACCOUNT), "{config}");
}

#[tokio::test]
async fn r02_the_account_is_the_one_that_signed_in() {
    // An ID token of another tenant.
    let world = World::new().await;
    world.fake.with(|state| state.tenant = Some(OTHER));
    assert!(failure(&world.login(&[]).await).contains("another tenant"));
    assert_eq!(world.config(), None);

    // Somebody else answers the second prompt.
    let world = World::new().await;
    world.fake.with(|state| {
        state.people = vec![PERSON, OTHER];
        state.refuse_silently.insert("api.powerplatform", 65001);
    });
    assert!(failure(&world.login(&[]).await).contains("somebody else"));
    assert_eq!(world.config(), None);

    // The same name for another person later on.
    let world = World::new().await;
    results(&world.login(&[]).await);
    world.fake.with(|state| state.people = vec![OTHER]);
    assert!(failure(&world.login(&[]).await).contains("another user"));
    let run = world.run(&["auth", "status", "--json"]).await;
    assert_eq!(results(&run)["user_id"], PERSON);
}

#[tokio::test]
async fn a_renewal_that_gives_a_token_about_to_end_fails() {
    let world = World::new().await;
    results(&world.login(&["--resources", "flow-service"]).await);
    world
        .fake
        .with(|state| state.answer = json!({"expires_in": 60}));
    let message = failure(&world.run(&["auth", "refresh", "--json"]).await);
    assert!(message.contains("expires too soon"), "{message}");
}

#[tokio::test]
async fn r39_only_login_and_add_resource_ask_and_not_under_no_input() {
    let world = World::new().await;
    results(&world.login(&["--resources", "flow-service"]).await);
    let asked = world.fake.log().len();
    for args in [
        &["auth", "status", "--json"][..],
        &["auth", "list", "--json"],
        &["auth", "refresh", "--json"],
        &["auth", "default", ACCOUNT, "--json"],
    ] {
        results(&world.run(args).await);
    }
    assert_eq!(world.fake.log()[asked..], ["redeem service.flow"]);

    // A silent renewal that is refused does not turn into a prompt.
    for code in [65001, 50076] {
        let asked = world.fake.log().len();
        world.fake.with(|state| {
            state.refuse_silently.insert("service.flow", code);
        });
        let message = failure(&world.run(&["auth", "refresh", "--json"]).await);
        assert!(
            message.contains("auth add-resource flow-service"),
            "{message}"
        );
        assert_eq!(world.fake.log()[asked..], ["redeem service.flow"]);
    }

    let before = world.identity.received_requests().await.unwrap().len();
    assert!(failure(&world.login(&["--no-input"]).await).contains("--no-input"));
    let args = [
        "auth",
        "add-resource",
        "power-platform-api",
        "--no-input",
        "--json",
    ];
    let after = world.identity.received_requests().await.unwrap().len();
    assert_eq!(before, after);
    // Where the silent way is enough, nobody is needed. Where it is not, the
    // refusal comes before any code is shown.
    let asked = world.fake.log().len();
    for code in [65001, 50076] {
        world.fake.with(|state| {
            state.refuse_silently.insert("api.powerplatform", code);
        });
        for browser in [&[][..], &["--browser"]] {
            let told = failure(&world.run(&[&args[..], browser].concat()).await);
            assert!(told.contains("--no-input"), "{told}");
        }
    }
    assert_eq!(
        world.fake.log()[asked..],
        ["redeem api.powerplatform"; 4],
        "nothing but the silent way"
    );
    world.fake.with(|state| state.refuse_silently.clear());
    let held = results(&world.run(&args).await);
    assert_eq!(held["resources"]["power-platform-api"]["state"], "have");
}

#[tokio::test]
async fn r40_identity_requests_go_to_fixed_paths_of_the_authority() {
    let world = World::new().await;
    results(&world.login(&["--dataverse-org", ORGANISATION]).await);
    results(&world.run(&["auth", "refresh", "--json"]).await);
    let start = format!("/{TENANT}/oauth2/v2.0/");
    for request in world.identity.received_requests().await.unwrap() {
        let path = request.url.path();
        let leaf = path.strip_prefix(&start).unwrap();
        assert!(matches!(leaf, "devicecode" | "token"), "{path}");
        assert_eq!(request.url.query(), None);
    }
    for server in [&world.flow, &world.platform, &world.dataverse] {
        for request in server.received_requests().await.unwrap() {
            assert_eq!(request.method.as_str(), "GET");
        }
    }
}

#[tokio::test]
async fn a_service_is_added_later_without_losing_the_others() {
    let world = World::new().await;
    results(&world.login(&["--resources", "flow-service"]).await);
    let args = ["auth", "add-resource", "dataverse", "--json"];
    assert!(failure(&world.run(&args).await).contains("--dataverse-org"));
    let args = [&args[..], &["--dataverse-org", ORGANISATION]].concat();
    let shown = results(&world.run(&args).await);
    assert_eq!(shown["resources"]["dataverse"]["state"], "have");
    assert_eq!(shown["resources"]["flow-service"]["state"], "have");
    assert_eq!(shown["tokens"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn signing_out_removes_the_credential_and_the_name() {
    let store = Arc::new(MemoryStore::default());
    let world = World::with(store.clone()).await;
    results(&world.login(&[]).await);
    assert!(!store.keys().is_empty());
    // A deletion that fails is not success, and can be tried again.
    store.fail_deletes(true);
    failure(&world.run(&["auth", "logout", "--json"]).await);
    assert!(world.config().unwrap().contains(ACCOUNT));
    store.fail_deletes(false);
    results(&world.run(&["auth", "logout", "--json"]).await);
    assert!(store.keys().is_empty());
    assert!(!world.config().unwrap().contains(ACCOUNT));
    let run = world.run(&["auth", "status", "--json"]).await;
    assert!(failure(&run).contains("nobody is signed in"));
}

#[tokio::test]
async fn the_file_store_is_private_and_says_that_it_is_in_use() {
    let folder = tempfile::tempdir().unwrap();
    let inside = folder.path().join("credentials");
    let world = World::with(Arc::new(FileStore::new(inside.clone()))).await;
    let shown = results(&world.login(&[]).await);
    assert!(shown["store"].as_str().unwrap().contains("not encrypted"));
    let files: Vec<_> = std::fs::read_dir(&inside).unwrap().flatten().collect();
    assert_eq!(files.len(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode =
            |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&inside), 0o700);
        assert_eq!(mode(&files[0].path()), 0o600);
        // One that somebody opened to others is refused.
        let open = std::fs::Permissions::from_mode(0o644);
        std::fs::set_permissions(files[0].path(), open).unwrap();
        let run = world.run(&["auth", "status", "--json"]).await;
        assert!(failure(&run).contains("can be read by others"));
        let closed = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(files[0].path(), closed).unwrap();
    }
    results(&world.run(&["auth", "logout", "--json"]).await);
    assert_eq!(std::fs::read_dir(&inside).unwrap().count(), 0);
}

#[tokio::test]
async fn verbose_and_trace_say_what_was_asked_and_nothing_else() {
    let world = World::new().await;
    let folder = world.harness.root().join("traces");
    let run = world
        .login(&["--verbose", "--trace", folder.to_str().unwrap()])
        .await;
    results(&run);
    let told = run.captured.stderr.text();
    assert!(told.contains("flow-service.environments"), "{told}");
    let files: Vec<_> = std::fs::read_dir(&folder).unwrap().flatten().collect();
    assert_eq!(files.len(), 1);
    let trace = std::fs::read_to_string(files[0].path()).unwrap();
    let records: Vec<Value> = serde_json::from_str(&trace).unwrap();
    assert_eq!(records.len(), 2);
    assert!(
        !trace.contains("canary") && !trace.contains(TENANT),
        "{trace}"
    );
}

fn only_key() -> String {
    let id = |text: &str| ms_powerautomate_cli::ids::Guid::parse(text).unwrap();
    ms_powerautomate_cli::credential::store_key("public", &id(TENANT), &id(PERSON), &id(CLIENT))
}

/// The stored refresh token of the only credential.
fn refresh_token(store: &MemoryStore) -> String {
    let value = secrets::find_value(store, &only_key()).unwrap().unwrap();
    let document: Value = serde_json::from_str(&value).unwrap();
    document["refresh_token"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn a_renewal_does_not_undo_that_of_another_process() {
    let store = Arc::new(MemoryStore::default());
    let world = World::with(store.clone()).await;
    results(&world.login(&["--resources", "flow-service"]).await);
    let key = only_key();
    let first = refresh_token(&store);

    // An ordinary renewal takes the new one.
    results(&world.run(&["auth", "refresh", "--json"]).await);
    let second = refresh_token(&store);
    assert_ne!(first, second);

    // While this one waits for the lock, another process stores a newer one.
    let lock = StateLock::at(world.harness.root().join("state.lock"));
    let held = lock.take().await.unwrap();
    let other = async {
        while world.fake.log().len() < 3 {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let text = secrets::find_value(store.as_ref(), &key).unwrap().unwrap();
        let newer = text.replace(&second, "canary-refresh-newer");
        let mut newer: Value = serde_json::from_str(&newer).unwrap();
        let token = &mut newer["tokens"]["flow-service"];
        token["secret"] = json!("canary-access-newer");
        token["expires_at"] = json!(token["expires_at"].as_i64().unwrap() + 100);
        let newer = newer.to_string();
        secrets::store_value_repairing(store.as_ref(), &key, &newer).unwrap();
        drop(held);
    };
    // Its token lasts longer than the one that this renewal gets.
    world
        .fake
        .with(|state| state.answer = json!({"expires_in": 60}));
    let args = ["auth", "refresh", "--json"];
    let (run, ()) = tokio::join!(world.run(&args), other);
    results(&run);
    let stored = secrets::find_value(store.as_ref(), &key).unwrap().unwrap();
    assert!(stored.contains("canary-access-newer"), "{stored}");
    assert_eq!(refresh_token(&store), "canary-refresh-newer");
}

#[tokio::test]
async fn an_id_token_that_is_not_whole_current_and_ours_is_refused() {
    let past = ms_powerautomate_cli::env::test_epoch().as_second() - 3600;
    let later = past + 7200;
    for (claims, said) in [
        (json!({"exp": past}), "expired"),
        (json!({"exp": null}), "expired"),
        (json!({"nbf": later}), "not valid yet"),
        (json!({"iss": "https://contoso.example/v2.0"}), "issuer"),
        (json!({"iss": null}), "issuer"),
        (json!({"aud": OTHER}), "another application"),
        (json!({"oid": null}), "no user id"),
    ] {
        let world = World::new().await;
        world.fake.with(|state| state.claims = claims);
        let message = failure(&world.login(&[]).await);
        assert!(message.contains(said), "{message}");
        assert_eq!(world.config(), None);
    }
    let world = World::new().await;
    world
        .fake
        .with(|state| state.claims = json!({"nonce": "another"}));
    let message = failure(&world.login(&["--browser"]).await);
    assert!(message.contains("another sign-in"), "{message}");
    // Good claims in a token that is not whole.
    let reshapes: [fn(&str) -> String; 3] = [
        |token| token.trim_end_matches(".x").to_owned(),
        |token| token.trim_end_matches('x').to_owned(),
        |token| token[token.find('.').unwrap()..].to_owned(),
    ];
    for reshape in reshapes {
        let world = World::new().await;
        world.fake.with(|state| state.reshape_token = Some(reshape));
        let message = failure(&world.login(&[]).await);
        assert!(message.contains("cannot be read"), "{message}");
        assert_eq!(world.config(), None);
    }
    for answer in [
        json!({"expires_in": 0}),
        json!({"expires_in": "soon"}),
        json!({"access_token": ""}),
    ] {
        let world = World::new().await;
        world.fake.with(|state| state.answer = answer);
        failure(&world.login(&[]).await);
        assert_eq!(world.config(), None);
    }
}

#[tokio::test]
async fn a_sign_in_is_not_looked_for_in_the_wrong_store() {
    let folder = tempfile::tempdir().unwrap();
    let files: Arc<dyn CredentialStore> =
        Arc::new(FileStore::new(folder.path().join("credentials")));
    let mut world = World::with(files.clone()).await;
    results(&world.login(&[]).await);
    world.store = Arc::new(MemoryStore::default());
    for args in [
        &["auth", "logout", "--json"][..],
        &["auth", "status", "--json"],
    ] {
        let message = failure(&world.run(args).await);
        assert!(message.contains("PAFLOW_TOKEN_STORE=file"), "{message}");
    }
    assert!(failure(&world.login(&[]).await).contains("PAFLOW_TOKEN_STORE"));
    world.store = files;
    results(&world.run(&["auth", "logout", "--json"]).await);
}

#[tokio::test]
async fn a_new_sign_in_name_replaces_the_former_one() {
    let world = World::new().await;
    results(&world.login(&[]).await);
    world
        .fake
        .with(|state| state.account = Some("sam@contoso.example"));
    // Another name than the one asked for is not accepted.
    let message = failure(&world.login(&["--account", ACCOUNT]).await);
    assert!(message.contains("--account"), "{message}");
    results(&world.login(&[]).await);
    let run = world.run(&["auth", "list", "--json"]).await;
    let accounts = results(&run);
    assert_eq!(accounts.as_array().unwrap().len(), 1);
    assert_eq!(accounts[0]["account"], "sam@contoso.example");
    assert_eq!(accounts[0]["default"], true);
}

#[tokio::test]
async fn a_failed_second_sign_in_leaves_the_first_as_it_was() {
    let store = Arc::new(MemoryStore::default());
    let world = World::with(store.clone()).await;
    results(&world.login(&[]).await);
    let (config, values) = (world.config(), store.all_values());
    store.fail_writes(true);
    failure(&world.login(&[]).await);
    store.fail_writes(false);
    assert_eq!(store.all_values(), values);
    assert_eq!(world.config(), config);
}

#[tokio::test]
async fn a_first_read_must_give_what_the_route_gives() {
    let world = World::new().await;
    world.dataverse.reset().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&world.dataverse)
        .await;
    world.flow.reset().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({})))
        .mount(&world.flow)
        .await;
    let run = world.login(&["--dataverse-org", ORGANISATION]).await;
    let shown = results(&run);
    assert_eq!(shown["resources"]["flow-service"]["state"], "have");
    assert_eq!(shown["resources"]["flow-service"]["read"], "AccessDenied");
    assert_ne!(shown["resources"]["dataverse"]["read"], "permitted");
    let told = run.captured.stderr.text();
    assert!(
        told.contains("GCC") && told.contains("security roles"),
        "{told}"
    );
}

#[test]
fn a_chunked_write_that_fails_leaves_no_chunk_behind() {
    let store = MemoryStore::windows(16);
    store.fail_headers(true);
    let text = "canary-refresh-0001 canary-refresh-0002";
    assert!(secrets::store_value_repairing(&store, "key", text).is_err());
    assert_eq!(store.keys(), Vec::<String>::new());

    // What cannot be removed is told, and does not keep the rest.
    store.fail_first_chunk_deletion(true);
    let error = secrets::store_value_repairing(&store, "key", text).unwrap_err();
    assert!(error.to_string().contains("may be left"), "{error}");
    assert_eq!(store.keys().len(), 1);
}

#[cfg(unix)]
#[test]
fn the_file_store_refuses_a_hard_link_and_an_open_folder() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("credentials");
    let store = FileStore::new(folder.clone());
    assert_eq!(store.get_password("key").unwrap(), None);
    store.set_password("key", "value").unwrap();
    assert_eq!(store.get_password("key").unwrap().as_deref(), Some("value"));
    let second = root.path().join("second");
    std::fs::hard_link(folder.join("key.json"), &second).unwrap();
    assert!(store.get_password("key").is_err());
    // A logout would leave the credential under the second name.
    assert!(store.delete("key").is_err());
    assert!(folder.join("key.json").exists());
    std::fs::remove_file(second).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(store.get_password("key").is_err());
    // It can still be removed, and seen to be gone.
    ms_powerautomate_cli::credential::Credential::delete(&store, "key").unwrap();
    assert!(!folder.join("key.json").exists());
}

#[test]
fn r03_a_credential_belongs_to_one_cloud_tenant_person_and_registration() {
    use ms_powerautomate_cli::credential::store_key;
    use ms_powerautomate_cli::ids::Guid;
    let id = |text: &str| Guid::parse(text).unwrap();
    let keys = std::collections::BTreeSet::from([
        store_key("public", &id(TENANT), &id(PERSON), &id(CLIENT)),
        store_key("other", &id(TENANT), &id(PERSON), &id(CLIENT)),
        store_key("public", &id(OTHER), &id(PERSON), &id(CLIENT)),
        store_key("public", &id(TENANT), &id(OTHER), &id(CLIENT)),
        store_key("public", &id(TENANT), &id(PERSON), &id(OTHER)),
        store_key("public", &id(PERSON), &id(TENANT), &id(CLIENT)),
    ]);
    assert_eq!(keys.len(), 6);
    assert!(keys.iter().all(|key| key.len() == 70 && !key.contains(':')));
}

/// The names of the permissions that the token of the flow service came with.
fn permissions(shown: &Value) -> Vec<String> {
    let tokens = shown["tokens"].as_array().unwrap();
    let one = tokens.iter().find(|token| token["for"] == "flow-service");
    let scope = one.unwrap()["scope"].as_str().unwrap();
    let last = |name: &str| name.rsplit('/').next().unwrap().to_owned();
    let names = scope.split_whitespace().map(last);
    let own = ["openid", "profile", "offline_access"];
    names.filter(|name| !own.contains(&name.as_str())).collect()
}

#[tokio::test]
async fn each_level_asks_for_its_own_permissions_and_a_renewal_for_no_more() {
    let read = ["Flows.Read.All", "Activity.Read.All"];
    for (level, more) in [
        ("read", &[][..]),
        ("write", &["Flows.Manage.All"]),
        ("admin-read", &["User"]),
        ("admin-write", &["Flows.Manage.All", "User"]),
    ] {
        let store = Arc::new(MemoryStore::default());
        let world = World::with(store.clone()).await;
        let wanted = [&read[..], more].concat();
        let args = ["--resources", "flow-service", "--access", level];
        let run = world.login(&args).await;
        let warned = run.captured.stderr.text().contains("changes too");
        assert_eq!(warned, more.contains(&"User"), "{level}");
        assert_eq!(permissions(&results(&run)), wanted, "{level}");
        let renew = ["auth", "refresh", "--json"];
        assert_eq!(permissions(&results(&world.run(&renew).await)), wanted);

        // As a version stored it that did not know of the permission.
        let text = secrets::find_value(store.as_ref(), &only_key());
        let mut old: Value = serde_json::from_str(&text.unwrap().unwrap()).unwrap();
        old.as_object_mut().unwrap().remove("administrative");
        secrets::store_value_repairing(store.as_ref(), &only_key(), &old.to_string()).unwrap();
        let renewed = permissions(&results(&world.run(&renew).await));
        assert!(
            !renewed.contains(&"User".to_owned()),
            "{level}: {renewed:?}"
        );
        if level.starts_with("admin-") {
            let args = ["admin", "flow", "list", TENANT, "--json"];
            let told = failure(&world.run(&args).await);
            assert!(told.contains("Sign in again"), "{told}");
        }
    }
}
