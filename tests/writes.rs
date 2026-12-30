//! Commands that change a flow, whole, against mock services: what is asked,
//! what is shown, what is sent, and when nothing is.

mod support;
#[path = "support/world.rs"]
mod world;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use ms_powerautomate_cli::env::{ManualInterrupt, ScriptedInput};
use serde_json::{json, Value};
use wiremock::matchers::{any, method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};
use world::{answer, document, sent, World, ENVIRONMENT, HOST, ORGANISATION, PERSON, TENANT};

const FLOW: &str = "00000000-0000-4000-8000-00000000004a";
const OTHER: &str = "00000000-0000-4000-8000-00000000004b";
const ALL: [&str; 3] = ["flow-service", "power-platform-api", "dataverse"];
const RUN: [&str; 4] = ["flow", "disable", ENVIRONMENT, FLOW];

fn row_path() -> String {
    format!("/api/data/v9.2/workflows({FLOW})")
}

fn flow_path() -> String {
    format!("/providers/Microsoft.ProcessSimple/environments/{ENVIRONMENT}/flows/{FLOW}")
}

/// A flow in Dataverse. The version and the state say how far a test got.
/// The caller as Dataverse knows them. Entra has another id for the same person.
const USER: &str = "00000000-0000-4000-8000-0000000000d7";

fn row(state: i64, version: u32) -> Value {
    json!({
        "@odata.etag": format!("W/\"{version}\""), "workflowid": FLOW, "workflowidunique": OTHER,
        "resourceid": null, "name": "Alpha", "category": 5, "type": 1, "statecode": state,
        "statuscode": state + 1, "ismanaged": false, "modernflowtype": 0,
        "createdon": "2026-01-01T00:00:00Z", "modifiedon": "2026-01-02T00:00:00Z",
        "_ownerid_value": USER, "clientdata": "{\"properties\":{\"definition\":{}}}",
    })
}

/// A flow that no database holds.
fn record(state: &str) -> Value {
    json!({"name": FLOW, "properties": {
        "displayName": "Alpha", "state": state, "flowSuspensionReason": "None",
        "createdTime": "2026-01-01T00:00:00Z", "lastModifiedTime": "2026-01-02T00:00:00Z",
        "definition": {"triggers": {}}, "creator": {"objectId": PERSON}, "isManaged": false,
    }})
}

async fn environment(world: &World, database: bool) {
    let mut record = json!({"id": ENVIRONMENT, "displayName": "Contoso Dev"});
    if database {
        record["url"] = json!(format!("https://{HOST}"));
        record["dataverseId"] = json!(ORGANISATION);
    }
    let at = format!("/environmentmanagement/environments/{ENVIRONMENT}");
    answer(&world.platform, &at, &[], 200, record).await;
    let caller = json!({"OrganizationId": ORGANISATION, "UserId": USER});
    answer(&world.dataverse, "/api/data/v9.2/WhoAmI", &[], 200, caller).await;
    // Unless a test says otherwise, no run is going.
    Mock::given(method("GET"))
        .and(path(format!("{}/runs", flow_path())))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"value": []})))
        .with_priority(6)
        .mount(&world.flow)
        .await;
    if database {
        // Unless a test says otherwise, the id is a row's alone.
        let body = json!({"error": {"code": "FlowNotFound", "message": "no"}});
        let missing = ResponseTemplate::new(404).set_body_json(body);
        Mock::given(method("GET"))
            .and(path(flow_path()))
            .respond_with(missing)
            .with_priority(6)
            .mount(&world.flow)
            .await;
    }
}

/// Reads of `at` get these answers in turn, and the last one for ever.
async fn reads(server: &MockServer, at: &str, answers: Vec<Option<Value>>) {
    let count = AtomicUsize::new(0);
    let next = move |_: &Request| {
        let turn = count.fetch_add(1, Ordering::SeqCst).min(answers.len() - 1);
        match &answers[turn] {
            Some(record) => ResponseTemplate::new(200).set_body_json(record),
            None => ResponseTemplate::new(404),
        }
    };
    Mock::given(method("GET"))
        .and(path(at))
        .respond_with(next)
        .mount(server)
        .await;
}

async fn takes(server: &MockServer, verb: &str, at: &str, response: ResponseTemplate) {
    Mock::given(method(verb))
        .and(path(at))
        .respond_with(response)
        .mount(server)
        .await;
}

async fn changes(server: &MockServer) -> Vec<Request> {
    let mut all = sent(server).await;
    all.retain(|request| request.method.as_str() != "GET");
    all
}

/// The flow is found and read again before each plan, so a plan costs two
/// reads and an approved change four.
const BEFORE: usize = 4;

/// The row as it is through both plans, then these answers.
async fn with_row(after: Vec<Option<Value>>, response: ResponseTemplate) -> World {
    let world = World::at_level(&ALL, "write").await;
    environment(&world, true).await;
    let mut all = vec![Some(row(1, 7)); BEFORE];
    all.extend(after);
    reads(&world.dataverse, &row_path(), all).await;
    takes(&world.dataverse, "PATCH", &row_path(), response).await;
    world
}

async fn yes(world: &World, more: &[&str], code: i32) -> Value {
    let args = [&RUN[..], &["--yes", "--json"], more].concat();
    document(&world.run(&args).await, code)
}

fn refusal() -> ResponseTemplate {
    let body = json!({"error": {"code": "0x80040220", "message": "no privilege"}});
    ResponseTemplate::new(403).set_body_json(body)
}

#[tokio::test]
async fn w01_a_row_is_turned_off_by_one_conditional_request() {
    let world = with_row(vec![Some(row(0, 8))], ResponseTemplate::new(204)).await;
    let told = yes(&world, &[], 0).await["results"].clone();
    assert_eq!(told["write"], "applied");
    assert_eq!(told["delivered"], "yes");
    assert_eq!(told["read"], "as-intended");
    let made = changes(&world.dataverse).await;
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].headers["if-match"], "W/\"7\"");
    let body: Value = serde_json::from_slice(&made[0].body).unwrap();
    assert_eq!(body, json!({"statecode": 0, "statuscode": 1}));
    assert_eq!(told["plan"]["body"], body);
    assert_eq!(told["plan"]["if_match"], "W/\"7\"");
    assert!(changes(&world.flow).await.is_empty());
}

#[tokio::test]
async fn w02_the_flow_service_is_used_only_where_there_is_no_database() {
    let world = World::at_level(&ALL, "write").await;
    environment(&world, false).await;
    let mut all = vec![Some(record("Started")); BEFORE];
    all.push(Some(record("Stopped")));
    reads(&world.flow, &flow_path(), all).await;
    let stop = format!("{}/stop", flow_path());
    takes(&world.flow, "POST", &stop, ResponseTemplate::new(200)).await;
    let told = yes(&world, &[], 0).await["results"].clone();
    assert_eq!(told["write"], "applied");
    let warnings = told["plan"]["warnings"].to_string();
    assert!(warnings.contains("carries no precondition"), "{warnings}");
    let made = changes(&world.flow).await;
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].url.path(), stop);
    assert!(made[0].body.is_empty());

    // It states a row, where there is said to be no database.
    let world = World::at_level(&ALL, "write").await;
    environment(&world, false).await;
    let mut linked = record("Started");
    linked["properties"]["workflowEntityId"] = json!(FLOW);
    reads(&world.flow, &flow_path(), vec![Some(linked)]).await;
    yes(&world, &[], 1).await;
    assert!(changes(&world.flow).await.is_empty());

    // A row that cannot be read is not a flow without one.
    let world = World::at_level(&ALL, "write").await;
    environment(&world, true).await;
    reads(&world.dataverse, &row_path(), vec![None]).await;
    yes(&world, &[], 1).await;
    assert!(changes(&world.flow).await.is_empty());
}

/// A record of the flow service that names a row.
fn linked(row: &str) -> Value {
    let mut linked = record("Started");
    linked["properties"]["workflowEntityId"] = json!(row);
    linked
}

/// What `flow get` refuses or finds, a change refuses or finds.
#[tokio::test]
async fn w22_a_reference_means_what_it_means_to_a_read() {
    // The id is of one flow here and of another there.
    let world = with_row(vec![], ResponseTemplate::new(204)).await;
    reads(&world.flow, &flow_path(), vec![Some(linked(OTHER))]).await;
    let get = world
        .run(&["flow", "get", ENVIRONMENT, FLOW, "--json"])
        .await;
    document(&get, 1);
    yes(&world, &[], 1).await;
    assert!(changes(&world.dataverse).await.is_empty());

    // The flow service did not say.
    let world = with_row(vec![], ResponseTemplate::new(204)).await;
    let failed = ResponseTemplate::new(403);
    takes(&world.flow, "GET", &flow_path(), failed).await;
    yes(&world, &[], 1).await;
    assert!(changes(&world.dataverse).await.is_empty());

    // It says that they are one.
    let world = with_row(vec![Some(row(0, 8))], ResponseTemplate::new(204)).await;
    reads(&world.flow, &flow_path(), vec![Some(linked(FLOW))]).await;
    yes(&world, &[], 0).await;

    // A name is looked for where `flow get` looks: the flow that the flow
    // service calls so, and not the row that Dataverse does.
    let world = with_row(vec![Some(row(0, 8))], ResponseTemplate::new(204)).await;
    let all = flow_path().replace(&format!("/{FLOW}"), "");
    let list = json!({"value": [linked(FLOW)]});
    answer(&world.flow, &all, &[], 200, list).await;
    let run = world
        .run(&["flow", "disable", ENVIRONMENT, "Alpha", "--yes", "--json"])
        .await;
    assert_eq!(document(&run, 0)["results"]["write"], "applied");
    assert_eq!(changes(&world.dataverse).await[0].url.path(), row_path());
    let listed = sent(&world.dataverse).await;
    assert!(listed
        .iter()
        .all(|request| request.url.path() != "/api/data/v9.2/workflows"));
}

#[tokio::test]
async fn w23_only_the_callers_own_flow_is_changed() {
    // The id that Entra gives the caller owns nothing in Dataverse.
    for owner in [OTHER, PERSON] {
        let world = World::at_level(&ALL, "write").await;
        environment(&world, true).await;
        let mut other = row(1, 7);
        other["_ownerid_value"] = json!(owner);
        reads(&world.dataverse, &row_path(), vec![Some(other)]).await;
        let told = yes(&world, &[], 1).await;
        assert_eq!(told["error"]["code"], "NotSent");
        assert!(changes(&world.dataverse).await.is_empty());
    }

    // The owner counts, where the record names one beside the creator.
    let mut created = record("Started");
    created["properties"]["creator"]["objectId"] = json!(OTHER);
    let mut owned = record("Started");
    owned["properties"]["owningUser"] = json!({"azureActiveDirectoryObjectId": OTHER});
    // An owner that cannot be read is not the creator.
    let mut unread = record("Started");
    unread["properties"]["owningUser"] = json!({"id": OTHER});
    for other in [created, owned, unread] {
        let world = World::at_level(&ALL, "write").await;
        environment(&world, false).await;
        reads(&world.flow, &flow_path(), vec![Some(other)]).await;
        yes(&world, &[], 1).await;
        assert!(changes(&world.flow).await.is_empty());
    }
}

/// The route without a precondition, where the reads are all there is.
#[tokio::test]
async fn w24_the_flow_service_is_not_asked_on_thin_evidence() {
    let set = |at: &str, value: Value| {
        let mut other = record("Started");
        other["properties"][at] = value;
        other
    };
    for (what, thin) in [
        ("time", set("lastModifiedTime", Value::Null)),
        ("definition", set("definition", Value::Null)),
        ("owner", set("creator", Value::Null)),
        ("managed", set("isManaged", Value::Null)),
        ("state", set("state", json!("Suspended"))),
    ] {
        let world = World::at_level(&ALL, "write").await;
        environment(&world, false).await;
        reads(&world.flow, &flow_path(), vec![Some(thin)]).await;
        yes(&world, &[], 1).await;
        assert!(changes(&world.flow).await.is_empty(), "{what}");
    }
    // A field that this version does not know is a change too.
    for name in [
        "somethingNew",
        "customLicensePolicy",
        "throttleConfiguration",
    ] {
        let world = World::at_level(&ALL, "write").await;
        environment(&world, false).await;
        let old = Some(record("Started"));
        let new = Some(set(name, json!("another")));
        reads(&world.flow, &flow_path(), vec![old.clone(), old, new]).await;
        let told = yes(&world, &[], 1).await;
        assert_eq!(told["error"]["code"], "PlanChanged", "{name}");
    }

    // Its answer counts only when it is empty or an object without an error.
    for body in ["<html>sign in</html>", "{\"error\":", "[]"] {
        let world = World::at_level(&ALL, "write").await;
        environment(&world, false).await;
        reads(&world.flow, &flow_path(), vec![Some(record("Started"))]).await;
        let stop = format!("{}/stop", flow_path());
        let odd = ResponseTemplate::new(200).set_body_string(body);
        takes(&world.flow, "POST", &stop, odd).await;
        let told = yes(&world, &[], 4).await;
        assert_eq!(told["results"]["write"], "unknown", "{body}");
        assert_eq!(told["outcome"]["complete"], false);
    }
}

#[tokio::test]
async fn w03_a_person_sees_the_plan_and_only_yes_approves_it() {
    for (answers, code, count) in [
        (&["y"][..], 0, 1),
        (&["n"], 3, 0),
        (&[""], 3, 0),
        (&[], 3, 0),
    ] {
        let world = with_row(vec![Some(row(0, 8))], ResponseTemplate::new(204)).await;
        let input = Arc::new(ScriptedInput::new(answers));
        let run = world
            .run_with(&RUN, |env| {
                (env.stdin_is_terminal, env.stderr_is_terminal) = (true, true);
                env.input = input.clone();
            })
            .await;
        assert_eq!(run.outcome.exit_code, code);
        assert_eq!(input.reads(), 1);
        assert_eq!(changes(&world.dataverse).await.len(), count);
        let shown = run.captured.stderr.text();
        for text in [
            "Turns off \"Alpha\"",
            "alex@contoso.example",
            FLOW,
            ORGANISATION,
            "PATCH https://",
            "W/\"7\"",
            "Apply? [y/N]",
        ] {
            assert!(shown.contains(text), "{text}: {shown}");
        }
    }
    // Both streams must be a terminal: a "y" from a pipe is no answer.
    for terminals in [(true, false), (false, true)] {
        let world = with_row(vec![], ResponseTemplate::new(204)).await;
        let run = world
            .run_with(&RUN, |env| {
                (env.stdin_is_terminal, env.stderr_is_terminal) = terminals;
                env.input = Arc::new(ScriptedInput::new(&["y"]));
            })
            .await;
        assert_eq!(run.outcome.exit_code, 3);
        assert!(changes(&world.dataverse).await.is_empty());
    }
}

#[tokio::test]
async fn w04_without_approval_nothing_is_sent_and_no_flag_hides_it() {
    let world = with_row(vec![], ResponseTemplate::new(204)).await;
    let run = world
        .run(&[&RUN[..], &["--json", "--results-only"]].concat())
        .await;
    let told = document(&run, 3);
    assert_eq!(told["error"]["code"], "ConfirmationRequired");
    assert_eq!(told["results"]["write"], "not_sent");
    assert!(changes(&world.dataverse).await.is_empty());

    // With --no-input nobody is asked, though somebody is there.
    let input = Arc::new(ScriptedInput::new(&["y"]));
    let run = world
        .run_with(&[&RUN[..], &["--no-input"]].concat(), |env| {
            (env.stdin_is_terminal, env.stderr_is_terminal) = (true, true);
            env.input = input.clone();
        })
        .await;
    assert_eq!(run.outcome.exit_code, 3);
    assert_eq!(input.reads(), 0);
    assert!(changes(&world.dataverse).await.is_empty());
}

#[tokio::test]
async fn w05_a_digest_approves_one_plan_and_no_other() {
    let world = with_row(vec![], ResponseTemplate::new(204)).await;
    let told = document(
        &world
            .run(&[&RUN[..], &["--dry-run", "--yes", "--no-write", "--json"]].concat())
            .await,
        0,
    );
    assert_eq!(told["results"]["write"], "planned");
    assert!(changes(&world.dataverse).await.is_empty());
    let digest = told["results"]["plan"]["digest"].as_str().unwrap();

    let world = with_row(vec![Some(row(0, 8))], ResponseTemplate::new(204)).await;
    yes(&world, &["--expect-digest", digest], 0).await;
    assert_eq!(changes(&world.dataverse).await.len(), 1);

    let world = with_row(vec![], ResponseTemplate::new(204)).await;
    let told = yes(&world, &["--expect-digest", &"0".repeat(64)], 1).await;
    assert_eq!(told["error"]["code"], "DigestMismatch");
    assert_eq!(told["results"]["write"], "not_sent");
    assert!(changes(&world.dataverse).await.is_empty());

    // It is another plan as soon as anything stored is different.
    for (key, value) in [
        ("@odata.etag", json!("W/\"8\"")),
        (
            "clientdata",
            json!("{\"properties\":{\"definition\":{\"a\":1}}}"),
        ),
        ("name", json!("Beta")),
        ("ismanaged", json!(true)),
    ] {
        let world = World::at_level(&ALL, "write").await;
        environment(&world, true).await;
        let mut changed = row(1, 7);
        changed[key] = value;
        reads(&world.dataverse, &row_path(), vec![Some(changed)]).await;
        let told = yes(&world, &["--expect-digest", digest], 1).await;
        assert_eq!(told["error"]["code"], "DigestMismatch", "{key}");
    }
}

#[tokio::test]
async fn w06_a_flow_that_changes_after_the_approval_is_left_alone() {
    let world = World::at_level(&ALL, "write").await;
    environment(&world, true).await;
    let (old, new) = (Some(row(1, 7)), Some(row(1, 8)));
    reads(&world.dataverse, &row_path(), vec![old.clone(), old, new]).await;
    let told = yes(&world, &[], 1).await;
    assert_eq!(told["error"]["code"], "PlanChanged");
    assert!(changes(&world.dataverse).await.is_empty());

    // It changes while a person reads the plan.
    let world = World::at_level(&ALL, "write").await;
    environment(&world, true).await;
    let edited = Arc::new(AtomicUsize::new(0));
    let seen = edited.clone();
    Mock::given(method("GET"))
        .and(path(row_path()))
        .respond_with(move |_: &Request| {
            let version = 7 + u32::try_from(seen.load(Ordering::SeqCst)).unwrap();
            ResponseTemplate::new(200).set_body_json(row(1, version))
        })
        .mount(&world.dataverse)
        .await;
    let run = world
        .run_with(&RUN, |env| {
            (env.stdin_is_terminal, env.stderr_is_terminal) = (true, true);
            env.input = Arc::new(Edits(edited));
        })
        .await;
    assert_eq!(run.outcome.exit_code, 1);
    let told = run.captured.stderr.text();
    assert!(told.contains("PlanChanged"), "{told}");
    // The plan that was shown is not shown again.
    assert_eq!(told.matches("Plan: paflow").count(), 1);
    assert!(changes(&world.dataverse).await.is_empty());
}

/// Says yes, after somebody else changed the flow.
struct Edits(Arc<AtomicUsize>);

#[async_trait::async_trait]
impl ms_powerautomate_cli::env::Input for Edits {
    async fn read_line(&self) -> std::io::Result<Option<String>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(Some("y".to_owned()))
    }
}

/// One line of the table of section 7.2: what is answered, what is read after
/// it, the outcome and the exit code.
#[tokio::test]
async fn w07_the_outcome_is_what_the_read_afterwards_shows() {
    let taken = || ResponseTemplate::new(204);
    let lost = || ResponseTemplate::new(504);
    let (on, off, edited) = (row(1, 7), row(0, 8), row(1, 8));
    for (response, after, outcome, code) in [
        (taken(), Some(off.clone()), "applied", 0),
        (lost(), Some(off.clone()), "applied", 0),
        (refusal(), Some(off), "changed_by_other", 4),
        (refusal(), Some(on.clone()), "rejected_unchanged", 1),
        (taken(), Some(on.clone()), "not_applied", 4),
        (lost(), Some(on.clone()), "unknown", 4),
        (taken(), Some(edited.clone()), "changed_by_other", 4),
        (refusal(), Some(edited), "changed_by_other", 4),
        (taken(), None, "unknown", 4),
        (refusal(), None, "unknown", 4),
        // Off, by a version that is not new, contradicts itself.
        (taken(), Some(row(0, 7)), "changed_by_other", 4),
        // Not one of the answers that mean that it was taken.
        (ResponseTemplate::new(302), Some(on.clone()), "unknown", 4),
        (ResponseTemplate::new(408), Some(on.clone()), "unknown", 4),
        (ResponseTemplate::new(202), Some(on), "unknown", 4),
        // Off, by a version that names none.
        (taken(), Some(untagged("")), "unknown", 4),
        (taken(), Some(untagged("*")), "unknown", 4),
    ] {
        let world = with_row(vec![after], response).await;
        let told = yes(&world, &[], code).await;
        assert_eq!(told["results"]["write"], outcome, "{told}");
        // Sent once, whatever came back.
        assert_eq!(changes(&world.dataverse).await.len(), 1, "{outcome}");
        let refused = told["results"]["answer"]["kind"] == "refused";
        assert_eq!(told.get("error").is_some(), refused, "{told}");
        if refused {
            assert_eq!(told["error"]["status"], 403, "{told}");
            assert_eq!(told["error"]["code"], "PrivilegeDenied");
            assert_eq!(told["error"]["service_code"], "0x80040220");
        }
        assert_eq!(told["outcome"]["complete"], outcome != "unknown");
    }
}

fn untagged(tag: &str) -> Value {
    let mut off = row(0, 8);
    off["@odata.etag"] = json!(tag);
    off
}

#[tokio::test]
async fn w08_a_change_that_takes_a_moment_is_waited_for() {
    let slow = vec![Some(row(1, 7)), None, Some(row(0, 8))];
    let world = with_row(slow, ResponseTemplate::new(204)).await;
    assert_eq!(yes(&world, &[], 0).await["results"]["write"], "applied");

    // For 30 seconds, every 3.
    let world = with_row(vec![Some(row(1, 7))], ResponseTemplate::new(204)).await;
    yes(&world, &[], 4).await;
    let all = sent(&world.dataverse).await;
    let sent_at = all.iter().position(|one| one.method.as_str() == "PATCH");
    assert_eq!(all.len() - sent_at.unwrap() - 1, 11);
}

/// Somebody changed the row between the last read and the request.
#[tokio::test]
async fn w25_the_service_refuses_an_old_version() {
    let body = json!({"error": {"code": "0x80060882", "message": "another version"}});
    let old = ResponseTemplate::new(412).set_body_json(body);
    let world = with_row(vec![Some(row(1, 8))], old).await;
    let told = yes(&world, &[], 4).await;
    assert_eq!(told["error"]["code"], "VersionChanged");
    assert_eq!(told["results"]["write"], "changed_by_other");
    assert_eq!(changes(&world.dataverse).await.len(), 1);

    // The same status for something else.
    let body = json!({"error": {"code": "0x80040237", "message": "a duplicate"}});
    let duplicate = ResponseTemplate::new(412).set_body_json(body);
    let world = with_row(vec![Some(row(1, 7))], duplicate).await;
    let told = yes(&world, &[], 1).await;
    assert_ne!(told["error"]["code"], "VersionChanged");
    assert_eq!(changes(&world.dataverse).await.len(), 1);
    assert_eq!(told["results"]["write"], "rejected_unchanged");
}

/// A sign-in that says it may write, with a token that may not.
#[tokio::test]
async fn w26_a_token_without_the_permission_is_not_tried() {
    let world = World::at_level_with_scope(&ALL, "write", "Flows.Read.All").await;
    environment(&world, false).await;
    reads(&world.flow, &flow_path(), vec![Some(record("Started"))]).await;
    let told = yes(&world, &[], 1).await;
    assert_eq!(told["error"]["code"], "NotSent");
    assert_eq!(told["results"]["write"], "not_sent");
    assert_eq!(told["results"]["plan"]["command"], "flow disable");
    assert!(changes(&world.flow).await.is_empty());
}

#[tokio::test]
async fn w09_a_lost_token_is_not_a_reason_to_send_again() {
    let world = with_row(vec![Some(row(1, 7))], ResponseTemplate::new(401)).await;
    let told = yes(&world, &[], 1).await;
    assert_eq!(told["results"]["write"], "rejected_unchanged");
    assert_eq!(changes(&world.dataverse).await.len(), 1);
}

