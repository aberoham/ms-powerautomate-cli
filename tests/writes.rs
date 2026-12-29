//! Commands that change a flow, whole, against mock services: what is asked,
//! what is shown, what is sent, and when nothing is.

mod support;
#[path = "support/world.rs"]
mod world;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use ms_powerautomate_cli::env::{ManualInterrupt, ScriptedInput};
use serde_json::{json, Value};
use wiremock::matchers::{any, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};
use world::{answer, document, sent, World, ENVIRONMENT, HOST, ORGANISATION, PERSON};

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
fn row(state: i64, version: u32) -> Value {
    json!({
        "@odata.etag": format!("W/\"{version}\""), "workflowid": FLOW, "workflowidunique": OTHER,
        "resourceid": null, "name": "Alpha", "category": 5, "type": 1, "statecode": state,
        "statuscode": state + 1, "ismanaged": false, "modernflowtype": 0,
        "createdon": "2026-01-01T00:00:00Z", "modifiedon": "2026-01-02T00:00:00Z",
        "_ownerid_value": PERSON, "clientdata": "{\"properties\":{\"definition\":{}}}",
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
    let caller = json!({"OrganizationId": ORGANISATION, "UserId": PERSON});
    answer(&world.dataverse, "/api/data/v9.2/WhoAmI", &[], 200, caller).await;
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
    assert!(sent(&world.flow).await.is_empty());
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
        .run(&[&RUN[..], &["--json", "--results-only", "--no-input"]].concat())
        .await;
    let told = document(&run, 3);
    assert_eq!(told["error"]["code"], "ConfirmationRequired");
    assert_eq!(told["results"]["write"], "not_sent");
    assert!(changes(&world.dataverse).await.is_empty());
}

#[tokio::test]
async fn w05_a_digest_approves_one_plan_and_no_other() {
    let world = with_row(vec![], ResponseTemplate::new(204)).await;
    let told = document(
        &world
            .run(&[&RUN[..], &["--dry-run", "--yes", "--json"]].concat())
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
        ("clientdata", json!("{}")),
        ("name", json!("Beta")),
        ("ismanaged", json!(true)),
        ("_ownerid_value", json!(OTHER)),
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
        (ResponseTemplate::new(302), Some(on), "unknown", 4),
    ] {
        let world = with_row(vec![after], response).await;
        let told = yes(&world, &[], code).await;
        assert_eq!(told["results"]["write"], outcome, "{told}");
        // Sent once, whatever came back.
        assert_eq!(changes(&world.dataverse).await.len(), 1, "{outcome}");
        let refused = told["results"]["answer"]["kind"] == "refused";
        assert_eq!(told.get("error").is_some(), refused, "{told}");
    }
}

#[tokio::test]
async fn w08_a_change_that_takes_a_moment_is_waited_for() {
    let slow = vec![Some(row(1, 7)), None, Some(row(0, 8))];
    let world = with_row(slow, ResponseTemplate::new(204)).await;
    assert_eq!(yes(&world, &[], 0).await["results"]["write"], "applied");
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

    for state in [2, 9] {
        let world = World::at_level(&ALL, "write").await;
        environment(&world, true).await;
        reads(&world.dataverse, &row_path(), vec![Some(row(state, 7))]).await;
        let told = yes(&world, &["--dry-run"], 1).await;
        assert_eq!(told["error"]["code"], "NotSent");
    }
}

#[tokio::test]
async fn w11_evidence_that_is_missing_is_a_refusal() {
    for (key, value) in [
        ("modernflowtype", Value::Null),
        ("modernflowtype", json!(1)),
        ("category", json!(0)),
        ("type", json!(2)),
        ("ismanaged", Value::Null),
        ("_ownerid_value", Value::Null),
        ("clientdata", Value::Null),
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
        assert!(changes(&world.dataverse).await.is_empty(), "{key}");
    }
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
    let told = yes(&world, &["--no-write", "--dry-run"], 1).await;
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
