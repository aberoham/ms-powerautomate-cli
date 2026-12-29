//! Runs, their actions and triggers, as the flow service gives them.

mod support;
#[path = "support/world.rs"]
mod world;

use serde_json::{json, Value};
use wiremock::matchers::path;
use wiremock::{Mock, ResponseTemplate};
use world::{answer, document, sent, World, ENVIRONMENT, HOST, ORGANISATION, PERSON};

const FLOW: &str = "00000000-0000-4000-8000-00000000004a";
const RUN: &str = "08580000000000000000000000001CU01";
const OLDER: &str = "08580000000000000000000000002CU02";
const LINK: &str = "https://content.contoso.example/x?sig=canary-signature";

fn at(rest: &str) -> String {
    format!("/providers/Microsoft.ProcessSimple/environments/{ENVIRONMENT}/flows/{FLOW}{rest}")
}

async fn world() -> World {
    let world = World::new().await;
    let record = json!({
        "id": ENVIRONMENT, "displayName": "Contoso Dev", "type": "Developer",
        "url": format!("https://{HOST}"), "dataverseId": ORGANISATION,
    });
    let environment = format!("/environmentmanagement/environments/{ENVIRONMENT}");
    answer(&world.platform, &environment, &[], 200, record).await;
    let flow = json!({"name": FLOW, "properties": {
        "displayName": "Contoso Flow", "state": "Started", "workflowEntityId": FLOW,
        "owningUser": {"id": PERSON},
    }});
    answer(&world.flow, &at(""), &[], 200, flow).await;
    world
}

fn a_run(id: &str, started: &str, status: &str) -> Value {
    json!({"name": id, "properties": {
        "startTime": started, "endTime": "2026-01-01T00:00:09.5Z", "status": status,
        "code": "ActionFailed", "error": {"code": "ActionFailed", "message": "An action failed."},
        "correlation": {"clientTrackingId": id},
        "trigger": {"name": "manual", "status": "Succeeded", "outputsLink": {"uri": LINK}},
    }})
}

fn action(name: &str, started: Value, more: Value) -> Value {
    let mut properties = json!({
        "startTime": started, "endTime": started, "status": "Succeeded", "code": "OK",
        "actionType": "Compose",
        "inputsLink": {"uri": LINK, "contentSize": 12},
        "outputsLink": {"contentSize": 7, "secureData": {"properties": ["outputs"]}},
    });
    for (field, value) in more.as_object().unwrap() {
        properties[field] = value.clone();
    }
    json!({"name": name, "properties": properties})
}

const SERVICE: &str = concat!("service", ":00000000-0000-4000-8000-00000000004a");

async fn run(world: &World, args: &[&str], code: i32) -> Value {
    document(&world.run(&[args, &["--json"]].concat()).await, code)
}

fn column<'a>(listed: &'a Value, name: &str) -> Vec<&'a Value> {
    let rows = listed["results"].as_array().unwrap();
    rows.iter().map(|row| &row[name]).collect()
}

#[tokio::test]
async fn runs_are_paged_to_their_end_and_say_how_long_they_are_kept() {
    let world = world().await;
    let next = format!("https://api.flow.microsoft.com{}?page=2", at("/runs"));
    let first = json!({
        "value": [a_run(RUN, "2026-01-01T00:00:05.25Z", "Failed")], "nextLink": next,
    });
    let query = [("$top", "250"), ("api-version", "2016-11-01")];
    answer(&world.flow, &at("/runs"), &query, 200, first).await;
    let second = json!({"value": [a_run(OLDER, "2026-01-01T00:00:00Z", "Resting")]});
    answer(&world.flow, &at("/runs"), &[("page", "2")], 200, second).await;

    let listed = run(&world, &["run", "list", ENVIRONMENT, SERVICE], 0).await;
    assert_eq!(column(&listed, "id"), [RUN, OLDER]);
    assert_eq!(column(&listed, "status"), ["failed", "unknown"]);
    assert_eq!(column(&listed, "raw_status"), ["Failed", "Resting"]);
    assert_eq!(listed["results"][0]["duration_ms"], 4250);
    assert_eq!(
        listed["results"][0]["error"]["message"],
        "An action failed."
    );
    let covers = &listed["outcome"]["sources"]["flow-service"]["covers"];
    assert!(covers.as_str().unwrap().contains("last 30 days"));
    // The address of what the trigger received is in the answer, and is a secret.
    assert!(!listed.to_string().contains("sig="));
}

