//! Each command with a service missing that it needs, and with no more than it
//! needs (`docs/SPEC.md` section 10). What a command needs is what it declares,
//! so the two together check that.

mod support;
#[path = "support/world.rs"]
mod world;

use std::collections::BTreeSet;

use ms_powerautomate_cli::capability::Need;
use ms_powerautomate_cli::cli::{needed_by, samples};
use ms_powerautomate_cli::credential::ResourceName;
use serde_json::{json, Value};
use wiremock::matchers::method;
use wiremock::{Mock, ResponseTemplate};
use world::{answer, sent, World, ENVIRONMENT, HOST, ORGANISATION, PERSON, TENANT};

const UNIQUE: &str = "00000000-0000-4000-8000-00000000004b";
const FLOW: &str = "00000000-0000-4000-8000-00000000004a";
const ALL: [&str; 3] = ["flow-service", "power-platform-api", "dataverse"];
/// What these show of one service is worth having without the other: the
/// command, where the flow was named from, and the service that is missing.
const IN_PART: [(&str, &str, &str); 8] = [
    ("flow connections", "service", "power-platform-api"),
    ("flow connections", "workflow", "power-platform-api"),
    ("flow owners", "service", "dataverse"),
    ("flow owners", "workflow", "flow-service"),
    ("admin flow owners", "service", "dataverse"),
    ("admin flow owners", "workflow", "dataverse"),
    ("admin flow overview", "service", "dataverse"),
    ("admin flow overview", "workflow", "dataverse"),
];

/// A world that knows one environment, with a database or without, and one
/// flow. The sign-in has these services.
async fn with(services: &[&str], database: bool) -> World {
    let world = World::at_level(services, "admin-write").await;
    let mut record = json!({
        "id": ENVIRONMENT, "name": ENVIRONMENT, "displayName": "Contoso Dev",
        "type": "Developer", "geo": "unitedstates", "state": "Enabled",
        "properties": {"displayName": "Contoso Dev"},
    });
    if database {
        record["url"] = json!(format!("https://{HOST}"));
        record["dataverseId"] = json!(ORGANISATION);
        record["properties"]["linkedEnvironmentMetadata"] =
            json!({"instanceUrl": format!("https://{HOST}"), "resourceId": ORGANISATION});
    }
    let platform = format!("/environmentmanagement/environments/{ENVIRONMENT}");
    answer(&world.platform, &platform, &[], 200, record.clone()).await;
    let flow = format!("/providers/Microsoft.ProcessSimple/environments/{ENVIRONMENT}");
    answer(&world.flow, &flow, &[], 200, record).await;
    let caller = json!({"OrganizationId": ORGANISATION, "UserId": PERSON});
    answer(&world.dataverse, "/api/data/v9.2/WhoAmI", &[], 200, caller).await;

    let row = json!({
        "@odata.etag": "W/\"1\"", "workflowid": FLOW, "workflowidunique": UNIQUE,
        "resourceid": FLOW, "name": "Contoso Flow", "category": 5, "type": 1, "statecode": 1,
        "statuscode": 2, "ismanaged": false, "modernflowtype": 0, "_ownerid_value": PERSON,
        "clientdata": json!({"properties": {
            "definition": {"triggers": {}, "actions": {}},
            "connectionReferences": {"one": {
                "connection": {"name": "one"}, "api": {"name": "shared_office365"},
            }},
        }}).to_string(),
    });
    let at = format!("/api/data/v9.2/workflows({FLOW})");
    answer(&world.dataverse, &at, &[], 200, row).await;

    let shown = json!({"name": FLOW, "properties": {
        "displayName": "Contoso Flow", "state": "Started", "workflowEntityId": database.then_some(FLOW),
        "definition": {"triggers": {}, "actions": {}},
        "connectionReferences": {"one": {"connectionName": "one", "id": "shared_office365"}},
    }});
    let scoped = flow.replace("ProcessSimple/", "ProcessSimple/scopes/admin/");
    for place in [&flow, &scoped] {
        let at = format!("{place}/flows/{FLOW}");
        answer(&world.flow, &at, &[], 200, shown.clone()).await;
        let owners = json!({"value": []});
        answer(&world.flow, &format!("{at}/permissions"), &[], 200, owners).await;
        let runs = json!({"value": []});
        answer(&world.flow, &format!("{at}/runs"), &[], 200, runs).await;
    }
    // Whatever else is asked for does not exist.
    for server in [&world.flow, &world.platform, &world.dataverse] {
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({})))
            .with_priority(150)
            .mount(server)
            .await;
    }
    world
}

/// The arguments, with ids for names. A path stays one argument.
fn arguments(line: &str, flow: &str, world: &World) -> Vec<String> {
    let folder = world.config_dir();
    let mut out = false;
    let word = |word: &str| {
        let is_out = std::mem::replace(&mut out, word == "--out");
        match word {
            "contoso-dev" => ENVIRONMENT.to_owned(),
            "contoso-flow" => flow.to_owned(),
            _ if is_out => folder.join("out.json").display().to_string(),
            "flow.json" => folder.join("saved.json").display().to_string(),
            "value.txt" => folder.join("value.txt").display().to_string(),
            _ => word.to_owned(),
        }
    };
    line.split(' ')
        .map(word)
        .chain(["--json".to_owned()])
        .collect()
}

