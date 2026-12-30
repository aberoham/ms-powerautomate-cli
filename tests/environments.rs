//! Environments, the organisation bound to one, and `doctor`.

mod support;
#[path = "support/world.rs"]
mod world;

use serde_json::{json, Value};
use world::{
    answer, document, failure_code, sent, World, ENVIRONMENT, HOST, ORGANISATION, OTHER_HOST,
    PERSON, TENANT,
};

const PLATFORM: &str = "/environmentmanagement/environments";
const FLOW: &str = "/providers/Microsoft.ProcessSimple/environments";
const WHO_AM_I: &str = "/api/data/v9.2/WhoAmI";

fn default_id() -> String {
    format!("Default-{TENANT}")
}

/// As the Power Platform API gives them: the default one has no name.
fn platform_records() -> Value {
    json!([
        {"id": default_id(), "type": "Default", "geo": "unitedstates", "state": "Disabled"},
        {
            "id": ENVIRONMENT, "displayName": "Contoso Dev", "type": "Developer",
            "geo": "unitedstates", "state": "Enabled",
            "url": format!("https://{HOST}"), "dataverseId": ORGANISATION,
        },
    ])
}

/// As the flow service gives them. The one without a database claims a type
/// of database all the same.
fn flow_records() -> Value {
    json!([
        {"name": default_id(), "location": "unitedstates", "properties": {
            "displayName": "Contoso (default)", "environmentSku": "Default",
            "databaseType": "CommonDataService", "states": {"runtime": {"id": "Enabled"}},
        }},
        {"name": ENVIRONMENT, "location": "unitedstates", "properties": {
            "displayName": "Contoso Dev", "environmentSku": "Developer",
            "states": {"runtime": {"id": "Enabled"}},
            "linkedEnvironmentMetadata": {
                "resourceId": ORGANISATION, "instanceUrl": format!("https://{HOST}/"),
                "instanceApiUrl": "https://contoso.api.crm.dynamics.com",
            },
        }},
    ])
}

async fn both() -> World {
    let world = World::new().await;
    answer(
        &world.platform,
        PLATFORM,
        &[],
        200,
        json!({"value": platform_records()}),
    )
    .await;
    answer(
        &world.flow,
        FLOW,
        &[],
        200,
        json!({"value": flow_records()}),
    )
    .await;
    for (server, at, records, id) in [
        (&world.platform, PLATFORM, platform_records(), "id"),
        (&world.flow, FLOW, flow_records(), "name"),
    ] {
        for record in records.as_array().unwrap() {
            let at = format!("{at}/{}", record[id].as_str().unwrap());
            answer(server, &at, &[], 200, record.clone()).await;
        }
    }
    let caller = json!({"OrganizationId": ORGANISATION, "UserId": PERSON});
    answer(&world.dataverse, WHO_AM_I, &[], 200, caller).await;
    world
}

#[tokio::test]
async fn both_services_give_the_same_list() {
    let world = both().await;
    let listed = document(&world.run(&["env", "list", "--json"]).await, 0);
    assert_eq!(listed["count"], 2);
    assert_eq!(listed["results"][0]["name"], Value::Null);
    assert_eq!(listed["results"][0]["dataverse"], "none");
    assert_eq!(listed["results"][0]["state"], Value::Null);
    assert_eq!(listed["results"][1]["state"], "Enabled");
    assert_eq!(listed["results"][1]["dataverse_host"], HOST);
    let source = &listed["outcome"]["sources"]["power-platform-api"];
    assert_eq!(source["status"], "read");
    assert!(sent(&world.flow).await.is_empty());

    let world = World::with(&["flow-service"]).await;
    answer(
        &world.flow,
        FLOW,
        &[],
        200,
        json!({"value": flow_records()}),
    )
    .await;
    let listed = document(&world.run(&["env", "list", "--json"]).await, 0);
    assert_eq!(listed["results"][0]["name"], "Contoso (default)");
    assert_eq!(listed["results"][0]["dataverse"], "none");
    assert_eq!(listed["results"][1]["organisation_id"], ORGANISATION);

    let world = World::with(&["dataverse"]).await;
    let run = world.run(&["env", "list", "--json"]).await;
    assert_eq!(failure_code(&run), "SignInNeeded");
}

