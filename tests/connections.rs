//! Connections, what a flow uses them for, and who has a flow.

mod support;
#[path = "support/world.rs"]
mod world;

use serde_json::{json, Value};
use world::{answer, document, failure_code, sent, World, ENVIRONMENT, HOST, ORGANISATION, PERSON};

const FLOW: &str = "00000000-0000-4000-8000-00000000004a";
const OWNER: &str = "00000000-0000-4000-8000-0000000000b1";
const TEAM: &str = "00000000-0000-4000-8000-0000000000b2";
const SERVICE: &str = concat!("service", ":00000000-0000-4000-8000-00000000004a");
const ROW: &str = concat!("workflow", ":00000000-0000-4000-8000-00000000004a");
const API: &str = "/providers/Microsoft.PowerApps/apis/shared_office365";

fn table(name: &str) -> String {
    format!("/api/data/v9.2/{name}")
}

fn at(rest: &str) -> String {
    format!("/providers/Microsoft.ProcessSimple/environments/{ENVIRONMENT}/flows/{FLOW}{rest}")
}

async fn at_dataverse(world: &World, name: &str, status: u16, body: Value) {
    answer(&world.dataverse, &table(name), &[], status, body).await;
}

/// A flow that names each connection of `used`, as both services show it.
async fn world(services: &[&str], used: &[(&str, Option<&str>, Option<&str>)]) -> World {
    let world = World::with(services).await;
    let record = json!({
        "id": ENVIRONMENT, "displayName": "Contoso Dev", "type": "Developer",
        "url": format!("https://{HOST}"), "dataverseId": ORGANISATION,
    });
    let environment = format!("/environmentmanagement/environments/{ENVIRONMENT}");
    answer(&world.platform, &environment, &[], 200, record).await;
    let (mut on_service, mut in_dataverse) = (json!({}), json!({}));
    for (key, reference, connection) in used {
        on_service[*key] = json!({
            "connectionName": connection, "connectionReferenceLogicalName": reference, "id": API,
            "source": "Invoker",
        });
        in_dataverse[*key] = json!({
            "connection": {"name": connection, "connectionReferenceLogicalName": reference},
            "api": {"name": "shared_office365"}, "runtimeSource": "invoker",
        });
        if reference.is_some() {
            in_dataverse[*key]["connection"]["name"] = Value::Null;
        }
    }
    let definition = json!({"triggers": {}, "actions": {}});
    let flow = json!({"name": FLOW, "properties": {
        "displayName": "Contoso Flow", "state": "Started", "workflowEntityId": FLOW,
        "definition": definition, "connectionReferences": on_service,
    }});
    answer(&world.flow, &at(""), &[], 200, flow).await;
    let stored =
        json!({"properties": {"definition": definition, "connectionReferences": in_dataverse}});
    let row = json!({
        "workflowid": FLOW, "name": "Contoso Flow", "category": 5, "type": 1, "statecode": 1,
        "modernflowtype": 0, "_ownerid_value": OWNER, "clientdata": stored.to_string(),
    });
    let one = table(&format!("workflows({FLOW})"));
    answer(&world.dataverse, &one, &[], 200, row).await;
    let caller = json!({"OrganizationId": ORGANISATION, "UserId": PERSON});
    answer(&world.dataverse, &table("WhoAmI"), &[], 200, caller).await;
    world
}

const ALL: &[&str] = &["flow-service", "power-platform-api", "dataverse"];

fn connections() -> String {
    format!("/connectivity/environments/{ENVIRONMENT}/connections")
}

fn connection(id: &str, statuses: Value) -> Value {
    json!({"name": id, "properties": {
        "apiId": API, "displayName": "alex@contoso.example", "statuses": statuses,
        "connectionParameters": {"password": "canary-parameter"}, "createdBy": {"id": PERSON},
    }})
}

async fn run(world: &World, args: &[&str], code: i32) -> Value {
    document(&world.run(&[args, &["--json"]].concat()).await, code)
}

fn column(listed: &Value, name: &str) -> Vec<Value> {
    let rows = listed["results"].as_array().unwrap();
    rows.iter().map(|row| row[name].clone()).collect()
}