#[tokio::test]
async fn filters_go_to_the_service_and_its_answer_is_checked() {
    let world = world().await;
    let wanted = "status eq 'Failed' and startTime ge 2026-01-01T00:00:00Z and startTime lt \
                  2026-01-02T00:00:00Z";
    let rows = json!({"value": [a_run(RUN, "2026-01-01T00:00:05Z", "Failed")]});
    let query = [("$filter", wanted), ("$top", "3")];
    answer(&world.flow, &at("/runs"), &query, 200, rows).await;
    let args = [
        "run",
        "list",
        ENVIRONMENT,
        SERVICE,
        "--status",
        "failed",
        "--since",
        "2026-01-01",
        "--until",
        "2026-01-02",
        "--limit",
        "3",
    ];
    // The clock of these tests stands within 30 days of it.
    let listed = run(&world, &args, 0).await;
    assert_eq!(listed["count"], 1);
    assert_eq!(listed["outcome"]["complete"], true);

    // A service that pays no heed to the filter is not believed.
    let rows = json!({"value": [a_run(RUN, "2026-01-01T00:00:05Z", "Failed")]});
    let query = [("$filter", "status eq 'Running'")];
    answer(&world.flow, &at("/runs"), &query, 200, rows).await;
    let args = ["run", "list", ENVIRONMENT, SERVICE, "--status", "running"];
    run(&world, &args, 1).await;
}

#[tokio::test]
async fn runs_from_before_the_service_keeps_them_are_not_promised() {
    let world = world().await;
    answer(&world.flow, &at("/runs"), &[], 200, json!({"value": []})).await;
    let args = ["run", "list", ENVIRONMENT, SERVICE, "--since", "31d"];
    let listed = run(&world, &args, 4).await;
    assert_eq!(listed["outcome"]["reasons"], json!(["beyond-retention"]));
    assert_eq!(listed["outcome"]["complete"], false);
    let args = ["run", "list", ENVIRONMENT, SERVICE, "--since", "29d"];
    run(&world, &args, 0).await;

    // Nothing found is not the same as nothing happened.
    let shown = world.run(&["run", "list", ENVIRONMENT, SERVICE]).await;
    let told = shown.captured.stderr.text();
    assert!(
        told.contains("30 days") && told.contains("trigger history"),
        "{told}"
    );
}

#[tokio::test]
async fn what_cannot_match_is_refused_before_anything_is_sent() {
    let world = World::new().await;
    for args in [
        &[
            "run",
            "list",
            ENVIRONMENT,
            SERVICE,
            "--since",
            "1d",
            "--until",
            "2d",
        ][..],
        &["run", "list", ENVIRONMENT, SERVICE, "--since", "last week"],
        &["run", "get", ENVIRONMENT, SERVICE, ".."],
        &[
            "run",
            "actions",
            ENVIRONMENT,
            SERVICE,
            RUN,
            "--repetitions",
            " ",
        ],
        &[
            "run",
            "actions",
            ENVIRONMENT,
            SERVICE,
            RUN,
            "--repetitions",
            "..",
        ],
        &["trigger", "history", ENVIRONMENT, SERVICE, " "],
        &["trigger", "history", ENVIRONMENT, SERVICE, ".."],
    ] {
        run(&world, args, 1).await;
    }
    for server in [&world.flow, &world.platform, &world.dataverse] {
        assert!(sent(server).await.is_empty());
    }
}

#[tokio::test]
async fn one_run_is_shown_with_why_it_failed_and_another_is_not_taken_for_it() {
    let world = world().await;
    let one = a_run(RUN, "2026-01-01T00:00:05Z", "Failed");
    let route = at(&format!("/runs/{RUN}"));
    answer(&world.flow, &route, &[], 200, one.clone()).await;
    let shown = run(&world, &["run", "get", ENVIRONMENT, SERVICE, RUN], 0).await;
    assert_eq!(shown["results"]["error"]["message"], "An action failed.");
    assert_eq!(shown["results"]["trigger"], "manual");
    let route = at(&format!("/runs/{OLDER}"));
    answer(&world.flow, &route, &[], 200, one).await;
    run(&world, &["run", "get", ENVIRONMENT, SERVICE, OLDER], 1).await;
}