struct Ran {
    exit: i32,
    text: String,
    document: Value,
}

async fn run(line: &str, flow: &str, world: &World) -> Ran {
    let of_service = flow.starts_with("service");
    let content = json!({"definition": {"triggers": {}, "actions": {}}});
    let saved = json!({
        "format": "paflow.definition/1", "tenant": TENANT, "environment": ENVIRONMENT,
        "ids": {"workflow": FLOW, "service": FLOW}, "name": "Contoso Flow", "state": "on",
        "read_at": "2026-01-01T00:00:00Z",
        "source": {"surface": if of_service { "flow-service" } else { "dataverse" }},
        "content": if of_service { content } else { json!({"properties": content}) },
    });
    std::fs::write(world.config_dir().join("saved.json"), saved.to_string()).unwrap();
    std::fs::write(world.config_dir().join("value.txt"), "hello").unwrap();
    let args = arguments(line, flow, world);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let run = world.run(&args).await;
    let text = run.captured.stdout.text();
    for server in [&world.flow, &world.platform, &world.dataverse] {
        let requests = sent(server).await;
        let reads = requests.iter().all(|one| one.method.as_str() == "GET");
        assert!(reads, "{line}: {requests:?}");
    }
    Ran {
        exit: run.outcome.exit_code,
        document: serde_json::from_str(&text).unwrap_or_default(),
        text: text + &run.captured.stderr.text(),
    }
}

/// Every sample, with the flow on each surface, and what it needs.
fn cases() -> Vec<(String, String, &'static [&'static [ResourceName]])> {
    let mut found = Vec::new();
    for line in samples() {
        // This one takes no name, so its sample has an id.
        let id = "--flow 00000000-0000-4000-8000-000000000001";
        let line = line.replace(id, "--flow contoso-flow");
        let flows = match line.contains("contoso-flow") {
            true => vec![format!("service:{FLOW}"), format!("workflow:{FLOW}")],
            false => vec![String::new()],
        };
        for flow in flows {
            // A flow with a row is refused before anything else.
            if line.starts_with("admin flow restore") && flow.starts_with("workflow") {
                continue;
            }
            match needed_by(&line.replace("contoso-flow", &flow)).unwrap() {
                Need::Nothing | Need::Person => panic!("{line} needs no service"),
                Need::All(groups)
                | Need::Admin(groups)
                | Need::Change(groups)
                | Need::AdminChange(groups) => found.push((line.clone(), flow, groups)),
            }
        }
    }
    found
}

#[tokio::test]
async fn each_command_says_which_service_is_missing_and_changes_nothing() {
    let mut wrong = Vec::new();
    for (line, flow, groups) in cases() {
        for group in groups {
            let missing: Vec<&str> = group.iter().map(|name| name.as_str()).collect();
            let left: Vec<&str> = ALL
                .into_iter()
                .filter(|name| !missing.contains(name))
                .collect();
            let world = with(&left, true).await;
            let ran = run(&line, &flow, &world).await;
            let name = line.split(" contoso").next().unwrap();
            let is_right =
                match IN_PART.contains(&(name, flow.split(':').next().unwrap(), missing[0])) {
                    true => {
                        let source = &ran.document["outcome"]["sources"][missing[0]];
                        ran.exit == 4 && source["status"] == "not-consented"
                    }
                    false => {
                        let error = &ran.document["error"];
                        let message = error["message"].as_str().unwrap_or_default();
                        ran.exit == 1
                            && error["code"] == "SignInNeeded"
                            && missing
                                .iter()
                                .any(|name| message.contains(&format!("does not cover {name}:")))
                    }
                };
            if !is_right {
                wrong.push(format!("{line} ({flow}) without {missing:?}: {}", ran.text));
            }
            assert!(!world.config_dir().join("out.json").exists(), "{line}");
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// One service of each group is enough: none asks for one that it did not name.
#[tokio::test]
async fn what_a_command_names_is_all_that_it_needs() {
    let mut wrong = Vec::new();
    for (line, flow, groups) in cases() {
        let mut choices: BTreeSet<BTreeSet<&str>> = BTreeSet::from([BTreeSet::new()]);
        for group in groups {
            let with = |chosen: &BTreeSet<&'static str>| {
                let one =
                    |name: &ResourceName| chosen.iter().copied().chain([name.as_str()]).collect();
                group.iter().map(one).collect::<Vec<_>>()
            };
            choices = choices.iter().flat_map(with).collect();
        }
        for services in choices {
            let services: Vec<&str> = services.into_iter().collect();
            let world = with(&services, services.contains(&"dataverse")).await;
            let ran = run(&line, &flow, &world).await;
            if ran.text.contains("SignInNeeded") || ran.text.contains("not-consented") {
                wrong.push(format!("{line} ({flow}) with {services:?}: {}", ran.text));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