#[tokio::test]
async fn r36_columns_cannot_hide_that_a_list_is_cut_short() {
    let world = both().await;
    for flags in [&["--select", "id"][..], &["--select", "id", "--plain"]] {
        let run = world
            .run(&[&["env", "list", "--limit", "1"], flags].concat())
            .await;
        assert_eq!(run.outcome.exit_code, 0);
        let told = run.captured.stderr.text();
        if flags.contains(&"--plain") {
            let told: Value = serde_json::from_str(&told).unwrap_or_else(|_| panic!("{told}"));
            assert_eq!(told["outcome"]["limited"], true);
        } else {
            assert!(told.contains("--limit ended the list"), "{told}");
        }
        let shown = run.captured.stdout.text();
        assert!(shown.contains(&default_id()) && !shown.contains("unitedstates"));
    }
    // A list that ends in a failure keeps its rows, and exits 4 in every mode.
    let world = World::new().await;
    let next = format!("https://api.powerplatform.com{PLATFORM}?api-version=x&page=2");
    let page = json!({"value": platform_records(), "nextLink": next});
    let first = [("api-version", "2022-03-01-preview")];
    answer(&world.platform, PLATFORM, &first, 200, page).await;
    answer(&world.platform, PLATFORM, &[("page", "2")], 403, json!({})).await;
    for flags in [
        &["--json"][..],
        &["--json", "--results-only"],
        &["--plain"],
        &[],
    ] {
        let run = world.run(&[&["env", "list"], flags].concat()).await;
        assert_eq!(run.outcome.exit_code, 4, "{flags:?}");
        let all = run.captured.stdout.text() + &run.captured.stderr.text();
        assert!(
            all.contains("stopped-early") || all.contains("not read to its end"),
            "{flags:?}: {all}"
        );
        assert!(all.contains(ENVIRONMENT));
    }
}

#[tokio::test]
async fn r35_a_wrong_column_is_refused_in_every_mode_before_a_request() {
    let world = both().await;
    for flags in [&["--json"][..], &["--plain"], &[]] {
        for columns in ["id,canary", ","] {
            let args = [&["env", "list", "--select", columns], flags].concat();
            assert_eq!(world.run(&args).await.outcome.exit_code, 1);
        }
    }
    assert!(sent(&world.platform).await.is_empty());
}

#[tokio::test]
async fn an_environment_is_found_by_id_or_exact_name() {
    let world = both().await;
    for named in [ENVIRONMENT, "Contoso Dev"] {
        let found = document(&world.run(&["env", "get", named, "--json"]).await, 0);
        assert_eq!(found["results"]["id"], ENVIRONMENT);
    }
    // The one without a name could be meant, so it is not said to be missing.
    let run = world
        .run(&["env", "get", "Contoso (default)", "--json"])
        .await;
    let text = document(&run, 1).to_string();
    assert!(text.contains(&default_id()), "{text}");
    let flow = World::with(&["flow-service"]).await;
    answer(&flow.flow, FLOW, &[], 200, json!({"value": flow_records()})).await;
    let run = flow.run(&["env", "get", "contoso dev", "--json"]).await;
    assert_eq!(failure_code(&run), "EnvironmentNotFound");
    // An id is one request, and is never looked for as a name.
    let before = sent(&world.platform).await.len();
    document(
        &world.run(&["env", "get", &default_id(), "--json"]).await,
        0,
    );
    let after = sent(&world.platform).await;
    assert_eq!(after.len(), before + 1);
    assert!(after[before].url.path().ends_with(&default_id()));

    // Two of one name are refused, with their ids.
    let world = World::new().await;
    let twins = json!([{"id": "one", "displayName": "Twin"}, {"id": "two", "displayName": "Twin"}]);
    answer(&world.platform, PLATFORM, &[], 200, json!({"value": twins})).await;
    let run = world.run(&["env", "get", "Twin", "--json"]).await;
    let text = document(&run, 1).to_string();
    assert!(text.contains("one, two"), "{text}");
}

