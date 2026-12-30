//! What an administrator reads of other people's flows.

mod support;
#[path = "support/world.rs"]
mod world;

use serde_json::{json, Value};
use world::{answer, document, sent, World, ENVIRONMENT, HOST, ORGANISATION, PERSON};

const FLOW: &str = "00000000-0000-4000-8000-00000000004a";
const NAME: &str = "00000000-0000-4000-8000-00000000004b";
const OTHER: &str = "00000000-0000-4000-8000-00000000005a";
const THIRD: &str = "00000000-0000-4000-8000-00000000006a";
const ALL: &[&str] = &["flow-service", "power-platform-api", "dataverse"];

fn at(rest: &str) -> String {
    format!("/providers/Microsoft.ProcessSimple/scopes/admin/environments/{ENVIRONMENT}{rest}")
}

fn actions() -> String {
    format!("/powerautomate/environments/{ENVIRONMENT}/flowActions")
}

async fn world(access: &str, database: bool) -> World {
    let world = World::at_level(ALL, access).await;
    let mut record = json!({"id": ENVIRONMENT, "displayName": "Contoso Dev", "type": "Developer"});
    if database {
        record["url"] = json!(format!("https://{HOST}"));
        record["dataverseId"] = json!(ORGANISATION);
    }
    let environment = format!("/environmentmanagement/environments/{ENVIRONMENT}");
    answer(&world.platform, &environment, &[], 200, record).await;
    world
}

fn flow(name: &str, row: Option<&str>, title: &str, state: &str) -> Value {
    json!({"name": name, "properties": {
        "displayName": title, "state": state, "workflowEntityId": row,
        "creator": {"objectId": PERSON},
        "definitionSummary": {"triggers": [], "actions": []},
    }})
}

fn whole(name: &str, row: Option<&str>, title: &str) -> Value {
    let mut record = flow(name, row, title, "Started");
    record["properties"]["definitionSummary"]["triggers"] = json!([{"type": "Recurrence"}]);
    record["properties"]["resourceId"] = json!(name);
    let api = "/providers/Microsoft.PowerApps/apis/shared_office365";
    record["properties"]["connectionReferences"] = json!({"a": {"id": api}, "b": {"id": api}});
    record
}

async fn run(world: &World, args: &[&str], code: i32) -> Value {
    document(&world.run(&[args, &["--json"]].concat()).await, code)
}

fn column(listed: &Value, name: &str) -> Vec<Value> {
    let rows = listed["results"].as_array().unwrap();
    rows.iter().map(|row| row[name].clone()).collect()
}

const COMMANDS: [&[&str]; 6] = [
    &["admin", "flow", "list", ENVIRONMENT],
    &["admin", "flow", "overview", ENVIRONMENT, "--limit", "1"],
    &["admin", "flow", "get", ENVIRONMENT, "x"],
    &["admin", "flow", "owners", ENVIRONMENT, "x"],
    &["admin", "flow", "uses", ENVIRONMENT, "--connector", "x"],
    &["admin", "run", "list", ENVIRONMENT, "x"],
];

#[tokio::test]
async fn r06_no_other_level_uses_an_administrative_route() {
    for access in ["read", "write"] {
        let world = world(access, true).await;
        for args in COMMANDS {
            let refused = run(&world, args, 1).await;
            let told = refused["error"]["message"].as_str().unwrap();
            assert!(told.contains("--access admin-read"), "{told}");
            let judged = run(&world, &["doctor", "--for", &args.join(" ")], 0).await;
            assert!(judged.to_string().contains("missing"), "{judged}");
        }
        assert!(sent(&world.flow).await.is_empty());
        assert!(sent(&world.platform).await.is_empty());
    }
}

/// The environment is found through another service than the flows.
#[tokio::test]
async fn doctor_counts_the_service_that_finds_the_environment() {
    let world = world("admin-read", true).await;
    let judged = async || {
        let told = run(&world, &["doctor"], 0).await;
        let rows = told["results"].as_array().unwrap().clone();
        let of = |command: &str| {
            let row = rows.iter().find(|row| row["check"] == command);
            row.unwrap_or_else(|| panic!("{command}")).clone()
        };
        ["list", "get", "owners"]
            .map(|what| of(&format!("admin flow {what}")))
            .into_iter()
            .chain([of("admin run list")])
            .collect::<Vec<Value>>()
    };
    let list = "/providers/Microsoft.ProcessSimple/environments";
    answer(&world.flow, list, &[], 200, json!({"value": []})).await;
    let platform = "/environmentmanagement/environments";
    answer(&world.platform, platform, &[], 403, json!({})).await;
    for row in judged().await {
        assert_eq!(row["status"], "missing", "{row}");
        let why = row["evidence"].as_str().unwrap();
        assert!(why.contains("power-platform-api"), "{row}");
    }
}

#[tokio::test]
async fn an_organisation_alone_has_no_administrative_route() {
    let world = world("admin-read", true).await;
    let place = format!("org:{HOST}");
    for args in COMMANDS {
        let args: Vec<&str> = args
            .iter()
            .map(|arg| if *arg == ENVIRONMENT { &place } else { *arg })
            .collect();
        run(&world, &args, 1).await;
    }
    assert!(sent(&world.flow).await.is_empty());
}

