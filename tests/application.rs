//! An application that signs in as itself, with a certificate.

mod support;
#[path = "support/world.rs"]
mod world;

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{json, Value};
use support::Run;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};
use world::{answer, document, sent, World, ENVIRONMENT, HOST, ORGANISATION, OTHER_HOST, TENANT};

const APP: &str = include_str!("fixtures/auth/made-up-app.pem");
/// The registration through which the person of `World` signed in too.
const CLIENT: &str = "00000000-0000-4000-8000-000000000001";
const ITSELF: &str = "00000000-0000-4000-8000-000000000013";
const WHO: &str = "/api/data/v9.2/WhoAmI";

fn file(world: &World) -> PathBuf {
    let file = world.config_dir().join("app.pem");
    ms_powerautomate_cli::files::replace_own_file(&file, APP.as_bytes()).unwrap();
    file
}

fn token(status: u16, body: Value) -> Mock {
    Mock::given(method("POST"))
        .and(path(format!("/{TENANT}/oauth2/v2.0/token")))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
}

async fn gives_tokens(world: &World) {
    let body = json!({"access_token": "canary-app-token", "expires_in": 3599});
    token(200, body).mount(&world.identity).await;
}

/// Only the application's own token is let in.
async fn knows_it(server: &MockServer) {
    let who = json!({"UserId": ITSELF, "OrganizationId": ORGANISATION, "BusinessUnitId": ITSELF});
    Mock::given(method("GET"))
        .and(path(WHO))
        .and(header("authorization", "Bearer canary-app-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(who))
        .mount(server)
        .await;
}

async fn login(world: &World, file: &str, more: &[&str]) -> Run {
    let organisation = format!("https://{HOST}");
    let args = [
        "auth",
        "login",
        "--certificate",
        file,
        "--client-id",
        CLIENT,
        "--tenant-id",
        TENANT,
        "--dataverse-org",
        &organisation,
        "--json",
    ];
    world.run(&[&args[..], more].concat()).await
}

async fn signed_in() -> (World, PathBuf) {
    let world = World::new().await;
    gives_tokens(&world).await;
    knows_it(&world.dataverse).await;
    let file = file(&world);
    document(&login(&world, file.to_str().unwrap(), &[]).await, 0);
    (world, file)
}

async fn as_app(world: &World, args: &[&str], code: i32) -> Value {
    let whole = [&["--account", CLIENT, "--json"][..], args].concat();
    document(&world.run(&whole).await, code)
}

fn form(request: &Request) -> BTreeMap<String, String> {
    url::form_urlencoded::parse(&request.body)
        .into_owned()
        .collect()
}

#[tokio::test]
async fn a_sign_in_proves_itself_with_the_certificate_and_asks_who_it_is() {
    let world = World::new().await;
    gives_tokens(&world).await;
    knows_it(&world.dataverse).await;
    let file = file(&world);
    // No person is needed.
    let told = document(
        &login(&world, file.to_str().unwrap(), &["--no-input"]).await,
        0,
    );
    let told = &told["results"];
    assert_eq!(told["account"], CLIENT);
    assert_eq!(told["user_id"], Value::Null);
    assert_eq!(told["access"], "read");
    assert_eq!(told["certificate"]["file"], file.to_str().unwrap());
    assert_eq!(told["certificate"]["expires_at"], "2055-01-01T00:00:00Z");
    assert_eq!(told["resources"]["dataverse"]["read"], "permitted");
    assert_eq!(told["resources"]["flow-service"]["state"], "person-only");
    let asked = sent(&world.identity).await;
    assert_eq!(asked.len(), 1);
    let form = form(&asked[0]);
    assert_eq!(form["grant_type"], "client_credentials");
    assert_eq!(form["client_id"], CLIENT);
    assert_eq!(form["scope"], format!("https://{HOST}/.default"));
    assert_eq!(form["client_assertion"].split('.').count(), 3);
    assert_eq!(form.len(), 5, "{form:?}");
    // The person who used the same registration is still there, and the default.
    let accounts = document(&world.run(&["auth", "list", "--json"]).await, 0);
    let accounts = accounts["results"].as_array().unwrap().clone();
    assert_eq!(accounts.len(), 2);
    let of = |application: bool| {
        let one = accounts
            .iter()
            .find(|one| one["application"] == application);
        one.unwrap().clone()
    };
    assert_eq!(of(false)["default"], true);
    assert_eq!(of(true)["account"], CLIENT);
    assert_eq!(of(true)["user_id"], Value::Null);
}

#[tokio::test]
async fn nothing_is_saved_when_the_certificate_or_the_application_user_is_missing() {
    let world = World::new().await;
    let file = file(&world);
    let file = file.to_str().unwrap();
    let refusal = json!({"error": "invalid_client", "error_codes": [700_027],
        "error_description": "AADSTS700027: Zertifikat unbekannt."});
    token(401, refusal)
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&world.identity)
        .await;
    let told = document(&login(&world, file, &[]).await, 1).to_string();
    assert!(told.contains("does not accept this certificate"), "{told}");
    assert!(sent(&world.dataverse).await.is_empty());
    gives_tokens(&world).await;
    let refusal = json!({"error": {"code": "0x80072560",
        "message": "The user is not a member of the organization."}});
    answer(&world.dataverse, WHO, &[], 403, refusal).await;
    let told = document(&login(&world, file, &[]).await, 1).to_string();
    assert!(told.contains("needs an application user"), "{told}");
    let accounts = document(&world.run(&["auth", "list", "--json"]).await, 0);
    assert_eq!(accounts["results"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_sign_in_that_could_not_work_sends_nothing() {
    let world = World::new().await;
    let file = file(&world);
    let file = file.to_str().unwrap();
    for (more, says) in [
        (&["--access", "write"][..], "only reads"),
        (&["--access", "admin-read"], "only reads"),
        (&["--account", "alex@contoso.example"], "by its client id"),
    ] {
        let told = document(&login(&world, file, more).await, 1).to_string();
        assert!(told.contains(says), "{told}");
    }
    let missing = world.config_dir().join("none.pem");
    let told = document(&login(&world, missing.to_str().unwrap(), &[]).await, 1);
    assert!(told.to_string().contains("could not be opened"), "{told}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let told = document(&login(&world, file, &[]).await, 1).to_string();
        assert!(told.contains("chmod 600"), "{told}");
    }
    // Refused as the words are read.
    for more in [&["--browser"][..], &["--resources", "dataverse"]] {
        let run = login(&world, file, more).await;
        assert_ne!(run.outcome.exit_code, 0);
    }
    assert!(sent(&world.identity).await.is_empty());
}

#[tokio::test]
async fn it_reads_dataverse_and_nothing_that_wants_a_person() {
    let (world, _) = signed_in().await;
    let place = format!("org:{HOST}");
    let solutions = "/api/data/v9.2/solutions";
    answer(&world.dataverse, solutions, &[], 200, json!({"value": []})).await;
    as_app(&world, &["solution", "list", &place], 0).await;
    let asked = sent(&world.dataverse).await;
    assert!(asked.iter().all(|one| {
        one.headers["authorization"].to_str().unwrap() == "Bearer canary-app-token"
    }));
    // The stored token was used.
    assert_eq!(sent(&world.identity).await.len(), 1);
    let before = asked.len();
    for (args, says) in [
        (&["flow", "list", ENVIRONMENT][..], "org:<host>"),
        (&["env", "list"], "signed-in person"),
        (&["admin", "flow", "list", ENVIRONMENT], "signed-in person"),
        (&["flow", "disable", &place, "workflow:x", "--dry-run"], ""),
        (
            &["flow", "disable", &place, ORGANISATION, "--dry-run"],
            "signed-in person",
        ),
        (
            &["auth", "add-resource", "flow-service"],
            "signed-in person",
        ),
    ] {
        let told = as_app(&world, args, 1).await.to_string();
        assert!(told.contains(says), "{args:?}: {told}");
        assert!(!told.contains("Run 'paflow auth add-resource"), "{told}");
    }
    assert_eq!(sent(&world.dataverse).await.len(), before);
    assert!(sent(&world.flow).await.is_empty());
    assert!(sent(&world.platform).await.is_empty());
}

#[tokio::test]
async fn doctor_says_what_an_application_cannot_do() {
    let (world, _) = signed_in().await;
    let told = as_app(&world, &["doctor"], 0).await;
    let rows = told["results"].as_array().unwrap();
    let of = |check: &str| {
        let row = rows.iter().find(|row| row["check"] == check);
        row.unwrap_or_else(|| panic!("{check}: {told}"))
    };
    for check in [
        "flow-service",
        "power-platform-api",
        "flow disable",
        "admin flow list",
    ] {
        assert_eq!(of(check)["status"], "missing");
        let why = of(check)["evidence"].as_str().unwrap();
        assert!(why.contains("signed-in person"), "{why}");
    }
    // With org:<host>, which is all that an application can name.
    for check in [
        "flow list",
        "flow get",
        "flow definition",
        "run list --source dataverse",
        "solution flows",
        "envvar list",
    ] {
        assert_eq!(of(check)["status"], "have", "{check}");
        assert_eq!(of(check)["evidence"], "would use dataverse");
    }
    assert_eq!(of("connection list")["status"], "missing");
    assert_eq!(of("dataverse")["status"], "unknown");
    let why = of("management application")["evidence"].as_str().unwrap();
    assert!(why.contains("never registers one"), "{why}");
}

/// A token is asked for again with a new assertion, from the file as it is then.
#[tokio::test]
async fn a_new_token_comes_from_the_file_and_an_organisation_can_be_added() {
    let (world, file) = signed_in().await;
    knows_it(&world.other).await;
    as_app(&world, &["auth", "refresh"], 0).await;
    let other = format!("https://{OTHER_HOST}");
    let add = [
        "auth",
        "add-resource",
        "dataverse",
        "--dataverse-org",
        &other,
    ];
    let told = as_app(&world, &add, 0).await;
    assert_eq!(told["results"]["tokens"].as_array().unwrap().len(), 2);
    let asked: Vec<_> = sent(&world.identity).await.iter().map(form).collect();
    assert_eq!(asked.len(), 3);
    assert_eq!(asked[2]["scope"], format!("https://{OTHER_HOST}/.default"));
    assert_ne!(asked[0]["client_assertion"], asked[1]["client_assertion"]);
    std::fs::remove_file(&file).unwrap();
    let told = as_app(&world, &["auth", "refresh"], 1).await.to_string();
    assert!(told.contains("could not be read"), "{told}");
    // The sign-in is still described, with what is wrong.
    let told = as_app(&world, &["auth", "status"], 0).await;
    let certificate = &told["results"]["certificate"];
    assert!(certificate["error"].is_string(), "{certificate}");
    assert_eq!(certificate["thumbprint"], Value::Null);
    as_app(&world, &["auth", "logout"], 0).await;
    let accounts = document(&world.run(&["auth", "list", "--json"]).await, 0);
    assert_eq!(accounts["results"].as_array().unwrap().len(), 1);
}

/// A variable with the key itself in place of the path of its file.
#[tokio::test]
async fn a_key_given_as_the_path_is_not_shown() {
    let world = World::new().await;
    let organisation = format!("https://{HOST}");
    let lines = APP.lines().filter(|line| !line.starts_with('-'));
    let one_line: String = lines.collect();
    for key in [APP, one_line.as_str()] {
        let certificate = format!("--certificate={key}");
        let args = [
            "auth",
            "login",
            &certificate,
            "--client-id",
            CLIENT,
            "--tenant-id",
            TENANT,
        ];
        let more = ["--dataverse-org", &organisation, "--json"];
        let command = [&args[..], &more].concat();
        let text = format!("'{}'", command[..].join("' '"));
        for command in [&command[..], &["doctor", "--for", &text, "--json"]] {
            let run = world.run(command).await;
            let told = format!(
                "{}{}",
                run.captured.stdout.text(),
                run.captured.stderr.text()
            );
            assert!(told.contains("error"), "{told}");
            for line in APP.lines().filter(|line| line.len() > 40) {
                assert!(!told.contains(line));
            }
        }
    }
    assert!(sent(&world.identity).await.is_empty());
}

/// An older version would look under another key and leave the credential.
#[tokio::test]
async fn an_older_version_refuses_the_configuration_of_an_application() {
    let (world, _) = signed_in().await;
    let version = |world: &World| {
        let file = std::fs::read(world.config_dir().join("config.json")).unwrap();
        serde_json::from_slice::<Value>(&file).unwrap()["version"].clone()
    };
    assert_eq!(version(&world), 2);
    as_app(&world, &["auth", "logout"], 0).await;
    assert_eq!(version(&world), 1);
}

#[tokio::test]
async fn doctor_judges_a_command_as_it_would_run() {
    let (world, _) = signed_in().await;
    let probe = format!("doctor --probe workflow-kinds --env org:{HOST}");
    for (command, status) in [
        ("auth add-resource flow-service", "missing"),
        (probe.as_str(), "have"),
    ] {
        let told = as_app(&world, &["doctor", "--for", command], 0).await;
        let text = told.to_string();
        assert!(text.contains(&format!("\"status\":\"{status}\"")), "{text}");
    }
}

/// Another process renewed a token while this one asked for a new one.
#[test]
fn a_new_organisation_leaves_a_token_that_was_renewed_meanwhile() {
    use ms_powerautomate_cli::cloud::{OrgHost, PUBLIC};
    use ms_powerautomate_cli::credential::Credential;
    use ms_powerautomate_cli::ids::Guid;
    use ms_powerautomate_cli::token::Resource;
    let of = |host: &str| Resource::Dataverse(OrgHost::parse(&PUBLIC, host).unwrap());
    let (old, new) = (of(HOST), of(OTHER_HOST));
    let id = |text: &str| Guid::parse(text).unwrap();
    let mut stored =
        Credential::of_application(&PUBLIC, id(TENANT), id(CLIENT), "app.pem".into()).unwrap();
    let accept = |to: &mut Credential, resource: &Resource, token: &str| {
        let answer = json!({"access_token": token, "expires_in": 3599});
        let answer = serde_json::from_value(answer).unwrap();
        to.accept(
            resource,
            &answer,
            None,
            "2026-01-01T00:00:00Z".parse().unwrap(),
        );
    };
    accept(&mut stored, &old, "first");
    let mut copy = stored.clone();
    accept(&mut stored, &old, "renewed");
    accept(&mut copy, &new, "added");
    stored.take_from(copy, &new);
    let text = serde_json::to_string(&stored).unwrap();
    assert!(text.contains("renewed") && text.contains("added"), "{text}");
    assert!(!text.contains("first"), "{text}");
}
