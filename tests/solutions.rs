//! Solutions, connection references and environment variables, from Dataverse.

mod support;
#[path = "support/world.rs"]
mod world;

use serde_json::{json, Value};
use world::{answer, document, failure_code, sent, World, ENVIRONMENT, HOST, ORGANISATION, PERSON};

const SOLUTION: &str = "00000000-0000-4000-8000-0000000000a1";
const TWIN: &str = "00000000-0000-4000-8000-0000000000a2";

fn table(name: &str) -> String {
    format!("/api/data/v9.2/{name}")
}

fn flow_id(number: usize) -> String {
    format!("00000000-0000-4000-8000-{number:012x}")
}

/// Signed in to what these commands need, and to nothing else.
async fn world() -> World {
    let world = World::with(&["power-platform-api", "dataverse"]).await;
    let record = json!({
        "id": ENVIRONMENT, "displayName": "Contoso Dev", "type": "Developer",
        "url": format!("https://{HOST}"), "dataverseId": ORGANISATION,
    });
    let at = format!("/environmentmanagement/environments/{ENVIRONMENT}");
    answer(&world.platform, &at, &[], 200, record).await;
    let caller = json!({"OrganizationId": ORGANISATION, "UserId": PERSON});
    answer(&world.dataverse, &table("WhoAmI"), &[], 200, caller).await;
    let one = |id: &str, name: &str, title: &str| {
        json!({
            "solutionid": id, "uniquename": name, "friendlyname": title, "version": "1.0.0.0",
            "ismanaged": false, "installedon": "2026-01-01T00:00:00Z",
        })
    };
    let rows = json!([
        one(SOLUTION, "contoso_core", "Contoso Core"),
        one(TWIN, "contoso_more", "Same Title"),
        one(&flow_id(0xa3), "contoso_most", "Same Title"),
    ]);
    list(&world, "solutions", rows).await;
    world
}

async fn list(world: &World, name: &str, rows: Value) {
    answer(
        &world.dataverse,
        &table(name),
        &[],
        200,
        json!({ "value": rows }),
    )
    .await;
}

async fn run(world: &World, args: &[&str], code: i32) -> Value {
    document(&world.run(&[args, &["--json"]].concat()).await, code)
}

fn row(id: &str, category: u32) -> Value {
    json!({"workflowid": id, "name": format!("Flow {id}"), "category": category, "type": 1, "statecode": 1})
}

#[tokio::test]
async fn r33_the_flows_of_a_solution_are_its_parts_asked_for_in_chunks() {
    let world = world().await;
    // One is there twice, one is a business rule, and one cannot be read.
    let mut parts: Vec<Value> = (1..=30).map(|n| json!({"objectid": flow_id(n)})).collect();
    parts.push(json!({"objectid": flow_id(1)}));
    list(&world, "solutioncomponents", json!(parts)).await;
    let filter = |ids: std::ops::RangeInclusive<usize>| {
        let each: Vec<String> = ids
            .map(|n| format!("workflowid eq {}", flow_id(n)))
            .collect();
        each.join(" or ")
    };
    let first: Vec<Value> = (1..=25).map(|n| row(&flow_id(n), 5)).collect();
    let mut second: Vec<Value> = (26..=28).map(|n| row(&flow_id(n), 5)).collect();
    second.push(row(&flow_id(29), 2));
    for (ids, rows) in [(filter(1..=25), first), (filter(26..=30), second)] {
        let query = [("$filter", &*ids)];
        let body = json!({ "value": rows });
        answer(&world.dataverse, &table("workflows"), &query, 200, body).await;
    }
    let args = ["solution", "flows", ENVIRONMENT, "contoso_core"];
    let listed = run(&world, &args, 4).await;
    assert_eq!(listed["results"].as_array().unwrap().len(), 28);
    assert_eq!(listed["outcome"]["unresolved"], 1);
    assert_eq!(listed["outcome"]["sources"]["dataverse"]["items"], 28);
    assert_eq!(listed["outcome"]["complete"], false);
    let asked = sent(&world.dataverse).await;
    let parts = asked
        .iter()
        .find(|one| one.url.path().ends_with("solutioncomponents"));
    let query: Vec<_> = parts.unwrap().url.query_pairs().collect();
    let filter = format!("componenttype eq 29 and _solutionid_value eq {SOLUTION}");
    assert!(query
        .iter()
        .any(|(name, value)| name == "$filter" && *value == filter));
}