#[tokio::test]
async fn r31_actions_are_in_start_order_and_keep_the_services_position() {
    let world = world().await;
    let rows = json!({"value": [
        action("Alpha_last", json!("2026-01-01T00:00:03Z"), json!({})),
        action("Never", Value::Null, json!({"status": null, "code": null})),
        // The same second, told with another number of digits.
        action("Middle", json!("2026-01-01T00:00:02.25Z"), json!({"status": "Failed"})),
        action("Zebra_first", json!("2026-01-01T00:00:02.0Z"), json!({})),
    ]});
    let route = at(&format!("/runs/{RUN}/actions"));
    answer(&world.flow, &route, &[], 200, rows).await;
    let args = ["run", "actions", ENVIRONMENT, SERVICE, RUN];
    let listed = run(&world, &args, 0).await;
    let order = ["Zebra_first", "Middle", "Alpha_last", "Never"];
    assert_eq!(column(&listed, "name"), order);
    assert_eq!(column(&listed, "position"), [3, 2, 0, 1]);
    // R-23: not `skipped`.
    assert_eq!(listed["results"][3]["status"], "unknown");
    let first = &listed["results"][0];
    assert_eq!(first["inputs"], json!({"bytes": 12, "hidden": false}));
    assert_eq!(first["outputs"], json!({"bytes": 7, "hidden": true}));

    for mode in [&["--plain"][..], &[]] {
        let shown = world.run(&[&args[..], mode].concat()).await;
        let text = shown.captured.stdout.text();
        let places: Vec<usize> = order.iter().map(|name| text.find(name).unwrap()).collect();
        assert!(places.is_sorted(), "{text}");
        assert!(!text.contains("sig="), "{text}");
    }
}

#[tokio::test]
async fn repetitions_are_of_an_action_in_a_loop_or_the_rounds_of_a_loop() {
    let world = world().await;
    let one = |name: &str, kind: &str| {
        action(
            name,
            json!("2026-01-01T00:00:02Z"),
            json!({"actionType": kind}),
        )
    };
    for (name, kind) in [
        ("Inner", "Compose"),
        ("Loop", "Foreach"),
        ("Alone", "Compose"),
    ] {
        let route = at(&format!("/runs/{RUN}/actions/{name}"));
        answer(&world.flow, &route, &[], 200, one(name, kind)).await;
    }
    let round = |index: u64, second: u64| {
        let start = json!(format!("2026-01-01T00:00:0{second}Z"));
        let more = json!({
            "repetitionIndexes": [{"scopeName": "Loop", "itemIndex": index}], "actionType": null,
        });
        action(&format!("{index:06}"), start, more)
    };
    let rows = json!({"value": [round(0, 5), round(1, 4)]});
    let route = at(&format!("/runs/{RUN}/actions/Inner/repetitions"));
    answer(&world.flow, &route, &[], 200, rows.clone()).await;
    let route = at(&format!("/runs/{RUN}/actions/Loop/scopeRepetitions"));
    answer(&world.flow, &route, &[], 200, rows).await;

    let args = |name| {
        [
            "run",
            "actions",
            ENVIRONMENT,
            SERVICE,
            RUN,
            "--repetitions",
            name,
        ]
    };
    for name in ["Inner", "Loop"] {
        let listed = run(&world, &args(name), 0).await;
        assert_eq!(column(&listed, "name"), [name, name]);
        // Rounds can go at the same time, and the second can start first.
        assert_eq!(column(&listed, "repetition"), ["000001", "000000"]);
        let rounds = &listed["results"][0]["rounds"];
        assert_eq!(rounds, &json!([{"loop": "Loop", "index": 1}]));
    }

    let missing = json!({"error": {
        "code": "AzureResourceManagerRequestFailed", "message": "failed with error: '<null>'.",
    }});
    let route = at(&format!("/runs/{RUN}/actions/Alone/repetitions"));
    answer(&world.flow, &route, &[], 404, missing).await;
    let told = run(&world, &args("Alone"), 1).await;
    let told = told["error"]["message"].as_str().unwrap().to_owned();
    assert!(told.contains("in no loop"), "{told}");
}