#[tokio::test]
async fn the_list_has_each_flow_once_and_does_not_say_that_none_has_a_trigger() {
    let world = world("admin-read", true).await;
    let rows = json!({"value": [
        flow(NAME, Some(FLOW), "Contoso Flow", "Started"),
        flow(NAME, Some(FLOW), "Contoso Flow", "Started"),
        flow(OTHER, None, "Contoso Other", "Stopped"),
        flow(THIRD, None, "Contoso Gone", "Deleted"),
    ]});
    answer(&world.flow, &at("/v2/flows"), &[], 200, rows).await;
    let listed = run(&world, &["admin", "flow", "list", ENVIRONMENT], 0).await;
    assert_eq!(column(&listed, "name"), ["Contoso Flow", "Contoso Other"]);
    assert_eq!(column(&listed, "triggers"), [Value::Null, Value::Null]);
    assert_eq!(column(&listed, "connectors"), [Value::Null, Value::Null]);
    let first = run(
        &world,
        &["admin", "flow", "list", ENVIRONMENT, "--limit", "1"],
        0,
    )
    .await;
    assert_eq!(first["outcome"]["limited"], true);
}

#[tokio::test]
async fn deleted_flows_are_asked_for_and_only_they_are_shown() {
    let world = world("admin-read", true).await;
    let rows = json!({"value": [
        flow(OTHER, None, "Contoso Other", "Stopped"),
        flow(THIRD, None, "Contoso Gone", "Deleted"),
    ]});
    let query = [("include", "softDeletedFlows")];
    answer(&world.flow, &at("/v2/flows"), &query, 200, rows).await;
    let listed = run(
        &world,
        &["admin", "flow", "list", ENVIRONMENT, "--deleted"],
        0,
    )
    .await;
    assert_eq!(column(&listed, "name"), ["Contoso Gone"]);
}

#[tokio::test]
async fn details_read_each_flow_and_one_that_fails_leaves_the_rest() {
    let world = world("admin-read", true).await;
    let rows = json!({"value": [
        flow(NAME, Some(FLOW), "Contoso Flow", "Started"),
        flow(OTHER, None, "Contoso Other", "Started"),
    ]});
    answer(&world.flow, &at("/v2/flows"), &[], 200, rows).await;
    let one = whole(NAME, Some(FLOW), "Contoso Flow");
    answer(&world.flow, &at(&format!("/flows/{FLOW}")), &[], 200, one).await;
    let gone = json!({"error": {"code": "FlowNotFound"}});
    answer(&world.flow, &at(&format!("/flows/{OTHER}")), &[], 404, gone).await;
    let listed = run(
        &world,
        &["admin", "flow", "list", ENVIRONMENT, "--details"],
        4,
    )
    .await;
    let connectors = [json!(["shared_office365"]), Value::Null];
    assert_eq!(column(&listed, "connectors"), connectors);
    assert_eq!(
        column(&listed, "triggers"),
        [json!(["Recurrence"]), Value::Null]
    );
    assert_eq!(listed["outcome"]["reasons"], json!(["stopped-early"]));
}

#[tokio::test]
async fn an_id_is_of_the_kind_that_was_typed() {
    let world = world("admin-read", true).await;
    let one = whole(NAME, Some(FLOW), "Contoso Flow");
    for id in [FLOW, NAME, OTHER] {
        let path = at(&format!("/flows/{id}"));
        answer(&world.flow, &path, &[], 200, one.clone()).await;
    }
    let get = |kind: &str, id: &str| format!("{kind}:{id}");
    for (reference, code) in [
        (get("workflow", FLOW), 0),
        (get("resource", NAME), 0),
        (FLOW.to_owned(), 0),
        (get("workflow", NAME), 1),
        // The service answers with another flow.
        (get("service", OTHER), 1),
    ] {
        run(
            &world,
            &["admin", "flow", "get", ENVIRONMENT, &reference],
            code,
        )
        .await;
    }
}

#[tokio::test]
async fn the_users_of_a_connector_have_no_value_that_a_maker_typed() {
    let world = world("admin-read", true).await;
    let action = |flow: &str, operation: &str, starts: bool| {
        json!({
            "workflowId": flow, "connector": "office365", "operationId": operation,
            "isTrigger": starts, "parameterName": "To", "parameterValue": "canary-value",
        })
    };
    let rows = json!({"value": [
        action(FLOW, "SendEmailV2", false),
        action(FLOW, "OnNewEmailV3", true),
        action(FLOW, "SendEmailV2", false),
        action(OTHER, "SendEmailV2", false),
    ]});
    let query = [("connector", "office365")];
    answer(&world.platform, &actions(), &query, 200, rows).await;
    let flows = json!({"value": [
        {"workflowId": FLOW, "name": "Contoso Flow", "stateCode": "Activated"},
    ]});
    let list = format!("/powerautomate/environments/{ENVIRONMENT}/cloudFlows");
    answer(&world.platform, &list, &[], 200, flows).await;
    let uses = ["admin", "flow", "uses", ENVIRONMENT, "--connector"];
    let listed = run(&world, &[&uses[..], &["shared_office365"]].concat(), 0).await;
    assert!(!listed.to_string().contains("canary"));
    assert_eq!(
        column(&listed, "name"),
        [Value::Null, json!("Contoso Flow")]
    );
    assert_eq!(column(&listed, "is_trigger"), [false, true]);
    let operations = json!(["OnNewEmailV3", "SendEmailV2"]);
    assert_eq!(listed["results"][1]["operations"], operations);
}