#[tokio::test]
async fn a_connection_works_only_if_every_part_says_so_and_what_it_was_given_is_not_shown() {
    let world = world(&["power-platform-api"], &[]).await;
    let broken = json!([{"status": "Connected"}, {"status": "Error", "error": {
        "code": "Unauthorized",
        "message": "GET https://contoso.example/a?sig=canary-one failed for canary-one",
    }}]);
    let rows = json!([
        connection("one", json!([{"status": "Connected"}])),
        connection("one", json!([{"status": "Connected"}])),
        connection("two", broken),
        connection("three", json!([])),
        connection("four", json!([{}])),
    ]);
    let body = json!({ "value": rows });
    answer(&world.platform, &connections(), &[], 200, body).await;
    let listed = run(&world, &["connection", "list", ENVIRONMENT], 0).await;
    assert_eq!(column(&listed, "id"), ["one", "two", "three", "four"]);
    let health = ["connected", "not-connected", "unknown", "unknown"];
    assert_eq!(column(&listed, "health"), health);
    // What works comes after what does not, for a person.
    let shown = world.run(&["connection", "list", ENVIRONMENT]).await;
    let shown = shown.captured.stdout.text();
    let at = |text: &str| {
        shown
            .find(text)
            .unwrap_or_else(|| panic!("{text}: {shown}"))
    };
    assert!(at("not-connected") < at("unknown") && at("unknown") < at(" connected"));
    // A program gets the service's order.
    let plain = world
        .run(&[
            "connection",
            "list",
            ENVIRONMENT,
            "--select",
            "connection",
            "--plain",
        ])
        .await;
    assert_eq!(plain.captured.stdout.text(), "one\ntwo\nthree\nfour\n");
    let why = listed["results"][1]["why"].as_str().unwrap();
    assert!(why.contains("https://contoso.example/a"), "{why}");
}

#[tokio::test]
async fn both_services_tell_the_same_of_the_connections_of_a_flow() {
    let used = [
        ("shared_a", Some("contoso_mail"), Some("one")),
        ("shared_b", Some("contoso_none"), None),
        ("shared_c", None, Some("hidden")),
        ("shared_d", Some("contoso_hurt"), Some("two")),
    ];
    let world = world(ALL, &used).await;
    let reference = |number: u32, name: &str, connection: Value| {
        json!({
            "connectionreferenceid": format!("00000000-0000-4000-8000-{number:012}"),
            "connectionreferencelogicalname": name, "connectorid": API, "connectionid": connection,
        })
    };
    let rows = json!([
        reference(1, "contoso_mail", json!("one")),
        reference(2, "contoso_none", Value::Null),
        reference(3, "contoso_hurt", json!("two")),
    ]);
    let body = json!({ "value": rows });
    answer(
        &world.dataverse,
        &table("connectionreferences"),
        &[],
        200,
        body,
    )
    .await;
    let rows = json!([
        connection("ONE", json!([{"status": "Connected"}])),
        connection(
            "two",
            json!([{"status": "Error", "error": {"code": "Unauthorized"}}])
        ),
    ]);
    let body = json!({ "value": rows });
    answer(&world.platform, &connections(), &[], 200, body).await;
    for flow in [SERVICE, ROW] {
        let listed = run(&world, &["flow", "connections", ENVIRONMENT, flow], 0).await;
        assert_eq!(
            column(&listed, "bound"),
            [true, false, true, true],
            "{flow}"
        );
        let health = ["connected", "none", "not-visible", "not-connected"];
        assert_eq!(column(&listed, "health"), health, "{flow}");
        assert_eq!(listed["results"][3]["why"], "Unauthorized");
        assert_eq!(listed["results"][0]["source"], "invoker");
        let ran = world.run(&["flow", "connections", ENVIRONMENT, flow]).await;
        let shown = ran.captured.stdout.text();
        assert!(shown.contains("whoever starts it"), "{shown}");
    }
}

#[tokio::test]
async fn a_reference_that_cannot_be_seen_is_not_told_as_unbound() {
    let used = [("shared_a", Some("contoso_mail"), None)];
    let world = world(ALL, &used).await;
    let body = json!({ "value": [] });
    answer(
        &world.dataverse,
        &table("connectionreferences"),
        &[],
        200,
        body,
    )
    .await;
    let listed = run(&world, &["flow", "connections", ENVIRONMENT, ROW], 0).await;
    assert_eq!(listed["results"][0]["bound"], Value::Null);
    assert_eq!(listed["results"][0]["health"], "unknown");
}