#[tokio::test]
async fn r25_no_environment_is_told_apart_from_no_dataverse() {
    // The answers of both services, as they were seen.
    let missing = "00000000-0000-4000-8000-0000000000ff";
    let world = World::new().await;
    answer(
        &world.platform,
        &format!("{PLATFORM}/{missing}"),
        &[],
        404,
        json!({}),
    )
    .await;
    let run = world.run(&["env", "get", missing, "--json"]).await;
    assert_eq!(failure_code(&run), "EnvironmentNotFound");
    let world = World::with(&["flow-service"]).await;
    let refusal = json!({"error": {"code": "EnvironmentAccessDenied", "message": "Nein."}});
    answer(&world.flow, &format!("{FLOW}/{missing}"), &[], 403, refusal).await;
    let run = world.run(&["env", "get", missing, "--json"]).await;
    assert_eq!(failure_code(&run), "EnvironmentNotFound");
    let error = document(&run, 1)["error"].clone();
    assert_eq!(error["status"], 403);
    assert_eq!(error["route"], "flow-service.environment");
    // Another 403 proves nothing about the environment.
    let world = World::with(&["flow-service"]).await;
    answer(
        &world.flow,
        &format!("{FLOW}/{missing}"),
        &[],
        403,
        json!({}),
    )
    .await;
    let run = world.run(&["env", "get", missing, "--json"]).await;
    assert_eq!(failure_code(&run), "AccessDenied");

    let world = both().await;
    let args = [
        "auth",
        "add-resource",
        "dataverse",
        "--env",
        &default_id(),
        "--json",
    ];
    assert_eq!(failure_code(&world.run(&args).await), "NoDataverse");
    let flows = format!("{FLOW}/{}/flows", default_id());
    answer(&world.flow, &flows, &[], 200, json!({"value": []})).await;
    let run = world
        .run(&["doctor", "--env", &default_id(), "--json"])
        .await;
    let checks = document(&run, 0)["results"].clone();
    assert_eq!(checks[1]["check"], "database");
    assert_eq!(checks[1]["status"], "missing");
    // Flows are asked for where they can be.
    assert_eq!(checks[2]["section"], "Flow service");
    assert_eq!(checks.as_array().unwrap().len(), 3);
    assert!(sent(&world.dataverse).await.is_empty());
}

