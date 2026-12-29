//! A stored sign-in, and one mock server for each service. A request that a
//! test did not expect gets 418.

// Each test file uses a part of this.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::Arc;

use ms_powerautomate_cli::credential::{application_key, store_key, StateLock};
use ms_powerautomate_cli::env::{test_epoch, Env};
use ms_powerautomate_cli::ids::Guid;
use ms_powerautomate_cli::secrets::{find_value, store_value_repairing, MemoryStore};
use serde_json::{json, Value};
use url::Url;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use crate::support::{Harness, Run};

pub const ACCOUNT: &str = "alex@contoso.example";
pub const TENANT: &str = "00000000-0000-4000-8000-000000000002";
pub const PERSON: &str = "00000000-0000-4000-8000-000000000011";
/// An application that signs in as itself.
pub const APPLICATION: &str = "00000000-0000-4000-8000-000000000013";
const CLIENT: &str = "00000000-0000-4000-8000-000000000001";
/// The organisation of `ENVIRONMENT`.
pub const HOST: &str = "contoso.crm.dynamics.com";
/// One that belongs to no environment here.
pub const OTHER_HOST: &str = "contoso.crm4.dynamics.com";
pub const ORGANISATION: &str = "00000000-0000-4000-8000-000000000021";
pub const ENVIRONMENT: &str = "00000000-0000-4000-8000-000000000031";

pub struct World {
    pub harness: Harness,
    pub store: Arc<MemoryStore>,
    pub flow: MockServer,
    pub platform: MockServer,
    pub dataverse: MockServer,
    pub other: MockServer,
    /// Serves the contents of runs of `ENVIRONMENT`, without a token.
    pub content: MockServer,
    /// Anything asked of it is a mistake: every stored token is good.
    pub identity: MockServer,
}

impl World {
    /// Signed in to every service.
    pub async fn new() -> Self {
        Self::with(&["flow-service", "power-platform-api", "dataverse"]).await
    }

    /// Signed in to these services alone.
    pub async fn with(services: &[&str]) -> Self {
        Self::at_level(services, "read").await
    }

    pub async fn at_level(services: &[&str], access: &str) -> Self {
        let scope = match access {
            "read" => "Flows.Read.All",
            "write" => "Flows.Manage.All",
            // The one that the administrative routes ask for.
            _ => "User",
        };
        Self::at_level_with_scope(services, access, scope).await
    }

    /// `scope` is the permission that the token of the flow service has.
    pub async fn at_level_with_scope(services: &[&str], access: &str, scope: &str) -> Self {
        let world = Self {
            harness: Harness::new(),
            store: Arc::new(MemoryStore::default()),
            flow: refusing().await,
            platform: refusing().await,
            dataverse: refusing().await,
            other: refusing().await,
            content: refusing().await,
            identity: refusing().await,
        };
        world.sign_in(services, access, scope);
        world
    }

    /// An application that signed in to Dataverse as itself.
    pub async fn of_application() -> Self {
        let world = Self::with(&["dataverse"]).await;
        let id = |text: &str| Guid::parse(text).unwrap();
        let person = store_key("public", &id(TENANT), &id(PERSON), &id(CLIENT));
        let stored = find_value(world.store.as_ref(), &person).unwrap().unwrap();
        let mut credential: Value = serde_json::from_str(&stored).unwrap();
        credential["account"] = json!(APPLICATION);
        credential["oid"] = json!(APPLICATION);
        credential["client_id"] = json!(APPLICATION);
        credential["refresh_token"] = json!("");
        // Read only when a token is needed, and there is one.
        credential["certificate"] = json!("/nowhere/app.pem");
        for name in ["flow-service", "power-platform-api"] {
            credential["resources"][name] = json!({"state": "person-only"});
        }
        let key = application_key("public", &id(TENANT), &id(APPLICATION));
        store_value_repairing(world.store.as_ref(), &key, &credential.to_string()).unwrap();
        world.name(json!({
            "version": 1,
            "default_account": APPLICATION,
            "accounts": { APPLICATION: {
                "cloud": "public",
                "tenant_id": TENANT,
                "oid": APPLICATION,
                "client_id": APPLICATION,
                "application": true,
                "signed_in_at": "2026-01-01T00:00:00Z",
                "store": "system",
            }},
        }));
        world
    }