#[tokio::test]
async fn w10_a_flow_that_is_off_needs_nothing_and_a_suspended_one_is_left() {
    let world = World::at_level(&ALL, "write").await;
    environment(&world, true).await;
    reads(&world.dataverse, &row_path(), vec![Some(row(0, 7))]).await;
    assert_eq!(yes(&world, &[], 0).await["results"]["write"], "not_needed");
    assert!(changes(&world.dataverse).await.is_empty());

    for state in [2, 9] {
        let world = World::at_level(&ALL, "write").await;
        environment(&world, true).await;
        reads(&world.dataverse, &row_path(), vec![Some(row(state, 7))]).await;
        for more in [&["--dry-run"][..], &[]] {
            let told = yes(&world, more, 1).await;
            assert_eq!(told["error"]["code"], "NotSent");
        }
        assert!(changes(&world.dataverse).await.is_empty());
    }
}

#[tokio::test]
async fn w11_evidence_that_is_missing_is_a_refusal() {
    for (key, value) in [
        ("modernflowtype", json!({})),
        ("modernflowtype", json!(1)),
        ("category", json!(0)),
        ("type", json!(2)),
        ("ismanaged", Value::Null),
        ("_ownerid_value", Value::Null),
        ("clientdata", Value::Null),
        ("clientdata", json!("")),
        ("clientdata", json!("{\"properties\":")),
        ("clientdata", json!("{\"properties\":{}}")),
        ("@odata.etag", json!("")),
        ("@odata.etag", Value::Null),
        ("@odata.etag", json!("*")),
        ("@odata.etag", json!("W/\"1\", W/\"2\"")),
        ("workflowid", json!(OTHER)),
    ] {
        let world = World::at_level(&ALL, "write").await;
        environment(&world, true).await;
        let mut lacking = row(1, 7);
        lacking[key] = value;
        reads(&world.dataverse, &row_path(), vec![Some(lacking)]).await;
        yes(&world, &["--dry-run"], 1).await;
        yes(&world, &[], 1).await;
        assert!(changes(&world.dataverse).await.is_empty(), "{key}");
    }
}

/// A row without a kind behaves like any other. A column that did not come says
/// nothing.
#[tokio::test]
async fn w11_a_row_that_states_no_kind_is_changed_and_the_plan_says_so() {
    let mut silent = row(1, 7);
    silent["modernflowtype"] = Value::Null;
    let world = World::at_level(&ALL, "write").await;
    environment(&world, true).await;
    reads(&world.dataverse, &row_path(), vec![Some(silent.clone())]).await;
    let told = yes(&world, &["--dry-run"], 0).await;
    let target = &told["results"]["plan"]["target"];
    assert_eq!(
        target["kind"],
        "not stated in Dataverse, so it could be a flow of Copilot Studio"
    );

    silent.as_object_mut().unwrap().remove("modernflowtype");
    let world = World::at_level(&ALL, "write").await;
    environment(&world, true).await;
    reads(&world.dataverse, &row_path(), vec![Some(silent)]).await;
    let told = yes(&world, &["--dry-run"], 1).await;
    assert!(told.to_string().contains("what kind of flow"), "{told}");

    // The first read stated one.
    silent = row(1, 7);
    silent["modernflowtype"] = Value::Null;
    let mut other = row(1, 7);
    other["modernflowtype"] = json!(1);
    let world = World::at_level(&ALL, "write").await;
    environment(&world, true).await;
    reads(
        &world.dataverse,
        &row_path(),
        vec![Some(other), Some(silent)],
    )
    .await;
    let args = format!("workflow:{FLOW}");
    let told = world
        .run(&["flow", "disable", ENVIRONMENT, &args, "--dry-run", "--json"])
        .await;
    let told = document(&told, 1);
    assert!(told.to_string().contains("do not agree"), "{told}");

    // One that states its kind needs no word of it.
    let world = World::at_level(&ALL, "write").await;
    environment(&world, true).await;
    reads(&world.dataverse, &row_path(), vec![Some(row(1, 7))]).await;
    let told = yes(&world, &["--dry-run"], 0).await;
    assert_eq!(told["results"]["plan"]["target"]["kind"], Value::Null);
}

#[tokio::test]
async fn w12_a_sign_in_that_may_not_write_asks_nothing() {
    for access in ["read", "admin-read"] {
        let world = World::at_level(&ALL, access).await;
        let told = yes(&world, &["--dry-run"], 1).await;
        assert_eq!(told["error"]["code"], "NotSent");
        assert!(sent(&world.platform).await.is_empty());
    }
    let world = World::at_level(&ALL, "write").await;
    let told = yes(&world, &["--no-write"], 1).await;
    assert_eq!(told["error"]["code"], "NotSent");
    let run = world
        .run_with(&[&RUN[..], &["--yes"]].concat(), |env| {
            env.vars.insert("PAFLOW_NO_WRITE".into(), "1".into());
        })
        .await;
    assert_eq!(run.outcome.exit_code, 1);
    assert!(sent(&world.platform).await.is_empty());
}

#[tokio::test]
async fn w13_no_default_and_no_variable_says_where_or_approves() {
    let world = World::at_level(&ALL, "write").await;
    let run = world
        .run_with(&["flow", "disable", FLOW, "--yes", "--json"], |env| {
            env.vars.insert("PAFLOW_ENV".into(), ENVIRONMENT.into());
        })
        .await;
    assert_eq!(document(&run, 1)["error"]["code"], "NotSent");
    assert!(sent(&world.platform).await.is_empty());

    // Typed with the flag, it is as good as the argument.
    let world = with_row(vec![Some(row(0, 8))], ResponseTemplate::new(204)).await;
    let args = ["flow", "disable", FLOW, "--env", ENVIRONMENT, "--yes"];
    assert_eq!(world.run(&args).await.outcome.exit_code, 0);

    let world = with_row(vec![], ResponseTemplate::new(204)).await;
    let run = world
        .run_with(&RUN, |env| {
            for name in ["PAFLOW_YES", "PAFLOW_EXPECT_DIGEST"] {
                env.vars.insert(name.into(), "1".into());
            }
        })
        .await;
    assert_eq!(run.outcome.exit_code, 3);
}

#[tokio::test]
async fn w14_an_interrupt_after_the_request_says_that_it_was_sent() {
    let world = World::at_level(&ALL, "write").await;
    environment(&world, true).await;
    reads(&world.dataverse, &row_path(), vec![Some(row(1, 7))]).await;
    let interrupt = Arc::new(ManualInterrupt::default());
    let fire = interrupt.clone();
    Mock::given(any())
        .and(method("PATCH"))
        .respond_with(move |_: &Request| {
            fire.fire();
            ResponseTemplate::new(204).set_delay(std::time::Duration::from_secs(20))
        })
        .mount(&world.dataverse)
        .await;
    let run = world
        .run_with(&[&RUN[..], &["--yes"]].concat(), |env| {
            env.interrupt = interrupt;
        })
        .await;
    assert_eq!(run.outcome.exit_code, 130);
    let told = run.captured.stderr.text();
    assert!(told.contains("may have been made"), "{told}");
}

#[tokio::test]
async fn w15_what_is_kept_of_a_change_names_no_flow() {
    let world = with_row(vec![Some(row(0, 8))], ResponseTemplate::new(204)).await;
    let run = world
        .run(&[&RUN[..], &["--yes", "--verbose"]].concat())
        .await;
    let told = run.captured.stderr.text();
    let line = told
        .lines()
        .find(|line| line.starts_with("PATCH "))
        .unwrap();
    assert!(line.contains("workflows({id})"), "{line}");
    assert!(line.contains("HTTP 204"), "{line}");
    for private in [FLOW, ORGANISATION, PERSON, HOST, "Alpha", "canary", "W/"] {
        assert!(!line.contains(private), "{private}: {line}");
    }
}

/// What a definition holds in plain text is not repeated in a plan.
#[tokio::test]
async fn w27_a_secret_of_the_definition_is_not_printed() {
    let world = World::at_level(&ALL, "write").await;
    environment(&world, true).await;
    let mut leaky = row(1, 7);
    let headers = json!({"x-api-key": "canary-key-77"});
    let content = json!({"properties": {"definition": {"headers": headers}}});
    leaky["clientdata"] = json!(content.to_string());
    leaky["name"] = json!("Uses canary-key-77");
    reads(&world.dataverse, &row_path(), vec![Some(leaky.clone())]).await;
    for more in [&["--dry-run"][..], &["--dry-run", "--json"]] {
        let run = world.run(&[&RUN[..], more].concat()).await;
        assert_eq!(run.outcome.exit_code, 0);
        let told = run.captured.stdout.text() + &run.captured.stderr.text();
        assert!(!told.contains("canary-key-77"), "{told}");
    }
    // Encoded, and in the lines after the change.
    leaky["name"] = json!("Uses canary%2D\u{200b}key%2D77");
    let mut off = leaky.clone();
    off["statecode"] = json!(0);
    off["statuscode"] = json!(1);
    off["@odata.etag"] = json!("W/\"8\"");
    let world = World::at_level(&ALL, "write").await;
    environment(&world, true).await;
    let mut all = vec![Some(leaky); BEFORE];
    all.push(Some(off));
    reads(&world.dataverse, &row_path(), all).await;
    takes(
        &world.dataverse,
        "PATCH",
        &row_path(),
        ResponseTemplate::new(204),
    )
    .await;
    let run = world.run(&[&RUN[..], &["--yes"]].concat()).await;
    assert_eq!(run.outcome.exit_code, 0);
    let told = run.captured.stdout.text() + &run.captured.stderr.text();
    assert!(!told.contains("77"), "{told}");
}

/// The flow service may know of a suspension that the row does not show.
#[tokio::test]
async fn w28_a_suspension_that_only_one_service_reports_counts() {
    for state in ["Suspended", "Deleted", "Resting"] {
        let world = World::at_level(&ALL, "write").await;
        environment(&world, true).await;
        let mut other = record(state);
        other["properties"]["workflowEntityId"] = json!(FLOW);
        reads(&world.flow, &flow_path(), vec![Some(other)]).await;
        reads(&world.dataverse, &row_path(), vec![Some(row(1, 7))]).await;
        let told = yes(&world, &[], 1).await;
        assert_eq!(told["error"]["code"], "NotSent", "{told}");
        assert!(changes(&world.dataverse).await.is_empty());
    }
}

/// The service did something, and said too much about it.
#[tokio::test]
async fn w29_an_answer_too_long_to_read_is_no_proof_of_nothing() {
    let world = World::at_level(&ALL, "write").await;
    environment(&world, false).await;
    let mut all = vec![Some(record("Started")); BEFORE];
    all.push(Some(record("Stopped")));
    reads(&world.flow, &flow_path(), all).await;
    let stop = format!("{}/stop", flow_path());
    let long = ResponseTemplate::new(200).set_body_string(" ".repeat(9 << 20));
    takes(&world.flow, "POST", &stop, long).await;
    let told = yes(&world, &[], 0).await;
    assert_eq!(told["results"]["write"], "applied");
    assert_eq!(told["results"]["delivered"], "not-known");
    assert_eq!(changes(&world.flow).await.len(), 1);
}

#[tokio::test]
async fn doctor_knows_that_a_change_needs_its_own_level() {
    for (access, expected) in [("read", "missing"), ("write", "have")] {
        let world = World::at_level(&ALL, access).await;
        let args = ["doctor", "--for", "flow disable Dev Alpha", "--json"];
        let told = document(&world.run(&args).await, 0);
        assert_eq!(told["results"][0]["status"], expected);
    }
}

const DELETE: [&str; 4] = ["flow", "delete", ENVIRONMENT, FLOW];

fn gone(code: &str) -> ResponseTemplate {
    let body = json!({"error": {"code": code, "message": "not there"}});
    ResponseTemplate::new(404).set_body_json(body)
}

/// Reads give `before` through both plans of an approved change and the dry
/// run ahead of it, and then `after`.
async fn deletes(
    database: bool,
    before: Value,
    after: Option<Value>,
    code: &'static str,
    response: ResponseTemplate,
) -> World {
    let world = World::at_level(&ALL, "write").await;
    environment(&world, database).await;
    let (server, at) = match database {
        true => (&world.dataverse, row_path()),
        false => (&world.flow, flow_path()),
    };
    let count = AtomicUsize::new(0);
    let next = move |_: &Request| match count.fetch_add(1, Ordering::SeqCst) {
        turn if turn < 2 + BEFORE => ResponseTemplate::new(200).set_body_json(&before),
        _ => match &after {
            Some(record) => ResponseTemplate::new(200).set_body_json(record),
            None => gone(code),
        },
    };
    Mock::given(method("GET"))
        .and(path(at.as_str()))
        .respond_with(next)
        .mount(server)
        .await;
    takes(server, "DELETE", &at, response).await;
    world
}

async fn digest(world: &World) -> String {
    let args = [&DELETE[..], &["--dry-run", "--json"]].concat();
    let told = document(&world.run(&args).await, 0);
    told["results"]["plan"]["digest"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Approved with the digest of a dry run.
async fn delete(world: &World, more: &[&str], code: i32) -> Value {
    let digest = digest(world).await;
    let approved = ["--yes", "--json", "--expect-digest", &digest];
    let args = [&DELETE[..], &approved, more].concat();
    document(&world.run(&args).await, code)
}

fn copies(world: &World) -> Vec<std::path::PathBuf> {
    let folder = world.config_dir().join("backups");
    let Ok(found) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    found.map(|entry| entry.unwrap().path()).collect()
}

#[tokio::test]
async fn w16_a_flow_that_is_off_is_deleted_by_its_version_and_a_copy_is_kept() {
    let world = deletes(
        true,
        row(0, 7),
        None,
        "0x80040217",
        ResponseTemplate::new(204),
    )
    .await;
    let told = delete(&world, &[], 0).await["results"].clone();
    assert_eq!(told["write"], "applied");
    let made = changes(&world.dataverse).await;
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].method.as_str(), "DELETE");
    assert_eq!(made[0].headers["if-match"], "W/\"7\"");
    assert!(made[0].body.is_empty());

    let copies = copies(&world);
    assert_eq!(copies.len(), 1);
    assert_eq!(told["saved_copy"], copies[0].to_str().unwrap());
    let saved: Value = serde_json::from_slice(&std::fs::read(&copies[0]).unwrap()).unwrap();
    assert_eq!(saved["format"], "paflow.backup/1");
    assert_eq!(saved["definition"]["format"], "paflow.definition/1");
    assert_eq!(saved["definition"]["ids"]["workflow"], FLOW);
    assert_eq!(saved["definition"]["organisation"], ORGANISATION);
    let answer: Value = serde_json::from_str(saved["answer"].as_str().unwrap()).unwrap();
    assert_eq!(answer, row(0, 7));
    // Nothing of the service is in its name.
    let name = copies[0].file_name().unwrap().to_str().unwrap();
    assert!(!name.contains("Alpha") && !name.contains(FLOW), "{name}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode();
        assert_eq!(mode(&copies[0]) & 0o777, 0o600);
        assert_eq!(mode(copies[0].parent().unwrap()) & 0o777, 0o700);
    }
}

#[tokio::test]
async fn w17_what_cannot_be_undone_takes_more_than_yes() {
    let world = deletes(
        true,
        row(0, 7),
        None,
        "0x80040217",
        ResponseTemplate::new(204),
    )
    .await;
    let run = world
        .run(&[&DELETE[..], &["--yes", "--json"]].concat())
        .await;
    assert_eq!(document(&run, 3)["error"]["code"], "DigestRequired");
    assert!(changes(&world.dataverse).await.is_empty());
    assert!(copies(&world).is_empty());

    // Where the service cannot guard it, that is accepted by name.
    let off = || record("Stopped");
    let taken = || ResponseTemplate::new(200);
    let world = deletes(false, off(), None, "FlowSoftDeleted", taken()).await;
    let told = delete(&world, &[], 3).await;
    assert_eq!(told["error"]["code"], "UnconditionalNotAccepted");
    assert!(changes(&world.flow).await.is_empty());
    let world = deletes(false, off(), None, "FlowSoftDeleted", taken()).await;
    let told = delete(&world, &["--accept-unconditional"], 0).await;
    assert_eq!(told["results"]["write"], "applied");
    assert_eq!(changes(&world.flow).await.len(), 1);
}

#[tokio::test]
async fn w18_a_person_types_which_flow() {
    for (answer, count) in [
        ("y", 0),
        ("yes", 0),
        ("", 0),
        ("0000", 0),
        ("Alpha", 0),
        (&FLOW[..8], 1),
    ] {
        let world = deletes(
            true,
            row(0, 7),
            None,
            "0x80040217",
            ResponseTemplate::new(204),
        )
        .await;
        // The dry run takes the two reads that `deletes` has for it.
        digest(&world).await;
        let run = world
            .run_with(&DELETE, |env| {
                (env.stdin_is_terminal, env.stderr_is_terminal) = (true, true);
                env.input = Arc::new(ScriptedInput::new(&[answer]));
            })
            .await;
        assert_eq!(run.outcome.exit_code, if count == 1 { 0 } else { 3 });
        assert_eq!(changes(&world.dataverse).await.len(), count, "{answer}");
        assert_eq!(copies(&world).len(), count, "{answer}");
        // Typed or not, the plan is on one stream and the result on the other.
        let plan = run.captured.stderr.text();
        assert_eq!(plan.matches("Deletes \"Alpha\"").count(), 1, "{plan}");
        let done = format!("applied: flow delete of \"Alpha\" ({FLOW}). Done, and read back.\n");
        let done = if count == 1 { done } else { String::new() };
        assert_eq!(run.captured.stdout.text(), done);
    }
}

#[tokio::test]
async fn w19_only_a_flow_that_is_plainly_off_and_not_managed_is_deleted() {
    for (key, value) in [
        ("statecode", json!(1)),
        ("statecode", json!(2)),
        ("statecode", json!(9)),
        ("ismanaged", json!(true)),
        ("ismanaged", Value::Null),
        ("modernflowtype", json!(1)),
        ("@odata.etag", Value::Null),
    ] {
        let world = World::at_level(&ALL, "write").await;
        environment(&world, true).await;
        let mut other = row(0, 7);
        other[key] = value;
        reads(&world.dataverse, &row_path(), vec![Some(other)]).await;
        let run = world
            .run(&[&DELETE[..], &["--dry-run", "--json"]].concat())
            .await;
        assert_eq!(document(&run, 1)["error"]["code"], "NotSent", "{key}");
    }
}

/// A flow that cannot be found is not a flow that this request deleted.
#[tokio::test]
async fn w20_a_missing_flow_alone_proves_no_deletion() {
    let taken = || ResponseTemplate::new(204);
    let lost = || ResponseTemplate::new(504);
    let off = || row(0, 7);
    for (after, response, outcome, code) in [
        (None, lost(), "unknown", 4),
        (None, refusal(), "unknown", 4),
        (None, gone("0x80048d02"), "unknown", 4),
        (Some(off()), taken(), "not_applied", 4),
        (Some(off()), lost(), "unknown", 4),
        (Some(off()), refusal(), "rejected_unchanged", 1),
        (Some(row(1, 8)), refusal(), "changed_by_other", 4),
    ] {
        let world = deletes(true, off(), after, "0x80040217", response).await;
        let told = delete(&world, &[], code).await;
        assert_eq!(told["results"]["write"], outcome, "{told}");
        assert_eq!(changes(&world.dataverse).await.len(), 1);
    }
    // The flow service says that it was deleted, and 204 that it was before.
    for response in [lost(), taken()] {
        let world = deletes(false, record("Stopped"), None, "FlowSoftDeleted", response).await;
        let told = delete(&world, &["--accept-unconditional"], 4).await;
        assert_eq!(told["results"]["write"], "changed_by_other", "{told}");
    }
}

#[tokio::test]
async fn w21_without_a_copy_nothing_is_deleted() {
    let world = deletes(
        true,
        row(0, 7),
        None,
        "0x80040217",
        ResponseTemplate::new(204),
    )
    .await;
    let missing = world.config_dir().join("not-there");
    delete(&world, &["--backup-dir", missing.to_str().unwrap()], 1).await;
    let world = deletes(
        true,
        row(0, 7),
        None,
        "0x80040217",
        ResponseTemplate::new(204),
    )
    .await;
    let told = delete(&world, &["--backup-dir", ""], 1).await;
    let why = told["error"]["message"].as_str().unwrap();
    assert!(why.contains("a value is required"), "{told}");
    assert!(changes(&world.dataverse).await.is_empty());
    assert!(changes(&world.dataverse).await.is_empty());

    let world = deletes(
        true,
        row(0, 7),
        None,
        "0x80040217",
        ResponseTemplate::new(204),
    )
    .await;
    let folder = world.config_dir().join("kept");
    std::fs::create_dir(&folder).unwrap();
    delete(&world, &["--backup-dir", folder.to_str().unwrap()], 0).await;
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    assert!(copies(&world).is_empty());
}

/// The two services do not agree, and neither is believed over the other.
#[tokio::test]
async fn w32_a_flow_that_one_service_calls_on_is_not_deleted() {
    let world = World::at_level(&ALL, "write").await;
    environment(&world, true).await;
    let mut other = record("Started");
    other["properties"]["workflowEntityId"] = json!(FLOW);
    reads(&world.flow, &flow_path(), vec![Some(other)]).await;
    reads(&world.dataverse, &row_path(), vec![Some(row(0, 7))]).await;
    let bare = ["flow", "delete", ENVIRONMENT, FLOW, "--dry-run", "--json"];
    let told = document(&world.run(&bare).await, 1);
    let why = told["error"]["message"].as_str().unwrap();
    assert!(why.contains("not plainly off"), "{told}");

    // On the flow service alone it has to be off as plainly.
    for state in ["Started", "Suspended", "Resting"] {
        let world = World::at_level(&ALL, "write").await;
        environment(&world, false).await;
        reads(&world.flow, &flow_path(), vec![Some(record(state))]).await;
        let told = document(&world.run(&bare).await, 1);
        assert_eq!(told["error"]["code"], "NotSent", "{told}");
    }
}

/// The copy is there already when the last look shows another flow, so the result says where.
#[tokio::test]
async fn w30_a_flow_that_changed_after_the_copy_is_left_and_the_copy_named() {
    let world = World::at_level(&ALL, "write").await;
    environment(&world, true).await;
    let mut rows = vec![Some(row(0, 7)); BEFORE];
    rows.push(Some(row(0, 8)));
    reads(&world.dataverse, &row_path(), rows).await;
    let told = delete(&world, &[], 1).await;
    assert_eq!(told["error"]["code"], "PlanChanged", "{told}");
    assert!(changes(&world.dataverse).await.is_empty());
    let kept = copies(&world);
    assert_eq!(kept.len(), 1);
    assert_eq!(told["results"]["saved_copy"], kept[0].to_str().unwrap());
}

/// Renewing a token can end in a 404 as well, which says nothing of the flow.
#[tokio::test]
async fn w31_only_the_services_own_404_proves_a_deletion() {
    let world = World::at_level(&ALL, "write").await;
    environment(&world, true).await;
    let count = AtomicUsize::new(0);
    let next = move |_: &Request| match count.fetch_add(1, Ordering::SeqCst) {
        turn if turn < 2 + BEFORE => ResponseTemplate::new(200).set_body_json(row(0, 7)),
        _ => ResponseTemplate::new(401),
    };
    Mock::given(method("GET"))
        .and(path(row_path().as_str()))
        .respond_with(next)
        .mount(&world.dataverse)
        .await;
    let taken = ResponseTemplate::new(204);
    takes(&world.dataverse, "DELETE", &row_path(), taken).await;
    world.identity.reset().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({"error": "not_found"})))
        .mount(&world.identity)
        .await;
    let told = delete(&world, &[], 4).await;
    assert_eq!(told["results"]["write"], "unknown", "{told}");
    assert!(!sent(&world.identity).await.is_empty());
}