#[tokio::test]
async fn an_action_of_another_connector_is_not_believed() {
    let world = world("admin-read", true).await;
    let rows = json!({"value": [{"workflowId": FLOW, "connector": "sql", "isTrigger": false}]});
    answer(&world.platform, &actions(), &[], 200, rows).await;
    let uses = [
        "admin",
        "flow",
        "uses",
        ENVIRONMENT,
        "--connector",
        "office365",
    ];
    run(&world, &uses, 1).await;
}

#[tokio::test]
async fn without_a_database_no_search_is_made() {
    let world = world("admin-read", false).await;
    let uses = [
        "admin",
        "flow",
        "uses",
        ENVIRONMENT,
        "--connector",
        "office365",
    ];
    let refused = run(&world, &uses, 1).await;
    assert!(
        refused.to_string().contains("no Dataverse database"),
        "{refused}"
    );
}

#[tokio::test]
async fn runs_and_owners_come_from_the_administrative_routes() {
    let world = world("admin-read", false).await;
    let one = whole(OTHER, None, "Contoso Other");
    answer(&world.flow, &at(&format!("/flows/{OTHER}")), &[], 200, one).await;
    let runs = json!({"value": [{"name": "08584000000000000000000000000CU00", "properties": {
        "status": "Succeeded", "startTime": "2026-01-01T00:00:00Z", "endTime": "2026-01-01T00:00:01Z",
    }}]});
    answer(
        &world.flow,
        &at(&format!("/flows/{OTHER}/runs")),
        &[],
        200,
        runs,
    )
    .await;
    let reference = format!("service:{OTHER}");
    let listed = run(
        &world,
        &["admin", "run", "list", ENVIRONMENT, &reference],
        0,
    )
    .await;
    assert_eq!(column(&listed, "status"), ["succeeded"]);
    let who = json!({"value": [{"name": PERSON, "properties": {
        "roleName": "Owner", "principal": {"id": PERSON, "type": "User"},
    }}]});
    answer(
        &world.flow,
        &at(&format!("/flows/{OTHER}/permissions")),
        &[],
        200,
        who,
    )
    .await;
    let listed = run(
        &world,
        &["admin", "flow", "owners", ENVIRONMENT, &reference],
        0,
    )
    .await;
    assert_eq!(column(&listed, "role"), ["Owner"]);
}

fn list_of_names() -> String {
    format!("/powerautomate/environments/{ENVIRONMENT}/cloudFlows")
}

const USES: [&str; 6] = [
    "admin",
    "flow",
    "uses",
    ENVIRONMENT,
    "--connector",
    "office365",
];

#[tokio::test]
async fn names_that_were_not_all_read_are_told_and_what_is_unknown_stays_so() {
    let world = world("admin-read", true).await;
    let used = |flow: &str| json!({"workflowId": flow, "connector": "office365"});
    let rows = json!({"value": [used(FLOW), used(OTHER)]});
    answer(&world.platform, &actions(), &[], 200, rows).await;
    let foreign = "https://foreign.contoso.example/more";
    let first = json!({"nextLink": foreign, "value": [
        {"workflowId": FLOW, "name": "Contoso Flow", "stateCode": "Activated"},
    ]});
    answer(&world.platform, &list_of_names(), &[], 200, first).await;
    let listed = run(&world, &USES, 4).await;
    assert_eq!(listed["outcome"]["reasons"], json!(["stopped-early"]));
    assert_eq!(
        column(&listed, "name"),
        [Value::Null, json!("Contoso Flow")]
    );
    assert_eq!(column(&listed, "is_trigger"), [Value::Null, Value::Null]);
}

#[tokio::test]
async fn a_service_that_was_not_signed_in_to_is_missed_before_anything_is_asked() {
    for (services, args) in [
        (
            "power-platform-api",
            ["admin", "flow", "list", ENVIRONMENT].to_vec(),
        ),
        (
            "power-platform-api",
            vec!["admin", "flow", "get", ENVIRONMENT, FLOW],
        ),
        ("flow-service", USES.to_vec()),
    ] {
        let world = World::at_level(&[services], "admin-read").await;
        run(&world, &args, 1).await;
        assert!(sent(&world.platform).await.is_empty());
        assert!(sent(&world.flow).await.is_empty());
    }
}

const GONE: &str = "00000000-0000-4000-8000-0000000000c1";
const STRANGER: &str = "00000000-0000-4000-8000-0000000000c2";

/// In a large environment each page counts.
#[tokio::test]
async fn a_limit_ends_the_reading_and_deleted_flows_do_not_count() {
    let world = world("admin-read", true).await;
    let link = |page: u32| {
        let host = "https://api.flow.microsoft.com";
        json!(format!(
            "{host}{}?api-version=2016-11-01&page={page}",
            at("/v2/flows")
        ))
    };
    let first = json!({"nextLink": link(2), "value": [
        flow(THIRD, None, "Contoso Gone", "Deleted"),
        flow(NAME, Some(FLOW), "Contoso Flow", "Started"),
    ]});
    let second = json!({"nextLink": link(3), "value": [
        flow(OTHER, None, "Contoso Other", "Stopped"),
    ]});
    answer(&world.flow, &at("/v2/flows"), &[("page", "2")], 200, second).await;
    answer(&world.flow, &at("/v2/flows"), &[], 200, first).await;
    let limited = ["admin", "flow", "list", ENVIRONMENT, "--limit", "2"];
    let listed = run(&world, &limited, 0).await;
    assert_eq!(column(&listed, "name"), ["Contoso Flow", "Contoso Other"]);
    assert_eq!(listed["outcome"]["limited"], true);
    // The third page is not there, and nobody asked for it.
    assert_eq!(sent(&world.flow).await.len(), 2);
}