    fn sign_in(&self, services: &[&str], access: &str, scope: &str) {
        let id = |text: &str| Guid::parse(text).unwrap();
        let state = |name: &str| match services.contains(&name) {
            true => json!({"state": "have"}),
            false => json!({"state": "declined", "code": "AADSTS65001"}),
        };
        let token = |name: &str| {
            json!({
                "secret": format!("canary-access-{name}"),
                "expires_at": test_epoch().as_second() + 86_400,
                "scope": format!("https://service.flow.example/{scope}"),
            })
        };
        let mut tokens = json!({});
        for name in services {
            match *name {
                "dataverse" => {
                    tokens[format!("dataverse:{HOST}")] = token("contoso");
                    tokens[format!("dataverse:{OTHER_HOST}")] = token("second");
                }
                name => tokens[name] = token(name),
            }
        }
        let credential = json!({
            "version": 1,
            "account": ACCOUNT,
            "cloud": "public",
            "tenant_id": TENANT,
            "oid": PERSON,
            "client_id": CLIENT,
            "access": access,
            "administrative": access.starts_with("admin-"),
            "sign_in": "one",
            "refresh_token": "canary-refresh",
            "resources": {
                "flow-service": state("flow-service"),
                "power-platform-api": state("power-platform-api"),
                "dataverse": state("dataverse"),
            },
            "tokens": tokens,
        });
        let key = store_key("public", &id(TENANT), &id(PERSON), &id(CLIENT));
        store_value_repairing(self.store.as_ref(), &key, &credential.to_string()).unwrap();
        let config = json!({
            "version": 1,
            "default_account": ACCOUNT,
            "accounts": { ACCOUNT: {
                "cloud": "public",
                "tenant_id": TENANT,
                "oid": PERSON,
                "client_id": CLIENT,
                "signed_in_at": "2026-01-01T00:00:00Z",
                "store": "system",
            }},
        });
        self.name(config);
    }

    /// Writes `config.json`.
    fn name(&self, config: Value) {
        let folder = self.harness.config_dir();
        let file = folder.join("config.json");
        ms_powerautomate_cli::files::replace_own_file(&file, config.to_string().as_bytes())
            .unwrap();
    }

    #[allow(dead_code)]
    pub fn config_dir(&self) -> std::path::PathBuf {
        self.harness.config_dir().to_path_buf()
    }

    pub async fn run(&self, args: &[&str]) -> Run {
        self.run_with(args, |_| ()).await
    }

    pub async fn run_with(&self, args: &[&str], change: impl FnOnce(&mut Env)) -> Run {
        let run = self
            .harness
            .run_with(args, |env| {
                let at = |server: &MockServer| Url::parse(&server.uri()).unwrap();
                env.host_map = Some(BTreeMap::from([
                    ("login.microsoftonline.com".into(), at(&self.identity)),
                    ("api.flow.microsoft.com".into(), at(&self.flow)),
                    ("api.powerplatform.com".into(), at(&self.platform)),
                    (content_host(), at(&self.content)),
                    (HOST.into(), at(&self.dataverse)),
                    (OTHER_HOST.into(), at(&self.other)),
                ]));
                env.credentials = self.store.clone();
                env.state_lock = Some(StateLock::at(self.harness.root().join("state.lock")));
                change(env);
            })
            .await;
        for text in [run.captured.stdout.text(), run.captured.stderr.text()] {
            assert!(!text.contains("canary"), "{text}");
        }
        // A mock server that is dropped waits for a lock of tokio, without
        // tokio. A task that has used up its turn would never get it.
        tokio::task::yield_now().await;
        run
    }
}

async fn refusing() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(418))
        .with_priority(200)
        // Seen when the server is dropped, also if the code swallowed the 418.
        .expect(0)
        .mount(&server)
        .await;
    server
}

/// `server` answers a GET of `at`, whose query must hold `query`.
pub async fn answer(
    server: &MockServer,
    at: &str,
    query: &[(&str, &str)],
    status: u16,
    body: Value,
) {
    let mut mock = Mock::given(method("GET")).and(path(at));
    for (name, value) in query {
        mock = mock.and(query_param(*name, *value));
    }
    mock.respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server)
        .await;
}

/// Its form is that of a real one: the id of `ENVIRONMENT`, and a dot before its
/// last two characters.
pub fn content_host() -> String {
    let id = ENVIRONMENT.replace('-', "");
    let (start, end) = id.split_at(id.len() - 2);
    format!("{start}.{end}.environment.api.powerplatformusercontent.com")
}

pub async fn sent(server: &MockServer) -> Vec<Request> {
    server.received_requests().await.unwrap()
}

/// The document of a run that ended with `code`.
pub fn document(run: &Run, code: i32) -> Value {
    let (out, err) = (run.captured.stdout.text(), run.captured.stderr.text());
    assert_eq!(run.outcome.exit_code, code, "{out}{err}");
    serde_json::from_str(&out).unwrap_or_else(|_| panic!("{out}{err}"))
}

pub fn failure_code(run: &Run) -> String {
    document(run, 1)["error"]["code"]
        .as_str()
        .unwrap()
        .to_owned()
}