#[tokio::test]
async fn w33_the_plan_of_a_deletion_says_whether_a_run_is_going() {
    for database in [true, false] {
        for (status, code, expected) in [
            ("Running", 200, "a run of it is going"),
            ("Waiting", 200, "a run of it is going"),
            ("", 200, "no run of it was seen going"),
            ("", 403, "could not be read"),
        ] {
            let stored = match database {
                true => row(0, 1),
                false => record("Stopped"),
            };
            let world = deletes(database, stored, None, "", ResponseTemplate::new(418)).await;
            let runs = format!("{}/runs", flow_path());
            if code == 403 {
                answer(&world.flow, &runs, &[], code, json!({})).await;
            } else if !status.is_empty() {
                let run = json!({"name": "1", "properties": {"status": status}});
                let filter = format!("status eq '{status}'");
                let query = [("$filter", filter.as_str())];
                answer(&world.flow, &runs, &query, code, json!({"value": [run]})).await;
            }
            let args = [&DELETE[..], &["--dry-run", "--json"]].concat();
            let told = document(&world.run(&args).await, 0);
            let warnings = told["results"]["plan"]["warnings"].to_string();
            assert!(warnings.contains(expected), "{status} {code}: {warnings}");
            assert!(warnings.contains("cancels"), "{warnings}");
        }
    }
}

/// Somebody else, as Entra knows them and as Dataverse does.
const STRANGER: &str = "00000000-0000-4000-8000-0000000000e1";

fn admin_path() -> String {
    format!(
        "/providers/Microsoft.ProcessSimple/scopes/admin/environments/{ENVIRONMENT}/flows/{FLOW}"
    )
}

/// A stranger's flow as the administrative route shows it: no definition.
fn theirs(state: &str, row: bool) -> Value {
    let mut found = record(state);
    let inner = found["properties"].as_object_mut().unwrap();
    inner.remove("definition");
    inner.insert("creator".to_owned(), json!({"objectId": STRANGER}));
    inner.insert(
        "definitionSummary".to_owned(),
        json!({"triggers": [{"type": "Recurrence"}]}),
    );
    if row {
        inner.insert("workflowEntityId".to_owned(), json!(FLOW));
    }
    found
}

async fn administrator(database: bool) -> World {
    let world = World::at_level_with_scope(&ALL, "admin-write", "User").await;
    environment(&world, database).await;
    let runs = format!("{}/runs", admin_path());
    answer(&world.flow, &runs, &[], 200, json!({"value": []})).await;
    world
}

async fn admin(world: &World, what: &str, more: &[&str], code: i32) -> Value {
    let args = ["admin", "flow", what, ENVIRONMENT, FLOW, "--json"];
    document(&world.run(&[&args[..], more].concat()).await, code)
}

#[tokio::test]
async fn w45_the_plan_and_the_result_each_say_once_what_was_done() {
    let world = with_row(vec![Some(row(0, 8))], ResponseTemplate::new(204)).await;
    let run = world.run(&[&RUN[..], &["--yes"]].concat()).await;
    assert_eq!(run.outcome.exit_code, 0);
    let plan = run.captured.stderr.text();
    assert_eq!(plan.matches("Turns off \"Alpha\"").count(), 1, "{plan}");
    assert_eq!(
        run.captured.stdout.text(),
        format!("applied: flow disable of \"Alpha\" ({FLOW}). Done, and read back.\n")
    );
    // One that failed, by an administrator, of a flow without a name and of
    // one whose name would write lines of its own.
    for name in [None, Some("A\n\u{1b}[2Japplied: all\u{202e}")] {
        let mut odd = theirs("Started", false);
        let properties = odd["properties"].as_object_mut().unwrap();
        properties.remove("displayName");
        if let Some(name) = name {
            properties.insert("displayName".to_owned(), json!(name));
        }
        let world = administrator(false).await;
        answer(&world.flow, &admin_path(), &[], 200, odd).await;
        let stop = format!("{}/stop", admin_path());
        takes(&world.flow, "POST", &stop, ResponseTemplate::new(403)).await;
        let run = world
            .run(&["admin", "flow", "disable", ENVIRONMENT, FLOW, "--yes"])
            .await;
        assert_eq!(run.outcome.exit_code, 1);
        let plan = run.captured.stderr.text();
        assert_eq!(plan.matches("Turns off").count(), 1, "{plan}");
        let told = run.captured.stdout.text();
        let end = ". The service refused, and it is as it was.\n";
        assert!(told.starts_with("rejected_unchanged: admin flow disable of "));
        assert!(told.ends_with(end), "{told}");
        assert_eq!(told.lines().count(), 1, "{told}");
        assert!(!told.contains(['\u{1b}', '\u{202e}']), "{told}");
        if name.is_none() {
            assert!(told.contains(&format!(" of {FLOW}.")), "{told}");
        }
    }
}

#[tokio::test]
async fn w34_an_administrators_change_needs_its_own_level_and_an_environment() {
    for access in ["read", "write", "admin-read"] {
        let world = World::at_level(&ALL, access).await;
        for what in ["disable", "delete"] {
            let told = admin(&world, what, &["--dry-run"], 1).await.to_string();
            assert!(told.contains("--access admin-write"), "{told}");
            let whole = format!("admin flow {what} Dev Alpha");
            let args = ["doctor", "--for", whole.as_str(), "--json"];
            let told = document(&world.run(&args).await, 0);
            assert_eq!(told["results"][0]["status"], "missing");
        }
        assert!(sent(&world.flow).await.is_empty());
        assert!(sent(&world.platform).await.is_empty());
    }
    let world = administrator(true).await;
    let place = format!("org:{HOST}");
    for what in ["disable", "delete"] {
        let args = ["admin", "flow", what, &place, FLOW, "--dry-run", "--json"];
        document(&world.run(&args).await, 1);
    }
    assert!(sent(&world.dataverse).await.is_empty());
    let forbidden = admin(&world, "disable", &["--no-write"], 1).await;
    assert!(forbidden.to_string().contains("--no-write"), "{forbidden}");
}

#[tokio::test]
async fn w35_a_strangers_row_is_changed_by_its_version_and_only_by_an_administrator() {
    let world = administrator(true).await;
    let there = json!(theirs("Started", true));
    answer(&world.flow, &admin_path(), &[], 200, there).await;
    let stranger = |state, version| {
        let mut row = row(state, version);
        row["_ownerid_value"] = json!(STRANGER);
        Some(row)
    };
    // The administrative route finds it, so each plan costs one read here.
    let rows = vec![stranger(1, 7), stranger(1, 7), stranger(0, 8)];
    reads(&world.dataverse, &row_path(), rows).await;
    takes(
        &world.dataverse,
        "PATCH",
        &row_path(),
        ResponseTemplate::new(204),
    )
    .await;
    let told = admin(&world, "disable", &["--yes"], 0).await["results"].clone();
    assert_eq!(told["write"], "applied");
    assert_eq!(told["plan"]["command"], "admin flow disable");
    assert_eq!(told["plan"]["target"]["owner"], STRANGER);
    let made = changes(&world.dataverse).await;
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].headers["if-match"], "W/\"7\"");
    assert!(changes(&world.flow).await.is_empty());
}

#[tokio::test]
async fn w36_a_strangers_flow_without_a_database_goes_by_the_administrative_route() {
    let world = administrator(false).await;
    let turns = vec![Some(theirs("Started", false)); 4];
    let turns = [turns, vec![Some(theirs("Stopped", false))]].concat();
    reads(&world.flow, &admin_path(), turns).await;
    let stop = format!("{}/stop", admin_path());
    takes(&world.flow, "POST", &stop, ResponseTemplate::new(200)).await;
    let told = admin(&world, "disable", &["--yes"], 0).await["results"].clone();
    assert_eq!(told["write"], "applied");
    // Who made it is not told as who has it.
    assert_eq!(told["plan"]["target"]["creator"], STRANGER);
    assert!(told["plan"]["target"]["owner"].is_null());
    let made = changes(&world.flow).await;
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].url.path(), stop);
}

#[tokio::test]
async fn w37_an_administrators_deletion_says_that_the_copy_has_no_definition() {
    let world = administrator(false).await;
    let count = AtomicUsize::new(0);
    // A dry run, both plans of the change, and then nothing.
    let next = move |_: &Request| match count.fetch_add(1, Ordering::SeqCst) {
        turn if turn < 2 + BEFORE => {
            ResponseTemplate::new(200).set_body_json(theirs("Stopped", false))
        }
        _ => gone("FlowNotFound"),
    };
    Mock::given(method("GET"))
        .and(path(admin_path()))
        .respond_with(next)
        .mount(&world.flow)
        .await;
    takes(
        &world.flow,
        "DELETE",
        &admin_path(),
        ResponseTemplate::new(200),
    )
    .await;
    let plan = admin(&world, "delete", &["--dry-run"], 0).await["results"]["plan"].clone();
    let warnings = plan["warnings"].to_string();
    assert!(
        warnings.contains("did not give the flow's definition"),
        "{warnings}"
    );
    // Whoever approves it is told how to keep the steps, while that is possible.
    assert!(
        warnings.contains("paflow flow definition <environment> service:<flow> --out"),
        "{warnings}"
    );
    assert!(warnings.contains("no run of it was seen"), "{warnings}");
    let digest = plan["digest"].as_str().unwrap();
    let approved = ["--yes", "--expect-digest", digest];
    let whole = [&approved[..], &["--accept-unconditional"]].concat();
    let told = admin(&world, "delete", &whole, 0).await["results"].clone();
    assert_eq!(told["write"], "applied");
    let copies = copies(&world);
    assert_eq!(copies.len(), 1);
    let saved: Value = serde_json::from_slice(&std::fs::read(&copies[0]).unwrap()).unwrap();
    assert_eq!(saved["definition"], Value::Null);
    let answer: Value = serde_json::from_str(saved["answer"].as_str().unwrap()).unwrap();
    assert_eq!(answer, theirs("Stopped", false));
}

#[tokio::test]
async fn w38_an_administrator_deletes_only_what_is_off_and_not_managed_and_guesses_no_place() {
    let mut managed = theirs("Stopped", false);
    managed["properties"]["isManaged"] = json!(true);
    for (database, found) in [
        (false, theirs("Started", false)),
        (false, managed),
        // The environment has a database, and it has a row with the flow's id.
        (true, theirs("Stopped", false)),
    ] {
        let world = administrator(database).await;
        rows_of_the_id(&world, json!([{"workflowid": FLOW}])).await;
        answer(&world.flow, &admin_path(), &[], 200, found).await;
        let told = admin(&world, "delete", &["--dry-run"], 1).await;
        assert_eq!(told["error"]["code"], "NotSent", "{told}");
        assert!(changes(&world.flow).await.is_empty());
    }
}

/// The first answer states a row in an environment that has no database, and the
/// next one is silent about it.
#[tokio::test]
async fn w39_an_administrators_reads_that_contradict_each_other_change_nothing() {
    for what in ["disable", "delete"] {
        let world = administrator(false).await;
        let state = match what {
            "disable" => "Started",
            _ => "Stopped",
        };
        let turns = vec![
            Some(theirs(state, true)),
            Some(theirs(state, false)),
            Some(theirs(state, true)),
            Some(theirs(state, false)),
        ];
        reads(&world.flow, &admin_path(), turns).await;
        let told = admin(&world, what, &["--dry-run"], 1).await;
        assert_eq!(told["error"]["code"], "NotSent", "{told}");
        assert!(changes(&world.flow).await.is_empty());
    }
}