/// A flow without a row, and what Dataverse answers when asked who is asking.
async fn without_a_row(status: u16) -> World {
    let world = world("admin-read", true).await;
    let mut one = whole(OTHER, None, "Contoso Other");
    one["properties"]["createdTime"] = json!("2026-01-01T00:00:00.1234567Z");
    answer(&world.flow, &at(&format!("/flows/{OTHER}")), &[], 200, one).await;
    let has = |id: &str, role: &str, kind: &str| {
        json!({"name": id, "properties": {
            "roleName": role, "principal": {"id": id, "type": kind},
        }})
    };
    let who = json!({"value": [
        has(GONE, "Owner", "User"), has(PERSON, "CanEdit", "User"), has(STRANGER, "CanEdit", "User"),
        has(THIRD, "CanEdit", "Group"), has(GONE, "CanEdit", "User"),
    ]});
    let permissions = at(&format!("/flows/{OTHER}/permissions"));
    answer(&world.flow, &permissions, &[], 200, who).await;
    let caller = json!({"OrganizationId": ORGANISATION, "UserId": PERSON});
    answer(
        &world.dataverse,
        "/api/data/v9.2/WhoAmI",
        &[],
        status,
        caller,
    )
    .await;
    world
}

/// A flow without a row, whose people Dataverse knows all the same.
#[tokio::test]
async fn owners_have_names_and_who_left_is_told_also_without_a_row_of_the_flow() {
    let world = without_a_row(403).await;
    let reference = format!("service:{OTHER}");
    let args = ["admin", "flow", "owners", ENVIRONMENT, &reference];
    // Without Dataverse the list is as whole as before.
    let listed = run(&world, &args, 0).await;
    assert_eq!(column(&listed, "name"), vec![Value::Null; 5]);
    let reason = &listed["outcome"]["sources"]["dataverse"]["reason"];
    assert!(
        reason.to_string().contains("Dataverse could not be asked"),
        "{reason}"
    );

    let world = without_a_row(200).await;
    let user = |row: &str, id: &str, name: &str, disabled: bool| {
        json!({"systemuserid": row, "fullname": name, "isdisabled": disabled,
            "azureactivedirectoryobjectid": id})
    };
    let users = json!({"value": [
        user(FLOW, GONE, "Sam Example", true), user(NAME, PERSON, "Alex Example", false),
        user(NAME, PERSON, "Alex Example", false),
    ]});
    // Asked by the id in Entra, and for each person once.
    let mut ids = [GONE, PERSON, STRANGER];
    ids.sort_unstable();
    let filter = ids
        .map(|id| format!("azureactivedirectoryobjectid eq {id}"))
        .join(" or ");
    let query = [("$filter", &*filter)];
    answer(
        &world.dataverse,
        "/api/data/v9.2/systemusers",
        &query,
        200,
        users,
    )
    .await;
    let listed = run(&world, &args, 0).await;
    let names = [
        json!("Sam Example"),
        json!("Alex Example"),
        Value::Null,
        Value::Null,
        json!("Sam Example"),
    ];
    assert_eq!(column(&listed, "name"), names);
    let disabled = [
        json!(true),
        json!(false),
        Value::Null,
        Value::Null,
        json!(true),
    ];
    assert_eq!(column(&listed, "disabled"), disabled);
    assert_eq!(listed["outcome"]["complete"], true);
    let shown = world.run(&args).await;
    let note = shown.captured.stderr.text();
    assert!(
        note.contains("Dataverse does not say whether the accounts of 1 of these people"),
        "{note}"
    );
    assert!(!note.contains("may not be everything"), "{note}");

    // A person reads whole seconds, and a program what the service said.
    let get = ["admin", "flow", "get", ENVIRONMENT, &reference];
    let text = world.run(&get).await.captured.stdout.text();
    assert!(text.contains("2026-01-01T00:00:00Z"), "{text}");
    let told = run(&world, &get, 0).await;
    assert!(told.to_string().contains("00:00:00.1234567Z"), "{told}");
}

#[tokio::test]
async fn doctor_says_whether_administrative_reads_work() {
    for (level, answered) in [("admin-read", true), ("admin-read", false), ("read", true)] {
        let world = world(level, false).await;
        let own = format!("/providers/Microsoft.ProcessSimple/environments/{ENVIRONMENT}/flows");
        answer(&world.flow, &own, &[], 200, json!({"value": []})).await;
        let rows = json!({"value": [flow(OTHER, None, "Contoso Other", "Started")]});
        match answered {
            true => answer(&world.flow, &at("/v2/flows"), &[], 200, rows).await,
            false => answer(&world.flow, &at("/v2/flows"), &[], 403, json!({})).await,
        }
        let told = run(&world, &["doctor", "--env", ENVIRONMENT], 0).await;
        let rows = told["results"].as_array().unwrap();
        let of = |check: &str| rows.iter().find(|row| row["check"] == check).cloned();
        let mine = of("flows").unwrap()["evidence"].to_string();
        assert!(mine.contains("your own flows"), "{mine}");
        let all = of("flows of everybody");
        assert_eq!(all.is_some(), level == "admin-read");
        if let Some(all) = all {
            assert_eq!(all["status"] == "have", answered, "{all}");
        }
    }
}