#[tokio::test]
async fn a_trigger_that_never_fired_shows_in_its_history() {
    let world = world().await;
    let row = json!({"name": "manual", "properties": {
        "state": "Enabled", "createdTime": "2026-01-01T00:00:00Z",
        "changedTime": "2026-01-01T00:00:01Z",
    }});
    answer(
        &world.flow,
        &at("/triggers"),
        &[],
        200,
        json!({"value": [row]}),
    )
    .await;
    let listed = run(&world, &["trigger", "list", ENVIRONMENT, SERVICE], 0).await;
    assert_eq!(column(&listed, "name"), ["manual"]);

    let rows = json!({"value": [
        {"name": RUN, "properties": {"startTime": "2026-01-01T00:00:02Z", "status": "Succeeded",
            "fired": true, "run": {"name": RUN}, "outputsLink": {"uri": LINK}}},
        {"name": OLDER, "properties": {"startTime": "2026-01-01T00:00:01Z", "status": "Skipped",
            "fired": false}},
        {"name": "strange", "properties": {}},
    ]});
    // A name is one segment, whatever is in it.
    let route = at("/triggers/When%20a%2Fb/histories");
    answer(&world.flow, &route, &[], 200, rows).await;
    let args = ["trigger", "history", ENVIRONMENT, SERVICE, "When a/b"];
    let listed = run(&world, &args, 0).await;
    assert_eq!(
        column(&listed, "fired"),
        [&json!(true), &json!(false), &Value::Null]
    );
    assert_eq!(
        column(&listed, "status"),
        ["succeeded", "skipped", "unknown"]
    );
    assert_eq!(
        column(&listed, "run"),
        [&json!(RUN), &Value::Null, &Value::Null]
    );
    assert!(!listed.to_string().contains("sig="));
}

#[tokio::test]
async fn a_list_that_breaks_off_is_not_whole() {
    let world = world().await;
    let next = format!("https://api.flow.microsoft.com{}?page=2", at("/runs"));
    let first = json!({"value": [a_run(RUN, "2026-01-01T00:00:05Z", "Failed")], "nextLink": next});
    answer(&world.flow, &at("/runs"), &[("$top", "250")], 200, first).await;
    answer(&world.flow, &at("/runs"), &[("page", "2")], 403, json!({})).await;
    let listed = run(&world, &["run", "list", ENVIRONMENT, SERVICE], 4).await;
    assert_eq!(listed["count"], 1);
    assert_eq!(listed["outcome"]["reasons"], json!(["stopped-early"]));
}

#[tokio::test]
async fn runs_need_the_flow_service() {
    let world = World::with(&["dataverse", "power-platform-api"]).await;
    let environment = format!("/environmentmanagement/environments/{ENVIRONMENT}");
    let record = json!({"id": ENVIRONMENT, "displayName": "Contoso Dev"});
    answer(&world.platform, &environment, &[], 200, record).await;
    let shown = world
        .run(&["run", "list", ENVIRONMENT, SERVICE, "--json"])
        .await;
    let told = document(&shown, 1)["error"].to_string();
    assert!(told.contains("flow-service"), "{told}");
    assert!(sent(&world.flow).await.is_empty());
    let args = ["doctor", "--for", "run actions x service:y z", "--json"];
    let told = document(&world.run(&args).await, 0);
    assert_eq!(told["results"][0]["status"], "missing");
}

#[tokio::test]
async fn pages_that_overlap_show_a_run_once() {
    let world = world().await;
    let next = format!("https://api.flow.microsoft.com{}?page=2", at("/runs"));
    let newer = a_run(RUN, "2026-01-01T00:00:05Z", "Failed");
    let older = a_run(OLDER, "2026-01-01T00:00:00Z", "Failed");
    let first = json!({"value": [newer.clone()], "nextLink": next});
    answer(&world.flow, &at("/runs"), &[("$top", "250")], 200, first).await;
    let second = json!({"value": [newer, older]});
    answer(&world.flow, &at("/runs"), &[("page", "2")], 200, second).await;
    let listed = run(&world, &["run", "list", ENVIRONMENT, SERVICE], 0).await;
    assert_eq!(column(&listed, "id"), [RUN, OLDER]);
}

#[tokio::test]
async fn what_is_there_twice_does_not_count_for_the_limit() {
    let world = world().await;
    let next = format!("https://api.flow.microsoft.com{}?page=2", at("/runs"));
    let newer = a_run(RUN, "2026-01-01T00:00:05Z", "Failed");
    let older = a_run(OLDER, "2026-01-01T00:00:00Z", "Failed");
    let first = json!({"value": [newer.clone()], "nextLink": next});
    for size in ["2", "4"] {
        answer(
            &world.flow,
            &at("/runs"),
            &[("$top", size)],
            200,
            first.clone(),
        )
        .await;
    }
    let second = json!({"value": [newer, older]});
    answer(&world.flow, &at("/runs"), &[("page", "2")], 200, second).await;
    let args = ["run", "list", ENVIRONMENT, SERVICE, "--limit", "2"];
    let listed = run(&world, &args, 0).await;
    assert_eq!(column(&listed, "id"), [RUN, OLDER]);
}