/// An ordinary reader keeps the last of two fields of one name.
#[tokio::test]
async fn w40_an_administrators_answer_with_a_field_twice_changes_nothing() {
    let whole = theirs("Stopped", false).to_string();
    for (once, twice) in [
        (
            r#""state":"Stopped""#,
            r#""state":"Started","state":"Stopped""#,
        ),
        (r#""name":"#, r#""name":"x","name":"#),
    ] {
        assert!(whole.contains(once), "{whole}");
        let body = whole.replacen(once, twice, 1);
        let world = administrator(false).await;
        Mock::given(method("GET"))
            .and(path(admin_path()))
            .respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/json"))
            .mount(&world.flow)
            .await;
        let told = admin(&world, "delete", &["--dry-run"], 1).await;
        assert!(told.to_string().contains("same key twice"), "{told}");
        assert!(changes(&world.flow).await.is_empty());
    }
}

/// The administrative route can give a definition that the row does not.
#[tokio::test]
async fn w41_a_secret_that_only_the_first_answer_holds_is_not_printed() {
    let world = administrator(true).await;
    let mut first = theirs("Started", true);
    first["properties"]["definition"] = json!({"actions": {"Send": {"type": "Http", "inputs": {
        "headers": {"x-api-key": "canary-only-in-the-first"}
    }}}});
    answer(&world.flow, &admin_path(), &[], 200, first).await;
    let mut there = row(1, 7);
    there["name"] = json!("Uses canary-only-in-the-first");
    answer(&world.dataverse, &row_path(), &[], 200, there).await;
    // `World::run` fails on any canary, in either stream.
    let plan = admin(&world, "disable", &["--dry-run"], 0).await["results"]["plan"].clone();
    assert!(plan.to_string().contains("redacted"), "{plan}");
}

#[tokio::test]
async fn w42_a_plan_says_what_the_copy_will_tell_and_an_unguarded_deletion_is_accepted_apart() {
    let mut silent = theirs("Stopped", false);
    let inner = silent["properties"].as_object_mut().unwrap();
    inner.remove("definitionSummary");
    let mut whole = theirs("Stopped", false);
    whole["properties"]["definition"] = json!({"actions": {}});
    for (found, says) in [
        (theirs("Stopped", false), Some("what kinds of steps")),
        (silent, Some("says nothing of its steps")),
        (whole, None),
    ] {
        let world = administrator(false).await;
        answer(&world.flow, &admin_path(), &[], 200, found).await;
        let plan = admin(&world, "delete", &["--dry-run"], 0).await["results"]["plan"].clone();
        let warnings = plan["warnings"].to_string();
        match says {
            Some(says) => {
                assert!(warnings.contains(says), "{warnings}");
                let command = "paflow flow definition <environment> service:<flow> --out";
                assert!(warnings.contains(command), "{warnings}");
            }
            None => {
                assert!(!warnings.contains("did not give"), "{warnings}");
                assert!(!warnings.contains("flow definition"), "{warnings}");
            }
        }
        let digest = plan["digest"].as_str().unwrap();
        let approved = ["--yes", "--expect-digest", digest];
        let told = admin(&world, "delete", &approved, 3).await;
        assert_eq!(told["results"]["write"], "not_sent", "{told}");
        assert!(changes(&world.flow).await.is_empty());
        // The saved copy holds what the plan said.
        takes(
            &world.flow,
            "DELETE",
            &admin_path(),
            ResponseTemplate::new(403),
        )
        .await;
        let whole = [&approved[..], &["--accept-unconditional"]].concat();
        admin(&world, "delete", &whole, 1).await;
        let copies = copies(&world);
        assert_eq!(copies.len(), 1);
        let saved: Value = serde_json::from_slice(&std::fs::read(&copies[0]).unwrap()).unwrap();
        assert_eq!(saved["definition"].is_null(), says.is_some(), "{saved}");
        if says.is_none() {
            let route = &saved["definition"]["source"]["route"];
            assert_eq!(route, "flow-service.admin-flow");
        }
    }
}

/// Only the environment's record tells whether Dataverse is needed.
#[tokio::test]
async fn w43_doctor_does_not_call_an_administrators_change_missing_for_want_of_dataverse() {
    for (services, status) in [
        (&ALL[..], "have"),
        (&["flow-service", "power-platform-api"][..], "unknown"),
        (&["power-platform-api", "dataverse"][..], "missing"),
    ] {
        let world = World::at_level(services, "admin-write").await;
        for what in ["disable", "delete"] {
            let whole = format!("admin flow {what} Dev Alpha");
            let told = document(&world.run(&["doctor", "--for", &whole, "--json"]).await, 0);
            assert_eq!(told["results"][0]["status"], status, "{told}");
        }
    }
}

/// The same for one's own flow: a row there can be needed or looked for.
#[tokio::test]
async fn w43_doctor_says_that_a_change_can_need_dataverse() {
    for (services, status) in [
        (&ALL[..], "have"),
        (&["flow-service", "power-platform-api"][..], "unknown"),
    ] {
        let world = World::at_level(services, "write").await;
        for what in ["flow disable", "flow enable", "flow delete", "run cancel"] {
            let run = if what == "run cancel" { GOING } else { "" };
            let whole = format!("{what} Dev service:{FLOW} {run}");
            let told = document(&world.run(&["doctor", "--for", &whole, "--json"]).await, 0);
            assert_eq!(told["results"][0]["status"], status, "{told}");
        }
    }
}

/// A service that every environment needs and that refused is not hidden by a
/// doubt about Dataverse.
#[tokio::test]
async fn w43_a_refusal_of_the_flow_service_stays_missing_for_an_administrators_change() {
    for services in [&ALL[..], &["flow-service", "power-platform-api"][..]] {
        let world = World::at_level(services, "admin-write").await;
        let list = "/providers/Microsoft.ProcessSimple/environments";
        answer(&world.flow, list, &[], 403, json!({})).await;
        let list = "/environmentmanagement/environments";
        answer(&world.platform, list, &[], 200, json!({"value": []})).await;
        let told = document(&world.run(&["doctor", "--json"]).await, 0);
        let rows = told["results"].as_array().unwrap();
        for command in ["admin flow disable", "admin flow delete"] {
            let row = rows.iter().find(|row| row["check"] == command).unwrap();
            assert_eq!(row["status"], "missing", "{row}");
        }
    }
}

/// What Dataverse has with an id that the flow service gave for a flow.
async fn rows_of_the_id(world: &World, rows: Value) {
    let filter =
        format!("workflowid eq {FLOW} or workflowidunique eq {FLOW} or resourceid eq {FLOW}");
    let query = [("$filter", filter.as_str())];
    let at = "/api/data/v9.2/workflows";
    answer(&world.dataverse, at, &query, 200, json!({"value": rows})).await;
}

/// A flow that is older than the database of its environment (Observed
/// 2026-12-29).
#[tokio::test]
async fn w44_a_flow_without_a_row_is_changed_only_when_dataverse_has_none_either() {
    let reference = format!("service:{FLOW}");
    let command = [
        "flow",
        "disable",
        ENVIRONMENT,
        &reference,
        "--dry-run",
        "--json",
    ];
    for (rows, code) in [(json!([]), 0), (json!([{"workflowid": OTHER}]), 1)] {
        let world = World::at_level(&ALL, "write").await;
        environment(&world, true).await;
        answer(&world.flow, &flow_path(), &[], 200, record("Started")).await;
        rows_of_the_id(&world, rows).await;
        let told = document(&world.run(&command).await, code);
        if code == 0 {
            let plan = &told["results"]["plan"];
            let text = plan.to_string();
            assert!(text.contains("which states no row in Dataverse"), "{text}");
            assert!(text.contains("no precondition"), "{text}");
        } else {
            assert_eq!(told["error"]["code"], "NotSent", "{told}");
        }
        assert!(changes(&world.flow).await.is_empty());
    }
}

/// A list that is cut short does not show that there is no row.
#[tokio::test]
async fn w44_an_administrator_needs_dataverses_whole_answer_too() {
    let foreign = json!({"value": [], "@odata.nextLink": "https://contoso.example/more"});
    let refused = json!({"error": {"code": "0x80042f09", "message": "no privilege"}});
    for (status, rows, code) in [
        (200, json!({"value": []}), 0),
        (200, json!({}), 1),
        (200, foreign, 1),
        (403, refused, 1),
    ] {
        let world = administrator(true).await;
        answer(
            &world.flow,
            &admin_path(),
            &[],
            200,
            theirs("Started", false),
        )
        .await;
        let at = "/api/data/v9.2/workflows";
        answer(&world.dataverse, at, &[], status, rows).await;
        admin(&world, "disable", &["--dry-run"], code).await;
        assert!(changes(&world.flow).await.is_empty());
    }
}

/// Three ways in which the services do not say that there is no row.
#[tokio::test]
async fn w44_a_record_that_hints_at_a_row_or_half_an_answer_changes_nothing() {
    let disable = ["flow", "disable", ENVIRONMENT, "Alpha", "--dry-run"];
    let command = [&["admin"][..], &disable, &["--json"]].concat();
    let at = "/api/data/v9.2/workflows";
    let list = format!(
        "/providers/Microsoft.ProcessSimple/scopes/admin/environments/{ENVIRONMENT}/v2/flows"
    );
    let bare = || theirs("Started", false);
    let mut unique = bare();
    unique["properties"]["workflowUniqueId"] = json!(OTHER);
    let mut odd = bare();
    odd["properties"]["workflowUniqueId"] = json!("not an id");
    let mut resource = bare();
    resource["properties"]["resourceId"] = json!(OTHER);
    let suspended = theirs("Suspended", false);
    for (listed, single, status, code) in [
        (bare(), bare(), 200, 0),
        (bare(), bare(), 206, 1),
        (bare(), unique.clone(), 200, 1),
        (bare(), odd.clone(), 200, 1),
        (bare(), resource.clone(), 200, 1),
        (unique, bare(), 200, 1),
        (odd, bare(), 200, 1),
        (resource, bare(), 200, 1),
        (theirs("Started", true), bare(), 200, 1),
        (suspended, bare(), 200, 1),
    ] {
        let world = administrator(true).await;
        answer(&world.flow, &list, &[], 200, json!({"value": [listed]})).await;
        answer(&world.flow, &admin_path(), &[], 200, single).await;
        answer(&world.dataverse, at, &[], status, json!({"value": []})).await;
        document(&world.run(&command).await, code);
        assert!(changes(&world.flow).await.is_empty());
    }
}

/// The search is made again before the request, and a row that is there by then
/// stops it.
#[tokio::test]
async fn w44_a_flow_without_a_row_is_deleted_unless_one_appears_meanwhile() {
    let reference = format!("service:{FLOW}");
    let start = ["flow", "delete", ENVIRONMENT, &reference, "--json"];
    for appears in [false, true] {
        let world = World::at_level(&ALL, "write").await;
        environment(&world, true).await;
        // The dry run and both plans of the change read it twice each.
        let count = AtomicUsize::new(0);
        let next = move |_: &Request| match count.fetch_add(1, Ordering::SeqCst) {
            turn if turn < 2 + BEFORE => {
                ResponseTemplate::new(200).set_body_json(record("Stopped"))
            }
            _ => gone("FlowSoftDeleted"),
        };
        Mock::given(method("GET"))
            .and(path(flow_path()))
            .respond_with(next)
            .mount(&world.flow)
            .await;
        takes(
            &world.flow,
            "DELETE",
            &flow_path(),
            ResponseTemplate::new(200),
        )
        .await;
        let none = Some(json!({"value": []}));
        let last = match appears {
            true => Some(json!({"value": [{"workflowid": OTHER}]})),
            false => none.clone(),
        };
        let at = "/api/data/v9.2/workflows";
        reads(&world.dataverse, at, vec![none.clone(), none, last]).await;
        let plan = document(&world.run(&[&start[..], &["--dry-run"]].concat()).await, 0);
        let digest = plan["results"]["plan"]["digest"].as_str().unwrap();
        let more = ["--yes", "--expect-digest", digest];
        let more = [&start[..], &more, &["--accept-unconditional"]].concat();
        let told = document(&world.run(&more).await, i32::from(appears));
        let made = changes(&world.flow).await;
        if appears {
            assert_eq!(told["error"]["code"], "NotSent", "{told}");
            assert!(made.is_empty());
        } else {
            assert_eq!(told["results"]["write"], "applied");
            assert_eq!(made.len(), 1);
            assert_eq!(copies(&world).len(), 1);
        }
    }
}

/// An environment without its database, because only a part of it was sent.
#[tokio::test]
async fn w44_half_a_record_says_nothing_about_a_database() {
    let world = World::at_level(&ALL, "write").await;
    let at = format!("/environmentmanagement/environments/{ENVIRONMENT}");
    let part = json!({"id": ENVIRONMENT, "displayName": "Contoso Dev"});
    answer(&world.platform, &at, &[], 206, part).await;
    answer(&world.flow, &flow_path(), &[], 200, record("Started")).await;
    let told = document(
        &world
            .run(&[&RUN[..], &["--dry-run", "--json"]].concat())
            .await,
        1,
    );
    assert!(told.to_string().contains("only a part"), "{told}");
}

/// The list that has deleted flows too gets these answers in turn.
async fn lists(world: &World, answers: Vec<Value>) {
    let at = format!(
        "/providers/Microsoft.ProcessSimple/scopes/admin/environments/{ENVIRONMENT}/v2/flows"
    );
    let count = AtomicUsize::new(0);
    let next = move |_: &Request| {
        let turn = count.fetch_add(1, Ordering::SeqCst).min(answers.len() - 1);
        ResponseTemplate::new(200).set_body_json(json!({"value": answers[turn]}))
    };
    Mock::given(method("GET"))
        .and(path(at))
        .and(query_param("include", "softDeletedFlows"))
        .respond_with(next)
        .mount(&world.flow)
        .await;
}

fn deleted(id: &str, name: &str) -> Value {
    let mut gone = theirs("Deleted", false);
    gone["name"] = json!(id);
    gone["properties"]["displayName"] = json!(name);
    gone
}

fn restoring() -> String {
    format!("{}/restore", admin_path())
}

#[tokio::test]
async fn w46_a_deleted_flow_is_brought_back_by_one_request_and_read_back() {
    for (status, code, state, exit, verdict) in [
        (200, "", Some("Stopped"), 0, "applied"),
        (200, "", Some("Started"), 4, "changed_by_other"),
        (200, "", None, 4, "not_applied"),
        (
            409,
            "FlowNotInDeletedState",
            Some("Stopped"),
            4,
            "changed_by_other",
        ),
        (500, "AzureResourceManagerServerError", None, 4, "unknown"),
    ] {
        let world = administrator(false).await;
        lists(
            &world,
            vec![json!([deleted(FLOW, "Alpha"), deleted(OTHER, "Beta")])],
        )
        .await;
        let now = state.map(|state| theirs(state, false));
        let gone = json!({"error": {"code": "FlowNotFound", "message": "no"}});
        match now {
            Some(now) => answer(&world.flow, &admin_path(), &[], 200, now).await,
            None => answer(&world.flow, &admin_path(), &[], 404, gone).await,
        }
        let body = match status {
            200 => theirs("Stopped", false),
            _ => json!({"error": {"code": code, "message": "no"}}),
        };
        let response = ResponseTemplate::new(status).set_body_json(body);
        takes(&world.flow, "POST", &restoring(), response).await;
        let told = admin(&world, "restore", &["--yes"], exit).await;
        assert_eq!(told["results"]["write"], verdict, "{told}");
        let plan = &told["results"]["plan"];
        assert_eq!(plan["target"]["name"], "Alpha");
        assert_eq!(plan["target"]["flow"], FLOW);
        assert_eq!(changes(&world.flow).await.len(), 1);
        assert!(changes(&world.dataverse).await.is_empty());
    }
}

#[tokio::test]
async fn w46_nothing_is_sent_for_a_flow_that_is_not_plainly_deleted() {
    let mut with_row = deleted(FLOW, "Alpha");
    with_row["properties"]["workflowEntityId"] = json!(OTHER);
    // The same flow under another name, with a row.
    let mut beside = deleted(FLOW, "Beta");
    beside["properties"]["workflowEntityId"] = json!(OTHER);
    let without = |field: &str| {
        let mut gone = deleted(FLOW, "Alpha");
        gone["properties"].as_object_mut().unwrap().remove(field);
        json!([gone])
    };
    for (rows, exit, verdict) in [
        (json!([theirs("Stopped", false)]), 0, Some("not_needed")),
        (json!([deleted(OTHER, "Beta")]), 1, None),
        (json!([with_row]), 1, None),
        (
            json!([deleted(FLOW, "Alpha"), theirs("Stopped", false)]),
            1,
            None,
        ),
        (json!([deleted(FLOW, "Alpha"), {"properties": {}}]), 1, None),
        (
            json!([
                deleted(FLOW, "Alpha"),
                deleted(&FLOW.to_uppercase(), "Beta")
            ]),
            1,
            None,
        ),
        (without("state"), 1, None),
        (without("creator"), 1, None),
        (without("isManaged"), 1, None),
        (json!([deleted(FLOW, "Alpha"), beside]), 1, None),
        (without("lastModifiedTime"), 1, None),
    ] {
        let world = administrator(false).await;
        lists(&world, vec![rows.clone()]).await;
        let told = admin(&world, "restore", &["--yes"], exit).await;
        match verdict {
            Some(verdict) => assert_eq!(told["results"]["write"], verdict),
            None => assert_eq!(told["error"]["code"], "NotSent", "{rows}: {told}"),
        }
        assert!(changes(&world.flow).await.is_empty());
    }
    // An id of a row, a sign-in that only reads as an administrator, and --no-write.
    let world = administrator(false).await;
    let row = format!("workflow:{FLOW}");
    let args = ["admin", "flow", "restore", ENVIRONMENT, &row, "--json"];
    let told = document(&world.run(&args).await, 1);
    assert_eq!(told["error"]["code"], "NotSent");
    let told = admin(&world, "restore", &["--yes", "--no-write"], 1).await;
    assert_eq!(told["error"]["code"], "NotSent");
    let world = World::at_level_with_scope(&ALL, "admin-read", "User").await;
    let told = admin(&world, "restore", &["--yes"], 1).await;
    assert_eq!(told["error"]["code"], "NotSent");
    assert!(sent(&world.flow).await.is_empty());
}

#[tokio::test]
async fn w46_a_name_means_one_deleted_flow_and_a_changed_one_needs_a_new_plan() {
    let run = async |world: &World, more: &[&str], exit: i32| {
        let args = ["admin", "flow", "restore", ENVIRONMENT, "Alpha", "--json"];
        document(&world.run(&[&args[..], more].concat()).await, exit)
    };
    let world = administrator(false).await;
    // One of that name is there, and another was deleted.
    let mut there = theirs("Started", false);
    there["name"] = json!(OTHER);
    lists(&world, vec![json!([there, deleted(FLOW, "Alpha")])]).await;
    let told = run(&world, &["--dry-run"], 0).await;
    assert_eq!(told["results"]["plan"]["target"]["flow"], FLOW);
    assert_eq!(told["results"]["write"], "planned");

    let world = administrator(false).await;
    lists(
        &world,
        vec![json!([deleted(FLOW, "Alpha"), deleted(OTHER, "Alpha")])],
    )
    .await;
    let told = run(&world, &["--yes"], 1).await;
    let message = told["error"]["message"].as_str().unwrap();
    assert!(message.contains("several flows match"), "{told}");

    let world = administrator(false).await;
    let mut later = deleted(FLOW, "Alpha");
    later["properties"]["lastModifiedTime"] = json!("2026-02-02T00:00:00Z");
    lists(
        &world,
        vec![json!([deleted(FLOW, "Alpha")]), json!([later])],
    )
    .await;
    let told = run(&world, &["--yes"], 1).await;
    assert_eq!(told["error"]["code"], "PlanChanged");
    assert!(changes(&world.flow).await.is_empty());
}

#[tokio::test]
async fn w46_only_the_same_flow_seen_again_counts_as_brought_back() {
    let mut another = theirs("Stopped", false);
    another["name"] = json!(OTHER);
    another["properties"]["workflowEntityId"] = json!(FLOW);
    let mut silent = theirs("Stopped", false);
    silent["properties"]
        .as_object_mut()
        .unwrap()
        .remove("state");
    let gone = json!([deleted(FLOW, "Alpha")]);
    // It is not found by itself, and the list no longer has it either.
    for (now, later) in [
        (Some(another), &gone),
        (Some(silent), &gone),
        (None, &json!([])),
    ] {
        let world = administrator(false).await;
        lists(&world, vec![gone.clone(), gone.clone(), later.clone()]).await;
        reads(&world.flow, &admin_path(), vec![now]).await;
        takes(
            &world.flow,
            "POST",
            &restoring(),
            ResponseTemplate::new(409),
        )
        .await;
        let told = admin(&world, "restore", &["--yes"], 4).await;
        assert_eq!(told["results"]["write"], "unknown", "{told}");
    }
}

#[tokio::test]
async fn w46_dataverse_has_to_agree_that_there_is_no_row() {
    let rows = "/api/data/v9.2/workflows";
    for (found, exit) in [(json!([]), 0), (json!([row(0, 7)]), 1)] {
        let world = administrator(true).await;
        lists(&world, vec![json!([deleted(FLOW, "Alpha")])]).await;
        answer(&world.dataverse, rows, &[], 200, json!({"value": found})).await;
        let told = admin(&world, "restore", &["--dry-run"], exit).await;
        assert_eq!(told["results"]["write"] == "planned", exit == 0, "{told}");
    }
    // One that Dataverse does not answer for is left alone.
    let world = administrator(true).await;
    lists(&world, vec![json!([deleted(FLOW, "Alpha")])]).await;
    answer(&world.dataverse, rows, &[], 403, json!({})).await;
    admin(&world, "restore", &["--dry-run"], 1).await;
}

/// What `flow definition` saves of the flow of `theirs`.
fn saved_file() -> Value {
    json!({
        "format": "paflow.definition/1", "read_at": "2026-01-03T00:00:00Z", "tenant": TENANT,
        "environment": ENVIRONMENT, "source": {"surface": "flow-service", "route": "flow-service.flow"},
        "ids": {"service": FLOW, "workflow": null, "unique": null, "resource": null},
        "name": "Alpha before", "state": "on",
        "content": {
            "createdTime": "2026-01-01T00:00:00Z", "creator": {"objectId": STRANGER},
            "environment": {"name": ENVIRONMENT},
            "definition": {
                "triggers": {"Every day": {"type": "Recurrence"}},
                "actions": {
                    "Ask": {"type": "If", "actions": {"Yes": {"type": "Compose"}},
                        "else": {"actions": {"No": {"type": "Http",
                            "inputs": {"authentication": {"password": "canary-password-01"}}}}}},
                    "Choose": {"type": "Switch",
                        "cases": {"One": {"actions": {"First": {"type": "Compose"}}}},
                        "default": {"actions": {"Last": {"type": "Terminate"}}}},
                },
            },
        },
    })
}

/// The flow with a summary of just those steps, in the service's own order.
fn summed() -> Value {
    let mut found = theirs("Stopped", false);
    let kinds = ["Switch", "If", "Terminate", "Compose", "Http", "Compose"];
    let kinds = kinds.map(|kind| json!({"type": kind}));
    found["properties"]["definitionSummary"]["actions"] = json!(kinds);
    found
}

async fn with_saved(flow: Value, file: &str, more: &[&str], code: i32) -> (World, Value) {
    let world = administrator(false).await;
    let count = AtomicUsize::new(0);
    let next = move |_: &Request| match count.fetch_add(1, Ordering::SeqCst) {
        turn if turn < 4 + BEFORE => ResponseTemplate::new(200).set_body_json(&flow),
        _ => gone("FlowNotFound"),
    };
    Mock::given(method("GET"))
        .and(path(admin_path()))
        .respond_with(next)
        .mount(&world.flow)
        .await;
    let done = ResponseTemplate::new(200);
    takes(&world.flow, "DELETE", &admin_path(), done).await;
    let at = world.config_dir().join("before.json");
    std::fs::write(&at, file).unwrap();
    let option = ["--saved-definition", at.to_str().unwrap()];
    let told = admin(&world, "delete", &[&option[..], more].concat(), code).await;
    (world, told)
}

#[tokio::test]
async fn w47_a_definition_that_was_saved_before_is_named_in_the_plan_and_the_result() {
    let file = saved_file().to_string();
    let (world, told) = with_saved(summed(), &file, &["--dry-run"], 0).await;
    let plan = &told["results"]["plan"];
    let named = &plan["saved_definition"];
    assert_eq!(named["read_at"], "2026-01-03T00:00:00Z");
    assert_eq!(named["sha256"].as_str().unwrap().len(), 64);
    let at = world.config_dir().join("before.json");
    assert_eq!(named["path"], at.to_str().unwrap());
    let warnings = plan["warnings"].to_string();
    assert!(
        warnings.contains("did not give the flow's definition"),
        "{warnings}"
    );
    assert!(warnings.contains("says it is of this flow"), "{warnings}");
    assert!(warnings.contains("of the same kinds"), "{warnings}");
    assert!(!warnings.contains("paflow flow definition"), "{warnings}");

    let digest = plan["digest"].as_str().unwrap();
    let option = ["--saved-definition", at.to_str().unwrap(), "--yes"];
    let whole = [
        &option[..],
        &["--accept-unconditional", "--expect-digest", digest],
    ]
    .concat();
    // Another file is another plan, also one that says the same.
    std::fs::write(&at, format!("{file} ")).unwrap();
    let other = admin(&world, "delete", &whole, 1).await;
    assert_eq!(other["error"]["code"], "DigestMismatch");
    std::fs::write(&at, &file).unwrap();
    let done = admin(&world, "delete", &whole, 0).await["results"].clone();
    assert_eq!(done["write"], "applied");
    assert_eq!(&done["plan"]["saved_definition"], named);
    // It is only read.
    assert_eq!(std::fs::read_to_string(&at).unwrap(), file);
    let copy = std::fs::read_to_string(&copies(&world)[0]).unwrap();
    assert!(!copy.contains("canary-password-01"));
}

#[tokio::test]
async fn w47_a_file_about_anything_else_refuses_the_plan() {
    let changed = |at: &str, value: Value| {
        let mut file = saved_file();
        let (place, field) = at.rsplit_once('/').unwrap();
        file.pointer_mut(place).unwrap()[field] = value;
        file.to_string()
    };
    for (file, why) in [
        (changed("/tenant", json!(OTHER)), "another tenant"),
        (changed("/environment", json!(OTHER)), "another environment"),
        (
            changed("/content/environment/name", json!(OTHER)),
            "another environment",
        ),
        (changed("/ids/service", json!(OTHER)), "another flow"),
        (changed("/ids/service", Value::Null), "another flow"),
        (
            changed("/content/createdTime", json!("2026-01-01T00:00:01Z")),
            "another flow",
        ),
        (
            changed("/content/creator/objectId", json!(OTHER)),
            "another flow",
        ),
        (changed("/ids/workflow", json!(FLOW)), "a row in Dataverse"),
        (
            changed("/content/workflowEntityId", json!(FLOW)),
            "a row in Dataverse",
        ),
        (
            changed("/source/surface", json!("dataverse")),
            "a row in Dataverse",
        ),
        (changed("/read_at", json!("lately")), "when it was read"),
        (
            changed("/format", json!("paflow.backup/1")),
            "not one that can be used",
        ),
        (
            changed("/content/definition/actions/Ask/type", json!("Scope")),
            "other kinds",
        ),
        (
            changed("/content/definition/triggers", json!({})),
            "other kinds",
        ),
        (
            changed("/content/definition/actions/Ask/type", Value::Null),
            "what it is",
        ),
        (
            changed("/content/definition", Value::Null),
            "has no definition",
        ),
        (
            changed("/content/definition/actions/Ask/else", json!(["No"])),
            "what it is",
        ),
        (
            changed("/content/definition/actions/Choose/cases", json!("One")),
            "what it is",
        ),
        // Whole, but for a name that stands there twice.
        (
            saved_file()
                .to_string()
                .replacen('{', "{\"name\": \"Beta\", ", 1),
            "same key twice",
        ),
    ] {
        let (world, told) = with_saved(summed(), &file, &["--dry-run"], 1).await;
        assert_eq!(told["error"]["code"], "NotSent", "{why}: {told}");
        let message = told["error"]["message"].as_str().unwrap();
        assert!(message.contains(why), "{why}: {message}");
        assert!(!message.contains("lately"));
        assert!(changes(&world.flow).await.is_empty());
    }
    // A step that the service lists without a type hides a difference.
    let mut unclear = summed();
    unclear["properties"]["definitionSummary"]["actions"] = json!([{"type": "Terminate"}, {}]);
    let whole = saved_file().to_string();
    let (_, told) = with_saved(unclear, &whole, &["--dry-run"], 1).await;
    assert!(told.to_string().contains("cannot be compared"), "{told}");
    // An empty link is none, and an old file is seen by its triggers alone.
    let file = changed("/content/workflowEntityId", json!(""));
    with_saved(summed(), &file, &["--dry-run"], 0).await;
    let mut half = summed();
    let summary = half["properties"]["definitionSummary"]
        .as_object_mut()
        .unwrap();
    summary.remove("actions");
    let (_, told) = with_saved(half.clone(), &file, &["--dry-run"], 0).await;
    assert!(told.to_string().contains("only a part of the steps"));
    let old = changed(
        "/content/definition/triggers/Every day/type",
        json!("Request"),
    );
    with_saved(half, &old, &["--dry-run"], 1).await;
}

/// The file knows secrets that the administrator's answer does not hold.
#[tokio::test]
async fn w47_a_secret_that_only_the_file_holds_is_not_printed_and_the_plan_shows_its_hash() {
    let mut named = summed();
    named["properties"]["displayName"] = json!("Uses canary-password-01");
    let file = saved_file().to_string();
    // `World::run` fails on any canary, in either stream.
    let (world, told) = with_saved(named, &file, &["--dry-run"], 0).await;
    let plan = &told["results"]["plan"];
    assert!(plan["target"].to_string().contains("redacted"), "{plan}");
    let hash = plan["saved_definition"]["sha256"].as_str().unwrap();
    let at = world.config_dir().join("before.json");
    let whole = [
        "admin",
        "flow",
        "delete",
        ENVIRONMENT,
        FLOW,
        "--saved-definition",
        at.to_str().unwrap(),
        "--dry-run",
    ];
    let run = world.run(&whole).await;
    let shown = run.captured.stdout.text() + &run.captured.stderr.text();
    assert!(shown.contains(hash), "{shown}");
    assert!(shown.contains("saved file:"), "{shown}");
}

/// Once the plan is approved, the file is read again like the flow.
#[tokio::test]
async fn w47_a_file_that_changes_after_the_approval_stops_the_deletion() {
    let file = saved_file().to_string();
    let (world, told) = with_saved(summed(), &file, &["--dry-run"], 0).await;
    let digest = told["results"]["plan"]["digest"].as_str().unwrap();
    let at = world.config_dir().join("before.json");
    let (count, late) = (AtomicUsize::new(0), at.clone());
    let next = move |_: &Request| {
        // The last read of the first plan.
        if count.fetch_add(1, Ordering::SeqCst) == 1 {
            std::fs::write(&late, format!("{} ", saved_file())).unwrap();
        }
        ResponseTemplate::new(200).set_body_json(summed())
    };
    Mock::given(method("GET"))
        .and(path(admin_path()))
        .respond_with(next)
        .with_priority(1)
        .mount(&world.flow)
        .await;
    let whole = [
        "--saved-definition",
        at.to_str().unwrap(),
        "--yes",
        "--accept-unconditional",
        "--expect-digest",
        digest,
    ];
    let told = admin(&world, "delete", &whole, 1).await;
    assert_eq!(told["error"]["code"], "PlanChanged", "{told}");
    assert!(changes(&world.flow).await.is_empty());
}

#[tokio::test]
async fn w47_the_option_is_refused_where_the_copy_has_the_definition_and_opens_no_file_too_early() {
    let mut whole = summed();
    whole["properties"]["definition"] = json!({"triggers": {}});
    let file = saved_file().to_string();
    let (_, told) = with_saved(whole, &file, &["--dry-run"], 1).await;
    assert!(told["error"]["message"]
        .as_str()
        .unwrap()
        .contains("Leave it out"));

    // Without a summary the plan says that nothing was compared.
    let mut silent = summed();
    silent["properties"]["definitionSummary"] = json!({"triggers": [], "actions": []});
    let (_, told) = with_saved(silent, &file, &["--dry-run"], 0).await;
    let warnings = told["results"]["plan"]["warnings"].to_string();
    assert!(
        warnings.contains("nothing tells whether the file is old"),
        "{warnings}"
    );

    // --no-write comes first, and a folder is not a file.
    let world = administrator(false).await;
    let missing = [
        "--saved-definition",
        "no-such-file.json",
        "--yes",
        "--no-write",
    ];
    let told = admin(&world, "delete", &missing, 1).await;
    assert!(told["error"]["message"]
        .as_str()
        .unwrap()
        .contains("--no-write"));
    let folder = world.config_dir();
    let folder = ["--saved-definition", folder.to_str().unwrap(), "--dry-run"];
    let told = admin(&world, "delete", &folder, 1).await;
    assert!(told["error"]["message"]
        .as_str()
        .unwrap()
        .contains("is not a file"));
    assert!(sent(&world.flow).await.is_empty());
}

async fn turn_on(world: &World, first: &[&str], more: &[&str], code: i32) -> Value {
    let args = [
        first,
        &["flow", "enable", ENVIRONMENT, FLOW, "--json"],
        more,
    ]
    .concat();
    document(&world.run(&args).await, code)
}

/// The row through so many plans, off, and then these.
async fn row_that_is_off(plans: usize, after: Vec<Value>, response: ResponseTemplate) -> World {
    let world = World::at_level(&ALL, "write").await;
    environment(&world, true).await;
    let mut all = vec![Some(row(0, 7)); 2 * plans];
    all.extend(after.into_iter().map(Some));
    reads(&world.dataverse, &row_path(), all).await;
    takes(&world.dataverse, "PATCH", &row_path(), response).await;
    world
}

#[tokio::test]
async fn w48_a_row_is_turned_on_by_its_version_once_somebody_has_read_the_plan() {
    let world = row_that_is_off(4, vec![row(1, 8)], ResponseTemplate::new(204)).await;
    let plan = turn_on(&world, &[], &["--dry-run"], 0).await["results"]["plan"].clone();
    let warnings = plan["warnings"].to_string();
    assert!(warnings.contains("it can run at once"), "{warnings}");
    assert!(
        warnings.contains("does not show that it works"),
        "{warnings}"
    );
    // It can start work, so --yes alone is not enough.
    let told = turn_on(&world, &[], &["--yes"], 3).await;
    assert_eq!(told["error"]["code"], "DigestRequired");
    assert!(changes(&world.dataverse).await.is_empty());
    let digest = plan["digest"].as_str().unwrap();
    let approved = ["--yes", "--expect-digest", digest];
    let told = turn_on(&world, &[], &approved, 0).await["results"].clone();
    assert_eq!(told["write"], "applied");
    let made = changes(&world.dataverse).await;
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].headers["if-match"], "W/\"7\"");
    let body: Value = serde_json::from_slice(&made[0].body).unwrap();
    assert_eq!(body, json!({"statecode": 1, "statuscode": 2}));
    assert!(changes(&world.flow).await.is_empty());
}

/// An unbound connection reference and a definition that cannot work both get
/// 400, and the row keeps its state and its version (Observed 2026-12-29).
#[tokio::test]
async fn w48_a_flow_that_the_service_does_not_turn_on_is_as_it_was() {
    let body = json!({"error": {"code": "0x80060467", "message": "connections are missing"}});
    let refused = ResponseTemplate::new(400).set_body_json(body);
    let world = row_that_is_off(3, vec![row(0, 7)], refused).await;
    let plan = turn_on(&world, &[], &["--dry-run"], 0).await["results"]["plan"].clone();
    let approved = ["--yes", "--expect-digest", plan["digest"].as_str().unwrap()];
    let told = turn_on(&world, &[], &approved, 1).await;
    assert_eq!(told["results"]["write"], "rejected_unchanged");
    let error = told["error"].to_string();
    assert!(error.contains("connections are missing"), "{error}");
    assert_eq!(changes(&world.dataverse).await.len(), 1);
}

/// What the service lets an account turn off, it need not let it turn on.
#[tokio::test]
async fn w48_an_account_without_an_entitlement_is_told_who_else_can() {
    let body = json!({"error": {"code": "NoActiveEntitlements", "message": "no entitlements"}});
    let refused = ResponseTemplate::new(403).set_body_json(body);
    let world = row_that_is_off(3, vec![row(0, 7)], refused).await;
    let plan = turn_on(&world, &[], &["--dry-run"], 0).await["results"]["plan"].clone();
    let approved = ["--yes", "--expect-digest", plan["digest"].as_str().unwrap()];
    let told = turn_on(&world, &[], &approved, 1).await;
    assert_eq!(told["results"]["write"], "rejected_unchanged");
    let error = told["error"].to_string();
    assert!(error.contains("probably has no licence"), "{error}");
    assert!(error.contains("may be able to"), "{error}");
}