#[tokio::test]
async fn r37_the_organisation_is_the_one_in_the_environments_record() {
    let world = both().await;
    let none = json!({"value": []});
    let flows = format!("{FLOW}/{ENVIRONMENT}/flows");
    answer(&world.flow, &flows, &[], 200, none.clone()).await;
    let rows = "/api/data/v9.2/workflows";
    answer(&world.dataverse, rows, &[], 200, none.clone()).await;
    let run = world.run(&["doctor", "--env", ENVIRONMENT, "--json"]).await;
    let checks = document(&run, 0)["results"].clone();
    assert_eq!(checks.as_array().unwrap().len(), 5);
    assert!(checks
        .as_array()
        .unwrap()
        .iter()
        .all(|check| check["status"] == "have"));
    let asked = sent(&world.dataverse).await;
    // Each host gets its own token (R-03).
    let token = "Bearer canary-access-contoso";
    assert!(asked
        .iter()
        .all(|one| one.headers["authorization"] == token));
    assert!(sent(&world.other).await.is_empty());

    // Another organisation answers at the address in the record.
    let world = World::new().await;
    let record = platform_records()[1].clone();
    answer(
        &world.platform,
        &format!("{PLATFORM}/{ENVIRONMENT}"),
        &[],
        200,
        record,
    )
    .await;
    let caller = json!({"OrganizationId": TENANT, "UserId": PERSON});
    answer(&world.dataverse, WHO_AM_I, &[], 200, caller.clone()).await;
    answer(&world.flow, &flows, &[], 200, none).await;
    let run = world.run(&["doctor", "--env", ENVIRONMENT, "--json"]).await;
    let checks = document(&run, 0)["results"].clone();
    assert_eq!(checks[2]["check"], "organisation");
    assert_ne!(checks[2]["status"], "have");
    let evidence = checks[2]["evidence"].as_str().unwrap();
    assert!(evidence.contains("not the one"), "{evidence}");

    // `org:` reaches that organisation alone, and no environment service.
    let world = World::new().await;
    answer(&world.other, WHO_AM_I, &[], 200, caller).await;
    answer(&world.other, rows, &[], 403, json!({})).await;
    let target = format!("org:{OTHER_HOST}");
    let run = world.run(&["doctor", "--env", &target, "--json"]).await;
    let checks = document(&run, 0)["results"].clone();
    assert_eq!(checks.as_array().unwrap().len(), 2);
    assert_eq!(checks[0]["status"], "have");
    // It knows the caller, and shows them no flow.
    assert_eq!(checks[1]["status"], "missing");
    assert_eq!(
        sent(&world.other).await[0].headers["authorization"],
        "Bearer canary-access-second"
    );
    for server in [&world.flow, &world.platform, &world.dataverse] {
        assert!(sent(server).await.is_empty());
    }
    // Nothing else takes it.
    for args in [&["env", "get"][..], &["env", "default"]] {
        let run = world
            .run(&[args, &[target.as_str(), "--json"]].concat())
            .await;
        assert_eq!(run.outcome.exit_code, 1);
    }
}

#[tokio::test]
async fn the_default_environment_is_used_when_none_is_named() {
    let world = both().await;
    let run = world.run(&["env", "get", "--json"]).await;
    assert!(document(&run, 1).to_string().contains("env default"));
    document(
        &world
            .run(&["env", "default", "Contoso Dev", "--json"])
            .await,
        0,
    );
    let shown = document(&world.run(&["env", "default", "--json"]).await, 0);
    assert_eq!(shown["results"]["default_environment"], ENVIRONMENT);
    let found = document(&world.run(&["env", "get", "--json"]).await, 0);
    assert_eq!(found["results"]["id"], ENVIRONMENT);
    let other = default_id();
    let found = document(
        &world.run(&["env", "get", "--env", &other, "--json"]).await,
        0,
    );
    assert_eq!(found["results"]["id"], other);
    let run = world
        .run(&["env", "get", ENVIRONMENT, "--env", &other, "--json"])
        .await;
    assert_eq!(run.outcome.exit_code, 1);
}

