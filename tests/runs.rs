//! Runs, their actions and triggers, as the flow service gives them.

mod support;
#[path = "support/world.rs"]
mod world;

use serde_json::{json, Value};
use wiremock::matchers::{path, query_param};
use wiremock::{Mock, ResponseTemplate};
use world::{answer, document, sent, World, ENVIRONMENT, HOST, ORGANISATION, PERSON};

const FLOW: &str = "00000000-0000-4000-8000-00000000004a";
const RUN: &str = "08580000000000000000000000001CU01";
const OLDER: &str = "08580000000000000000000000002CU02";
const LINK: &str = "https://content.contoso.example/x?sig=canary-signature";

fn at(rest: &str) -> String {
    format!("/providers/Microsoft.ProcessSimple/environments/{ENVIRONMENT}/flows/{FLOW}{rest}")
}

async fn knows_environment(world: &World) {
    let record = json!({
        "id": ENVIRONMENT, "displayName": "Contoso Dev", "type": "Developer",
        "url": format!("https://{HOST}"), "dataverseId": ORGANISATION,
    });
    let environment = format!("/environmentmanagement/environments/{ENVIRONMENT}");
    answer(&world.platform, &environment, &[], 200, record).await;
}

async fn world() -> World {
    let world = World::new().await;
    knows_environment(&world).await;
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

/// So the service answers for an action in a loop, however long its rounds took.
#[tokio::test]
async fn an_action_that_took_no_time_at_all_is_not_called_fast() {
    let world = world().await;
    let start = json!("2026-01-01T00:00:02.5Z");
    let rows = json!({"value": [
        action("Inner", start.clone(), json!({"endTime": start})),
        action("Skipped", start.clone(), json!({"endTime": start, "status": "Skipped"})),
        action("Alone", start.clone(), json!({"endTime": "2026-01-01T00:00:03.5Z"})),
        action("Brief", start.clone(), json!({"endTime": "2026-01-01T00:00:02.5007Z"})),
    ]});
    let route = at(&format!("/runs/{RUN}/actions"));
    answer(&world.flow, &route, &[], 200, rows).await;
    let args = ["run", "actions", ENVIRONMENT, SERVICE, RUN];
    let shown = world.run(&args).await;
    let text = shown.captured.stdout.text();
    let took = |name: &str| {
        let line = text.lines().find(|line| line.starts_with(name)).unwrap();
        line.split_whitespace().last().unwrap().to_owned()
    };
    assert_eq!(
        ["Inner", "Skipped", "Alone", "Brief"].map(took),
        // The time it started is the last that is said of a skipped one.
        ["-", "2026-01-01T00:00:02Z", "1.0s", "-"],
        "{text}"
    );
    let note = shown.captured.stderr.text();
    assert!(note.contains("--repetitions"), "{note}");
    assert_eq!(
        column(&run(&world, &args, 0).await, "duration_ms"),
        [0, 0, 1000, 0]
    );
    let plain = world
        .run(&[&args[..], &["--select", "took", "--plain"]].concat())
        .await;
    assert_eq!(plain.captured.stdout.text(), "0ms\n0ms\n1.0s\n0ms\n");
}

/// The order of what started at one time is no order.
#[tokio::test]
async fn actions_with_one_start_are_told_to_have_no_order() {
    let at_second = |second: &str| json!(format!("2026-01-01T00:00:{second}Z"));
    for (one, other, is_told) in [
        (at_second("02"), at_second("02.000"), true),
        (at_second("02"), at_second("02.0007"), true),
        (at_second("02.1"), at_second("02.5"), false),
        (at_second("02"), at_second("03"), false),
        (Value::Null, Value::Null, false),
    ] {
        let world = world().await;
        let ended = json!({"endTime": at_second("09")});
        let skipped = json!({"endTime": at_second("09"), "status": "Skipped"});
        let rows =
            json!({"value": [action("One", one.clone(), ended), action("Other", other, skipped)]});
        let route = at(&format!("/runs/{RUN}/actions"));
        answer(&world.flow, &route, &[], 200, rows).await;
        let args = ["run", "actions", ENVIRONMENT, SERVICE, RUN];
        let shown = world.run(&args).await.captured;
        let told = "does not say which ran first";
        assert_eq!(shown.stderr.text().contains(told), is_told, "{one}");
        // Only the one that ran has a time.
        let took =
            shown.stdout.text().matches(".0s").count() + shown.stdout.text().matches(".9s").count();
        assert_eq!(took, usize::from(!one.is_null()), "{}", shown.stdout.text());
        for mode in ["--json", "--plain"] {
            let shown = world.run(&[&args[..], &[mode]].concat()).await.captured;
            assert!(!shown.stderr.text().contains(told), "{mode}");
        }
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

    // The service gives no reason for one that failed in a loop.
    let failed = json!({"status": "Failed", "code": "BadRequest", "outputsLink": null});
    let rows = json!({"value": [action("Inner", json!("2026-01-01T00:00:02Z"), failed)]});
    let route = at(&format!("/runs/{RUN}/actions"));
    answer(&world.flow, &route, &[], 200, rows).await;
    let ran = world.run(&["run", "actions", ENVIRONMENT, SERVICE, RUN]);
    let told = ran.await.captured.stderr.text();
    assert!(told.contains("gives no reason"), "{told}");
    assert!(
        told.contains("--repetition NAME --output --out FILE"),
        "{told}"
    );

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
    // It was read to its end.
    assert_eq!(listed["outcome"]["complete"], true);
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

/// The signed address of one content. `sig` stands apart from its value, which
/// the lint would take for a real one.
fn address(host: &str, signature: &str) -> String {
    format!(
        "https://{host}/powerautomate/contents/ActionOutputs?se=1&{}={signature}",
        "sig"
    )
}

/// One action `Alpha` of `RUN` whose output is at `address`.
async fn with_output(world: &World, link: Value) {
    let more = json!({ "outputsLink": link });
    let one = action("Alpha", json!("2026-01-01T00:00:05Z"), more);
    let route = at(&format!("/runs/{RUN}/actions/Alpha"));
    answer(&world.flow, &route, &[], 200, one).await;
}

/// `run content` for that action, saving to a file in a folder of its own.
async fn save(world: &World, more: &[&str]) -> (support::Run, std::path::PathBuf) {
    let out = world.config_dir().join("content.bin");
    let file = out.to_str().unwrap().to_owned();
    let args = [
        "run",
        "content",
        ENVIRONMENT,
        SERVICE,
        RUN,
        "Alpha",
        "--out",
        &file,
    ];
    (world.run(&[&args[..], more].concat()).await, out)
}

const OUTPUT: &[&str] = &["--output", "--json"];

#[tokio::test]
async fn r10_a_content_is_fetched_without_a_token_and_only_saved() {
    let world = world().await;
    let link = address(&world::content_host(), "canary%2Bsignature");
    with_output(
        &world,
        json!({"uri": link, "contentSize": 19, "contentVersion": "\"0x8D\""}),
    )
    .await;
    let body = b"canary\0\xff content".to_vec();
    Mock::given(path("/powerautomate/contents/ActionOutputs"))
        .and(query_param("sig", "canary+signature"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(body.clone(), "image/png"))
        .mount(&world.content)
        .await;
    let (shown, out) = save(&world, OUTPUT).await;
    let told = document(&shown, 0);
    assert_eq!(std::fs::read(&out).unwrap(), body);
    assert_eq!(told["results"]["bytes"], body.len());
    assert_eq!(told["results"]["content_type"], "image/png");
    // Three bytes more is how the service counts some contents.
    assert_eq!(told["results"]["size_agrees"], true);
    let asked = sent(&world.content).await;
    assert_eq!(asked.len(), 1);
    assert!(!asked[0].headers.contains_key("authorization"));
    let printed = [shown.captured.stdout.text(), shown.captured.stderr.text()].concat();
    assert!(!printed.contains("canary"), "{printed}");

    // The file is there now, which costs no request.
    let before = sent(&world.flow).await.len();
    assert_eq!(save(&world, OUTPUT).await.0.outcome.exit_code, 1);
    assert_eq!(sent(&world.flow).await.len(), before);
}

#[tokio::test]
async fn r10_an_address_on_another_host_is_refused_and_named() {
    let known = world::content_host();
    for (link, named) in [
        (
            address("files.contoso.example", "canary"),
            "files.contoso.example",
        ),
        (
            address(&format!("{known}.contoso.example"), "canary"),
            "contoso.example",
        ),
        (
            address(&format!("{known}:8443"), "canary"),
            "environment.api",
        ),
        (
            address(&known, "canary").replace("https", "http"),
            "environment.api",
        ),
        // Another environment's.
        (
            address(&known.replacen("0000", "0001", 1), "canary"),
            "environment.api",
        ),
        (
            address(&known.replacen('.', "", 1), "canary"),
            "environment.api",
        ),
    ] {
        let world = world().await;
        with_output(&world, json!({ "uri": link })).await;
        let (shown, out) = save(&world, OUTPUT).await;
        let told = document(&shown, 1).to_string();
        assert!(
            told.contains(named) && told.contains("Nothing was sent"),
            "{told}"
        );
        assert!(!told.contains("canary"), "{told}");
        assert!(!out.exists());
        assert!(sent(&world.content).await.is_empty());
    }
}

#[tokio::test]
async fn a_content_that_does_not_come_whole_leaves_no_file() {
    for (status, why) in [
        (401, "good for some hours"),
        (404, "HTTP 404"),
        (302, "HTTP 302"),
        (204, "HTTP 204"),
        (206, "HTTP 206"),
    ] {
        let world = world().await;
        let link = address(&world::content_host(), "canary");
        with_output(&world, json!({ "uri": link })).await;
        let elsewhere = address("files.contoso.example", "canary");
        Mock::given(path("/powerautomate/contents/ActionOutputs"))
            .respond_with({
                // Nothing knows this word as a secret.
                let said = json!({"error": {"code": "private", "message": "private"}});
                let answer = ResponseTemplate::new(status).set_body_json(said);
                answer.insert_header("location", &*elsewhere)
            })
            .mount(&world.content)
            .await;
        let (shown, out) = save(&world, OUTPUT).await;
        let told = document(&shown, 1).to_string();
        assert!(told.contains(why) && !told.contains("canary"), "{told}");
        assert!(!told.contains("private"), "{told}");
        assert!(!out.exists());
        // No new token could help, so it is asked once.
        assert_eq!(sent(&world.content).await.len(), 1);
    }
}

#[tokio::test]
async fn a_content_that_is_hidden_or_not_there_is_told_apart() {
    let hidden = json!({"contentSize": 8, "secureData": {"properties": ["outputs"]}});
    for (link, why) in [(hidden, "maker hid it"), (Value::Null, "--repetition")] {
        let world = world().await;
        with_output(&world, link).await;
        let told = document(&save(&world, OUTPUT).await.0, 1).to_string();
        assert!(told.contains(why), "{told}");
    }
    // Which of the two has to be said.
    let world = World::new().await;
    for sides in [&[][..], &["--input", "--output"]] {
        assert_eq!(save(&world, sides).await.0.outcome.exit_code, 1);
    }
    assert!(sent(&world.flow).await.is_empty());
}

#[tokio::test]
async fn one_time_in_a_loop_has_a_content_of_its_own() {
    let world = world().await;
    let link = address(&world::content_host(), "canary");
    let mut one = action(
        "000001",
        json!("2026-01-01T00:00:05Z"),
        json!({ "outputsLink": { "uri": link, "contentSize": 6 } }),
    );
    one["actionName"] = json!("Alpha");
    let route = at(&format!("/runs/{RUN}/actions/Alpha/repetitions/000001"));
    answer(&world.flow, &route, &[], 200, one).await;
    Mock::given(path("/powerautomate/contents/ActionOutputs"))
        .respond_with(ResponseTemplate::new(200).set_body_string("two"))
        .mount(&world.content)
        .await;
    let (shown, out) = save(&world, &["--output", "--json", "--repetition", "000001"]).await;
    // What may be cut never passes for whole.
    let told = document(&shown, 4);
    assert_eq!(told["outcome"]["reasons"], json!(["stopped-early"]));
    assert_eq!(told["results"]["repetition"], "000001");
    assert_eq!(std::fs::read(out).unwrap(), b"two");
    assert_eq!(told["results"]["size_agrees"], false);
    assert!(shown.captured.stderr.text().contains("another size"));
}

#[tokio::test]
async fn neither_a_trace_nor_what_is_printed_has_the_address_of_a_content() {
    let world = world().await;
    let link = address(&world::content_host(), "canary");
    let one = action(
        "Alpha",
        json!("2026-01-01T00:00:05Z"),
        json!({ "inputsLink": { "uri": link, "contentSize": 13 } }),
    );
    let route = at(&format!("/runs/{RUN}/actions/Alpha"));
    answer(&world.flow, &route, &[], 200, one).await;
    Mock::given(path("/powerautomate/contents/ActionOutputs"))
        .respond_with(ResponseTemplate::new(200).set_body_string("canary inside"))
        .mount(&world.content)
        .await;
    let folder = world.config_dir().join("trace");
    let trace = ["--verbose", "--trace", folder.to_str().unwrap()];
    for (more, code) in [
        (&[][..], 0),
        (&[], 1),
        (&["--force"], 0),
        (&["--force", "--plain"], 0),
    ] {
        let args = [&["--input"], more, &trace].concat();
        let (shown, out) = save(&world, &args).await;
        let printed = [shown.captured.stdout.text(), shown.captured.stderr.text()].concat();
        assert_eq!(shown.outcome.exit_code, code, "{printed}");
        assert!(!printed.contains("canary"), "{printed}");
        assert_eq!(std::fs::read(&out).unwrap(), b"canary inside");
    }
    let mut traced = String::new();
    for entry in std::fs::read_dir(&folder).unwrap() {
        traced += &std::fs::read_to_string(entry.unwrap().path()).unwrap();
    }
    assert!(traced.contains("{signed}"), "{traced}");
    assert!(
        !traced.contains("canary") && !traced.contains("ActionOutputs"),
        "{traced}"
    );
}

const ROWS: &str = "/api/data/v9.2/flowruns";

/// `world`, with the row of the flow, two copied runs and what the organisation
/// chose.
async fn copied(kept: Value, gaps: Value) -> World {
    let world = world().await;
    let row = json!({
        "workflowid": FLOW, "name": "Contoso Flow", "category": 5, "type": 1, "statecode": 1,
    });
    let at = format!("/api/data/v9.2/workflows({FLOW})");
    answer(&world.dataverse, &at, &[], 200, row).await;
    let caller = json!({"OrganizationId": ORGANISATION, "UserId": PERSON});
    answer(&world.dataverse, "/api/data/v9.2/WhoAmI", &[], 200, caller).await;
    let copy = |id: &str, started: &str, status: &str| {
        json!({
            "name": id, "_workflow_value": FLOW, "status": status, "starttime": started,
            "endtime": "2026-01-01T00:00:09Z", "triggertype": "Instant", "errorcode": "ActionFailed",
            "errormessage": "{\r\n  \"code\": \"x\",\r\n  \"message\": \"An action failed.\"\r\n}",
            "clienttrackingid": id,
        })
    };
    let rows = json!({"value": [
        copy(RUN, "2026-01-01T00:00:05Z", "Failed"), copy(RUN, "2026-01-01T00:00:05Z", "Failed"),
        copy(OLDER, "2026-01-01T00:00:00Z", "Cancelled"),
    ]});
    answer(&world.dataverse, ROWS, &[], 200, rows).await;
    let chosen = json!({"value": [{"flowruntimetoliveinseconds": kept}]});
    let at = "/api/data/v9.2/organizations";
    answer(&world.dataverse, at, &[], 200, chosen).await;
    let at = "/api/data/v9.2/flowevents";
    answer(&world.dataverse, at, &[], 200, json!({ "value": gaps })).await;
    world
}

const ROW: &str = concat!("workflow", ":00000000-0000-4000-8000-00000000004a");
const COPY: &[&str] = &["run", "list", ENVIRONMENT, ROW, "--source", "dataverse"];

#[tokio::test]
async fn r26_a_list_from_the_copy_never_passes_for_the_whole() {
    let world = copied(json!(2_419_200), json!([])).await;
    let listed = run(&world, COPY, 4).await;
    assert_eq!(column(&listed, "id"), [RUN, OLDER]);
    assert_eq!(column(&listed, "status"), ["failed", "cancelled"]);
    assert_eq!(
        listed["results"][0]["error"]["message"],
        "An action failed."
    );
    assert_eq!(listed["results"][0]["trigger_type"], "Instant");
    let outcome = &listed["outcome"];
    assert_eq!(outcome["reasons"], json!(["inherently-lossy"]));
    assert_eq!(
        (&outcome["retention"], &outcome["gaps"]),
        (&json!("28-days"), &json!([]))
    );

    // Accepting that removes that reason, and says no less.
    let listed = run(&world, &[COPY, &["--accept-lossy"]].concat(), 0).await;
    let outcome = &listed["outcome"];
    assert_eq!(outcome["reasons"], json!([]));
    assert_eq!(
        (&outcome["lossy"], &outcome["complete"]),
        (&json!(true), &json!(false))
    );
    let args = [COPY, &["--accept-lossy", "--since", "2020-01-01"]].concat();
    let listed = run(&world, &args, 4).await;
    assert_eq!(listed["outcome"]["reasons"], json!(["beyond-retention"]));

    let args = [COPY, &["--limit", "1", "--status", "cancelled"]].concat();
    assert_eq!(column(&run(&world, &args, 4).await, "id"), [OLDER]);
    // What is there twice takes nobody's place.
    let listed = run(&world, &[COPY, &["--limit", "2"]].concat(), 4).await;
    assert_eq!(column(&listed, "id"), [RUN, OLDER]);
    assert!(sent(&world.flow).await.is_empty());
    // And it is not what a limit left out.
    let twice = copied(json!(2_419_200), json!([])).await;
    let mut only = json!({"name": RUN, "_workflow_value": FLOW, "status": "Success"});
    only["starttime"] = json!("2026-01-01T00:00:05Z");
    let body = json!({"value": [only, only]});
    Mock::given(path(ROWS))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .with_priority(1)
        .mount(&twice.dataverse)
        .await;
    let listed = run(&twice, &[COPY, &["--limit", "1"]].concat(), 4).await;
    assert_eq!(column(&listed, "status"), ["succeeded"]);
    assert_eq!(listed["outcome"]["limited"], false);
    // It is for a copy alone.
    let args = ["run", "list", ENVIRONMENT, SERVICE, "--accept-lossy"];
    run(&world, &args, 1).await;
}

#[tokio::test]
async fn r26_a_gap_that_the_copy_notes_is_told_whatever_is_accepted() {
    let noted = json!([{"eventcode": "IngestionRateDataLoss"}, {"eventcode": "not a code"},
        {"eventcode": "TtlSettingEqual0", "createdon": "2020-01-01T00:00:00Z"}]);
    let world = copied(json!(604_800), noted).await;
    let accepted = [COPY, &["--accept-lossy"]].concat();
    let outcome = run(&world, &accepted, 4).await["outcome"].clone();
    assert_eq!(outcome["reasons"], json!(["ingestion-gap"]));
    assert_eq!(outcome["gaps"], json!(["IngestionRateDataLoss", "unknown"]));
    assert_eq!(outcome["retention"], "7-days");

    let world = copied(json!(0), json!([])).await;
    let outcome = run(&world, &accepted, 4).await["outcome"].clone();
    assert_eq!(outcome["reasons"], json!(["ingestion-gap"]));
    assert_eq!(outcome["retention"], "off");

    // Whoever may not read the setting is told what is only documented.
    let world = copied(Value::Null, json!([])).await;
    let outcome = run(&world, &accepted, 0).await["outcome"].clone();
    assert_eq!(outcome["retention"], "assumed-default");
}

#[tokio::test]
async fn r32_the_copy_is_asked_by_its_lookup_and_nothing_is_expanded() {
    let world = copied(json!(2_419_200), json!([])).await;
    let args = [COPY, &["--since", "2026-01-01", "--until", "2026-01-02"]].concat();
    run(&world, &args, 4).await;
    let asked = sent(&world.dataverse).await;
    let asked = asked
        .iter()
        .find(|request| request.url.path() == ROWS)
        .unwrap();
    let query: Vec<(String, String)> = asked.url.query_pairs().into_owned().collect();
    let of = |name: &str| {
        query
            .iter()
            .find(|(given, _)| given == name)
            .map(|(_, value)| &**value)
    };
    assert_eq!(
        of("$filter").unwrap(),
        format!(
            "_workflow_value eq {FLOW} and starttime ge 2026-01-01T00:00:00Z and starttime lt \
             2026-01-02T00:00:00Z"
        )
    );
    assert_eq!(of("$expand"), None);
}

#[tokio::test]
async fn the_power_platform_api_needs_no_other_service_and_gets_the_id_in_small_letters() {
    const CAPITALS: &str = "00000000-0000-4000-8000-0000000000AB";
    let small = CAPITALS.to_ascii_lowercase();
    let world = World::with(&["power-platform-api"]).await;
    knows_environment(&world).await;
    let below = format!("/powerautomate/environments/{ENVIRONMENT}");
    let flow = json!({"value": [{"workflowId": small, "name": "Contoso Flow"}]});
    answer(
        &world.platform,
        &format!("{below}/cloudFlows"),
        &[],
        200,
        flow,
    )
    .await;
    let copy = |id: &str, started: &str, status: &str| {
        json!({"name": id, "workflowId": small, "status": status, "startTime": started,
               "endTime": "2026-01-01T00:00:09Z", "triggerType": "Scheduled"})
    };
    // Its filters do nothing, so what it sends is looked through here.
    let runs = json!({"value": [
        copy(OLDER, "2026-01-01T00:00:00Z", "Succeeded"), copy(RUN, "2026-01-01T00:00:05Z", "Succeeded"),
        copy("08580000000000000000000000003CU03", "2026-01-01T00:00:06Z", "Failed"),
    ]});
    let query = [("workflowId", &*small)];
    answer(
        &world.platform,
        &format!("{below}/flowRuns"),
        &query,
        200,
        runs,
    )
    .await;
    let reference = format!("workflow:{CAPITALS}");
    let list = ["run", "list", ENVIRONMENT, &reference, "--source", "ppapi"];
    let listed = run(&world, &[&list[..], &["--status", "succeeded"]].concat(), 4).await;
    assert_eq!(column(&listed, "id"), [RUN, OLDER]);
    assert_eq!(listed["outcome"]["retention"], "assumed-default");
    assert_eq!(listed["outcome"]["gaps"], Value::Null);
    let since = [
        &list[..],
        &["--since", "2026-01-01T00:00:06Z", "--accept-lossy"],
    ]
    .concat();
    assert_eq!(run(&world, &since, 0).await["count"], 1);
    assert!(sent(&world.flow).await.is_empty() && sent(&world.dataverse).await.is_empty());
    // Neither copy knows the flow service's own name of a flow.
    for source in ["ppapi", "dataverse"] {
        let args = ["run", "list", ENVIRONMENT, SERVICE, "--source", source];
        run(&world, &args, 1).await;
    }
}

#[tokio::test]
async fn a_run_of_another_flow_is_not_taken_from_a_copy() {
    let world = world().await;
    let below = format!("/powerautomate/environments/{ENVIRONMENT}");
    let flow = json!({"value": [{"workflowId": FLOW, "name": "Contoso Flow"}]});
    answer(
        &world.platform,
        &format!("{below}/cloudFlows"),
        &[],
        200,
        flow,
    )
    .await;
    let runs = json!({"value": [{"name": RUN, "workflowId": PERSON, "status": "Failed"}]});
    answer(
        &world.platform,
        &format!("{below}/flowRuns"),
        &[],
        200,
        runs,
    )
    .await;
    let args = [
        "run",
        "list",
        ENVIRONMENT,
        "Contoso Flow",
        "--source",
        "ppapi",
    ];
    let told = run(&world, &args, 1).await.to_string();
    assert!(told.contains("another flow"), "{told}");
}

#[tokio::test]
async fn a_copy_that_the_sign_in_lacks_is_refused_before_anything_is_sent() {
    for (has, source) in [
        ("flow-service", "ppapi"),
        ("power-platform-api", "dataverse"),
    ] {
        let world = World::with(&[has]).await;
        let args = ["run", "list", ENVIRONMENT, ROW, "--source", source];
        let told = run(&world, &args, 1).await;
        assert_eq!(told["error"]["code"], "SignInNeeded", "{told}");
        assert!(sent(&world.flow).await.is_empty() && sent(&world.platform).await.is_empty());
    }
}

#[tokio::test]
async fn half_a_list_of_gaps_does_not_say_that_there_is_none() {
    let world = copied(json!(129_600), json!([])).await;
    let next = format!("https://{HOST}/api/data/v9.2/flowevents?page=2");
    let old = json!({"eventcode": "TtlSettingEqual0", "createdon": "2020-01-01T00:00:00Z"});
    let first = json!({ "value": [old], "@odata.nextLink": next });
    let events = || Mock::given(path("/api/data/v9.2/flowevents"));
    events()
        .respond_with(ResponseTemplate::new(200).set_body_json(first))
        .with_priority(2)
        .mount(&world.dataverse)
        .await;
    events()
        .and(query_param("page", "2"))
        .respond_with(ResponseTemplate::new(403))
        .with_priority(1)
        .mount(&world.dataverse)
        .await;
    let outcome = run(&world, &[COPY, &["--accept-lossy"]].concat(), 4).await["outcome"].clone();
    assert_eq!(outcome["reasons"], json!(["stopped-early"]));
    assert_eq!(outcome["gaps"], Value::Null);
    assert_eq!(outcome["retention"], "129600-seconds");
    // A person is told why this ends with 4 too.
    let shown = world.run(&[COPY, &["--accept-lossy"]].concat()).await;
    assert_eq!(shown.outcome.exit_code, 4);
    let told = shown.captured.stderr.text();
    assert!(told.contains("besides the list itself"), "{told}");
}

#[tokio::test]
async fn r25_an_environment_without_a_database_has_no_copy_and_says_so() {
    let world = World::with(&["power-platform-api"]).await;
    let record = json!({"id": ENVIRONMENT, "displayName": "Contoso", "type": "Default"});
    let environment = format!("/environmentmanagement/environments/{ENVIRONMENT}");
    answer(&world.platform, &environment, &[], 200, record).await;
    let args = ["run", "list", ENVIRONMENT, ROW, "--source", "ppapi"];
    let told = run(&world, &args, 1).await;
    assert_eq!(told["error"]["code"], "NoDataverse", "{told}");
    assert_eq!(sent(&world.platform).await.len(), 1);
}

#[tokio::test]
async fn a_copied_error_shows_no_signature_in_any_form() {
    let world = copied(json!(2_419_200), json!([])).await;
    let encoded = "https%3A%2F%2Fcontoso.example%2Frun%3Fsig%3Dcanary-one%26x%3D1";
    let row = json!({
        "name": RUN, "_workflow_value": FLOW, "status": "Failed", "starttime": "2026-01-01T00:00:05Z",
        "errorcode": encoded,
        "errormessage": "GET https://contoso.example/a?sig=canary-two failed for canary-two, not design=blue",
    });
    Mock::given(path(ROWS))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "value": [row] })))
        .with_priority(1)
        .mount(&world.dataverse)
        .await;
    // `World::run` looks for `canary` in all that is printed.
    let error = run(&world, COPY, 4).await["results"][0]["error"].to_string();
    assert!(error.contains("design=blue"), "{error}");
}
