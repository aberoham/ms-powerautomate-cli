//! `doctor --probe` prints shapes, and nothing that belongs to the tenant.

mod support;
#[path = "support/world.rs"]
mod world;

use serde_json::json;
use world::{answer, document, World, ENVIRONMENT, HOST, ORGANISATION, PERSON};

const ONE: &str = "00000000-0000-4000-8000-00000000004a";
const RESOURCE: &str = "00000000-0000-4000-8000-000000000061";
const PLANTED: &str = "planted";

async fn planted_world() -> World {
    let world = World::new().await;
    let record = json!({
        "id": ENVIRONMENT, "displayName": "planted environment", "type": "Developer",
        "url": format!("https://{HOST}"), "dataverseId": ORGANISATION, "planted-key 7": 48151,
    });
    let at = format!("/environmentmanagement/environments/{ENVIRONMENT}");
    answer(&world.platform, &at, &[], 200, record).await;
    let flows = "/providers/Microsoft.ProcessSimple/environments";
    let record = json!({"name": ENVIRONMENT, "properties": {"displayName": "planted"}});
    answer(
        &world.flow,
        &format!("{flows}/{ENVIRONMENT}"),
        &[],
        200,
        record,
    )
    .await;
    let flow = json!({"name": RESOURCE, "properties": {
        "displayName": "planted flow", "state": "Started", "workflowEntityId": ONE,
        "flowTriggerUri": "https://planted.example/",
    }});
    let at = format!("{flows}/{ENVIRONMENT}/flows");
    answer(&world.flow, &at, &[], 200, json!({"value": [flow]})).await;
    let caller = json!({"OrganizationId": ORGANISATION, "UserId": PERSON});
    answer(&world.dataverse, "/api/data/v9.2/WhoAmI", &[], 200, caller).await;
    let content = json!({"schemaVersion": "1.0.0.0", "properties": {"definition": {"actions": {
        "planted_action": {"type": "Compose", "inputs": "planted secret"},
    }}}});
    let row = json!({
        "@odata.etag": "planted", "workflowid": ONE, "resourceid": RESOURCE, "category": 5,
        "name": "planted flow", "type": 1, "modernflowtype": 0, "statecode": 1,
        "clientdata": content.to_string(),
    });
    let rows = "/api/data/v9.2/workflows";
    answer(
        &world.dataverse,
        &format!("{rows}({ONE})"),
        &[],
        200,
        row.clone(),
    )
    .await;
    answer(&world.dataverse, rows, &[], 200, json!({"value": [row]})).await;
    let table = "/api/data/v9.2/EntityDefinitions(LogicalName='workflow')";
    let about = json!({"IsOptimisticConcurrencyEnabled": true});
    answer(&world.dataverse, table, &[], 200, about).await;
    let flow = json!({"name": ONE, "properties": {
        "displayName": "planted flow", "state": "Started", "workflowEntityId": ONE,
    }});
    let at = format!("{flows}/{ENVIRONMENT}/flows/{ONE}");
    answer(&world.flow, &at, &[], 200, flow).await;
    let run = json!({"name": "planted-run", "properties": {
        "status": "Failed", "error": {"message": "planted"}, "trigger": {"name": "planted"},
    }});
    let runs = format!("{at}/runs");
    answer(&world.flow, &runs, &[], 200, json!({"value": [run]})).await;
    let host = "environment.api.powerplatformusercontent.com";
    let link = format!("https://{}.0a.{host}/planted", "00000000000048151");
    let action = json!({"name": "planted", "properties": {
        "status": "Failed", "actionType": "Compose", "error": {"message": "planted"},
        "outputsLink": {"uri": link},
    }});
    let actions = format!("{runs}/planted-run/actions");
    answer(&world.flow, &actions, &[], 200, json!({"value": [action]})).await;
    let copied = json!({
        "@odata.etag": "planted", "_workflow_value": ONE, "workflowid": ONE, "name": "planted-run",
        "status": "Failed", "triggertype": "Instant", "errormessage": "planted", "duration": 48151,
        "planted_column": 1, "_planted_lookup_value": ONE, "plant_x@odata.type": "planted",
    });
    let at = "/api/data/v9.2/flowruns";
    answer(&world.dataverse, at, &[], 200, json!({ "value": [copied] })).await;
    let copied = json!({
        "workflowId": ONE, "name": "planted-run", "status": "Failed", "runningUser": PERSON,
    });
    let at = format!("/powerautomate/environments/{ENVIRONMENT}/flowRuns");
    answer(&world.platform, &at, &[], 200, json!({ "value": [copied] })).await;
    let at = format!("/powerautomate/environments/{ENVIRONMENT}/cloudFlows");
    let flow = json!({"workflowId": ONE, "name": "planted flow", "definition": "planted"});
    answer(&world.platform, &at, &[], 200, json!({"value": [flow]})).await;
    world
}