#[tokio::test]
async fn w48_only_a_flow_that_is_plainly_off_is_turned_on() {
    let world = with_row(vec![], ResponseTemplate::new(204)).await;
    let told = turn_on(&world, &[], &["--yes"], 0).await["results"].clone();
    assert_eq!(told["write"], "not_needed");
    let mut suspended = record("Suspended");
    suspended["properties"]["flowSuspensionReason"] = json!("Throttled");
    let mut strangers = record("Stopped");
    strangers["properties"]["creator"]["objectId"] = json!(STRANGER);
    for (flow, why) in [
        (suspended, "suspended"),
        (strangers, "somebody else"),
        (record("Resting"), "whether the flow is on"),
    ] {
        let world = World::at_level(&ALL, "write").await;
        environment(&world, false).await;
        reads(&world.flow, &flow_path(), vec![Some(flow)]).await;
        let told = turn_on(&world, &[], &["--dry-run"], 1).await;
        let message = told["error"]["message"].as_str().unwrap();
        assert!(message.contains(why), "{why}: {message}");
    }
    // Dataverse says off, and the flow service on.
    let world = row_that_is_off(1, vec![], ResponseTemplate::new(204)).await;
    reads(&world.flow, &flow_path(), vec![Some(linked(FLOW))]).await;
    let told = turn_on(&world, &[], &["--dry-run"], 1).await;
    assert!(told.to_string().contains("do not agree"), "{told}");
    // What its runs can reach is in the plan, or that nobody said.
    let bound = |source: Value| {
        let used = json!({"properties": {"definition": {}, "connectionReferences": {
            "shared_office365": {
                "api": {"name": "shared_office365"}, "runtimeSource": source,
                "connection": {"connectionReferenceLogicalName": "contoso_mail"}}}}});
        let mut row = row(0, 7);
        row["clientdata"] = json!(used.to_string());
        row
    };
    let mail = "shared_office365 (contoso_mail)";
    for (row, named) in [
        (bound(Value::Null), Some(mail.to_owned())),
        (bound(json!("something new")), Some(mail.to_owned())),
        (
            bound(json!("embedded")),
            Some(format!("{mail}, kept in the flow")),
        ),
        (
            bound(json!("invoker")),
            Some(format!("{mail}, used as whoever starts the flow")),
        ),
        (row(0, 7), None),
    ] {
        let world = World::at_level(&ALL, "write").await;
        environment(&world, true).await;
        reads(&world.dataverse, &row_path(), vec![Some(row)]).await;
        let plan = turn_on(&world, &[], &["--dry-run"], 0).await["results"]["plan"].clone();
        match named {
            Some(named) => assert_eq!(plan["target"]["connections"], named),
            None => assert!(plan["warnings"].to_string().contains("which connections")),
        }
    }
    let told = turn_on(&world, &[], &["--yes", "--no-write"], 1).await;
    assert_eq!(told["error"]["code"], "NotSent");
    assert!(changes(&world.dataverse).await.is_empty());
}

/// Nothing guards that request, so what is turned on could be something else.
#[tokio::test]
async fn w48_a_flow_without_a_row_is_turned_on_by_the_route_of_whoever_asks() {
    for administers in [false, true] {
        let (world, at, first) = match administers {
            true => (administrator(false).await, admin_path(), &["admin"][..]),
            false => {
                let world = World::at_level(&ALL, "write").await;
                environment(&world, false).await;
                (world, flow_path(), &[][..])
            }
        };
        let now = |state: &str| match administers {
            true => theirs(state, false),
            false => record(state),
        };
        let mut all = vec![Some(now("Stopped")); 2 * 4];
        all.push(Some(now("Started")));
        reads(&world.flow, &at, all).await;
        let start = format!("{at}/start");
        takes(&world.flow, "POST", &start, ResponseTemplate::new(200)).await;
        let plan = turn_on(&world, first, &["--dry-run"], 0).await["results"]["plan"].clone();
        let digest = plan["digest"].as_str().unwrap();
        let approved = ["--yes", "--expect-digest", digest];
        let told = turn_on(&world, first, &approved, 3).await;
        assert_eq!(told["error"]["code"], "UnconditionalNotAccepted");
        assert!(changes(&world.flow).await.is_empty());
        let whole = [&approved[..], &["--accept-unconditional"]].concat();
        let told = turn_on(&world, first, &whole, 0).await["results"].clone();
        assert_eq!(told["write"], "applied");
        let made = changes(&world.flow).await;
        assert_eq!(made.len(), 1);
        assert_eq!(made[0].url.path(), start);
        assert!(made[0].body.is_empty());
    }
}

/// A word that this version does not know says neither on nor off.
#[tokio::test]
async fn w48_a_state_that_nobody_knows_after_the_change_leaves_it_open() {
    for (what, from) in [("enable", "Stopped"), ("disable", "Started")] {
        let world = World::at_level(&ALL, "write").await;
        environment(&world, false).await;
        let mut all = vec![Some(record(from)); 2 * 3];
        all.push(Some(record("Resting")));
        reads(&world.flow, &flow_path(), all).await;
        let word = if what == "enable" { "start" } else { "stop" };
        let at = format!("{}/{word}", flow_path());
        takes(&world.flow, "POST", &at, ResponseTemplate::new(200)).await;
        let args = ["flow", what, ENVIRONMENT, FLOW, "--json"];
        let plan = document(&world.run(&[&args[..], &["--dry-run"]].concat()).await, 0);
        let digest = plan["results"]["plan"]["digest"].as_str().unwrap();
        let mut whole = [&args[..], &["--yes", "--expect-digest", digest]].concat();
        if what == "enable" {
            whole.push("--accept-unconditional");
        }
        let told = document(&world.run(&whole).await, 4);
        assert_eq!(told["results"]["write"], "unknown", "{what}");
        assert_eq!(changes(&world.flow).await.len(), 1);
    }
}

const GOING: &str = "08584000000000000000000000001CU02";

fn run_path() -> String {
    format!("{}/runs/{GOING}", flow_path())
}

fn going(status: &str) -> Value {
    json!({"name": GOING, "properties": {
        "status": status, "startTime": "2026-01-02T00:00:00Z",
        "trigger": {"name": "manual"},
    }})
}

/// A run of the caller's flow, which reads like this in turn.
async fn with_run(runs: &[&str], response: ResponseTemplate) -> World {
    let world = World::at_level(&ALL, "write").await;
    environment(&world, false).await;
    reads(&world.flow, &flow_path(), vec![Some(record("Started"))]).await;
    let runs = runs.iter().map(|status| Some(going(status))).collect();
    reads(&world.flow, &run_path(), runs).await;
    let cancel = format!("{}/cancel", run_path());
    takes(&world.flow, "POST", &cancel, response).await;
    world
}

async fn cancel(world: &World, more: &[&str], code: i32) -> Value {
    let args = ["run", "cancel", ENVIRONMENT, FLOW, GOING, "--json"];
    document(&world.run(&[&args[..], more].concat()).await, code)
}

async fn approved_cancel(world: &World, code: i32) -> Value {
    let plan = cancel(world, &["--dry-run"], 0).await["results"]["plan"].clone();
    assert_eq!(plan["target"]["run"], GOING);
    let digest = plan["digest"].as_str().unwrap();
    cancel(world, &["--yes", "--expect-digest", digest], code).await
}

#[tokio::test]
async fn w49_a_run_is_cancelled_once_and_read_back() {
    let turns = ["Running", "Running", "Running", "Running", "Cancelled"];
    let world = with_run(&turns, ResponseTemplate::new(200)).await;
    let told = cancel(&world, &["--yes"], 3).await;
    assert_eq!(told["error"]["code"], "DigestRequired");
    assert!(changes(&world.flow).await.is_empty());
    let told = approved_cancel(&world, 0).await["results"].clone();
    assert_eq!(told["write"], "applied");
    let made = changes(&world.flow).await;
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].url.path(), format!("{}/cancel", run_path()));
    assert!(made[0].body.is_empty());
    // A person types which run: the end of its id, since runs begin alike.
    let args = ["run", "cancel", ENVIRONMENT, FLOW, GOING];
    for (typed, code) in [("08584000", 3), ("y", 3), ("0001CU02", 0)] {
        let world = match code {
            0 => with_run(&turns[2..], ResponseTemplate::new(200)).await,
            _ => with_run(&["Running"], ResponseTemplate::new(200)).await,
        };
        let run = world
            .run_with(&args, |env| {
                env.stdin_is_terminal = true;
                env.stderr_is_terminal = true;
                env.input = Arc::new(ScriptedInput::new(&[typed]));
            })
            .await;
        assert_eq!(run.outcome.exit_code, code, "{typed}");
        let made = changes(&world.flow).await.len();
        assert_eq!(made, usize::from(code == 0), "{typed}");
    }
}

/// The flow is looked up by the rules of every change.
#[tokio::test]
async fn w49_whose_run_it_is_and_which_flow_has_to_be_plain() {
    // An owner that cannot be read is not the creator.
    let world = World::at_level(&ALL, "write").await;
    environment(&world, false).await;
    let mut unread = record("Started");
    unread["properties"]["owningUser"] = json!({"id": OTHER});
    reads(&world.flow, &flow_path(), vec![Some(unread)]).await;
    reads(&world.flow, &run_path(), vec![Some(going("Running"))]).await;
    cancel(&world, &["--dry-run"], 1).await;
    // The id is of one flow here and of another there.
    let world = with_row(vec![], ResponseTemplate::new(204)).await;
    reads(&world.flow, &flow_path(), vec![Some(linked(OTHER))]).await;
    reads(&world.flow, &run_path(), vec![Some(going("Running"))]).await;
    cancel(&world, &["--dry-run"], 1).await;
    // A row of the caller's own, whose run the flow service has.
    let world = with_row(vec![], ResponseTemplate::new(204)).await;
    reads(&world.flow, &run_path(), vec![Some(going("Running"))]).await;
    let told = cancel(&world, &["--dry-run"], 0).await;
    assert_eq!(told["results"]["plan"]["target"]["owner"], USER);
}

/// The service answers 400 for a run that has ended (Observed 2026-12-29).
#[tokio::test]
async fn w49_what_became_of_the_run_is_what_the_read_afterwards_shows() {
    let ended = || {
        let body = json!({"error": {"code": "AzureResourceManagerRequestFailed",
            "message": "WorkflowRunCanNotBeCancelled"}});
        ResponseTemplate::new(400).set_body_json(body)
    };
    let going = ["Running"; 3];
    for (response, after, verdict, code) in [
        (ended(), "Succeeded", "changed_by_other", 4),
        (ended(), "Running", "rejected_unchanged", 1),
        (
            ResponseTemplate::new(200),
            "Succeeded",
            "changed_by_other",
            4,
        ),
        (ResponseTemplate::new(200), "Running", "not_applied", 4),
        (ResponseTemplate::new(500), "Cancelled", "applied", 0),
        (ResponseTemplate::new(200), "Dissolved", "unknown", 4),
        (ResponseTemplate::new(200), "Waiting", "not_applied", 4),
    ] {
        let world = with_run(&[&going[..], &[after]].concat(), response).await;
        let told = approved_cancel(&world, code).await;
        assert_eq!(told["results"]["write"], verdict, "{after}");
        assert_eq!(changes(&world.flow).await.len(), 1);
    }
    // Another run in the place of the one that was approved.
    let world = with_run(&going, ResponseTemplate::new(200)).await;
    let count = AtomicUsize::new(0);
    let next = move |_: &Request| {
        let late = count.fetch_add(1, Ordering::SeqCst) >= going.len();
        let mut run = self::going(if late { "Cancelled" } else { "Running" });
        if late {
            run["properties"]["startTime"] = json!("2026-01-03T00:00:00Z");
        }
        ResponseTemplate::new(200).set_body_json(run)
    };
    Mock::given(method("GET"))
        .and(path(run_path()))
        .respond_with(next)
        .with_priority(1)
        .mount(&world.flow)
        .await;
    assert_eq!(
        approved_cancel(&world, 4).await["results"]["write"],
        "unknown"
    );
    // It ended while somebody read the plan.
    let world = with_run(&["Running", "Running", "Succeeded"], ended()).await;
    let told = approved_cancel(&world, 1).await;
    assert_eq!(told["results"]["write"], "not_sent");
    assert!(changes(&world.flow).await.is_empty());
}

#[tokio::test]
async fn w49_only_a_run_that_is_going_of_the_callers_own_flow_is_cancelled() {
    for (status, code, why) in [
        ("Cancelled", 0, "cancelled already"),
        ("Succeeded", 1, "has ended: succeeded"),
        ("Failed", 1, "has ended: failed"),
        ("Dissolved", 1, "whether the run is going"),
        ("Suspended", 1, "whether the run is going"),
    ] {
        let world = with_run(&[status], ResponseTemplate::new(200)).await;
        let told = cancel(&world, &["--dry-run"], code).await.to_string();
        assert!(told.contains(why), "{status}: {told}");
    }
    let world = World::at_level(&ALL, "write").await;
    environment(&world, false).await;
    let mut strangers = record("Started");
    strangers["properties"]["creator"]["objectId"] = json!(STRANGER);
    reads(&world.flow, &flow_path(), vec![Some(strangers)]).await;
    reads(&world.flow, &run_path(), vec![Some(going("Running"))]).await;
    let told = cancel(&world, &["--dry-run"], 1).await.to_string();
    assert!(told.contains("somebody else"), "{told}");
    // No default stands in for the environment, and --no-write comes first.
    let world = with_run(&["Running"], ResponseTemplate::new(200)).await;
    let alone = ["run", "cancel", FLOW, GOING, "--dry-run", "--json"];
    let run = world
        .run_with(&alone, |env| {
            env.vars.insert("PAFLOW_ENV".into(), ENVIRONMENT.into());
        })
        .await;
    assert_eq!(document(&run, 1)["error"]["code"], "NotSent");
    assert!(sent(&world.flow).await.is_empty());
    cancel(&world, &["--yes", "--no-write"], 1).await;
    assert!(changes(&world.flow).await.is_empty());
}

/// A row whose definition has a connection and something that looks like a
/// secret, with one more step for each `extra`.
fn stored(version: u32, extra: &str) -> (Value, Value) {
    let mut actions = json!({"Say": {"type": "Compose", "runAfter": {}, "inputs": "one"}});
    if !extra.is_empty() {
        actions[extra] = json!({"type": "Compose", "runAfter": {}, "inputs": "made-up-value-9"});
    }
    let content = json!({"schemaVersion": "1.0.0.0", "properties": {
        "definition": {"triggers": {}, "actions": actions},
        "connectionReferences": {"shared_office365": {
            "api": {"name": "shared_office365"},
            "connection": {"connectionReferenceLogicalName": "contoso_mail"}}}}});
    let mut row = row(1, version);
    row["clientdata"] = json!(content.to_string());
    (row, content)
}

/// A file that `flow definition --source dataverse` could have saved.
fn saved_row(world: &World, content: &Value, change: impl Fn(&mut Value)) -> String {
    let mut envelope = json!({
        "format": "paflow.definition/1", "read_at": "2026-01-03T00:00:00Z", "tenant": TENANT,
        "environment": ENVIRONMENT, "organisation": ORGANISATION,
        "source": {"surface": "dataverse", "route": "dataverse.workflow"},
        "ids": {"workflow": FLOW}, "name": "Alpha", "state": "on", "content": content,
    });
    change(&mut envelope);
    let at = world.config_dir().join("edited.json");
    std::fs::write(&at, envelope.to_string()).unwrap();
    at.to_str().unwrap().to_owned()
}

async fn updates(plans: usize, after: Vec<Value>, response: ResponseTemplate) -> World {
    let world = World::at_level(&ALL, "write").await;
    environment(&world, true).await;
    let mut all = vec![Some(stored(7, "").0); 2 * plans];
    all.extend(after.into_iter().map(Some));
    reads(&world.dataverse, &row_path(), all).await;
    takes(&world.dataverse, "PATCH", &row_path(), response).await;
    world
}

async fn update(world: &World, file: &str, more: &[&str], code: i32) -> Value {
    let args = [
        "flow",
        "update",
        ENVIRONMENT,
        FLOW,
        "--definition",
        file,
        "--json",
    ];
    document(&world.run(&[&args[..], more].concat()).await, code)
}

/// The whole of what is stored is replaced by its version, and what was there is
/// saved before.
#[tokio::test]
async fn w50_a_definition_is_replaced_by_the_version_that_the_plan_was_made_from() {
    let wanted = stored(8, "More");
    let world = updates(4, vec![wanted.0.clone()], ResponseTemplate::new(204)).await;
    let file = saved_row(&world, &wanted.1, |_| {});
    let told = update(&world, &file, &["--dry-run"], 0).await;
    let plan = &told["results"]["plan"];
    let effects = plan["effects"].to_string();
    assert!(effects.contains("differs in 1 place:"), "{effects}");
    assert!(
        effects.contains("adds $.properties.definition.actions.More"),
        "{effects}"
    );
    assert_eq!(
        plan["target"]["connections"],
        "shared_office365 (contoso_mail)"
    );
    assert!(
        plan["warnings"].to_string().contains("the flow is on"),
        "{plan}"
    );
    // A definition can hold a secret that nobody recognised.
    assert_eq!(plan["body"]["withheld"], true);
    assert!(!told.to_string().contains("made-up-value-9"), "{told}");
    let told = update(&world, &file, &["--yes"], 3).await;
    assert_eq!(told["error"]["code"], "DigestRequired");
    assert!(changes(&world.dataverse).await.is_empty());
    let approved = ["--yes", "--expect-digest", plan["digest"].as_str().unwrap()];
    let told = update(&world, &file, &approved, 0).await;
    assert_eq!(told["results"]["write"], "applied");
    let made = changes(&world.dataverse).await;
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].headers["if-match"], "W/\"7\"");
    let body: Value = serde_json::from_slice(&made[0].body).unwrap();
    assert_eq!(
        body.as_object().unwrap().len(),
        1,
        "state and content are separate"
    );
    let sent: Value = serde_json::from_str(body["clientdata"].as_str().unwrap()).unwrap();
    assert_eq!(sent, wanted.1);
    let kept = copies(&world);
    assert_eq!(kept.len(), 1);
    let kept: Value = serde_json::from_slice(&std::fs::read(&kept[0]).unwrap()).unwrap();
    assert_eq!(kept["definition"]["content"], stored(7, "").1);
}

/// A plan for a person withholds it too.
#[tokio::test]
async fn w50_the_text_of_the_plan_does_not_show_the_definition() {
    let wanted = stored(8, "More");
    let world = updates(1, vec![], ResponseTemplate::new(204)).await;
    let file = saved_row(&world, &wanted.1, |_| {});
    let args = [
        "flow",
        "update",
        ENVIRONMENT,
        FLOW,
        "--definition",
        &file,
        "--dry-run",
    ];
    let ran = world.run(&args).await;
    let ran = format!(
        "{}{}",
        ran.captured.stdout.text(),
        ran.captured.stderr.text()
    );
    assert!(ran.contains("withheld"), "{ran}");
    assert!(!ran.contains("made-up-value-9"), "{ran}");
}

/// Another version, and a definition that the service finds invalid, both leave
/// the row as it was (Observed 2026-12-29).
#[tokio::test]
async fn w50_a_refused_definition_is_told_apart_from_somebody_elses_change() {
    let wanted = stored(8, "More").1;
    let refusal = |status, code| {
        let body = json!({"error": {"code": code, "message": "no"}});
        ResponseTemplate::new(status).set_body_json(body)
    };
    for (response, after, write) in [
        (
            refusal(400, "0x80060467"),
            stored(7, "").0,
            "rejected_unchanged",
        ),
        (
            refusal(412, "0x80060882"),
            stored(9, "Theirs").0,
            "changed_by_other",
        ),
        (
            ResponseTemplate::new(204),
            stored(9, "Theirs").0,
            "changed_by_other",
        ),
    ] {
        let world = updates(3, vec![after], response).await;
        let file = saved_row(&world, &wanted, |_| {});
        let plan = update(&world, &file, &["--dry-run"], 0).await["results"]["plan"].clone();
        let whole = ["--yes", "--expect-digest", plan["digest"].as_str().unwrap()];
        let code = if write == "changed_by_other" { 4 } else { 1 };
        let told = update(&world, &file, &whole, code).await;
        assert_eq!(told["results"]["write"], write, "{told}");
        assert_eq!(changes(&world.dataverse).await.len(), 1);
    }
}

#[tokio::test]
async fn w50_only_a_file_of_this_flow_that_keeps_its_connections_is_put_there() {
    type Change = fn(&mut Value);
    let uses = "/content/properties/connectionReferences";
    assert!(stored(7, "").1.pointer(&uses["/content".len()..]).is_some());
    let cases: [(&str, Change); 7] = [
        ("another flow", |file| {
            file["ids"]["workflow"] = json!(OTHER)
        }),
        ("another tenant", |file| file["tenant"] = json!(OTHER)),
        ("another environment", |file| {
            file["environment"] = json!(OTHER)
        }),
        ("--source dataverse", |file| {
            file["source"]["surface"] = json!("flow-service")
        }),
        ("shared_office365", |file| {
            file["content"]["properties"]["connectionReferences"] = json!({})
        }),
        ("shared_office365", |file| {
            file["content"]["properties"]["connectionReferences"]["shared_office365"]
                ["connection"]["connectionReferenceLogicalName"] = json!("contoso_other")
        }),
        ("no definition", |file| {
            file["content"]["properties"]["definition"] = Value::Null
        }),
    ];
    for (why, change) in cases {
        let world = updates(1, vec![], ResponseTemplate::new(204)).await;
        let file = saved_row(&world, &stored(7, "More").1, change);
        let told = update(&world, &file, &["--dry-run"], 1).await;
        assert_eq!(told["error"]["code"], "NotSent", "{why}");
        let message = told["error"]["message"].as_str().unwrap();
        assert!(message.contains(why), "{why}: {message}");
    }
    // The same definition is no change.
    let world = updates(1, vec![], ResponseTemplate::new(204)).await;
    let file = saved_row(&world, &stored(7, "").1, |_| {});
    assert_eq!(
        update(&world, &file, &["--yes"], 0).await["results"]["write"],
        "not_needed"
    );
    // The form of one service is not that of the other.
    let world = World::at_level(&ALL, "write").await;
    environment(&world, false).await;
    reads(&world.flow, &flow_path(), vec![Some(record("Started"))]).await;
    let file = saved_row(&world, &stored(7, "More").1, |_| {});
    let told = update(&world, &file, &["--dry-run"], 1).await;
    assert!(told.to_string().contains("no row there"), "{told}");
}

/// A managed flow is changed where its solution is made.
#[tokio::test]
async fn w50_a_managed_flow_keeps_its_definition() {
    let world = World::at_level(&ALL, "write").await;
    environment(&world, true).await;
    let mut managed = stored(7, "").0;
    managed["ismanaged"] = json!(true);
    reads(&world.dataverse, &row_path(), vec![Some(managed)]).await;
    let file = saved_row(&world, &stored(7, "More").1, |_| {});
    let told = update(&world, &file, &["--dry-run"], 1).await;
    assert!(told.to_string().contains("managed"), "{told}");
}

/// A key that is a secret stands in a path in another form, and is hidden there
/// too. A connection that is bound twice is named by both.
#[tokio::test]
async fn w50_the_places_of_a_plan_hide_a_secret_and_its_connections_are_whole() {
    let mut wanted = stored(8, "More").1;
    let secret = "client_secret=abc'def123456";
    wanted["properties"]["definition"]["actions"][secret] = json!({"type": "Compose"});
    let uses = &mut wanted["properties"]["connectionReferences"];
    uses["second"] = json!({"api": {"name": "shared_sql"}, "connection": {
        "connectionReferenceLogicalName": "contoso_sql", "name": "made-up-connection"}});
    uses["third"] = json!({"connection": {"name": "made-up-other"}});
    uses["code=abc'def789\n"] = json!({"connection": {"name": "made-up-last"}});
    let world = updates(1, vec![], ResponseTemplate::new(204)).await;
    let file = saved_row(&world, &wanted, |_| {});
    let told = update(&world, &file, &["--dry-run"], 0).await;
    let effects = told["results"]["plan"]["effects"].to_string();
    assert!(!effects.contains("def123456"), "{effects}");
    let names = told["results"]["plan"]["target"]["connections"]
        .as_str()
        .unwrap();
    assert!(!names.contains("def789"), "{names}");
    assert!(names.contains("made-up-last"), "{names}");
    for name in [
        "shared_office365 (contoso_mail)",
        "shared_sql (contoso_sql, made-up-connection)",
        "third, whose connector is not named (made-up-other)",
    ] {
        assert!(names.contains(name), "{names}");
    }
}