#[tokio::test]
async fn doctor_says_what_is_missing_and_what_is_unknown() {
    let world = World::with(&["power-platform-api"]).await;
    answer(&world.platform, PLATFORM, &[], 500, json!({})).await;
    let checks = document(&world.run(&["doctor", "--json"]).await, 0)["results"].clone();
    let status = |name: &str| {
        let all = checks.as_array().unwrap();
        let found = all.iter().find(|check| check["check"] == name);
        found.unwrap_or_else(|| panic!("no {name}"))["status"].clone()
    };
    assert_eq!(status("flow-service"), "missing");
    // It broke. That is not a refusal.
    assert_eq!(status("power-platform-api"), "unknown");
    assert_eq!(status("dataverse"), "missing");
    // The command would use the service that just broke.
    assert_eq!(status("env list"), "unknown");

    // Without a service that knows environments there is still a report.
    let world = World::with(&["dataverse"]).await;
    let run = world.run(&["doctor", "--env", ENVIRONMENT, "--json"]).await;
    assert_eq!(document(&run, 0)["results"][0]["status"], "missing");
    // `--env` is not ignored where it means nothing.
    for args in [
        &["env", "default", "--env", ENVIRONMENT][..],
        &[
            "auth",
            "add-resource",
            "dataverse",
            "--env",
            ENVIRONMENT,
            "--dataverse-org",
            HOST,
        ],
    ] {
        assert_eq!(world.run(args).await.outcome.exit_code, 1);
    }

    // `--for` runs nothing.
    let world = World::with(&["dataverse"]).await;
    for (command, expected) in [
        ("env list", "missing"),
        ("paflow env get 'Contoso Dev'", "missing"),
        ("env default", "have"),
        ("auth add-resource dataverse --env Dev", "missing"),
        (
            "auth add-resource dataverse --dataverse-org contoso.crm.dynamics.com",
            "have",
        ),
        ("version", "have"),
        ("doctor --probe workflow-kinds --env Dev", "missing"),
    ] {
        let run = world.run(&["doctor", "--for", command, "--json"]).await;
        assert_eq!(
            document(&run, 0)["results"][0]["status"],
            expected,
            "{command}"
        );
    }
    // The Power Platform API finds a flow by its name, and none by a bare id.
    let platform = World::with(&["power-platform-api"]).await;
    for (command, expected) in [
        ("flow list Dev", "have"),
        ("flow get Dev 'My flow'", "have"),
        ("flow definition Dev 'My flow' --out x", "missing"),
        (
            "flow get Dev 00000000-0000-4000-8000-000000000001",
            "missing",
        ),
        ("flow list Dev --source service", "missing"),
        ("flow list Dev --source all", "missing"),
        (
            "flow get one workflow:00000000-0000-4000-8000-000000000001 --source service",
            "missing",
        ),
    ] {
        let run = platform.run(&["doctor", "--for", command, "--json"]).await;
        let status = document(&run, 0)["results"][0]["status"].clone();
        assert_eq!(status, expected, "{command}");
    }
    // What the command itself would refuse is refused here.
    for command in [
        "env",
        "env lst",
        "env get 'x",
        "",
        "env get",
        "env get org:contoso.crm.dynamics.com",
        "env get one --env two",
        "env default --env two",
        "auth add-resource dataverse --env one --dataverse-org contoso.crm.dynamics.com",
        "flow get org:contoso.crm.dynamics.com workflow:00000000-0000-4000-8000-000000000001 --source service",
        "flow list org:contoso.crm.dynamics.com --source all",
        "flow list org:contoso.crm.dynamics.com --source ppapi",
        "auth add-resource dataverse",
        "env list --account sam@contoso.example",
    ] {
        let run = world.run(&["doctor", "--for", command, "--json"]).await;
        assert_eq!(run.outcome.exit_code, 1, "{command}");
    }
    for server in [&world.flow, &world.platform, &world.dataverse] {
        assert!(sent(server).await.is_empty());
    }
}

#[tokio::test]
async fn a_record_that_cannot_be_read_proves_nothing() {
    let world = World::new().await;
    let mut records = platform_records();
    records[0]["url"] = json!(7);
    records[1]["dataverseId"] = json!("canary");
    answer(
        &world.platform,
        PLATFORM,
        &[],
        200,
        json!({"value": records}),
    )
    .await;
    let listed = document(&world.run(&["env", "list", "--json"]).await, 0);
    for row in listed["results"].as_array().unwrap() {
        assert_eq!(row["dataverse"], "unknown");
    }
    let world = World::with(&["flow-service"]).await;
    let mut records = flow_records();
    records[1]["properties"]["linkedEnvironmentMetadata"] = json!({"instanceApiUrl": "x"});
    records[0]["properties"] = json!(7);
    answer(&world.flow, FLOW, &[], 200, json!({"value": records})).await;
    let listed = document(&world.run(&["env", "list", "--json"]).await, 0);
    for row in listed["results"].as_array().unwrap() {
        assert_eq!(row["dataverse"], "unknown");
    }

    // A record without an id costs that record, and the claim to be whole.
    let world = World::new().await;
    let mut records = platform_records();
    records[0] = json!({});
    answer(
        &world.platform,
        PLATFORM,
        &[],
        200,
        json!({"value": records}),
    )
    .await;
    let listed = document(&world.run(&["env", "list", "--json"]).await, 4);
    assert_eq!(listed["count"], 1);
    let source = &listed["outcome"]["sources"]["power-platform-api"];
    assert_eq!(source["status"], "stopped-early");
}

