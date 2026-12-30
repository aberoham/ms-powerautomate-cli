//! `flow definition` and `flow diff`.

mod support;
#[path = "support/world.rs"]
mod world;

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};
use world::{answer, document, sent, World, ENVIRONMENT, HOST, ORGANISATION, PERSON, TENANT};

const ONE: &str = "00000000-0000-4000-8000-00000000004a";
const TWO: &str = "00000000-0000-4000-8000-00000000004b";

fn on_service() -> String {
    format!("/providers/Microsoft.ProcessSimple/environments/{ENVIRONMENT}/flows/{ONE}")
}

fn on_dataverse() -> String {
    format!("/api/data/v9.2/workflows({ONE})")
}

/// A stored definition with keys that this tool does not know, at every depth.
fn stored() -> Value {
    json!({
        "schemaVersion": "1.0.0.0",
        "unknown above": {"kept": [1, 2.50, null]},
        "properties": {
            "unknownBeside": true,
            "connectionReferences": {},
            "definition": {
                "unknownInside": "yes",
                "triggers": {"manual": {"type": "Request", "kind": "Button"}},
                "actions": {"Say it": {"type": "Compose", "inputs": "hello", "unknown": 1}},
            },
        },
    })
}

fn row(stored: &str) -> Value {
    json!({
        "workflowid": ONE, "category": 5, "type": 1, "statecode": 1, "modernflowtype": 0,
        "name": "Alpha", "clientdata": stored,
    })
}

fn record(properties: Value) -> Value {
    let mut all = json!({
        "displayName": "Alpha", "state": "Started", "workflowEntityId": ONE,
        "definition": {"actions": {}}, "connectionReferences": {},
    });
    all.as_object_mut()
        .unwrap()
        .extend(properties.as_object().unwrap().clone());
    json!({"name": ONE, "properties": all})
}

async fn world() -> World {
    let world = World::new().await;
    let at = format!("/environmentmanagement/environments/{ENVIRONMENT}");
    let found = json!({"id": ENVIRONMENT, "displayName": "Contoso Dev",
        "url": format!("https://{HOST}"), "dataverseId": ORGANISATION});
    answer(&world.platform, &at, &[], 200, found).await;
    let caller = json!({"OrganizationId": ORGANISATION, "UserId": PERSON});
    answer(&world.dataverse, "/api/data/v9.2/WhoAmI", &[], 200, caller).await;
    world
}

/// Answers with these very bytes.
async fn bytes(server: &MockServer, at: &str, body: Vec<u8>) {
    Mock::given(method("GET"))
        .and(path(at))
        .respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/json"))
        .mount(server)
        .await;
}

struct Files(tempfile::TempDir);