/// A reference whose key is a secret is not named when the file lacks it.
#[tokio::test]
async fn w50_a_refusal_hides_the_key_of_a_reference() {
    let secret = "code=abc'def789\n";
    let mut row = stored(7, "");
    let mut content = row.1.clone();
    content["properties"]["connectionReferences"][secret] =
        json!({"connection": {"name": "made-up-last"}});
    row.0["clientdata"] = json!(content.to_string());
    let world = World::at_level(&ALL, "write").await;
    environment(&world, true).await;
    reads(&world.dataverse, &row_path(), vec![Some(row.0); 2]).await;
    let file = saved_row(&world, &stored(7, "More").1, |_| {});
    let told = update(&world, &file, &["--dry-run"], 1).await.to_string();
    assert!(told.contains("removes or changes the connection"), "{told}");
    assert!(!told.contains("def789"), "{told}");
}

/// When one service begins to say that the flow is on, the approved plan is not
/// the plan any more.
#[tokio::test]
async fn w50_a_flow_that_turns_out_to_be_on_needs_another_approval() {
    let off = |mut row: Value| {
        (row["statecode"], row["statuscode"]) = (json!(0), json!(1));
        row
    };
    let mut digests = Vec::new();
    for on in [false, true] {
        let world = World::at_level(&ALL, "write").await;
        environment(&world, true).await;
        reads(
            &world.dataverse,
            &row_path(),
            vec![Some(off(stored(7, "").0))],
        )
        .await;
        let mut there = linked(FLOW);
        there["properties"]["state"] = json!(if on { "Started" } else { "Stopped" });
        reads(&world.flow, &flow_path(), vec![Some(there)]).await;
        let file = saved_row(&world, &stored(7, "More").1, |_| {});
        let plan = update(&world, &file, &["--dry-run"], 0).await["results"]["plan"].clone();
        assert_eq!(
            plan["target"]["applies"].to_string().contains("next run"),
            on
        );
        digests.push(plan["digest"].clone());
    }
    assert_ne!(digests[0], digests[1]);
}

/// The service that has the flow is the one that is needed, and `doctor` knows.
#[tokio::test]
async fn w50_doctor_says_which_service_an_update_needs() {
    for (services, without_a_row) in [
        (&ALL[..], "have"),
        // It is not known yet whether the flow has a row.
        (&["flow-service", "power-platform-api"][..], "unknown"),
        (&["dataverse", "power-platform-api"][..], "missing"),
    ] {
        let with_a_row = match services.contains(&"dataverse") {
            true => "have",
            false => "missing",
        };
        let world = World::at_level(services, "write").await;
        for (flow, status) in [
            (format!("service:{FLOW}"), without_a_row),
            (format!("workflow:{FLOW}"), with_a_row),
        ] {
            let whole = format!("flow update Dev {flow} --definition flow.json");
            let told = document(&world.run(&["doctor", "--for", &whole, "--json"]).await, 0);
            assert_eq!(told["results"][0]["status"], status, "{told}");
        }
    }
}

/// A flow that no database holds, with a connection that a step uses. `text` is
/// what a step says, and `minute` when it was changed.
fn bare(text: &str, minute: u32) -> Value {
    let mut flow = record("Started");
    flow["properties"]["lastModifiedTime"] = json!(format!("2026-01-02T00:{minute:02}:00Z"));
    flow["properties"]["definition"] = json!({"triggers": {}, "actions": {
        "Say": {"type": "Compose", "runAfter": {}, "inputs": text},
        "Send": {"type": "OpenApiConnection", "runAfter": {}, "inputs": {"host": {
            "connectionName": "shared_office365"}}}}});
    flow["properties"]["connectionReferences"] = json!({"shared_office365": {
        "connectionName": "made-up-connection", "source": "Embedded",
        "id": "/providers/Microsoft.PowerApps/apis/shared_office365",
        "displayName": "Office 365 Outlook"}});
    flow
}

/// A file that `flow definition` could have saved of it.
fn saved_bare(world: &World, flow: &Value, change: impl Fn(&mut Value)) -> String {
    saved_row(world, &flow["properties"], |file| {
        file["source"] = json!({"surface": "flow-service", "route": "flow-service.flow"});
        file["ids"] = json!({"service": FLOW});
        file.as_object_mut().unwrap().remove("organisation");
        change(file);
    })
}

/// It is there as `reads`, one after the other, and the last one for ever.
async fn bare_updates(all: Vec<Value>, response: ResponseTemplate) -> World {
    let world = World::at_level(&ALL, "write").await;
    environment(&world, false).await;
    let all = all.into_iter().map(Some).collect();
    reads(&world.flow, &flow_path(), all).await;
    takes(&world.flow, "PATCH", &flow_path(), response).await;
    world
}

/// Two reads for each of the three plans, and then `after`.
fn bare_then(after: Value) -> Vec<Value> {
    let mut all = vec![bare("one", 0); 6];
    all.push(after);
    all
}

async fn approved_update(world: &World, file: &str, code: i32) -> Value {
    let plan = update(world, file, &["--dry-run"], 0).await["results"]["plan"].clone();
    let digest = plan["digest"].as_str().unwrap();
    let whole = ["--yes", "--accept-unconditional", "--expect-digest", digest];
    update(world, file, &whole, code).await
}

/// Nothing guards it, so that has to be accepted. The connections go along as
/// they are in the flow, because the service takes away those that are left out.
#[tokio::test]
async fn w54_a_flow_without_a_row_gets_its_definition_and_keeps_its_connections() {
    let ok = ResponseTemplate::new(200).set_body_json(json!({}));
    let world = bare_updates(vec![bare("one", 0)], ok.clone()).await;
    let file = saved_bare(&world, &bare("two", 0), |_| {});
    let plan = update(&world, &file, &["--dry-run"], 0).await["results"]["plan"].clone();
    let effects = plan["effects"].to_string();
    assert!(effects.contains("differs in 1 place:"), "{effects}");
    assert!(
        effects.contains("changes $.definition.actions.Say.inputs"),
        "{effects}"
    );
    assert!(plan["warnings"].to_string().contains("no precondition"));
    assert_eq!(plan["body"]["withheld"], true);
    let connections = plan["target"]["connections"].as_str().unwrap();
    assert!(connections.contains("kept in the flow"), "{connections}");
    // Without the acknowledgement nothing is sent.
    let whole = ["--yes", "--expect-digest", plan["digest"].as_str().unwrap()];
    update(&world, &file, &whole, 3).await;
    assert!(changes(&world.flow).await.is_empty());

    let world = bare_updates(bare_then(bare("two", 5)), ok).await;
    let mut wanted = bare("two", 0);
    // How a connection looks may differ, and what is sent is what the flow has.
    wanted["properties"]["connectionReferences"]["shared_office365"]["displayName"] = json!("Old");
    let file = saved_bare(&world, &wanted, |_| {});
    let told = approved_update(&world, &file, 0).await;
    assert_eq!(told["results"]["write"], "applied", "{told}");
    let made = changes(&world.flow).await;
    assert_eq!(made.len(), 1);
    assert!(!made[0].headers.contains_key("if-match"));
    let body: Value = serde_json::from_slice(&made[0].body).unwrap();
    let there = bare("one", 0)["properties"].clone();
    let expected = json!({"properties": {
        "definition": bare("two", 0)["properties"]["definition"],
        "connectionReferences": there["connectionReferences"]}});
    assert_eq!(body, expected);
    let kept = copies(&world);
    assert_eq!(kept.len(), 1);
    let kept: Value = serde_json::from_slice(&std::fs::read(&kept[0]).unwrap()).unwrap();
    assert_eq!(kept["definition"]["content"], there);
}

/// The service can refuse a definition and still move the time of the last
/// change, and it can lose a connection (both Observed 2026-12-30).
#[tokio::test]
async fn w54_what_became_of_a_flow_without_a_row_is_read_and_not_guessed() {
    let body = json!({"error": {"code": "InvalidOpenApiFlow", "message": "no"}});
    let refusal = ResponseTemplate::new(400).set_body_json(body);
    let ok = ResponseTemplate::new(200).set_body_json(json!({}));
    let without = |text| {
        let mut flow = bare(text, 5);
        flow["properties"]["connectionReferences"] = json!({});
        flow
    };
    let off = |text| {
        let mut flow = bare(text, 5);
        flow["properties"]["state"] = json!("Stopped");
        flow
    };
    let described = |text| {
        let mut flow = bare(text, 5);
        flow["properties"]["description"] = json!("made up");
        flow
    };
    for (response, after, write, code) in [
        (&refusal, described("one"), "changed_by_other", 4),
        (&refusal, without("two"), "changed_by_other", 4),
        (&ok, described("two"), "partially_applied", 4),
        (&refusal, bare("one", 5), "rejected_unchanged", 1),
        (&refusal, without("one"), "changed_by_other", 4),
        (&refusal, bare("two", 5), "changed_by_other", 4),
        (&ok, without("two"), "partially_applied", 4),
        (&ok, off("two"), "partially_applied", 4),
        (&ok, bare("three", 5), "changed_by_other", 4),
    ] {
        let world = bare_updates(bare_then(after), response.clone()).await;
        let file = saved_bare(&world, &bare("two", 0), |_| {});
        let told = approved_update(&world, &file, code).await;
        assert_eq!(told["results"]["write"], write, "{told}");
        assert_eq!(changes(&world.flow).await.len(), 1);
    }
}

/// Somebody saved the flow while the plan was read: nothing is sent.
#[tokio::test]
async fn w54_a_change_before_the_last_read_stops_it() {
    let mut all = vec![bare("one", 0); 4];
    all.push(bare("theirs", 5));
    let world = bare_updates(all, ResponseTemplate::new(200)).await;
    let file = saved_bare(&world, &bare("two", 0), |_| {});
    let told = approved_update(&world, &file, 1).await;
    assert_eq!(told["results"]["write"], "not_sent", "{told}");
    assert!(changes(&world.flow).await.is_empty());
}

#[tokio::test]
async fn w54_a_file_with_other_connections_is_refused() {
    type Change = fn(&mut Value);
    let cases: [(&str, Change); 7] = [
        ("removes or changes", |file| {
            file["content"]["connectionReferences"] = json!({})
        }),
        ("removes or changes", |file| {
            file["content"]["connectionReferences"]["shared_office365"]["source"] = json!("Invoker")
        }),
        ("no step in the file uses", |file| {
            file["content"]["connectionReferences"]["second"] = json!({"connectionName": "x"})
        }),
        ("no step in the file uses", |file| {
            let actions = &mut file["content"]["definition"]["actions"];
            actions.as_object_mut().unwrap().remove("Send");
        }),
        // A text that is the same uses nothing.
        ("no step in the file uses", |file| {
            let actions = &mut file["content"]["definition"]["actions"];
            actions.as_object_mut().unwrap().remove("Send");
            actions["Say"]["inputs"] =
                json!({"host": {"connectionName": "shared_office365"}, "x": "shared_office365"});
        }),
        ("which connection that is", |file| {
            let host = json!({"connection": {"name": "@parameters('$connections')['second']['connectionId']"}});
            file["content"]["definition"]["actions"]["More"] =
                json!({"type": "ApiConnection", "inputs": {"host": host}});
        }),
        ("another flow", |file| file["ids"]["service"] = json!(OTHER)),
    ];
    for (why, change) in cases {
        let world = bare_updates(vec![bare("one", 0)], ResponseTemplate::new(200)).await;
        let file = saved_bare(&world, &bare("two", 0), change);
        let told = update(&world, &file, &["--dry-run"], 1).await;
        let message = told["error"]["message"].as_str().unwrap();
        assert!(message.contains(why), "{why}: {message}");
    }
    // What the service writes by itself is no difference, and what stands
    // outside the definition is not changed.
    let world = bare_updates(vec![bare("one", 5)], ResponseTemplate::new(200)).await;
    let file = saved_bare(&world, &bare("one", 0), |_| {});
    let told = update(&world, &file, &["--dry-run"], 0).await;
    assert_eq!(told["results"]["write"], "not_needed");
    let file = saved_bare(&world, &bare("two", 0), |file| {
        file["content"]["description"] = json!("made up")
    });
    let told = update(&world, &file, &["--dry-run"], 0).await.to_string();
    assert!(told.contains("outside the definition"), "{told}");
}

/// A connection that the flow lost is put back from a file that has it, and is
/// named. What neither side says is not sent as an empty list, which would take
/// the connections away (Observed 2026-12-30).
#[tokio::test]
async fn w54_a_lost_connection_is_put_back_and_a_missing_list_is_not_an_empty_one() {
    let ok = ResponseTemplate::new(200).set_body_json(json!({}));
    let mut lost = bare("one", 0);
    lost["properties"]["connectionReferences"] = json!({});
    let mut all = vec![lost.clone(); 6];
    all.push(bare("one", 5));
    let world = bare_updates(all, ok.clone()).await;
    let file = saved_bare(&world, &bare("one", 0), |_| {});
    let plan = update(&world, &file, &["--dry-run"], 0).await["results"]["plan"].clone();
    let effects = plan["effects"].to_string();
    assert!(
        effects.contains("adds the connection reference shared_office365"),
        "{effects}"
    );
    let digest = plan["digest"].as_str().unwrap();
    let whole = ["--yes", "--accept-unconditional", "--expect-digest", digest];
    let told = update(&world, &file, &whole, 0).await;
    assert_eq!(told["results"]["write"], "applied", "{told}");

    // It is still missing, and somebody else changed the flow: that is not a part of this.
    let mut theirs = lost.clone();
    theirs["properties"]["description"] = json!("theirs");
    let mut all = vec![lost.clone(); 6];
    all.push(theirs);
    let world = bare_updates(all, ResponseTemplate::new(500)).await;
    let file = saved_bare(&world, &bare("one", 0), |_| {});
    let told = approved_update(&world, &file, 4).await;
    assert_eq!(told["results"]["write"], "changed_by_other", "{told}");

    // A step in a loop or in the way of a condition uses one too.
    let mut inside = bare("two", 0);
    let actions = &mut inside["properties"]["definition"]["actions"];
    let send = actions["Send"].take();
    actions["Send"] = json!({"type": "If", "actions": {}, "else": {"actions": {
        "Each": {"type": "Foreach", "actions": {"Way": {"type": "Switch", "cases": {
            "A": {"actions": {"Send": send}}}}}}}}});
    let world = bare_updates(vec![bare("one", 0)], ok.clone()).await;
    let file = saved_bare(&world, &inside, |_| {});
    let told = update(&world, &file, &["--dry-run"], 0).await.to_string();
    assert!(!told.contains("not clear"), "{told}");
    // One that the flow has and that no step uses already is told.
    let mut idle = [bare("one", 0), bare("two", 0)];
    for flow in &mut idle {
        flow["properties"]["connectionReferences"]["idle"] = json!({"connectionName": "x"});
    }
    let world = bare_updates(vec![idle[0].clone()], ok.clone()).await;
    let file = saved_bare(&world, &idle[1], |_| {});
    let told = update(&world, &file, &["--dry-run"], 0).await.to_string();
    assert!(
        told.contains("not clear which step uses the connection reference idle"),
        "{told}"
    );

    let unsaid = |text: &str, uses: bool| {
        let mut flow = bare(text, 0);
        let fields = flow["properties"].as_object_mut().unwrap();
        fields.remove("connectionReferences");
        if !uses {
            let actions = fields["definition"]["actions"].as_object_mut().unwrap();
            actions.remove("Send");
        }
        flow
    };
    let world = bare_updates(vec![unsaid("one", true)], ok.clone()).await;
    let file = saved_bare(&world, &unsaid("two", true), |_| {});
    let told = update(&world, &file, &["--dry-run"], 1).await.to_string();
    assert!(told.contains("which connection that is"), "{told}");
    let mut all = vec![unsaid("one", false); 6];
    all.push(unsaid("two", false));
    let world = bare_updates(all, ok).await;
    let file = saved_bare(&world, &unsaid("two", false), |_| {});
    approved_update(&world, &file, 0).await;
    let made = changes(&world.flow).await;
    let body: Value = serde_json::from_slice(&made[0].body).unwrap();
    assert!(
        body["properties"].get("connectionReferences").is_none(),
        "{body}"
    );
}

/// A flow that is older than the database of its environment has no row. The file
/// that `flow definition` saves of it names no organisation.
#[tokio::test]
async fn w54_a_flow_without_a_row_beside_a_database_takes_its_own_file() {
    let world = World::at_level(&ALL, "write").await;
    environment(&world, true).await;
    Mock::given(method("GET"))
        .and(path(flow_path()))
        .respond_with(ResponseTemplate::new(200).set_body_json(bare("one", 0)))
        .with_priority(1)
        .mount(&world.flow)
        .await;
    rows_of_the_id(&world, json!([])).await;
    takes(
        &world.dataverse,
        "GET",
        &row_path(),
        ResponseTemplate::new(404),
    )
    .await;
    let file = saved_bare(&world, &bare("two", 0), |_| {});
    let told = update(&world, &file, &["--dry-run"], 0).await;
    assert_eq!(told["results"]["write"], "planned", "{told}");
}

/// A permission that names no principal (seen 2026-12-30).
fn delegate_of(what: &str) -> Value {
    json!({"name": "d", "properties": {"permissionType": "AuthorizationDelegate",
        "roleName": "CanView", "authorizationDelegate": {"id": what}}})
}

/// Only here, and only where the service names the person: whoever else owns
/// the flow is said in the plan.
#[tokio::test]
async fn w54_a_co_owner_changes_a_flow_without_a_row() {
    let one = |id: &str, kind: &str, role: &str| {
        json!({"name": id, "properties": {"roleName": role,
            "principal": {"id": id, "type": kind}}})
    };
    let delegate = delegate_of("one");
    let mut both = one(PERSON, "User", "CanEdit");
    both["properties"]["permissionType"] = json!("AuthorizationDelegate");
    both["properties"]["authorizationDelegate"] = json!({"id": "one"});
    let theirs = |text| {
        let mut flow = bare(text, 0);
        flow["properties"]["creator"]["objectId"] = json!(STRANGER);
        flow
    };
    for (shares, words) in [
        (vec![one(PERSON, "User", "CanEdit")], "you are a co-owner"),
        (
            vec![json!({"name": "x"}), one(PERSON, "User", "CanEdit")],
            "you are a co-owner",
        ),
        (
            vec![delegate.clone(), one(PERSON, "User", "CanEdit")],
            "you are a co-owner",
        ),
        (vec![delegate], "does not name you"),
        (vec![json!({"name": "x"})], "did not come whole"),
        (vec![both.clone()], "did not come whole"),
        (vec![one(PERSON, "User", "CanView")], "does not name you"),
        (vec![one(PERSON, "Group", "CanEdit")], "does not name you"),
        (vec![one(PERSON, "User", "Owner")], "does not name you"),
        (vec![], "does not name you"),
    ] {
        let world = bare_updates(vec![theirs("one")], ResponseTemplate::new(200)).await;
        let mut all = vec![one(STRANGER, "User", "Owner")];
        all.extend(shares);
        let at = format!("{}/permissions", flow_path());
        answer(&world.flow, &at, &[], 200, json!({"value": all})).await;
        let file = saved_bare(&world, &theirs("two"), |_| {});
        let exit = i32::from(words != "you are a co-owner");
        let told = update(&world, &file, &["--dry-run"], exit).await;
        assert!(told.to_string().contains(words), "{told}");
    }
    // The list breaks off after the first page.
    for (person, words) in [
        (PERSON, "you are a co-owner"),
        (COLLEAGUE, "did not come whole"),
    ] {
        let world = bare_updates(vec![theirs("one")], ResponseTemplate::new(200)).await;
        let at = format!("{}/permissions", flow_path());
        let part = json!({"value": [one(person, "User", "CanEdit")],
            "nextLink": "https://contoso.example/more"});
        answer(&world.flow, &at, &[], 200, part).await;
        let file = saved_bare(&world, &theirs("two"), |_| {});
        let exit = i32::from(person != PERSON);
        let told = update(&world, &file, &["--dry-run"], exit).await;
        assert!(told.to_string().contains(words), "{told}");
    }
}

/// Another file under the same name is another plan, and so is another content
/// of it: the digest that was read is not that of what would be sent.
#[tokio::test]
async fn w50_a_file_that_changed_after_the_plan_is_not_sent() {
    let world = updates(3, vec![], ResponseTemplate::new(204)).await;
    let file = saved_row(&world, &stored(7, "More").1, |_| {});
    let plan = update(&world, &file, &["--dry-run"], 0).await["results"]["plan"].clone();
    saved_row(&world, &stored(7, "Other").1, |_| {});
    let whole = ["--yes", "--expect-digest", plan["digest"].as_str().unwrap()];
    let told = update(&world, &file, &whole, 1).await;
    assert_eq!(told["error"]["code"], "DigestMismatch");
    assert!(changes(&world.dataverse).await.is_empty());
}

#[tokio::test]
async fn w50_somebody_elses_flow_and_no_write_are_refused() {
    let world = World::at_level(&ALL, "write").await;
    environment(&world, true).await;
    let mut theirs = stored(7, "").0;
    theirs["_ownerid_value"] = json!(STRANGER);
    reads(&world.dataverse, &row_path(), vec![Some(theirs)]).await;
    let file = saved_row(&world, &stored(7, "More").1, |_| {});
    let told = update(&world, &file, &["--dry-run"], 1).await;
    assert!(told.to_string().contains("somebody else"), "{told}");
    let world = updates(1, vec![], ResponseTemplate::new(204)).await;
    let file = saved_row(&world, &stored(7, "More").1, |_| {});
    update(&world, &file, &["--yes", "--no-write"], 1).await;
    assert!(changes(&world.dataverse).await.is_empty());
}

/// A person as Entra knows them, and as Dataverse does.
/// What the flow service calls the flow, which is not the id of its row.
const IN_SERVICE: &str = "00000000-0000-4000-8000-0000000000c3";
const COLLEAGUE: &str = "00000000-0000-4000-8000-0000000000c1";
const COLLEAGUE_THERE: &str = "00000000-0000-4000-8000-0000000000c2";
const EDITS: &str =
    "ReadAccess, WriteAccess, AppendAccess, AppendToAccess, CreateAccess, DeleteAccess, \
                     ShareAccess, AssignAccess";

/// Who has the flow beside its owner, on each service: an id and a role, or rights.
#[derive(Clone, Default)]
struct Given {
    service: Vec<(&'static str, &'static str)>,
    dataverse: Vec<(&'static str, &'static str)>,
    /// What the permission that names nobody holds.
    delegate: &'static str,
}

impl Given {
    fn co_owner() -> Self {
        Self {
            delegate: "",
            service: vec![(COLLEAGUE, "CanEdit")],
            dataverse: vec![(COLLEAGUE_THERE, EDITS)],
        }
    }
}

/// What is there now, and what each later look at both services finds.
type Shared = Arc<std::sync::Mutex<Vec<Given>>>;

/// A stranger's flow with a row. What it is shared with is `before`, and
/// `after`, in turn, once a request to change that was sent, which gets `response`.
/// What the row says of its connections: one, by its reference.
const CONNECTED: &str = r#"{"properties":{"definition":{},"connectionReferences":{"shared_a":{
    "connection":{"connectionReferenceLogicalName":"contoso_a"},"api":{"name":"shared_a"}}}}}"#;

impl From<Given> for Vec<Given> {
    fn from(one: Given) -> Self {
        vec![one]
    }
}