#[tokio::test]
async fn without_the_list_of_connections_their_health_is_unknown_and_the_result_not_whole() {
    let used = [("shared_a", None, Some("one"))];
    let world = world(ALL, &used).await;
    answer(
        &world.platform,
        &connections(),
        &[],
        403,
        json!({"code": "Forbidden"}),
    )
    .await;
    let listed = run(&world, &["flow", "connections", ENVIRONMENT, SERVICE], 4).await;
    assert_eq!(listed["results"][0]["health"], "unknown");
    assert_eq!(listed["results"][0]["bound"], true);
    assert_eq!(listed["outcome"]["reasons"], json!(["source-failed"]));
}

async fn shared(world: &World) {
    let permissions = json!({"value": [
        {"name": PERSON, "properties": {"roleName": "Owner", "principal": {"id": PERSON, "type": "User"}}},
        {"name": "g", "properties": {"roleName": "CanEdit", "principal": {"id": "g", "type": "Group"}}},
    ]});
    answer(&world.flow, &at("/permissions"), &[], 200, permissions).await;
    let shares = json!({"PrincipalAccesses": [{
        "AccessMask": "ReadAccess, WriteAccess", "Principal": {"ownerid": TEAM},
    }]});
    let target = format!("{{\"@odata.id\":\"workflows({FLOW})\"}}");
    let at = table("RetrieveSharedPrincipalsAndAccess(Target=@flow)");
    answer(&world.dataverse, &at, &[("@flow", &target)], 200, shares).await;
    let users = json!({"value": [{
        "systemuserid": OWNER, "fullname": "Alex Example", "isdisabled": true,
        "azureactivedirectoryobjectid": PERSON, "applicationid": null,
    }]});
    answer(&world.dataverse, &table("systemusers"), &[], 200, users).await;
    let filter = format!("teamid eq {TEAM}");
    let teams = json!({"value": [{"teamid": TEAM, "name": "Contoso Team"}]});
    let query = [("$filter", &*filter)];
    answer(&world.dataverse, &table("teams"), &query, 200, teams).await;
}

#[tokio::test]
async fn the_owners_are_those_of_both_services_and_one_person_is_one_row() {
    let world = world(ALL, &[]).await;
    shared(&world).await;
    for flow in [SERVICE, ROW] {
        let listed = run(&world, &["flow", "owners", ENVIRONMENT, flow], 0).await;
        let names = [json!("Alex Example"), Value::Null, json!("Contoso Team")];
        assert_eq!(column(&listed, "name"), names, "{flow}");
        let roles = [json!("Owner"), json!("CanEdit"), Value::Null];
        assert_eq!(column(&listed, "role"), roles);
        assert_eq!(column(&listed, "type"), ["User", "Group", "Team"]);
        // Only Dataverse knows whether an account is disabled.
        let disabled = [json!(true), Value::Null, Value::Null];
        assert_eq!(column(&listed, "disabled"), disabled);
        let seen = json!(["flow-service", "dataverse"]);
        assert_eq!(listed["results"][0]["seen_on"], seen);
        let rights = json!(["ReadAccess", "WriteAccess"]);
        assert_eq!(listed["results"][2]["access"], rights);
    }
}