impl Files {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn at(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn json(&self, name: &str) -> Value {
        serde_json::from_slice(&std::fs::read(self.at(name)).unwrap()).unwrap()
    }

    fn count(&self) -> usize {
        std::fs::read_dir(self.0.path()).unwrap().count()
    }
}

async fn save(world: &World, flow: &str, file: &Path, more: &[&str], code: i32) -> Value {
    let file = file.to_str().unwrap();
    let args = [
        "flow",
        "definition",
        ENVIRONMENT,
        flow,
        "--out",
        file,
        "--json",
    ];
    document(&world.run(&[&args[..], more].concat()).await, code)
}

async fn diff(world: &World, flow: &str, file: &Path, more: &[&str], code: i32) -> Value {
    let args = [
        "flow",
        "diff",
        ENVIRONMENT,
        flow,
        file.to_str().unwrap(),
        "--json",
    ];
    document(&world.run(&[&args[..], more].concat()).await, code)
}

#[tokio::test]
async fn r22_every_key_stays_where_it_was() {
    let (world, files) = (world().await, Files::new());
    let content = stored();
    answer(
        &world.dataverse,
        &on_dataverse(),
        &[],
        200,
        row(&content.to_string()),
    )
    .await;
    let told = save(
        &world,
        &format!("workflow:{ONE}"),
        &files.at("a.json"),
        &[],
        0,
    )
    .await;
    assert_eq!(told["results"]["possible_secrets"], json!([]));
    let envelope = files.json("a.json");
    assert_eq!(envelope["content"], content);
    assert_eq!(envelope["format"], "paflow.definition/1");
    assert_eq!(envelope["environment"], ENVIRONMENT);
    assert_eq!(envelope["tenant"], TENANT);
    assert_eq!(envelope["source"]["surface"], "dataverse");
    assert_eq!(envelope["ids"]["workflow"], ONE);
    assert_eq!(envelope["state"], "on");

    // The flow service has another form, and keeps it.
    let found = record(json!({"unknownBeside": [1]}));
    answer(&world.flow, &on_service(), &[], 200, found.clone()).await;
    save(
        &world,
        &format!("service:{ONE}"),
        &files.at("b.json"),
        &[],
        0,
    )
    .await;
    let envelope = files.json("b.json");
    assert_eq!(envelope["content"], found["properties"]);
    assert_eq!(envelope["source"]["surface"], "flow-service");
}

#[tokio::test]
async fn r21_ten_mebibytes_come_back_whole() {
    let (world, files) = (world().await, Files::new());
    let mut content = stored();
    content["properties"]["definition"]["actions"]["Say it"]["inputs"] =
        json!("\"é\n".repeat(10 * 1024 * 1024 / 4));
    // Spaces that no writer of JSON would put there.
    let body = format!(
        "{{ \n \"x\" :1, {}",
        &row(&content.to_string()).to_string()[1..]
    );
    assert!(body.len() > 10 * 1024 * 1024);
    bytes(&world.dataverse, &on_dataverse(), body.clone().into_bytes()).await;
    let flow = format!("workflow:{ONE}");
    save(&world, &flow, &files.at("raw.json"), &["--raw"], 0).await;
    assert!(std::fs::read(files.at("raw.json")).unwrap() == body.as_bytes());
    save(&world, &flow, &files.at("a.json"), &[], 0).await;
    assert!(files.json("a.json")["content"] == content);
}

#[tokio::test]
async fn a_definition_in_doubt_is_saved_raw_alone() {
    let twice = r#"{"properties": {"definition": {"a": 1, "a": 2}}}"#;
    let digits = r#"{"properties": {"definition": {"a": 12345678901234567890123}}}"#;
    for (stored, why) in [(twice, "same key twice"), (digits, "more digits")] {
        let (world, files) = (world().await, Files::new());
        answer(&world.dataverse, &on_dataverse(), &[], 200, row(stored)).await;
        let flow = format!("workflow:{ONE}");
        let told = save(&world, &flow, &files.at("a.json"), &[], 1).await;
        assert!(told.to_string().contains(why), "{told}");
        assert_eq!(files.count(), 0);
        save(&world, &flow, &files.at("a.json"), &["--raw"], 0).await;
        assert_eq!(files.count(), 1);
    }
}

#[tokio::test]
async fn r28_a_secret_in_a_definition_is_pointed_out_and_kept() {
    let (world, files) = (world().await, Files::new());
    let mut content = stored();
    content["properties"]["definition"]["actions"]["Call"] = json!({"type": "Http", "inputs": {
        "uri": "https://contoso.example/run?sig=canary-signature",
        "headers": {"X-Api-Key": "canary-key", "Authorization": "@parameters('token')"},
    }});
    answer(
        &world.dataverse,
        &on_dataverse(),
        &[],
        200,
        row(&content.to_string()),
    )
    .await;
    let file = files.at("a.json");
    // `World::run` looks for a canary in what is printed.
    let args = [
        "flow",
        "definition",
        ENVIRONMENT,
        &format!("workflow:{ONE}"),
        "--out",
        file.to_str().unwrap(),
        "--json",
    ];
    let run = world.run(&args).await;
    let warning = run.captured.stderr.text();
    assert!(
        warning.contains("looks like a secret") && warning.contains("['X-Api-Key']"),
        "{warning}"
    );
    let told = document(&run, 0);
    let found = told["results"]["possible_secrets"].as_array().unwrap();
    let paths: Vec<&str> = found
        .iter()
        .map(|one| one["path"].as_str().unwrap())
        .collect();
    let inputs = "$.properties.definition.actions.Call.inputs";
    assert_eq!(
        paths,
        [
            format!("{inputs}.headers['X-Api-Key']"),
            format!("{inputs}.uri")
        ]
    );
    assert_eq!(files.json("a.json")["content"], content);

    // Nor does a comparison print it, when values were asked for.
    answer(
        &world.dataverse,
        &on_dataverse(),
        &[("$select", "nothing")],
        200,
        json!({}),
    )
    .await;
    let mut saved = files.json("a.json");
    saved["content"]["properties"]["definition"]["actions"]["Call"]["inputs"]["headers"]
        ["X-Api-Key"] = json!("canary-older");
    std::fs::write(&file, saved.to_string()).unwrap();
    let told = diff(
        &world,
        &format!("workflow:{ONE}"),
        &file,
        &["--show-values"],
        0,
    )
    .await;
    assert_eq!(
        told["results"]["content"][0]["now"],
        "(looks like a secret)"
    );
}

#[tokio::test]
async fn r38_a_file_that_exists_costs_no_request_and_stays() {
    let (world, files) = (world().await, Files::new());
    let file = files.at("a.json");
    std::fs::write(&file, "mine").unwrap();
    let flow = format!("workflow:{ONE}");
    let told = save(&world, &flow, &file, &[], 1).await;
    assert_eq!(told["error"]["code"], "TargetExists");
    assert_eq!(std::fs::read(&file).unwrap(), b"mine");
    assert!(sent(&world.platform).await.is_empty());
    // A failure leaves what was there, also with --force, and nothing beside it.
    answer(&world.dataverse, &on_dataverse(), &[], 404, json!({})).await;
    save(&world, &flow, &file, &["--force"], 1).await;
    assert_eq!(std::fs::read(&file).unwrap(), b"mine");
    assert_eq!(files.count(), 1);
}

#[tokio::test]
async fn a_flow_of_another_kind_is_not_exported() {
    let (world, files) = (world().await, Files::new());
    let mut other = row(&stored().to_string());
    other["modernflowtype"] = json!(1);
    answer(&world.dataverse, &on_dataverse(), &[], 200, other).await;
    let told = save(
        &world,
        &format!("workflow:{ONE}"),
        &files.at("a.json"),
        &[],
        1,
    )
    .await;
    assert!(
        told.to_string().contains("not an ordinary cloud flow"),
        "{told}"
    );
    assert_eq!(files.count(), 0);
}

#[tokio::test]
async fn a_comparison_says_where_and_only_when_asked_what() {
    let (world, files) = (world().await, Files::new());
    let (flow, file) = (format!("workflow:{ONE}"), files.at("a.json"));
    answer(
        &world.dataverse,
        &on_dataverse(),
        &[],
        200,
        row(&stored().to_string()),
    )
    .await;
    save(&world, &flow, &file, &[], 0).await;
    let told = diff(&world, &flow, &file, &[], 0).await;
    assert_eq!(told["results"]["same"], true);

    let mut saved = files.json("a.json");
    saved["state"] = json!("off");
    let actions = &mut saved["content"]["properties"]["definition"]["actions"];
    actions["Say it"]["inputs"] = json!("goodbye");
    std::fs::write(&file, saved.to_string()).unwrap();
    let told = diff(&world, &flow, &file, &[], 0).await;
    assert_eq!(told["results"]["same"], false);
    assert_eq!(
        told["results"]["state"],
        json!({"path": "state", "change": "changed", "saved": "off", "now": "on"})
    );
    let path = "$.properties.definition.actions['Say it'].inputs";
    assert_eq!(
        told["results"]["content"],
        json!([{"path": path, "change": "changed"}])
    );
    assert!(!told.to_string().contains("goodbye"));
    let told = diff(&world, &flow, &file, &["--show-values"], 0).await;
    let row = &told["results"]["content"][0];
    assert_eq!(
        (&row["saved"], &row["now"]),
        (&json!("goodbye"), &json!("hello"))
    );

    // Lines for a script hold the state too.
    let args = [
        "flow",
        "diff",
        ENVIRONMENT,
        &flow,
        file.to_str().unwrap(),
        "--plain",
    ];
    let run = world.run(&args).await;
    let expected = format!("state\tchanged\n{path}\tchanged\n");
    assert_eq!(run.captured.stdout.text(), expected);
}

#[tokio::test]
async fn a_saved_definition_of_something_else_is_refused() {
    let (world, files) = (world().await, Files::new());
    let (flow, file) = (format!("workflow:{ONE}"), files.at("a.json"));
    answer(
        &world.dataverse,
        &on_dataverse(),
        &[],
        200,
        row(&stored().to_string()),
    )
    .await;
    save(&world, &flow, &file, &[], 0).await;
    let good = files.json("a.json");
    for (key, value, why) in [
        ("tenant", json!(TWO), "another tenant"),
        ("environment", json!(TWO), "another environment"),
        ("organisation", json!(TWO), "another environment"),
        ("ids", json!({"service": ONE}), "another flow"),
        ("ids", json!({"workflow": TWO}), "another flow"),
        ("ids", json!({}), "another flow"),
        ("format", json!("paflow.definition/2"), "another version"),
        ("source", json!({"surface": "elsewhere"}), "another version"),
        ("content", json!(null), "another version"),
    ] {
        let mut other = good.clone();
        other[key] = value;
        std::fs::write(&file, other.to_string()).unwrap();
        let told = diff(&world, &flow, &file, &[], 1).await;
        assert!(told.to_string().contains(why), "{key}: {told}");
    }
}

/// The answer to the second question for the same flow.
async fn then(server: &MockServer, at: &str, first: Value, second: Value) {
    Mock::given(method("GET"))
        .and(path(at))
        .respond_with(ResponseTemplate::new(200).set_body_json(first))
        .up_to_n_times(1)
        .mount(server)
        .await;
    answer(server, at, &[], 200, second).await;
}

#[tokio::test]
async fn the_answer_that_is_kept_is_checked_like_the_first() {
    // Without a row, only the name says which flow it is.
    let unlinked = |name: &str| {
        let mut one = record(json!({"workflowEntityId": null}));
        one["name"] = json!(name);
        one
    };
    let mut other = row(&stored().to_string());
    other["modernflowtype"] = json!(1);
    let mut classic = row(&stored().to_string());
    classic["category"] = json!(0);
    let good = row(&stored().to_string());
    for (surface, first, second, why) in [
        ("service", unlinked(ONE), unlinked(TWO), "another flow"),
        (
            "workflow",
            good.clone(),
            other,
            "not an ordinary cloud flow",
        ),
        ("workflow", good, classic, "not a cloud flow"),
    ] {
        let (world, files) = (world().await, Files::new());
        let (server, at) = match surface {
            "service" => (&world.flow, on_service()),
            _ => (&world.dataverse, on_dataverse()),
        };
        then(server, &at, first, second).await;
        let told = save(
            &world,
            &format!("{surface}:{ONE}"),
            &files.at("a.json"),
            &[],
            1,
        )
        .await;
        assert!(told.to_string().contains(why), "{told}");
        assert_eq!(files.count(), 0);
    }
}

#[tokio::test]
async fn a_comparison_shows_a_secret_nowhere() {
    let (world, files) = (world().await, Files::new());
    let (flow, file) = (format!("workflow:{ONE}"), files.at("a.json"));
    let mut content = stored();
    let actions = &mut content["properties"]["definition"]["actions"];
    actions["Call"] = json!({"inputs": {"headers": {"X-Api-Key": "canary-key"}}});
    actions["https://contoso.example/?code=canary-code"] = json!({"inputs": "one"});
    let mut now = row(&content.to_string());
    answer(&world.dataverse, &on_dataverse(), &[], 200, now.clone()).await;
    save(&world, &flow, &file, &[], 0).await;
    // The key also stands where nothing tells that it is one, and in the name.
    let actions = &mut content["properties"]["definition"]["actions"];
    actions["Say it"]["inputs"] = json!("with canary-key in it");
    actions["https://contoso.example/?code=canary-code"]["inputs"] = json!("two");
    now["clientdata"] = json!(content.to_string());
    now["name"] = json!("canary-key");
    world.dataverse.reset().await;
    let caller = json!({"OrganizationId": ORGANISATION, "UserId": PERSON});
    answer(&world.dataverse, "/api/data/v9.2/WhoAmI", &[], 200, caller).await;
    answer(&world.dataverse, &on_dataverse(), &[], 200, now).await;
    // `World::run` looks for a canary in what is printed.
    let told = diff(&world, &flow, &file, &[], 0).await;
    assert_eq!(
        told["results"]["name"],
        json!({"path": "name", "change": "changed"})
    );
    let told = diff(&world, &flow, &file, &["--show-values"], 0).await;
    assert_eq!(told["results"]["name"]["saved"], "Alpha");
    assert_eq!(told["results"]["content"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn a_state_that_no_word_exists_for_is_still_a_difference() {
    let (world, files) = (world().await, Files::new());
    let (flow, file) = (format!("service:{ONE}"), files.at("a.json"));
    let found = record(json!({"state": "Resting"}));
    answer(&world.flow, &on_service(), &[], 200, found).await;
    save(&world, &flow, &file, &[], 0).await;
    let mut saved = files.json("a.json");
    saved["content"]["state"] = json!("Dreaming");
    std::fs::write(&file, saved.to_string()).unwrap();
    let told = diff(&world, &flow, &file, &[], 0).await;
    assert_eq!(told["results"]["same"], false);
    assert_eq!(told["results"]["content"][0]["path"], "$.state");
}

#[tokio::test]
async fn an_envelope_that_could_not_be_read_again_is_not_written() {
    let (world, files) = (world().await, Files::new());
    // The deepest that is read, with nothing left for the envelope.
    let deep = format!("{}{}", "[".repeat(125), "]".repeat(125));
    let stored = format!(r#"{{"properties":{{"definition":{{}}}},"deep":{deep}}}"#);
    answer(&world.dataverse, &on_dataverse(), &[], 200, row(&stored)).await;
    let flow = format!("workflow:{ONE}");
    let deeper = stored.replacen(&deep, &format!("[{deep}]"), 1);
    save(&world, &flow, &files.at("a.json"), &[], 0).await;
    world.dataverse.reset().await;
    let caller = json!({"OrganizationId": ORGANISATION, "UserId": PERSON});
    answer(&world.dataverse, "/api/data/v9.2/WhoAmI", &[], 200, caller).await;
    answer(&world.dataverse, &on_dataverse(), &[], 200, row(&deeper)).await;
    let told = save(&world, &flow, &files.at("b.json"), &[], 1).await;
    assert!(told.to_string().contains("--raw"), "{told}");
    assert_eq!(files.count(), 1);
}

#[tokio::test]
async fn a_name_is_not_looked_for_where_no_definition_can_be_read() {
    let (world, files) = (World::with(&["power-platform-api"]).await, Files::new());
    let at = format!("/environmentmanagement/environments/{ENVIRONMENT}");
    let found =
        json!({"id": ENVIRONMENT, "url": format!("https://{HOST}"), "dataverseId": ORGANISATION});
    answer(&world.platform, &at, &[], 200, found).await;
    let told = save(&world, "Alpha", &files.at("a.json"), &[], 1).await;
    assert_eq!(told["error"]["code"], "SignInNeeded", "{told}");
    assert_eq!(sent(&world.platform).await.len(), 1);
}

#[tokio::test]
async fn a_comparison_asks_the_service_that_the_file_is_from() {
    let (world, files) = (world().await, Files::new());
    let file = files.at("a.json");
    answer(&world.flow, &on_service(), &[], 200, record(json!({}))).await;
    save(&world, &format!("service:{ONE}"), &file, &[], 0).await;
    let mine = row(&stored().to_string());
    answer(&world.dataverse, &on_dataverse(), &[], 200, mine).await;
    // The reference is of the other service, and the stated link leads back.
    let told = diff(&world, &format!("workflow:{ONE}"), &file, &[], 0).await;
    assert_eq!(told["results"]["same"], true);
    assert_eq!(told["results"]["source"], "flow-service");
}

#[tokio::test]
async fn a_flow_that_its_row_calls_another_kind_is_not_exported_from_the_service() {
    let (world, files) = (world().await, Files::new());
    answer(&world.flow, &on_service(), &[], 200, record(json!({}))).await;
    let mut other = row(&stored().to_string());
    other["modernflowtype"] = json!(1);
    answer(&world.dataverse, &on_dataverse(), &[], 200, other).await;
    let flow = format!("workflow:{ONE}");
    let from = ["--source", "service"];
    let told = save(&world, &flow, &files.at("a.json"), &from, 1).await;
    assert!(told.to_string().contains("another kind"), "{told}");
    assert_eq!(files.count(), 0);
}

/// Nothing is written to the pipe, so only the interrupt can end this.
#[cfg(unix)]
#[test]
fn an_interrupt_ends_a_comparison_that_waits_for_a_pipe() {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let folder = tempfile::tempdir().unwrap();
    let pipe = folder.path().join("pipe");
    assert!(Command::new("mkfifo")
        .arg(&pipe)
        .status()
        .unwrap()
        .success());
    let mut child = Command::new(assert_cmd::cargo::cargo_bin!("paflow"))
        .args(["flow", "diff", "--env", "Dev", "Alpha"])
        .arg(&pipe)
        .env_clear()
        .env("PAFLOW_CONFIG_DIR", folder.path())
        .env("PAFLOW_TOKEN_STORE", "file")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // To open it for writing takes a reader, so then the command has it open.
    let (opened, wait) = std::sync::mpsc::channel();
    let path = pipe.clone();
    std::thread::spawn(move || opened.send(std::fs::File::options().write(true).open(path)));
    let writer = wait.recv_timeout(Duration::from_secs(30));
    if writer.is_err() {
        child.kill().unwrap();
    }
    let _writer = writer.expect("the command never opened the pipe").unwrap();
    let interrupt = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status();
    assert!(interrupt.unwrap().success());
    let started = Instant::now();
    let ended = loop {
        match child.try_wait().unwrap() {
            Some(status) => break status.code(),
            None if started.elapsed() > Duration::from_secs(10) => {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("the interrupt did nothing");
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    assert_eq!(ended, Some(130));
}