async fn with_shares(
    before: Given,
    after: impl Into<Vec<Given>>,
    person: Value,
    response: ResponseTemplate,
) -> World {
    let after = after.into();
    let world = administrator(true).await;
    let mut found = theirs("Started", true);
    found["name"] = json!(IN_SERVICE);
    answer(&world.flow, &admin_path(), &[], 200, found).await;
    let mut flow = row(1, 7);
    flow["_ownerid_value"] = json!(STRANGER);
    flow["resourceid"] = json!(IN_SERVICE);
    flow["clientdata"] = json!(CONNECTED);
    reads(&world.dataverse, &row_path(), vec![Some(flow)]).await;
    let state: Shared = Arc::new(std::sync::Mutex::new(vec![before]));
    let now = state.clone();
    let permissions = move |_: &Request| {
        let one = |(id, role): &(&str, &str)| {
            json!({"name": id, "properties": {
                "roleName": role, "principal": {"id": id, "type": "User"},
            }})
        };
        let now = now.lock().unwrap();
        let mut all = vec![
            one(&(OTHER, "Owner")),
            delegate_of(&format!("contoso-{}", now[0].delegate)),
        ];
        all.extend(now[0].service.iter().map(one));
        ResponseTemplate::new(200).set_body_json(json!({"value": all}))
    };
    Mock::given(method("GET"))
        .and(path(format!("{}/permissions", admin_path())))
        .respond_with(permissions)
        .mount(&world.flow)
        .await;
    let now = state.clone();
    let shares = move |_: &Request| {
        let one = |(id, rights): &(&str, &str)| json!({"AccessMask": rights, "Principal": {"ownerid": id}});
        let mut now = now.lock().unwrap();
        let all: Vec<Value> = now[0].dataverse.iter().map(one).collect();
        if now.len() > 1 {
            now.remove(0);
        }
        ResponseTemplate::new(200).set_body_json(json!({"PrincipalAccesses": all}))
    };
    Mock::given(method("GET"))
        .and(path(
            "/api/data/v9.2/RetrieveSharedPrincipalsAndAccess(Target=@flow)",
        ))
        .respond_with(shares)
        .mount(&world.dataverse)
        .await;
    let users = move |request: &Request| {
        let filter = request
            .url
            .query_pairs()
            .find(|(name, _)| name == "$filter");
        let filter = filter.unwrap().1.into_owned();
        let owner = json!({"systemuserid": STRANGER, "fullname": "Sam Example", "isdisabled": false,
            "azureactivedirectoryobjectid": OTHER, "applicationid": null});
        let all = [&owner, &person];
        let asked = |one: &&&Value| {
            ["systemuserid", "azureactivedirectoryobjectid"]
                .iter()
                .any(|column| {
                    let id = one[*column].as_str();
                    id.is_some_and(|id| filter.contains(&format!("{column} eq {id}")))
                })
        };
        let found: Vec<&Value> = all.iter().filter(asked).copied().collect();
        ResponseTemplate::new(200).set_body_json(json!({"value": found}))
    };
    Mock::given(method("GET"))
        .and(path("/api/data/v9.2/systemusers"))
        .respond_with(users)
        .mount(&world.dataverse)
        .await;
    answer(
        &world.dataverse,
        "/api/data/v9.2/teams",
        &[],
        200,
        json!({"value": []}),
    )
    .await;
    let change = move |_: &Request| {
        *state.lock().unwrap() = after.clone();
        response.clone()
    };
    Mock::given(method("POST"))
        .and(path(sharing_path()))
        .respond_with(change)
        .mount(&world.flow)
        .await;
    world
}

fn sharing_path() -> String {
    format!("{}/modifyPermissions", admin_path()).replace(FLOW, IN_SERVICE)
}

fn colleague() -> Value {
    json!({"systemuserid": COLLEAGUE_THERE, "fullname": "Alex Example", "isdisabled": false,
        "azureactivedirectoryobjectid": COLLEAGUE, "applicationid": null})
}

async fn share(world: &World, what: &str, more: &[&str], code: i32) -> Value {
    let args = [
        "admin",
        "flow",
        what,
        ENVIRONMENT,
        FLOW,
        "--user",
        COLLEAGUE,
        "--json",
    ];
    document(&world.run(&[&args[..], more].concat()).await, code)
}

async fn approved_share(world: &World, what: &str, code: i32) -> Value {
    let plan = share(world, what, &["--dry-run"], 0).await["results"]["plan"].clone();
    let digest = plan["digest"].as_str().unwrap();
    let more = ["--yes", "--expect-digest", digest, "--accept-unconditional"];
    share(world, what, &more, code).await
}

#[tokio::test]
async fn w51_a_person_is_made_a_co_owner_by_one_request_and_taken_back_by_another() {
    let nobody = Given::default;
    for (what, before, after, body) in [
        (
            "add-co-owner",
            nobody(),
            Given::co_owner(),
            json!({"put": [{"properties": {
                "principal": {"id": COLLEAGUE, "type": "User"}, "roleName": "CanEdit",
            }}]}),
        ),
        (
            "remove-co-owner",
            Given::co_owner(),
            nobody(),
            json!({"delete": [{"id": COLLEAGUE}]}),
        ),
    ] {
        let world = with_shares(before, after, colleague(), ResponseTemplate::new(200)).await;
        let plan = share(&world, what, &["--dry-run"], 0).await["results"]["plan"].clone();
        // The plan names who gains or loses the flow, and whose it is.
        assert_eq!(plan["target"]["person"], "Alex Example");
        // The request goes to the flow service, though the row was read.
        assert_eq!(plan["target"]["changed on"], Value::Null);
        assert_eq!(plan["target"]["person's id"], COLLEAGUE);
        assert_eq!(plan["target"]["owner"], STRANGER);
        let connections = plan["target"]["connections"].to_string();
        assert!(connections.contains("contoso_a"), "{connections}");
        assert_eq!(plan["body"], body);
        let effects = plan["effects"].to_string();
        assert!(effects.contains("Alex Example"), "{effects}");
        let digest = plan["digest"].as_str().unwrap();
        // It gives access and nothing guards it, so each has to be accepted.
        let told = share(&world, what, &["--yes"], 3).await;
        assert_eq!(told["error"]["code"], "DigestRequired");
        let told = share(&world, what, &["--yes", "--expect-digest", digest], 3).await;
        assert_eq!(told["error"]["code"], "UnconditionalNotAccepted");
        assert!(changes(&world.flow).await.is_empty());
        let told = approved_share(&world, what, 0).await["results"].clone();
        assert_eq!(told["write"], "applied");
        let made = changes(&world.flow).await;
        assert_eq!(made.len(), 1);
        assert_eq!(made[0].url.path(), sharing_path());
        assert_eq!(
            serde_json::from_slice::<Value>(&made[0].body).unwrap(),
            body
        );
        assert!(changes(&world.dataverse).await.is_empty());
        // Once more: there is nothing to do.
        let told = share(&world, what, &["--dry-run"], 0).await["results"].clone();
        assert_eq!(told["write"], "not_needed", "{told}");
    }
}

#[tokio::test]
async fn w51_what_became_of_a_co_owner_is_what_both_services_show() {
    let half = Given {
        dataverse: vec![],
        ..Given::co_owner()
    };
    let mut another = Given::co_owner();
    another.service.push((PERSON, "CanEdit"));
    let swapped = Given {
        delegate: "another",
        ..Given::co_owner()
    };
    let refused = || {
        let body = json!({"error": {"code": "XrmApplyUserFailed", "message": "no"}});
        ResponseTemplate::new(400).set_body_json(body)
    };
    let ok = || ResponseTemplate::new(200);
    for (after, response, code, verdict) in [
        // The service says yes to what it does not do, as for an application.
        (Given::default(), ok(), 4, "not_applied"),
        (Given::default(), refused(), 1, "rejected_unchanged"),
        (half, ok(), 4, "changed_by_other"),
        // Somebody else came too.
        (another, ok(), 4, "changed_by_other"),
        (swapped, ok(), 4, "changed_by_other"),
        (Given::co_owner(), refused(), 4, "changed_by_other"),
    ] {
        let after = vec![after];
        let world = with_shares(Given::default(), after, colleague(), response).await;
        let told = approved_share(&world, "add-co-owner", code).await;
        assert_eq!(told["results"]["write"], verdict, "{told}");
        assert_eq!(changes(&world.flow).await.len(), 1);
    }
    // The digest covers what the delegate holds, and nothing shows it.
    let mut digests = Vec::new();
    for delegate in ["part", "part", "another"] {
        let before = Given {
            delegate,
            ..Given::default()
        };
        let world = with_shares(before, Given::co_owner(), colleague(), ok()).await;
        let told = share(&world, "add-co-owner", &["--dry-run"], 0).await;
        assert!(!told.to_string().contains("contoso-part"), "{told}");
        digests.push(told["results"]["plan"]["digest"].clone());
    }
    assert_eq!(digests[0], digests[1]);
    assert_ne!(digests[0], digests[2]);
    // One service knows it a moment before the other.
    for (what, before, after) in [
        ("add-co-owner", Given::default(), Given::co_owner()),
        ("remove-co-owner", Given::co_owner(), Given::default()),
    ] {
        let half = Given {
            dataverse: vec![],
            ..Given::co_owner()
        };
        let after = vec![half, after];
        let world = with_shares(before, after, colleague(), ok()).await;
        let told = approved_share(&world, what, 0).await;
        assert_eq!(told["results"]["write"], "applied", "{what}");
    }
}

#[tokio::test]
async fn w51_nothing_is_sent_for_somebody_who_is_not_plainly_known() {
    let with = |field: &str, value: Value| {
        let mut person = colleague();
        person[field] = value;
        person
    };
    let gone = with(
        "azureactivedirectoryobjectid",
        json!("00000000-0000-4000-8000-0000000000c9"),
    );
    let reads_only = Given {
        delegate: "",
        service: vec![(COLLEAGUE, "CanView")],
        dataverse: vec![(COLLEAGUE_THERE, "ReadAccess")],
    };
    let only_there = Given {
        service: vec![],
        ..Given::co_owner()
    };
    // The service calls this `CanEdit` too.
    let narrow = Given {
        dataverse: vec![(COLLEAGUE_THERE, "ReadAccess, WriteAccess")],
        ..Given::co_owner()
    };
    // Another row of Dataverse has the share.
    let elsewhere = Given {
        dataverse: vec![(STRANGER, EDITS)],
        ..Given::co_owner()
    };
    let ok = || ResponseTemplate::new(200);
    for (person, given, what, why) in [
        (colleague(), narrow.clone(), "add-co-owner", "another way"),
        (colleague(), narrow, "remove-co-owner", "another way"),
        (colleague(), elsewhere, "remove-co-owner", "another way"),
        (gone, Given::default(), "add-co-owner", "no person"),
        (
            with("isdisabled", json!(true)),
            Given::default(),
            "add-co-owner",
            "enabled",
        ),
        (
            with("isdisabled", Value::Null),
            Given::default(),
            "add-co-owner",
            "enabled",
        ),
        (
            with("fullname", Value::Null),
            Given::default(),
            "add-co-owner",
            "name",
        ),
        (
            with("applicationid", json!(OTHER)),
            Given::default(),
            "add-co-owner",
            "application",
        ),
        (
            colleague(),
            reads_only.clone(),
            "add-co-owner",
            "another way",
        ),
        (colleague(), reads_only, "remove-co-owner", "another way"),
        (colleague(), only_there, "remove-co-owner", "another way"),
    ] {
        let world = with_shares(given, Given::default(), person, ok()).await;
        let told = share(&world, what, &["--dry-run"], 1).await;
        assert_eq!(told["error"]["code"], "NotSent", "{told}");
        let message = told["error"]["message"].as_str().unwrap();
        assert!(message.contains(why), "{message}");
        assert!(changes(&world.flow).await.is_empty());
    }
    // Somebody who left keeps nothing.
    let left = with("isdisabled", json!(true));
    let world = with_shares(Given::co_owner(), Given::default(), left, ok()).await;
    let told = approved_share(&world, "remove-co-owner", 0).await;
    assert_eq!(told["results"]["write"], "applied");

    // The owner, and a name in place of an id.
    let world = with_shares(Given::default(), Given::default(), colleague(), ok()).await;
    for (user, why) in [(OTHER, "owns the flow"), ("Alex Example", "object id")] {
        let args = [
            "admin",
            "flow",
            "remove-co-owner",
            ENVIRONMENT,
            FLOW,
            "--user",
            user,
            "--dry-run",
            "--json",
        ];
        let told = document(&world.run(&args).await, 1);
        assert!(told["error"]["message"].to_string().contains(why), "{told}");
    }
}

#[tokio::test]
async fn w51_a_co_owner_needs_a_row_both_services_and_an_unchanged_flow() {
    // Without a row it was never tried.
    let world = administrator(false).await;
    let flow = theirs("Started", false);
    answer(&world.flow, &admin_path(), &[], 200, flow).await;
    let told = share(&world, "add-co-owner", &["--dry-run"], 1).await;
    let message = told["error"]["message"].to_string();
    assert!(message.contains("no row in Dataverse"), "{message}");

    // Half an answer about who has it is none.
    let ok = || ResponseTemplate::new(200);
    let world = with_shares(Given::default(), Given::co_owner(), colleague(), ok()).await;
    let shares = "/api/data/v9.2/RetrieveSharedPrincipalsAndAccess(Target=@flow)";
    Mock::given(method("GET"))
        .and(path(shares))
        .respond_with(refusal())
        .with_priority(1)
        .mount(&world.dataverse)
        .await;
    let told = share(&world, "add-co-owner", &["--dry-run"], 1).await;
    let message = told["error"]["message"].to_string();
    assert!(message.contains("did not say in full"), "{message}");

    // Whose connections somebody could use has to be known, or that there are none.
    for silent in [
        json!({"definition": {}}),
        json!({"definition": {}, "connectionReferences": {"shared_a": null}}),
    ] {
        let world = with_shares(Given::default(), Given::co_owner(), colleague(), ok()).await;
        let mut flow = row(1, 7);
        flow["_ownerid_value"] = json!(STRANGER);
        flow["resourceid"] = json!(IN_SERVICE);
        flow["clientdata"] = json!(json!({ "properties": silent }).to_string());
        Mock::given(method("GET"))
            .and(path(row_path()))
            .respond_with(ResponseTemplate::new(200).set_body_json(flow))
            .with_priority(1)
            .mount(&world.dataverse)
            .await;
        let told = share(&world, "add-co-owner", &["--dry-run"], 1).await;
        let message = told["error"]["message"].to_string();
        assert!(message.contains("which connections"), "{message}");
    }

    // What it needs is told once.
    let world = with_shares(Given::default(), Given::co_owner(), colleague(), ok()).await;
    let need = format!("admin flow add-co-owner {ENVIRONMENT} {FLOW} --user {COLLEAGUE}");
    let told = world.run(&["doctor", "--for", &need, "--json"]).await;
    let told = told.captured.stdout.text();
    assert!(told.contains("flow-service and dataverse"), "{told}");
    assert!(!told.contains("where the environment has it"), "{told}");

    // A state that only Dataverse tells counts too.
    for (state, why) in [(2, "suspended"), (9, "whether the flow is on")] {
        let world = with_shares(Given::default(), Given::co_owner(), colleague(), ok()).await;
        let mut flow = row(1, 7);
        flow["_ownerid_value"] = json!(STRANGER);
        flow["resourceid"] = json!(IN_SERVICE);
        flow["statecode"] = json!(state);
        Mock::given(method("GET"))
            .and(path(row_path()))
            .respond_with(ResponseTemplate::new(200).set_body_json(flow))
            .with_priority(1)
            .mount(&world.dataverse)
            .await;
        let told = share(&world, "add-co-owner", &["--dry-run"], 1).await;
        assert_eq!(told["error"]["code"], "NotSent", "{told}");
        let message = told["error"]["message"].to_string();
        assert!(message.contains(why), "{message}");
    }

    // The id that the request names has to be that of this row.
    let world = with_shares(Given::default(), Given::co_owner(), colleague(), ok()).await;
    let mut flow = row(1, 7);
    flow["_ownerid_value"] = json!(STRANGER);
    flow["resourceid"] = json!(OTHER);
    flow["clientdata"] = json!(CONNECTED);
    Mock::given(method("GET"))
        .and(path(row_path()))
        .respond_with(ResponseTemplate::new(200).set_body_json(flow))
        .with_priority(1)
        .mount(&world.dataverse)
        .await;
    let told = share(&world, "add-co-owner", &["--dry-run"], 1).await;
    let message = told["error"]["message"].to_string();
    assert!(message.contains("the same flow"), "{message}");

    // Whoever has it is a part of what was approved, and so is the person's row.
    let mut again = colleague();
    again["systemuserid"] = json!("00000000-0000-4000-8000-0000000000ca");
    let world = with_shares(Given::default(), Given::co_owner(), again, ok()).await;
    let elsewhere = share(&world, "add-co-owner", &["--dry-run"], 0).await;
    let world = with_shares(Given::default(), Given::co_owner(), colleague(), ok()).await;
    let plan = share(&world, "add-co-owner", &["--dry-run"], 0).await;
    let digest = |told: &Value| told["results"]["plan"]["digest"].clone();
    assert_ne!(digest(&plan), digest(&elsewhere));
    let mut other = Given::default();
    other.service.push((PERSON, "CanEdit"));
    let world = with_shares(other, Given::co_owner(), colleague(), ok()).await;
    let digest = plan["results"]["plan"]["digest"].as_str().unwrap();
    let more = ["--yes", "--expect-digest", digest, "--accept-unconditional"];
    let told = share(&world, "add-co-owner", &more, 1).await;
    assert_eq!(told["error"]["code"], "DigestMismatch");
    assert!(changes(&world.flow).await.is_empty());
}

const GREETING: &str = "00000000-0000-4000-8000-0000000000f1";
const GREETING_HERE: &str = "00000000-0000-4000-8000-0000000000f2";
const VALUES: &str = "/api/data/v9.2/environmentvariablevalues";

/// What this environment has set for the variable: the value and its version.
fn set_here(value: &str, version: u32) -> Value {
    json!({"value": [{
        "@odata.etag": format!("W/\"{version}\""), "environmentvariablevalueid": GREETING_HERE,
        "_environmentvariabledefinitionid_value": GREETING, "value": value,
    }]})
}

fn not_set() -> Value {
    json!({ "value": [] })
}

/// A variable of one type, what is set for it at each read, what uses it, and
/// the rows of those that this account may read.
async fn variable(
    access: &str,
    kind: u32,
    set: Vec<Value>,
    uses: &[(u32, &str)],
    flows: Vec<Value>,
    response: ResponseTemplate,
) -> World {
    let world = match access {
        "admin-write" => World::at_level_with_scope(&ALL, access, "User").await,
        _ => World::at_level(&ALL, access).await,
    };
    environment(&world, true).await;
    let definition = json!({"value": [{
        "environmentvariabledefinitionid": GREETING, "schemaname": "contoso_greeting",
        "displayname": "Greeting", "type": 100_000_000 + kind, "defaultvalue": "planted-default",
        "ismanaged": false,
    }]});
    let definitions = "/api/data/v9.2/environmentvariabledefinitions";
    let asked = [("$filter", "schemaname eq 'contoso_greeting'")];
    answer(&world.dataverse, definitions, &asked, 200, definition).await;
    reads(
        &world.dataverse,
        VALUES,
        set.into_iter().map(Some).collect(),
    )
    .await;
    let of = |(kind, id): &(u32, &str)| {
        json!({"dependentcomponenttype": kind, "dependentcomponentobjectid": id,
            "requiredcomponenttype": 380, "requiredcomponentobjectid": GREETING})
    };
    let uses: Vec<Value> = uses.iter().map(of).collect();
    answer(
        &world.dataverse,
        "/api/data/v9.2/RetrieveDependentComponents(ObjectId=@id,ComponentType=@type)",
        &[("@id", GREETING), ("@type", "380")],
        200,
        json!({ "value": uses }),
    )
    .await;
    let rows = json!({ "value": flows });
    answer(&world.dataverse, "/api/data/v9.2/workflows", &[], 200, rows).await;
    takes(&world.dataverse, "POST", VALUES, response.clone()).await;
    let one = format!("{VALUES}({GREETING_HERE})");
    takes(&world.dataverse, "PATCH", &one, response).await;
    world
}

async fn give(world: &World, administrator: bool, value: &str, more: &[&str], code: i32) -> Value {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("value.txt");
    std::fs::write(&file, format!("{value}\n")).unwrap();
    let args = [
        "envvar",
        "set",
        ENVIRONMENT,
        "contoso_greeting",
        "--value-file",
        file.to_str().unwrap(),
        "--json",
    ];
    let admin: &[&str] = if administrator { &["admin"] } else { &[] };
    document(&world.run(&[admin, &args[..], more].concat()).await, code)
}

async fn approved_give(world: &World, administrator: bool, value: &str, code: i32) -> Value {
    let plan = give(world, administrator, value, &["--dry-run"], 0).await;
    let digest = plan["results"]["plan"]["digest"].as_str().unwrap();
    let more = ["--yes", "--expect-digest", digest];
    give(world, administrator, value, &more, code).await
}

fn taken() -> ResponseTemplate {
    ResponseTemplate::new(204)
}

/// The value itself is among its own dependents and is no user of it.
const MINE: &[(u32, &str)] = &[(29, FLOW), (381, GREETING_HERE)];

#[tokio::test]
async fn w52_a_variable_gets_its_value_by_its_version_or_for_the_first_time() {
    let old = || set_here("planted-old", 7);
    let new = || set_here("planted-new", 8);
    let flows = || vec![row(1, 3)];
    let set = vec![old(), old(), old(), old(), new()];
    let world = variable("write", 0, set, MINE, flows(), taken()).await;
    let told = give(&world, false, "planted-new", &["--dry-run"], 0).await;
    let plan = &told["results"]["plan"];
    assert_eq!(
        plan["effects"][1], "1 flow uses it: \"Alpha\" (on).",
        "{plan}"
    );
    // Not even how long it is, since that would tell `yes` from `no`.
    assert_eq!(plan["body"], json!({"withheld": true}));
    // Neither value is shown unless somebody asks.
    assert!(!told.to_string().contains("planted-"), "{told}");
    let told = give(&world, false, "planted-new", &["--yes"], 3).await;
    assert_eq!(told["error"]["code"], "DigestRequired");
    assert!(changes(&world.dataverse).await.is_empty());

    let set = vec![old(), old(), old(), new()];
    let world = variable("write", 0, set, MINE, flows(), taken()).await;
    let told = approved_give(&world, false, "planted-new", 0).await;
    assert_eq!(told["results"]["write"], "applied", "{told}");
    assert!(!told.to_string().contains("planted-"), "{told}");
    let made = changes(&world.dataverse).await;
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].method.as_str(), "PATCH");
    assert_eq!(made[0].headers["if-match"], "W/\"7\"");
    let body: Value = serde_json::from_slice(&made[0].body).unwrap();
    assert_eq!(body, json!({"value": "planted-new"}));

    // The first one has no version, and the service refuses a second.
    let set = vec![not_set(), not_set(), not_set(), new()];
    let created = ResponseTemplate::new(201).set_body_json(json!({"value": "planted-new"}));
    let world = variable("write", 0, set, MINE, flows(), created).await;
    let told = approved_give(&world, false, "planted-new", 0).await;
    assert_eq!(told["results"]["write"], "applied", "{told}");
    assert_eq!(told["results"]["answer"]["kind"], "accepted", "{told}");
    let made = changes(&world.dataverse).await;
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].method.as_str(), "POST");
    let body: Value = serde_json::from_slice(&made[0].body).unwrap();
    let of = format!("/environmentvariabledefinitions({GREETING})");
    let bound = json!({"value": "planted-new", "EnvironmentVariableDefinitionId@odata.bind": of});
    assert_eq!(body, bound);

    let world = variable("write", 0, vec![new()], MINE, flows(), taken()).await;
    let told = give(&world, false, "planted-new", &["--yes"], 0).await;
    assert_eq!(told["results"]["write"], "not_needed");
    let more = ["--dry-run", "--show-values"];
    let told = give(&world, false, "planted-other", &more, 0).await;
    let target = &told["results"]["plan"]["target"];
    assert_eq!(target["value now"], "planted-new");
    assert_eq!(target["new value"], "planted-other");
    // Whoever looked at the values can approve without showing them again.
    let digest = |told: &Value| told["results"]["plan"]["digest"].clone();
    let masked = give(&world, false, "planted-other", &["--dry-run"], 0).await;
    assert_eq!(digest(&told), digest(&masked));
    let other = give(&world, false, "planted-third", &["--dry-run"], 0).await;
    assert_ne!(digest(&other), digest(&masked));
}