/// Such an entry names no principal, and the list is whole all the same. One of
/// an unknown shape still stops it.
#[tokio::test]
async fn a_permission_that_is_a_delegation_is_a_row_without_an_id() {
    let delegate = json!({"name": "d", "properties": {"permissionType": "AuthorizationDelegate",
        "roleName": "CanView", "authorizationDelegate": {"id": "contoso-secret-part"}}});
    let owner = json!({"name": PERSON, "properties": {"roleName": "Owner",
        "permissionType": "Principal", "principal": {"id": PERSON, "type": "User"}}});
    let mut broken = delegate.clone();
    broken["properties"]["permissionType"] = json!("Principal");
    let without = |field: &str| {
        let mut one = delegate.clone();
        one["properties"].as_object_mut().unwrap().remove(field);
        one
    };
    let mut nameless = delegate.clone();
    nameless["properties"]["principal"] = json!({"type": "User"});
    for (extra, exit, rows) in [
        (vec![delegate.clone(), delegate.clone()], 0, 3),
        (vec![broken], 4, 1),
        (vec![without("authorizationDelegate")], 4, 1),
        (vec![without("roleName")], 4, 1),
        (vec![nameless], 4, 1),
    ] {
        let world = world(ALL, &[]).await;
        let mut all = vec![owner.clone()];
        all.extend(extra);
        answer(
            &world.flow,
            &at("/permissions"),
            &[],
            200,
            json!({"value": all}),
        )
        .await;
        let none = json!({"PrincipalAccesses": []});
        let shares = table("RetrieveSharedPrincipalsAndAccess(Target=@flow)");
        answer(&world.dataverse, &shares, &[], 200, none).await;
        let users = json!({"value": [{"systemuserid": OWNER, "fullname": "Alex Example",
            "isdisabled": false, "azureactivedirectoryobjectid": PERSON, "applicationid": null}]});
        answer(&world.dataverse, &table("systemusers"), &[], 200, users).await;
        let listed = run(&world, &["flow", "owners", ENVIRONMENT, SERVICE], exit).await;
        assert_eq!(column(&listed, "role").len(), rows, "{listed}");
        assert!(!listed.to_string().contains("contoso-secret-part"));
        if exit == 0 {
            let one = &listed["results"][1];
            assert_eq!(one["type"], "AuthorizationDelegate");
            assert_eq!(one["role"], "CanView");
            assert_eq!(one["ids"]["entra"], Value::Null);
        }
    }
}

/// A flow without a row can stand in an environment that has a database.
#[tokio::test]
async fn why_a_service_does_not_apply_is_told_as_it_is() {
    let world = world(ALL, &[]).await;
    let shown = world
        .run(&["flow", "connections", ENVIRONMENT, SERVICE])
        .await;
    let told = shown.captured.stderr.text() + &shown.captured.stdout.text();
    assert!(!told.contains("has no database"), "{told}");
    let outcome = ms_powerautomate_cli::output::Completeness::of(
        std::collections::BTreeMap::from([(
            "dataverse".to_owned(),
            ms_powerautomate_cli::output::Source {
                status: ms_powerautomate_cli::output::SourceStatus::NotApplicable,
                reason: Some("the flow service states no row".to_owned()),
                pages: None,
                items: None,
                covers: None,
            },
        )]),
        &["dataverse"],
        false,
    )
    .unresolved(2);
    let words = outcome.in_words();
    assert!(
        words.contains(&"dataverse does not apply: the flow service states no row".to_owned()),
        "{words:?}"
    );
    let unresolved = "records that could not be resolved: 2".to_owned();
    assert!(words.contains(&unresolved), "{words:?}");
}

#[tokio::test]
async fn owners_from_one_service_alone_are_not_the_whole() {
    let world = world(&["power-platform-api", "flow-service"], &[]).await;
    shared(&world).await;
    let listed = run(&world, &["flow", "owners", ENVIRONMENT, SERVICE], 4).await;
    assert_eq!(column(&listed, "role"), ["Owner", "CanEdit"]);
    let status = &listed["outcome"]["sources"]["dataverse"]["status"];
    assert_eq!(status, "not-consented");
}

#[tokio::test]
async fn a_known_owner_stays_when_the_shares_cannot_be_read() {
    let world = world(ALL, &[]).await;
    let shares = "RetrieveSharedPrincipalsAndAccess(Target=@flow)";
    at_dataverse(
        &world,
        shares,
        403,
        json!({"error": {"code": "0x80040220"}}),
    )
    .await;
    let users = json!({"value": [{"systemuserid": OWNER, "fullname": "Alex Example"}]});
    at_dataverse(&world, "systemusers", 200, users).await;
    let place = format!("org:{HOST}");
    let listed = run(&world, &["flow", "owners", &place, ROW], 4).await;
    assert_eq!(column(&listed, "name"), ["Alex Example"]);
    assert_eq!(listed["outcome"]["reasons"], json!(["stopped-early"]));
}