/// A version that did not ask for the permission stored it.
#[tokio::test]
async fn doctor_tells_an_older_administrative_sign_in_to_sign_in_again() {
    let world = world("admin-read", false).await;
    let config = world.run(&["auth", "status", "--json"]).await;
    let told = document(&config, 0)["results"].clone();
    let id =
        |name: &str| ms_powerautomate_cli::ids::Guid::parse(told[name].as_str().unwrap()).unwrap();
    let key = ms_powerautomate_cli::credential::store_key(
        "public",
        &id("tenant_id"),
        &id("user_id"),
        &id("client_id"),
    );
    let text = ms_powerautomate_cli::secrets::find_value(world.store.as_ref(), &key);
    let mut old: Value = serde_json::from_str(&text.unwrap().unwrap()).unwrap();
    old.as_object_mut().unwrap().remove("administrative");
    ms_powerautomate_cli::secrets::store_value_repairing(
        world.store.as_ref(),
        &key,
        &old.to_string(),
    )
    .unwrap();
    let own = format!("/providers/Microsoft.ProcessSimple/environments/{ENVIRONMENT}/flows");
    answer(&world.flow, &own, &[], 200, json!({"value": []})).await;
    let told = run(&world, &["doctor", "--env", ENVIRONMENT], 0).await;
    let rows = told["results"].as_array().unwrap();
    let all = rows
        .iter()
        .find(|row| row["check"] == "flows of everybody")
        .unwrap();
    assert_eq!(all["status"], "missing");
    assert!(
        all["evidence"].to_string().contains("Sign in again"),
        "{all}"
    );
}

/// Three flows: one that only fails and whose creator left, one that did not
/// run, and one that cannot be read.
async fn to_look_over(database: bool) -> World {
    let world = world("admin-read", database).await;
    let one = |id: &str, title: &str, creator: &str| {
        let mut one = whole(id, None, title);
        one["properties"]["creator"]["objectId"] = json!(creator);
        one
    };
    let run = |number: u32, status: &str| {
        json!({"name": format!("0858400000000000000000000{number:04}CU00"), "properties": {
            "status": status, "startTime": format!("2026-01-01T00:00:{:02}.1234567Z", 59 - number),
        }})
    };
    let mut runs: Vec<Value> = (0..11).map(|number| run(number, "Failed")).collect();
    runs[1] = run(1, "TimedOut");
    runs[2] = run(2, "Succeeded");
    for (id, title, creator, runs) in [
        (OTHER, "Contoso Other", GONE, runs),
        (THIRD, "Contoso Third", PERSON, Vec::new()),
    ] {
        let flow = one(id, title, creator);
        answer(&world.flow, &at(&format!("/flows/{id}")), &[], 200, flow).await;
        let (path, ten) = (at(&format!("/flows/{id}/runs")), [("$top", "10")]);
        answer(&world.flow, &path, &ten, 200, json!({"value": runs})).await;
    }
    answer(
        &world.flow,
        &at(&format!("/flows/{NAME}")),
        &[],
        404,
        json!({}),
    )
    .await;
    world
}

async fn who_they_are(world: &World) {
    let caller = json!({"OrganizationId": ORGANISATION, "UserId": PERSON});
    answer(&world.dataverse, "/api/data/v9.2/WhoAmI", &[], 200, caller).await;
    let users = json!({"value": [{"systemuserid": FLOW, "fullname": "Sam Example",
        "isdisabled": true, "azureactivedirectoryobjectid": GONE}]});
    let mut ids = [GONE, PERSON];
    ids.sort_unstable();
    let ids = ids.map(|id| format!("azureactivedirectoryobjectid eq {id}"));
    let query = [("$filter", &*ids.join(" or "))];
    let path = "/api/data/v9.2/systemusers";
    answer(&world.dataverse, path, &query, 200, users).await;
}

const LOOK: [&str; 4] = ["admin", "flow", "overview", ENVIRONMENT];

#[tokio::test]
async fn an_overview_tells_the_newest_runs_and_whether_the_creator_is_disabled() {
    let world = to_look_over(true).await;
    who_they_are(&world).await;
    let [other, third] = [OTHER, THIRD].map(|id| format!("service:{id}"));
    // The same flow twice is one row.
    let args = [
        &LOOK[..],
        &["--flow", &other, "--flow", &third, "--flow", OTHER],
    ]
    .concat();
    let shown = run(&world, &args, 0).await;
    assert_eq!(column(&shown, "name"), ["Contoso Other", "Contoso Third"]);
    let runs = column(&shown, "recent_runs");
    assert_eq!(runs[0]["last"]["status"], "failed");
    assert_eq!(
        (&runs[0]["read"], &runs[0]["failed"]),
        (&json!(10), &json!(9))
    );
    assert_eq!(runs[0]["more"], true);
    assert_eq!(
        runs[1],
        json!({"last": null, "mixed": false, "read": 0, "failed": 0, "unknown": 0, "more": false, "kept_days": 30})
    );
    assert_eq!(column(&shown, "state"), ["on", "on"]);
    assert_eq!(column(&shown, "triggers")[0], json!(["Recurrence"]));
    let creators = column(&shown, "creator");
    assert_eq!(
        creators[0],
        json!({"name": "Sam Example", "disabled": true})
    );
    assert_eq!(creators[1], json!({"name": null, "disabled": null}));
    assert_eq!(shown["outcome"]["complete"], true);
    let reason = shown["outcome"]["sources"]["dataverse"]["reason"].to_string();
    assert!(reason.contains("of one flow"), "{reason}");

    let text = world.run(&args).await.captured;
    let (table, notes) = (text.stdout.text(), text.stderr.text());
    for told in [
        "2026-01-01T00:00:59Z",
        "9 of 10",
        "none in 30 days",
        "Sam Example",
        "disabled",
    ] {
        assert!(table.contains(told), "{told}: {table}");
    }
    assert!(notes.contains("can still be needed"), "{notes}");
}