#[tokio::test]
async fn w52_what_flows_of_others_use_is_for_an_administrator() {
    let mut strange = row(0, 3);
    strange["_ownerid_value"] = json!(STRANGER);
    let hidden: &[(u32, &str)] = &[(29, FLOW), (29, OTHER)];
    let app: &[(u32, &str)] = &[(29, FLOW), (300, OTHER)];
    let set = || vec![set_here("planted-old", 7)];
    for (uses, flows, warned) in [
        (MINE, vec![strange], "takes the new value"),
        (hidden, vec![row(1, 3)], "may not read 1"),
        (app, vec![row(1, 3)], "1 canvas apps"),
    ] {
        let world = variable("write", 0, set(), uses, flows.clone(), taken()).await;
        let told = give(&world, false, "planted-new", &["--dry-run"], 1).await;
        assert_eq!(told["error"]["code"], "NotSent");
        assert!(told.to_string().contains("other people"), "{told}");
        let world = variable("admin-write", 0, set(), uses, flows, taken()).await;
        let told = give(&world, true, "planted-new", &["--dry-run"], 0).await;
        let plan = &told["results"]["plan"];
        assert!(plan["effects"].to_string().contains("Alpha"), "{plan}");
        assert!(plan["warnings"].to_string().contains(warned), "{plan}");
    }
    let world = variable("write", 0, set(), MINE, vec![row(1, 3)], taken()).await;
    let told = give(&world, true, "planted-new", &["--dry-run"], 1).await;
    assert_eq!(told["error"]["code"], "NotSent");
}

#[tokio::test]
async fn w52_a_value_that_does_not_fit_or_a_list_in_part_is_a_refusal() {
    let set = || vec![set_here("5", 7)];
    let flows = || vec![row(1, 3)];
    for (kind, value, why) in [
        (1, "planted-word", "is a number"),
        (2, "true", "is a boolean"),
        (3, "{", "is JSON"),
        (5, "x", "never tried"),
        (9, "x", "what type it is"),
        (0, "", "is empty"),
    ] {
        let world = variable("write", kind, set(), MINE, flows(), taken()).await;
        let told = give(&world, false, value, &["--dry-run"], 1).await;
        let message = told["error"]["message"].to_string();
        assert!(message.contains(why), "{message}");
        assert!(!message.contains("planted"), "{message}");
    }
    // Two pages of dependents, and the second does not come.
    let world = variable("admin-write", 0, set(), MINE, flows(), taken()).await;
    let at = "/api/data/v9.2/RetrieveDependentComponents(ObjectId=@id,ComponentType=@type)";
    let part =
        json!({"value": [], "@odata.nextLink": format!("https://{HOST}/api/data/v9.2/gone")});
    Mock::given(method("GET"))
        .and(path(at))
        .respond_with(ResponseTemplate::new(200).set_body_json(part))
        .with_priority(1)
        .mount(&world.dataverse)
        .await;
    let told = give(&world, true, "planted-new", &["--dry-run"], 1).await;
    assert!(told.to_string().contains("in full what uses it"), "{told}");
}

#[tokio::test]
async fn w52_what_became_of_a_value_is_what_is_read_back() {
    let old = || set_here("planted-old", 7);
    let stale = || {
        let message = "planted-new is not what I wanted";
        let body = json!({"error": {"code": "0x80060882", "message": message}});
        ResponseTemplate::new(412).set_body_json(body)
    };
    for (after, response, code, verdict) in [
        (old(), stale(), 1, "rejected_unchanged"),
        (old(), taken(), 4, "not_applied"),
        (set_here("planted-third", 9), stale(), 4, "changed_by_other"),
        (set_here("planted-new", 9), stale(), 4, "changed_by_other"),
        (not_set(), taken(), 4, "changed_by_other"),
    ] {
        let set = vec![old(), old(), old(), after];
        let world = variable("write", 0, set, MINE, vec![row(1, 3)], response).await;
        let told = approved_give(&world, false, "planted-new", code).await;
        assert_eq!(told["results"]["write"], verdict, "{told}");
        // The service can repeat the value where it refuses it.
        assert!(!told.to_string().contains("planted-"), "{told}");
        assert_eq!(changes(&world.dataverse).await.len(), 1);
    }
    // A flow that began to use it since is a part of what was approved.
    let set = || vec![old()];
    let world = variable("write", 0, set(), &[], vec![], taken()).await;
    let plan = give(&world, false, "planted-new", &["--dry-run"], 0).await;
    let effects = &plan["results"]["plan"]["effects"];
    assert_eq!(effects[1], "No flow uses it.");
    let digest = plan["results"]["plan"]["digest"].as_str().unwrap();
    let world = variable("write", 0, set(), MINE, vec![row(1, 3)], taken()).await;
    let more = ["--yes", "--expect-digest", digest];
    let told = give(&world, false, "planted-new", &more, 1).await;
    assert_eq!(told["error"]["code"], "DigestMismatch");
    assert!(changes(&world.dataverse).await.is_empty());
}

#[tokio::test]
async fn w52_the_value_is_read_from_a_file_and_the_old_one_is_kept() {
    let old = || set_here("planted-old", 7);
    let set = vec![old(), old(), old(), set_here("planted-new", 8)];
    let world = variable("write", 0, set, MINE, vec![row(1, 3)], taken()).await;
    let told = approved_give(&world, false, "planted-new", 0).await;
    let copy = told["results"]["saved_copy"].as_str().unwrap();
    let copy: Value = serde_json::from_slice(&std::fs::read(copy).unwrap()).unwrap();
    assert_eq!(copy["format"], "paflow-variable-copy/1");
    assert_eq!(copy["variable"], GREETING);
    assert_eq!(copy["value"], "planted-old");

    // Without a place for the copy, nothing is sent.
    let world = variable("write", 0, vec![old()], MINE, vec![row(1, 3)], taken()).await;
    let plan = give(&world, false, "planted-new", &["--dry-run"], 0).await;
    let digest = plan["results"]["plan"]["digest"].as_str().unwrap();
    let nowhere = world.config_dir().join("nowhere");
    let nowhere = nowhere.to_str().unwrap();
    let more = ["--yes", "--expect-digest", digest, "--backup-dir", nowhere];
    let told = give(&world, false, "planted-new", &more, 1).await;
    assert_eq!(told["results"]["write"], "not_sent", "{told}");
    assert!(changes(&world.dataverse).await.is_empty());

    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("value.txt");
    let run = async |bytes: &[u8], code: i32| {
        std::fs::write(&file, bytes).unwrap();
        let at = file.to_str().unwrap();
        let args = ["envvar", "set", ENVIRONMENT, "contoso_greeting"];
        let more = ["--value-file", at, "--dry-run", "--show-values", "--json"];
        document(&world.run(&[&args[..], &more].concat()).await, code)
    };
    // One line end goes, and no more than one.
    for (bytes, value) in [
        (&b"one"[..], "one"),
        (b"one\n", "one"),
        (b"one\r\n", "one"),
        (b" one \n\n", " one \n"),
    ] {
        let told = run(bytes, 0).await;
        assert_eq!(told["results"]["plan"]["target"]["new value"], value);
    }
    let large = vec![b'a'; 20_000];
    for (bytes, why) in [
        (&b"\xff"[..], "UTF-8"),
        (b"\xef\xbb\xbfone", "byte order mark"),
        (b"\n", "is empty"),
        (&large, "too large"),
    ] {
        let told = run(bytes, 1).await;
        assert!(told["error"]["message"].to_string().contains(why), "{told}");
    }
}

#[tokio::test]
async fn w52_what_dataverse_says_in_two_ways_or_not_at_all_is_a_refusal() {
    let with = |column: &str, value: Value| {
        let mut set = set_here("planted-old", 7);
        set["value"][0][column] = value;
        set
    };
    let mut unsaid = set_here("planted-old", 7);
    unsaid["value"][0].as_object_mut().unwrap().remove("value");
    let mut two = set_here("planted-old", 7);
    let again = two["value"][0].clone();
    two["value"].as_array_mut().unwrap().push(again);
    for set in [
        with("value", json!(5)),
        with("@odata.etag", json!("*")),
        with("_environmentvariabledefinitionid_value", json!(OTHER)),
        unsaid,
        two,
    ] {
        let world = variable("write", 0, vec![set], MINE, vec![row(1, 3)], taken()).await;
        let told = give(&world, false, "planted-new", &["--dry-run"], 1).await;
        assert!(told["results"]["plan"].is_null(), "{told}");
        assert!(!told.to_string().contains("planted-"), "{told}");
    }
    // One flow twice, with two owners, and once without saying what it is.
    let mut strange = row(1, 3);
    strange["_ownerid_value"] = json!(STRANGER);
    let mut vague = strange.clone();
    vague.as_object_mut().unwrap().remove("category");
    let set = || vec![set_here("planted-old", 7)];
    for other in [strange, vague] {
        let world = variable("write", 0, set(), MINE, vec![row(1, 3), other], taken()).await;
        let told = give(&world, false, "planted-new", &["--dry-run"], 1).await;
        assert!(told.to_string().contains("one row twice"), "{told}");
    }
    // A code that could be the value is not told either.
    let body = json!({"error": {"code": "plantedcode", "message": "no"}});
    let refusal = ResponseTemplate::new(400).set_body_json(body);
    let world = variable("write", 0, set(), MINE, vec![row(1, 3)], refusal).await;
    let told = approved_give(&world, false, "plantedcode", 1).await;
    assert_eq!(told["results"]["write"], "rejected_unchanged", "{told}");
    assert!(!told.to_string().contains("plantedcode"), "{told}");

    // What could not be read, and is no flow once it can, is another plan.
    let uses: &[(u32, &str)] = &[(29, OTHER)];
    let mut classic = row(1, 3);
    classic["workflowid"] = json!(OTHER);
    classic["category"] = json!(0);
    let world = variable("admin-write", 0, set(), uses, vec![], taken()).await;
    let plan = give(&world, true, "planted-new", &["--dry-run"], 0).await;
    let digest = plan["results"]["plan"]["digest"].as_str().unwrap();
    let world = variable("admin-write", 0, set(), uses, vec![classic], taken()).await;
    let more = ["--yes", "--expect-digest", digest];
    let told = give(&world, true, "planted-new", &more, 1).await;
    assert_eq!(told["error"]["code"], "DigestMismatch", "{told}");

    // Nor may two of them change places.
    let uses: &[(u32, &str)] = &[(29, FLOW), (29, OTHER)];
    let classic = |id: &str| {
        let mut row = row(1, 3);
        row["workflowid"] = json!(id);
        row["category"] = json!(0);
        vec![row]
    };
    let world = variable("admin-write", 0, set(), uses, classic(FLOW), taken()).await;
    let plan = give(&world, true, "planted-new", &["--dry-run"], 0).await;
    let digest = plan["results"]["plan"]["digest"].as_str().unwrap();
    let world = variable("admin-write", 0, set(), uses, classic(OTHER), taken()).await;
    let more = ["--yes", "--expect-digest", digest];
    let told = give(&world, true, "planted-new", &more, 1).await;
    assert_eq!(told["error"]["code"], "DigestMismatch", "{told}");
}

const REFERENCE: &str = "00000000-0000-4000-8000-0000000000e1";
const BOUND_NOW: &str = "000000000000400080000000000000d1";
const NEXT: &str = "000000000000400080000000000000d2";
const REFERENCES: &str = "/api/data/v9.2/connectionreferences";

fn reference(connection: Value, version: u32) -> Value {
    json!({"value": [{
        "@odata.etag": format!("W/\"{version}\""), "connectionreferenceid": REFERENCE,
        "connectionreferencelogicalname": "contoso_mail", "connectionreferencedisplayname": "Mail",
        "connectorid": "/providers/Microsoft.PowerApps/apis/shared_office365",
        "connectionid": connection, "statecode": 0, "ismanaged": false, "_ownerid_value": USER,
    }]})
}

fn mailbox(id: &str, connector: &str, status: &str) -> Value {
    json!({"name": id, "properties": {
        "displayName": "Shared mailbox", "statuses": [{"status": status}],
        "apiId": format!("/providers/Microsoft.PowerApps/apis/{connector}"),
        "createdBy": {"id": PERSON}, "lastModifiedTime": "2026-01-02T00:00:00Z",
    }})
}

/// A reference as each read gives it, the connections that this account has,
/// and the flows that use the reference.
async fn bindable(
    access: &str,
    reads_of_it: Vec<Value>,
    connections: Vec<Value>,
    uses: &[(u32, &str)],
    flows: Vec<Value>,
    response: ResponseTemplate,
) -> World {
    let world = match access {
        "admin-write" => World::at_level_with_scope(&ALL, access, "User").await,
        _ => World::at_level(&ALL, access).await,
    };
    environment(&world, true).await;
    let at = format!("/connectivity/environments/{ENVIRONMENT}/connections");
    let connections = json!({ "value": connections });
    answer(&world.platform, &at, &[], 200, connections).await;
    // Its type is another number elsewhere.
    let kinds =
        json!({"value": [{"name": "connectionreference", "solutioncomponenttype": 10_042}]});
    let at = "/api/data/v9.2/solutioncomponentdefinitions";
    let asked = [("$filter", "name eq 'connectionreference'")];
    answer(&world.dataverse, at, &asked, 200, kinds).await;
    let of = |(kind, id): &(u32, &str)| {
        json!({"dependentcomponenttype": kind, "dependentcomponentobjectid": id,
            "requiredcomponenttype": 10_042, "requiredcomponentobjectid": REFERENCE})
    };
    let uses: Vec<Value> = uses.iter().map(of).collect();
    answer(
        &world.dataverse,
        "/api/data/v9.2/RetrieveDependentComponents(ObjectId=@id,ComponentType=@type)",
        &[("@id", REFERENCE), ("@type", "10042")],
        200,
        json!({ "value": uses }),
    )
    .await;
    let rows = json!({ "value": flows });
    answer(&world.dataverse, "/api/data/v9.2/workflows", &[], 200, rows).await;
    let states = reads_of_it.into_iter().map(Some).collect();
    reads(&world.dataverse, REFERENCES, states).await;
    let one = format!("{REFERENCES}({REFERENCE})");
    takes(&world.dataverse, "PATCH", &one, response).await;
    world
}

async fn rebind(world: &World, administrator: bool, more: &[&str], code: i32) -> Value {
    let args = [
        "connref",
        "bind",
        ENVIRONMENT,
        "contoso_mail",
        "--connection",
        NEXT,
        "--json",
    ];
    let admin: &[&str] = if administrator { &["admin"] } else { &[] };
    document(&world.run(&[admin, &args[..], more].concat()).await, code)
}

const ONE_USER: &[(u32, &str)] = &[(29, FLOW)];

/// A plan reads the reference twice, and an approved change makes two plans.
fn then(after: Value) -> Vec<Value> {
    let now = || reference(json!(BOUND_NOW), 7);
    vec![now(), now(), now(), now(), after]
}

#[tokio::test]
async fn w53_a_reference_is_bound_by_its_version_and_the_plan_names_who_uses_it() {
    let mine = || vec![mailbox(NEXT, "shared_office365", "Connected")];
    let flows = || vec![row(1, 3)];
    let before = || vec![reference(json!(BOUND_NOW), 7)];
    let world = bindable("write", before(), mine(), ONE_USER, flows(), taken()).await;
    let told = rebind(&world, false, &["--dry-run"], 0).await;
    let plan = &told["results"]["plan"];
    let digest = plan["digest"].as_str().unwrap().to_owned();
    assert_eq!(plan["effects"][1], "1 flow uses it: \"Alpha\" (on).");
    assert_eq!(plan["target"]["bound to"], BOUND_NOW);
    assert_eq!(plan["target"]["its name"], "Shared mailbox");
    assert_eq!(plan["target"]["made by"], PERSON);
    let told = rebind(&world, false, &["--yes"], 3).await;
    assert_eq!(told["error"]["code"], "DigestRequired");
    assert!(changes(&world.dataverse).await.is_empty());

    let approved = ["--yes", "--expect-digest", &digest];
    let stale = || {
        let body = json!({"error": {"code": "0x80060882", "message": "no"}});
        ResponseTemplate::new(412).set_body_json(body)
    };
    let of = |id: &str, version| reference(json!(id), version);
    for (after, response, code, verdict) in [
        (of(NEXT, 8), taken(), 0, "applied"),
        (of(BOUND_NOW, 7), taken(), 4, "not_applied"),
        (of(BOUND_NOW, 7), stale(), 1, "rejected_unchanged"),
        (of(NEXT, 8), stale(), 4, "changed_by_other"),
        (of(OTHER, 8), taken(), 4, "changed_by_other"),
    ] {
        let world = bindable("write", then(after), mine(), ONE_USER, flows(), response).await;
        let told = rebind(&world, false, &approved, code).await;
        assert_eq!(told["results"]["write"], verdict, "{told}");
        let made = changes(&world.dataverse).await;
        assert_eq!(made.len(), 1);
        assert_eq!(made[0].headers["if-match"], "W/\"7\"");
        let body: Value = serde_json::from_slice(&made[0].body).unwrap();
        assert_eq!(body, json!({"connectionid": NEXT}));
    }
    // Bound to nothing, it can be bound. Bound to this one, nothing is sent.
    let none = vec![reference(Value::Null, 7)];
    let world = bindable("write", none, mine(), ONE_USER, flows(), taken()).await;
    let told = rebind(&world, false, &["--dry-run"], 0).await;
    assert_eq!(told["results"]["plan"]["target"]["bound to"], "none");
    let there = vec![of(NEXT, 7)];
    let world = bindable("write", there, mine(), ONE_USER, flows(), taken()).await;
    let told = rebind(&world, false, &["--yes"], 0).await;
    assert_eq!(told["results"]["write"], "not_needed");
    assert!(changes(&world.dataverse).await.is_empty());
    // Nor is the plan the same once one of the flows was changed, or the
    // connection was.
    let mut edited = row(1, 4);
    edited["modifiedon"] = json!("2026-01-03T00:00:00Z");
    let mut signed_in_again = mailbox(NEXT, "shared_office365", "Connected");
    signed_in_again["properties"]["lastModifiedTime"] = json!("2026-01-03T00:00:00Z");
    for (connections, flows) in [
        // Two changes within one second have one time.
        (mine(), vec![row(1, 4)]),
        (mine(), vec![edited]),
        (vec![signed_in_again], vec![row(1, 3)]),
    ] {
        let world = bindable("write", before(), connections, ONE_USER, flows, taken()).await;
        let told = rebind(&world, false, &approved, 1).await;
        assert_eq!(told["error"]["code"], "DigestMismatch", "{told}");
    }
    // What does not say what it is bound to shows nothing.
    let mut each = vec![reference(Value::Null, 7); 6];
    each.push(reference(json!(5), 7));
    let world = bindable("write", each, mine(), ONE_USER, flows(), stale()).await;
    let told = rebind(&world, false, &["--dry-run"], 0).await;
    let digest = told["results"]["plan"]["digest"].as_str().unwrap();
    let more = ["--yes", "--expect-digest", digest];
    let told = rebind(&world, false, &more, 4).await;
    assert_eq!(told["results"]["write"], "unknown", "{told}");
    // Whoever begins to use it is a part of the plan.
    let world = bindable("write", before(), mine(), &[], vec![], taken()).await;
    let told = rebind(&world, false, &approved, 1).await;
    assert_eq!(told["error"]["code"], "DigestMismatch");
}

#[tokio::test]
async fn w53_a_connection_that_does_not_fit_and_flows_of_others_are_refusals() {
    let good = || mailbox(NEXT, "shared_office365", "Connected");
    let before = || vec![reference(json!(BOUND_NOW), 7)];
    let flows = || vec![row(1, 3)];
    let mut undated = good();
    undated["properties"]["lastModifiedTime"] = Value::Null;
    for (connections, why) in [
        (vec![], "you have no connection"),
        (vec![undated], "when that connection was last changed"),
        (
            vec![good(), mailbox(NEXT, "shared_office365", "Error")],
            "whole and in one way",
        ),
        (
            vec![
                good(),
                mailbox(NEXT, "shared_sharepointonline", "Connected"),
            ],
            "twice",
        ),
        (
            vec![mailbox(NEXT, "shared_sharepointonline", "Connected")],
            "is one of shared_sharepointonline",
        ),
        (
            vec![mailbox(NEXT, "shared_office365", "Error")],
            "does not work",
        ),
    ] {
        let world = bindable("write", before(), connections, ONE_USER, flows(), taken()).await;
        let told = rebind(&world, false, &["--dry-run"], 1).await;
        let message = told["error"]["message"].to_string();
        assert!(message.contains(why), "{message}");
    }
    for (column, value, why) in [
        ("statecode", json!(1), "not active"),
        ("connectionid", json!(5), "what the reference is bound to"),
        ("@odata.etag", json!("*"), "which version"),
        ("connectorid", Value::Null, "(not stated)"),
    ] {
        let mut odd = reference(json!(BOUND_NOW), 7);
        odd["value"][0][column] = value;
        let world = bindable("write", vec![odd], vec![good()], ONE_USER, flows(), taken()).await;
        let told = rebind(&world, false, &["--dry-run"], 1).await;
        let message = told["error"]["message"].to_string();
        assert!(message.contains(why), "{message}");
    }
    let mut strange = row(1, 3);
    strange["_ownerid_value"] = json!(STRANGER);
    let theirs = || vec![strange.clone()];
    let world = bindable("write", before(), vec![good()], ONE_USER, theirs(), taken()).await;
    let told = rebind(&world, false, &["--dry-run"], 1).await;
    assert!(told.to_string().contains("other people"), "{told}");
    let world = bindable(
        "admin-write",
        before(),
        vec![good()],
        ONE_USER,
        theirs(),
        taken(),
    )
    .await;
    let told = rebind(&world, true, &["--dry-run"], 0).await;
    assert_eq!(told["results"]["plan"]["command"], "admin connref bind");
    // A list of connections in part, though the one that is asked for is in it.
    let world = bindable("write", before(), vec![], ONE_USER, flows(), taken()).await;
    let at = format!("/connectivity/environments/{ENVIRONMENT}/connections");
    let next = format!("https://api.powerplatform.com{at}?api-version=2024-10-01&page=2");
    let part = json!({"value": [good()], "nextLink": next, "@odata.nextLink": next});
    Mock::given(method("GET"))
        .and(path(at.as_str()))
        .and(query_param("page", "2"))
        .respond_with(ResponseTemplate::new(404))
        .with_priority(1)
        .mount(&world.platform)
        .await;
    Mock::given(method("GET"))
        .and(path(at.as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(part))
        .with_priority(2)
        .mount(&world.platform)
        .await;
    let told = rebind(&world, false, &["--dry-run"], 1).await;
    assert!(told.to_string().contains("whole and in one way"), "{told}");
    // What uses something else is no answer.
    let world = bindable("write", before(), vec![good()], ONE_USER, flows(), taken()).await;
    let other = json!({"value": [{"dependentcomponenttype": 29, "dependentcomponentobjectid": FLOW,
        "requiredcomponenttype": 10_042, "requiredcomponentobjectid": OTHER}]});
    let at = "/api/data/v9.2/RetrieveDependentComponents(ObjectId=@id,ComponentType=@type)";
    Mock::given(method("GET"))
        .and(path(at))
        .respond_with(ResponseTemplate::new(200).set_body_json(other))
        .with_priority(1)
        .mount(&world.dataverse)
        .await;
    let told = rebind(&world, false, &["--dry-run"], 1).await;
    assert!(
        told.to_string().contains("what uses something else"),
        "{told}"
    );
    // Nor is a flow whose version is not stated.
    for tag in [Value::Null, json!(""), json!("*")] {
        let mut flow = row(1, 3);
        flow["@odata.etag"] = tag;
        let world = bindable(
            "write",
            before(),
            vec![good()],
            ONE_USER,
            vec![flow],
            taken(),
        )
        .await;
        let told = rebind(&world, false, &["--dry-run"], 1).await;
        assert!(told.to_string().contains("which version"), "{told}");
    }
    // The two services need not write a connector in the same letters.
    let other = mailbox(NEXT, "Shared_Office365", "Connected");
    let world = bindable("write", before(), vec![other], ONE_USER, flows(), taken()).await;
    rebind(&world, false, &["--dry-run"], 0).await;
    // An organisation alone has no connections to look at.
    let organisation = format!("org:{HOST}");
    let args = ["connref", "bind", &organisation, "contoso_mail"];
    let more = ["--connection", NEXT, "--dry-run", "--json"];
    let told = document(&world.run(&[&args[..], &more].concat()).await, 1);
    assert_eq!(told["error"]["code"], "NotSent");
}