#[tokio::test]
async fn a_permission_told_twice_is_one_and_rights_add_up() {
    let world = world(ALL, &[]).await;
    let one = json!({"name": PERSON, "properties": {
        "roleName": "CanEdit", "principal": {"id": PERSON, "type": "User"},
    }});
    let twice = json!({"value": [one, one]});
    answer(&world.flow, &at("/permissions"), &[], 200, twice).await;
    let share = |rights: &str| json!({"AccessMask": rights, "Principal": {"ownerid": OWNER}});
    let told = json!({"PrincipalAccesses": [share("ReadAccess"), share("WriteAccess"), {
        "Principal": {"ownerid": TEAM},
    }]});
    let shares = "RetrieveSharedPrincipalsAndAccess(Target=@flow)";
    at_dataverse(&world, shares, 200, told).await;
    let users = json!({"value": [{
        "systemuserid": OWNER, "fullname": "Alex Example", "azureactivedirectoryobjectid": PERSON,
    }]});
    at_dataverse(&world, "systemusers", 200, users).await;
    let teams = json!({"value": [{"teamid": TEAM, "name": "Contoso Team"}]});
    at_dataverse(&world, "teams", 200, teams).await;
    // A share without its rights is not a whole answer.
    let listed = run(&world, &["flow", "owners", ENVIRONMENT, SERVICE], 4).await;
    assert_eq!(listed["results"].as_array().unwrap().len(), 2);
    assert_eq!(listed["results"][0]["role"], "Owner");
    let rights = json!(["ReadAccess", "WriteAccess"]);
    assert_eq!(listed["results"][0]["access"], rights);
}

#[tokio::test]
async fn a_definition_whose_connections_cannot_be_read_does_not_say_that_there_are_none() {
    for (named, code) in [(json!([]), 1), (json!({"a": "text"}), 4), (Value::Null, 0)] {
        let world = world(ALL, &[]).await;
        let stored = json!({"properties": {
            "definition": {"triggers": {}, "actions": {}}, "connectionReferences": named,
        }});
        let row = json!({
            "workflowid": FLOW, "name": "Contoso Flow", "category": 5, "type": 1, "statecode": 1,
            "clientdata": stored.to_string(),
        });
        world.dataverse.reset().await;
        at_dataverse(&world, &format!("workflows({FLOW})"), 200, row).await;
        let caller = json!({"OrganizationId": ORGANISATION, "UserId": PERSON});
        at_dataverse(&world, "WhoAmI", 200, caller).await;
        let args = ["flow", "connections", ENVIRONMENT, ROW];
        if code == 1 {
            let ran = world.run(&[&args[..], &["--json"]].concat()).await;
            failure_code(&ran);
        } else {
            let listed = run(&world, &args, code).await;
            assert_eq!(listed["results"], json!([]), "{named}");
        }
    }
}

#[tokio::test]
async fn somebody_whom_dataverse_does_not_name_leaves_the_list_open() {
    let world = world(ALL, &[]).await;
    let shares = "RetrieveSharedPrincipalsAndAccess(Target=@flow)";
    at_dataverse(&world, shares, 200, json!({"PrincipalAccesses": []})).await;
    at_dataverse(&world, "systemusers", 200, json!({"value": []})).await;
    at_dataverse(&world, "teams", 200, json!({"value": []})).await;
    let place = format!("org:{HOST}");
    let listed = run(&world, &["flow", "owners", &place, ROW], 4).await;
    assert_eq!(listed["results"][0]["ids"]["dataverse"], OWNER);
}

#[tokio::test]
async fn connections_are_not_asked_of_an_organisation() {
    let world = World::with(&[]).await;
    let place = format!("org:{HOST}");
    let ran = world.run(&["connection", "list", &place, "--json"]).await;
    let told = document(&ran, 1)["error"]["message"].to_string();
    let words = format!("connection list {place}");
    let ran = world.run(&["doctor", "--for", &words, "--json"]).await;
    let doctor = document(&ran, 1)["error"]["message"].to_string();
    assert_eq!(told, doctor);
}

#[tokio::test]
async fn a_list_of_connections_needs_the_power_platform_api() {
    let world = world(&["flow-service", "dataverse"], &[]).await;
    let args = ["connection", "list", ENVIRONMENT, "--json"];
    assert_eq!(failure_code(&world.run(&args).await), "SignInNeeded");
    assert!(sent(&world.flow).await.is_empty());
}