#[tokio::test]
async fn every_probe_answers_and_none_shows_what_was_planted() {
    let world = planted_world().await;
    let reference = format!("workflow:{ONE}");
    for (probe, expected) in [
        (
            "flow-list-variants",
            "plain against personal and shared: equal",
        ),
        ("flow-link-fields", "name against resourceid: equal"),
        (
            "workflow-kinds",
            "type 1, modernflowtype 0, statecode 1: one",
        ),
        ("workflow-etag", "IsOptimisticConcurrencyEnabled: true"),
        (
            "clientdata-shape",
            "properties.definition.actions.<key>.type: string (Compose)",
        ),
        ("ppapi-flows", "against the rows in Dataverse: equal"),
        ("environment-record", "properties.displayName: string"),
        ("run-shape", "properties.status: string (Failed)"),
        ("action-shape", "properties.actionType: string (Compose)"),
        (
            "flowrun-shape",
            "by the lookup against by workflowid: equal",
        ),
        ("ppapi-runs", "status: string (Failed)"),
        (
            "content-link-hosts",
            "outputsLink: https://<hexadecimal>.<hexadecimal>.environment.api.\
             powerplatformusercontent.com",
        ),
    ] {
        let args = [
            "doctor",
            "--probe",
            probe,
            "--env",
            ENVIRONMENT,
            "--flow",
            &reference,
            "--run",
            "planted-run",
        ];
        for mode in [&[][..], &["--plain"], &["--json"]] {
            let run = world.run(&[&args[..], mode].concat()).await;
            let (out, err) = (run.captured.stdout.text(), run.captured.stderr.text());
            assert_eq!(run.outcome.exit_code, 0, "{out}{err}");
            assert!(out.contains(expected), "{probe}: {out}");
            for text in [out, err] {
                assert!(!text.contains(PLANTED), "{probe}: {text}");
                assert!(!text.contains("0000-") && !text.contains("48151"), "{text}");
                assert!(!text.contains(HOST) && !text.contains("contoso"), "{text}");
            }
        }
    }
}

#[tokio::test]
async fn a_refusal_is_a_finding_without_the_words_of_the_service() {
    let world = World::new().await;
    let at = format!("/environmentmanagement/environments/{ENVIRONMENT}");
    answer(&world.platform, &at, &[], 200, json!({"id": ENVIRONMENT})).await;
    let at = format!("/powerautomate/environments/{ENVIRONMENT}/cloudFlows");
    let refusal = json!({"error": {"code": "Refused", "message": "planted"}});
    answer(&world.platform, &at, &[], 403, refusal).await;
    let args = [
        "doctor",
        "--probe",
        "ppapi-flows",
        "--env",
        ENVIRONMENT,
        "--json",
    ];
    let shown = document(&world.run(&args).await, 0)["results"].to_string();
    assert!(
        shown.contains("failed: AccessDenied, HTTP 403, Refused"),
        "{shown}"
    );
    assert!(!shown.contains(PLANTED));
}

#[tokio::test]
async fn an_environment_that_is_not_found_is_a_finding_without_ids() {
    let world = World::new().await;
    let twice = |id: &str| json!({"id": id, "displayName": "planted"});
    let list = json!({"value": [twice(ENVIRONMENT), twice(ONE)]});
    answer(
        &world.platform,
        "/environmentmanagement/environments",
        &[],
        200,
        list,
    )
    .await;
    let args = [
        "doctor",
        "--probe",
        "ppapi-flows",
        "--env",
        "planted",
        "--json",
    ];
    let run = world.run(&args).await;
    let (out, err) = (run.captured.stdout.text(), run.captured.stderr.text());
    assert!(out.contains("failed: "), "{out}{err}");
    for text in [out, err] {
        assert!(!text.contains(PLANTED) && !text.contains("0000-"), "{text}");
    }
}