#[tokio::test]
async fn an_overview_keeps_what_it_read_and_tells_what_it_did_not() {
    let [other, missing] = [OTHER, NAME].map(|id| format!("service:{id}"));
    let world = to_look_over(false).await;
    let args = [&LOOK[..], &["--flow", &other, "--flow", &missing]].concat();
    let shown = run(&world, &args, 4).await;
    assert_eq!(column(&shown, "reference"), [&*other, &*missing]);
    assert_eq!(column(&shown, "recent_runs")[1], Value::Null);
    let reason = shown["outcome"]["sources"]["flow-service"]["reason"].to_string();
    assert!(reason.contains("one flow was not read"), "{reason}");
    // Without a database nobody can say who the creators are.
    let people = &shown["outcome"]["sources"]["dataverse"]["status"];
    assert_eq!(people, "not-applicable");

    // Where nothing at all was read, that is an error and no table.
    run(&world, &[&LOOK[..], &["--flow", &missing]].concat(), 1).await;

    // The creators are a part of the view, so it is not whole without them.
    let world = to_look_over(true).await;
    answer(
        &world.dataverse,
        "/api/data/v9.2/WhoAmI",
        &[],
        403,
        json!({}),
    )
    .await;
    let shown = run(&world, &[&LOOK[..], &["--flow", &other]].concat(), 4).await;
    assert_eq!(column(&shown, "name"), ["Contoso Other"]);
}

#[tokio::test]
async fn an_overview_needs_a_choice_and_takes_no_name() {
    let world = to_look_over(false).await;
    let named = run(
        &world,
        &[&LOOK[..], &["--flow", "Contoso Other"]].concat(),
        1,
    )
    .await;
    assert!(named.to_string().contains("admin flow list"), "{named}");
    let both = [&LOOK[..], &["--flow", OTHER, "--limit", "1"]].concat();
    for args in [&LOOK[..], &both] {
        assert_eq!(world.run(args).await.outcome.exit_code, 1);
    }
    assert!(sent(&world.flow).await.is_empty());

    let rows = json!({"value": [
        flow(OTHER, None, "Contoso Other", "Started"), flow(THIRD, None, "Contoso Third", "Started"),
    ]});
    answer(&world.flow, &at("/v2/flows"), &[], 200, rows).await;
    let shown = run(&world, &[&LOOK[..], &["--limit", "1"]].concat(), 0).await;
    assert_eq!(column(&shown, "name"), ["Contoso Other"]);
    assert_eq!(shown["outcome"]["limited"], true);
    // The list, the flow and its runs.
    assert_eq!(sent(&world.flow).await.len(), 3);
}

/// One flow whose runs are answered like this.
async fn with_runs(status: u16, runs: Value) -> World {
    let world = world("admin-read", false).await;
    for id in [OTHER, THIRD] {
        let one = whole(id, None, "Contoso Other");
        answer(&world.flow, &at(&format!("/flows/{id}")), &[], 200, one).await;
    }
    let path = |id: &str| at(&format!("/flows/{id}/runs"));
    answer(&world.flow, &path(OTHER), &[], status, runs).await;
    answer(&world.flow, &path(THIRD), &[], 200, json!({"value": []})).await;
    world
}

#[tokio::test]
async fn runs_that_cannot_be_relied_on_are_not_told_as_none_or_as_good() {
    let run_of = |number: u32, second: u32, status: Value| {
        json!({"name": format!("0858400000000000000000000{number:04}CU00"), "properties": {
            "status": status, "startTime": format!("2026-01-01T00:00:{second:02}Z"),
        }})
    };
    let good = || json!("Succeeded");
    let older_first = json!({"value": [run_of(1, 1, good()), run_of(2, 2, good())]});
    let cut = json!({"value": [run_of(1, 2, good())], "nextLink": "https://foreign.contoso.example/more"});
    let args = [&LOOK[..], &["--flow", OTHER, "--flow", THIRD]].concat();
    let mut undated = json!({"value": [run_of(1, 2, good()), run_of(2, 1, good())]});
    undated["value"][0]["properties"]["startTime"] = Value::Null;
    let mut malformed = json!({"value": [run_of(1, 2, good()), run_of(2, 1, good())]});
    malformed["value"][1]["properties"]["startTime"] = json!("contoso");
    for (status, runs) in [
        (403, json!({})),
        (200, older_first),
        (200, cut),
        (200, undated),
        (200, malformed),
    ] {
        let world = with_runs(status, runs).await;
        let shown = run(&world, &args, 4).await;
        // The flow itself was read.
        assert_eq!(column(&shown, "state"), ["on", "on"]);
        assert_eq!(column(&shown, "recent_runs")[0], Value::Null);
        assert_eq!(column(&shown, "recent_runs")[1]["read"], 0);
        let table = world.run(&args).await.captured.stdout.text();
        assert_eq!(table.matches("none in 30 days").count(), 1, "{table}");
    }
    for word in [Value::Null, json!("Contoso")] {
        let runs = json!({"value": [run_of(2, 2, good()), run_of(1, 1, word)]});
        let world = with_runs(200, runs).await;
        let shown = run(&world, &args, 0).await;
        assert_eq!(column(&shown, "recent_runs")[0]["unknown"], 1);
        let table = world.run(&args).await.captured.stdout.text();
        assert!(table.contains("0 of 2, 1 unknown"), "{table}");
    }
}