#[tokio::test]
async fn a_list_of_nothing_but_repeats_ends() {
    let world = world().await;
    let page = |number: u32| {
        let next = format!(
            "https://api.flow.microsoft.com{}?page={}",
            at("/runs"),
            number + 1
        );
        // Each page differs, and has the one run.
        let ended = format!("2026-01-01T00:01:{number:02}Z");
        let mut one = a_run(RUN, "2026-01-01T00:00:05Z", "Failed");
        one["properties"]["endTime"] = json!(ended);
        match number {
            40 => json!({ "value": [one] }),
            _ => json!({ "value": [one], "nextLink": next }),
        }
    };
    for number in 2..=40 {
        let number_text = number.to_string();
        let query = [("page", &*number_text)];
        answer(&world.flow, &at("/runs"), &query, 200, page(number)).await;
    }
    answer(&world.flow, &at("/runs"), &[], 200, page(1)).await;
    let args = ["run", "list", ENVIRONMENT, SERVICE, "--limit", "2"];
    let listed = run(&world, &args, 0).await;
    assert_eq!(column(&listed, "id"), [RUN]);
    let asked = sent(&world.flow).await.len();
    assert!(asked < 120, "{asked}");
}

#[tokio::test]
async fn a_signature_is_printed_nowhere() {
    let world = world().await;
    let mut failed = a_run(RUN, "2026-01-01T00:00:05Z", "Failed");
    // Its own link, one of the other record, and one that no record has.
    failed["properties"]["error"] = json!({
        "code": "canary-signature",
        "message": format!(
            "not {LINK} nor canary%252Dsignature nor canary%252Dsecond nor canary-second nor \
             https://contoso.example/?code=canary-other"
        ),
    });
    let mut older = a_run(OLDER, "2026-01-01T00:00:00Z", "Failed");
    let link = LINK.replace("canary-signature", "canary-second");
    older["properties"]["trigger"]["outputsLink"]["uri"] = json!(link);
    // Without words, the code is shown.
    older["properties"]["error"] = json!({ "code": "nor-canary%2Dsecond" });
    let listed = json!({ "value": [failed.clone(), older] });
    answer(&world.flow, &at("/runs"), &[], 200, listed).await;
    failed["properties"]["error"]["message"] = json!("nor canary%252Dsignature");
    answer(&world.flow, &at(&format!("/runs/{RUN}")), &[], 200, failed).await;
    // The name of the flow is in the title.
    let flow = json!({"name": FLOW, "properties": {
        "displayName": "nor canary%2Dsignature", "state": "Started", "workflowEntityId": FLOW,
    }});
    let named =
        format!("/providers/Microsoft.ProcessSimple/environments/{ENVIRONMENT}/flows/{FLOW}");
    Mock::given(path(named))
        .respond_with(ResponseTemplate::new(200).set_body_json(flow))
        .with_priority(1)
        .mount(&world.flow)
        .await;
    for format in [&["--json"][..], &["--plain"], &[]] {
        for command in [
            &["run", "list", ENVIRONMENT, SERVICE][..],
            &["run", "get", ENVIRONMENT, SERVICE, RUN],
        ] {
            let shown = world.run(&[command, format].concat()).await;
            let told = [shown.captured.stdout.text(), shown.captured.stderr.text()].concat();
            assert_eq!(shown.outcome.exit_code, 0, "{told}");
            assert!(told.contains("nor") && !told.contains("canary"), "{told}");
        }
    }
}

#[tokio::test]
async fn an_action_of_another_run_is_not_taken_for_one_of_this() {
    let world = world().await;
    let mut other = action("Alpha", json!("2026-01-01T00:00:05Z"), json!({}));
    other["runName"] = json!(OLDER);
    let route = at(&format!("/runs/{RUN}/actions"));
    answer(&world.flow, &route, &[], 200, json!({ "value": [other] })).await;
    let told = run(&world, &["run", "actions", ENVIRONMENT, SERVICE, RUN], 1).await;
    assert!(told.to_string().contains("another run"), "{told}");
}

#[tokio::test]
async fn a_probe_of_one_run_asks_for_the_run_first() {
    let world = World::new().await;
    for (probe, more) in [
        ("run-shape", &[][..]),
        ("action-shape", &["--flow", SERVICE]),
        ("content-link-hosts", &["--flow", SERVICE]),
    ] {
        let args = ["doctor", "--probe", probe, "--env", ENVIRONMENT];
        let told = run(&world, &[&args[..], more].concat(), 1).await;
        assert!(told.to_string().contains("this probe looks at"), "{told}");
    }
    assert!(sent(&world.flow).await.is_empty());
}