#[tokio::test]
async fn a_claims_challenge_is_not_a_missing_environment() {
    let world = World::with(&["flow-service"]).await;
    let refusal = json!({"error": {"code": "EnvironmentAccessDenied", "message": "Nein."}});
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .respond_with(
            wiremock::ResponseTemplate::new(403)
                .insert_header(
                    "WWW-Authenticate",
                    r#"Bearer error="insufficient_claims", claims="e30=""#,
                )
                .set_body_json(refusal),
        )
        .mount(&world.flow)
        .await;
    let run = world.run(&["env", "get", ENVIRONMENT, "--json"]).await;
    assert_eq!(failure_code(&run), "ClaimsChallenge");
}

/// The identity platform gives a token for whatever is asked.
async fn gives_tokens(world: &World) {
    let answer = json!({
        "token_type": "Bearer", "expires_in": 3600, "scope": "",
        "access_token": "canary-access-new", "refresh_token": "canary-refresh-new",
    });
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(answer))
        .mount(&world.identity)
        .await;
}

#[tokio::test]
async fn r37_adding_dataverse_by_environment_checks_the_organisation() {
    let args = ["auth", "add-resource", "dataverse", "--env", ENVIRONMENT];
    let args = [&args[..], &["--json"]].concat();
    let world = both().await;
    gives_tokens(&world).await;
    let shown = document(&world.run(&args).await, 0);
    assert_eq!(
        shown["results"]["resources"]["dataverse"]["read"],
        "permitted"
    );

    let world = World::new().await;
    gives_tokens(&world).await;
    let at = format!("{PLATFORM}/{ENVIRONMENT}");
    answer(
        &world.platform,
        &at,
        &[],
        200,
        platform_records()[1].clone(),
    )
    .await;
    let caller = json!({"OrganizationId": TENANT, "UserId": PERSON});
    answer(&world.dataverse, WHO_AM_I, &[], 200, caller).await;
    assert_eq!(failure_code(&world.run(&args).await), "OtherOrganisation");
}

#[tokio::test]
async fn text_that_reorders_a_line_is_escaped_in_json() {
    let world = World::new().await;
    let records = json!([{"id": "one", "displayName": "Dev\u{202e}oproD"}]);
    answer(
        &world.platform,
        PLATFORM,
        &[],
        200,
        json!({"value": records}),
    )
    .await;
    let run = world.run(&["env", "list", "--json"]).await;
    assert!(!run.captured.stdout.text().contains('\u{202e}'));
    let name = &document(&run, 0)["results"][0]["name"];
    assert_eq!(name, "Dev\u{202e}oproD");
}

#[tokio::test]
async fn doctor_wants_both_services_where_a_command_does() {
    let row = "flow get one workflow:00000000-0000-4000-8000-000000000001 --source service";
    for (service, expected) in [
        (&["power-platform-api", "flow-service"][..], "missing"),
        (&["power-platform-api", "dataverse"], "missing"),
        (&["power-platform-api", "flow-service", "dataverse"], "have"),
    ] {
        let world = World::with(service).await;
        for command in ["flow list Dev --source all", row] {
            let run = world.run(&["doctor", "--for", command, "--json"]).await;
            let status = document(&run, 0)["results"][0]["status"].clone();
            assert_eq!(status, expected, "{command} with {service:?}");
        }
    }
}