/// Seen 2026-12-30: one of several that a trigger started at once came a moment
/// too late in the list.
#[tokio::test]
async fn runs_that_started_together_come_in_any_order() {
    let runs = |all: &[(&str, &str)]| {
        let one = |(number, (start, status)): (usize, &(&str, &str))| {
            json!({"name": format!("0858400000000000000000000{number:04}CU00"), "properties": {
                "status": status, "startTime": format!("2026-01-01T00:00:{start}Z"),
            }})
        };
        let all: Vec<Value> = all.iter().enumerate().map(one).collect();
        json!({"value": all})
    };
    let args = [&LOOK[..], &["--flow", OTHER]].concat();
    let failed = "Failed";
    let good = "Succeeded";
    for (all, last, mixed) in [
        // The second started last.
        (
            vec![("09.1234560", good), ("09.1234567", good), ("01", failed)],
            "2026-01-01T00:00:09.1234567Z",
            false,
        ),
        (
            vec![("09.1234560", failed), ("09.1234567", good)],
            "2026-01-01T00:00:09.1234567Z",
            true,
        ),
        // A whole second is not together.
        (
            vec![("09", good), ("08", failed), ("08.9", failed)],
            "2026-01-01T00:00:09Z",
            true,
        ),
        (
            vec![("09", good), ("08", failed)],
            "2026-01-01T00:00:09Z",
            false,
        ),
    ] {
        let world = with_runs(200, runs(&all)).await;
        let shown = run(&world, &args, 0).await;
        let recent = &column(&shown, "recent_runs")[0];
        assert_eq!(recent["last"]["started_at"], last, "{recent}");
        assert_eq!(recent["mixed"], mixed, "{recent}");
        let text = world.run(&args).await.captured;
        assert_eq!(text.stdout.text().contains(", mixed"), mixed);
        assert_eq!(text.stderr.text().contains("note: mixed"), mixed);
    }
    // The status of one of them is not known.
    let world = with_runs(200, runs(&[("09.1", good), ("09", "Contoso")])).await;
    let shown = run(&world, &args, 0).await;
    assert_eq!(column(&shown, "recent_runs")[0]["mixed"], true);
    let world = with_runs(200, runs(&[("09.1", "Contoso"), ("09", "Other")])).await;
    let shown = run(&world, &args, 0).await;
    assert_eq!(column(&shown, "recent_runs")[0]["mixed"], true);
    // One that was not read can have started together with the last one.
    for (oldest, mixed) in [("08.4", true), ("07", false)] {
        let mut eleven = vec![("09.5", good); 9];
        eleven.extend([(oldest, good), (oldest, failed)]);
        let world = with_runs(200, runs(&eleven)).await;
        let shown = run(&world, &args, 0).await;
        let recent = &column(&shown, "recent_runs")[0];
        assert_eq!(recent["more"], true);
        assert_eq!(recent["mixed"], mixed, "{recent}");
    }
    // Ten at once show no order, so one that was not read can be far newer.
    let mut eleven = vec![("01", good); 10];
    eleven.push(("30", failed));
    let world = with_runs(200, runs(&eleven)).await;
    let shown = run(&world, &args, 4).await;
    assert_eq!(column(&shown, "recent_runs")[0], Value::Null);
    let reason = shown["outcome"].to_string();
    assert!(reason.contains("started together"), "{reason}");
    // Without an eleventh there is nothing else to be the last.
    let world = with_runs(200, runs(&eleven[..10])).await;
    let shown = run(&world, &args, 0).await;
    assert_eq!(column(&shown, "recent_runs")[0]["mixed"], false);
    // Small steps that add up are no small step.
    let steps = runs(&[("01", good), ("01.6", good), ("02.2", good)]);
    let world = with_runs(200, steps).await;
    let shown = run(&world, &args, 4).await;
    assert_eq!(column(&shown, "recent_runs")[0], Value::Null);
}

#[tokio::test]
async fn an_address_from_the_portal_is_of_this_environment_and_is_not_repeated() {
    let world = to_look_over(false).await;
    let address = |environment: &str, flow: &str| {
        let host = "https://make.powerautomate.com";
        format!("{host}/environments/{environment}/flows/{flow}/details?code=contoso-private")
    };
    // Nothing is read for a list that has a flow of somewhere else.
    let elsewhere = address(THIRD, OTHER);
    let args = [&LOOK[..], &["--flow", OTHER, "--flow", &elsewhere]].concat();
    let refused = run(&world, &args, 1).await;
    assert!(
        refused.to_string().contains("another environment"),
        "{refused}"
    );
    assert!(sent(&world.flow).await.is_empty());

    // The one that fails is named without the rest of its address.
    let missing = address(ENVIRONMENT, NAME);
    let args = [&LOOK[..], &["--flow", &missing, "--flow", OTHER]].concat();
    let shown = run(&world, &args, 4).await;
    assert!(!shown.to_string().contains("contoso-private"), "{shown}");
    assert_eq!(column(&shown, "reference")[0], NAME);
}