#[tokio::test]
async fn a_solution_is_found_by_its_id_its_name_or_a_title_that_is_the_only_one() {
    let world = world().await;
    list(&world, "solutioncomponents", json!([])).await;
    for wanted in ["contoso_core", "CONTOSO_CORE", "Contoso Core", SOLUTION] {
        let listed = run(&world, &["solution", "flows", ENVIRONMENT, wanted], 0).await;
        assert_eq!(listed["results"], json!([]));
    }
    for (wanted, told) in [
        ("Same Title", "contoso_more, contoso_most"),
        ("contoso", "no such solution"),
    ] {
        let refused = run(&world, &["solution", "flows", ENVIRONMENT, wanted], 1).await;
        let message = refused["error"]["message"].as_str().unwrap();
        assert!(message.contains(told), "{message}");
    }
    let before = sent(&world.dataverse).await.len();
    run(&world, &["solution", "flows", ENVIRONMENT, " "], 1).await;
    assert_eq!(sent(&world.dataverse).await.len(), before);
    // Nothing is asked about a solution that was not found.
    let asked = sent(&world.dataverse).await;
    let parts = asked
        .iter()
        .filter(|one| one.url.path().ends_with("solutioncomponents"));
    assert_eq!(parts.count(), 4);
}

#[tokio::test]
async fn a_reference_says_whether_it_is_bound() {
    let world = world().await;
    let one = |number: usize, name: &str, connection: Value| {
        json!({
            "connectionreferenceid": flow_id(number), "connectionreferencelogicalname": name,
            "connectorid": "/providers/Microsoft.PowerApps/apis/shared_office365",
            "connectionid": connection, "statecode": 0, "ismanaged": false,
        })
    };
    let rows = json!([
        one(1, "contoso_mail", json!("shared-office365-1")),
        one(2, "contoso_none", Value::Null),
        one(3, "contoso_empty", json!("")),
    ]);
    list(&world, "connectionreferences", rows).await;
    let listed = run(&world, &["connref", "list", ENVIRONMENT], 0).await;
    let bound: Vec<&Value> = listed["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| &one["bound"])
        .collect();
    assert_eq!(bound, [true, false, false]);
}

/// A default and a value: one secret in each, and nowhere in the output.
#[tokio::test]
async fn r34_the_value_of_a_variable_is_shown_only_when_asked_for() {
    let world = world().await;
    let one = |number: usize, name: &str, kind: u32, default: Value| {
        json!({
            "environmentvariabledefinitionid": flow_id(number), "schemaname": name, "type": kind,
            "defaultvalue": default, "ismanaged": false,
        })
    };
    let rows = json!([
        one(1, "contoso_both", 100_000_000, json!("the default")),
        one(2, "contoso_default", 100_000_001, json!("42")),
        one(3, "contoso_none", 100_000_005, Value::Null),
        one(4, "contoso_new", 100_000_099, Value::Null),
    ]);
    list(&world, "environmentvariabledefinitions", rows).await;
    let values = json!([
        {"_environmentvariabledefinitionid_value": flow_id(1), "value": "the value"},
    ]);
    list(&world, "environmentvariablevalues", values).await;
    let args = ["envvar", "list", ENVIRONMENT];
    let folder = tempfile::tempdir().unwrap();
    let traces = folder.path().join("traces");
    let trace = ["--trace", traces.to_str().unwrap()];
    let hidden = run(&world, &[&args[..], &trace].concat(), 0).await;
    let column = |name: &str| -> Vec<Value> {
        let rows = hidden["results"].as_array().unwrap();
        rows.iter().map(|one| one[name].clone()).collect()
    };
    assert_eq!(column("set_by"), ["environment", "default", "none", "none"]);
    assert_eq!(column("type"), ["string", "number", "secret", "unknown"]);
    assert!(column("value")
        .iter()
        .chain(&column("default"))
        .all(Value::is_null));
    let mut told = hidden.to_string();
    for file in std::fs::read_dir(&traces).unwrap() {
        told.push_str(&std::fs::read_to_string(file.unwrap().path()).unwrap());
    }
    for value in ["the default", "the value", "42\""] {
        assert!(!told.contains(value), "{told}");
    }
    let shown = run(&world, &[&args[..], &["--show-values"]].concat(), 0).await;
    assert_eq!(shown["results"][0]["value"], "the value");
    assert_eq!(shown["results"][0]["default"], "the default");
    assert_eq!(shown["results"][1]["value"], Value::Null);
}

#[tokio::test]
async fn values_that_cannot_be_read_are_not_told_as_unset() {
    let world = world().await;
    let one = json!({
        "environmentvariabledefinitionid": flow_id(1), "schemaname": "contoso_one", "defaultvalue": "7",
    });
    // Two pages can have the same row.
    let rows = json!([one, one]);
    list(&world, "environmentvariabledefinitions", rows).await;
    let at = table("environmentvariablevalues");
    let refusal = json!({"error": {"code": "0x80040220"}});
    answer(&world.dataverse, &at, &[], 403, refusal).await;
    let listed = run(&world, &["envvar", "list", ENVIRONMENT, "--show-values"], 4).await;
    assert_eq!(listed["results"].as_array().unwrap().len(), 1);
    assert_eq!(listed["results"][0]["set_by"], "unknown");
    assert_eq!(listed["outcome"]["reasons"], json!(["stopped-early"]));
}

#[tokio::test]
async fn a_failed_chunk_keeps_the_flows_before_it_and_an_unknown_kind_is_unresolved() {
    let world = world().await;
    let parts: Vec<Value> = (1..=26).map(|n| json!({"objectid": flow_id(n)})).collect();
    list(&world, "solutioncomponents", json!(parts)).await;
    let last = format!("workflowid eq {}", flow_id(26));
    let query = [("$filter", &*last)];
    let refusal = json!({"error": {"code": "0x80040220"}});
    answer(&world.dataverse, &table("workflows"), &query, 403, refusal).await;
    let mut rows: Vec<Value> = (1..=25).map(|n| row(&flow_id(n), 5)).collect();
    rows[0].as_object_mut().unwrap().remove("category");
    let first: Vec<String> = (1..=25)
        .map(|n| format!("workflowid eq {}", flow_id(n)))
        .collect();
    let first = first.join(" or ");
    let query = [("$filter", &*first)];
    let body = json!({ "value": rows });
    answer(&world.dataverse, &table("workflows"), &query, 200, body).await;
    let args = ["solution", "flows", ENVIRONMENT, "contoso_core"];
    let listed = run(&world, &args, 4).await;
    assert_eq!(listed["results"].as_array().unwrap().len(), 24);
    // Of the one in the failed chunk, nobody knows.
    assert_eq!(listed["outcome"]["unresolved"], 1);
    let reasons = json!(["stopped-early", "unresolved"]);
    assert_eq!(listed["outcome"]["reasons"], reasons);
}

#[tokio::test]
async fn without_dataverse_nothing_is_sent() {
    let world = World::with(&["power-platform-api", "flow-service"]).await;
    for args in [
        &["solution", "list", ENVIRONMENT][..],
        &["solution", "flows", ENVIRONMENT, "contoso_core"],
        &["connref", "list", ENVIRONMENT],
        &["envvar", "list", ENVIRONMENT],
    ] {
        assert_eq!(
            failure_code(&world.run(&[args, &["--json"]].concat()).await),
            "SignInNeeded"
        );
    }
    assert!(sent(&world.platform).await.is_empty() && sent(&world.flow).await.is_empty());
}