/// One flow under two of its names is one row, and `doctor` refuses what the command does.
#[tokio::test]
async fn a_flow_that_is_named_twice_is_one_row() {
    let world = world("admin-read", false).await;
    let one = whole(OTHER, Some(FLOW), "Contoso Other");
    answer(&world.flow, &at(&format!("/flows/{FLOW}")), &[], 200, one).await;
    let path = at(&format!("/flows/{FLOW}/runs"));
    answer(&world.flow, &path, &[], 200, json!({"value": []})).await;
    let [service, workflow] = [format!("service:{FLOW}"), format!("workflow:{FLOW}")];
    let args = [&LOOK[..], &["--flow", &service, "--flow", &workflow]].concat();
    let shown = run(&world, &args, 0).await;
    assert_eq!(column(&shown, "name"), ["Contoso Other"]);
    let judged = "admin flow overview contoso --flow Example";
    let refused = run(&world, &["doctor", "--for", judged], 1).await;
    assert!(refused.to_string().contains("service:<id>"), "{refused}");
}

#[tokio::test]
async fn what_the_list_said_of_a_suspended_flow_stays_when_its_record_does_not_say_it() {
    let world = world("admin-read", false).await;
    let mut listed = flow(OTHER, None, "Contoso Other", "Suspended");
    listed["properties"]["flowSuspensionReason"] = json!("Contoso policy");
    let rows = json!({"value": [listed]});
    answer(&world.flow, &at("/v2/flows"), &[], 200, rows).await;
    let one = flow(OTHER, None, "Contoso Other", "Suspended");
    answer(&world.flow, &at(&format!("/flows/{OTHER}")), &[], 200, one).await;
    let path = at(&format!("/flows/{OTHER}/runs"));
    answer(&world.flow, &path, &[], 200, json!({"value": []})).await;
    let shown = run(&world, &[&LOOK[..], &["--limit", "1"]].concat(), 0).await;
    assert_eq!(column(&shown, "suspension_reason"), ["Contoso policy"]);
}

/// Of a list of people that broke off nobody is told, for the rest could name them again.
#[tokio::test]
async fn people_from_a_list_that_broke_off_are_not_told() {
    let world = to_look_over(true).await;
    let caller = json!({"OrganizationId": ORGANISATION, "UserId": PERSON});
    answer(&world.dataverse, "/api/data/v9.2/WhoAmI", &[], 200, caller).await;
    let users = json!({
        "value": [{"systemuserid": FLOW, "fullname": "Sam Example", "isdisabled": true,
            "azureactivedirectoryobjectid": GONE}],
        "@odata.nextLink": "https://foreign.contoso.example/more",
    });
    let path = "/api/data/v9.2/systemusers";
    answer(&world.dataverse, path, &[], 200, users).await;
    let shown = run(&world, &[&LOOK[..], &["--flow", OTHER]].concat(), 4).await;
    let creator = &column(&shown, "creator")[0];
    assert_eq!(creator, &json!({"name": null, "disabled": null}));
    let people = &shown["outcome"]["sources"]["dataverse"]["status"];
    assert_eq!(people, "stopped-early");
    assert_eq!(column(&shown, "recent_runs")[0]["read"], 10);
}

#[tokio::test]
async fn somebody_who_was_not_asked_for_is_not_believed() {
    let world = to_look_over(true).await;
    let caller = json!({"OrganizationId": ORGANISATION, "UserId": PERSON});
    answer(&world.dataverse, "/api/data/v9.2/WhoAmI", &[], 200, caller).await;
    let users = json!({"value": [{"systemuserid": FLOW, "fullname": "Sam Example",
        "isdisabled": true, "azureactivedirectoryobjectid": STRANGER}]});
    let path = "/api/data/v9.2/systemusers";
    answer(&world.dataverse, path, &[], 200, users).await;
    let shown = run(&world, &[&LOOK[..], &["--flow", OTHER]].concat(), 4).await;
    let reason = shown["outcome"]["sources"]["dataverse"]["reason"].to_string();
    assert!(reason.contains("not asked for"), "{reason}");
}

#[tokio::test]
async fn the_note_names_the_service_that_knows_every_account() {
    let world = without_a_row(200).await;
    let users = [(FLOW, GONE), (NAME, PERSON), (THIRD, STRANGER)].map(|(row, id)| {
        json!({"systemuserid": row, "fullname": "Sam Example", "isdisabled": false,
            "azureactivedirectoryobjectid": id})
    });
    let path = "/api/data/v9.2/systemusers";
    answer(&world.dataverse, path, &[], 200, json!({"value": users})).await;
    let reference = format!("service:{OTHER}");
    let shown = world
        .run(&["admin", "flow", "owners", ENVIRONMENT, &reference])
        .await;
    let note = shown.captured.stderr.text();
    assert!(
        note.contains("Dataverse was asked about the people"),
        "{note}"
    );
}
