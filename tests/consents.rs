//! Each command with a service missing that it needs (`docs/SPEC.md` section
//! 10). What a command needs is what it declares, so this also checks that.

mod support;
#[path = "support/world.rs"]
mod world;

use ms_powerautomate_cli::capability::Need;
use ms_powerautomate_cli::cli::samples;
use serde_json::json;
use world::{answer, sent, World, ENVIRONMENT, HOST, ORGANISATION, PERSON};

const FLOW: &str = "00000000-0000-4000-8000-00000000004a";
/// What these show of one service is worth having without the other.
const IN_PART: [&str; 3] = ["flow connections ", "flow owners ", "admin flow owners "];
const ALL: [&str; 3] = ["flow-service", "power-platform-api", "dataverse"];

#[tokio::test]
async fn each_command_says_which_service_is_missing_and_changes_nothing() {
    let mut tried = 0;
    let mut wrong = Vec::new();
    for (line, need) in samples() {
        let groups = match need {
            Need::Nothing | Need::Person => continue,
            Need::All(groups)
            | Need::Admin(groups)
            | Need::Change(groups)
            | Need::AdminChange(groups) => groups,
        };
        for group in groups {
            let missing: Vec<&str> = group.iter().map(|name| name.as_str()).collect();
            let left: Vec<&str> = ALL
                .into_iter()
                .filter(|name| !missing.contains(name))
                .collect();
            let world = World::at_level(&left, "admin-write").await;
            let record = json!({
                "id": ENVIRONMENT, "name": ENVIRONMENT, "displayName": "Contoso Dev",
                "type": "Developer", "geo": "unitedstates", "state": "Enabled",
                "url": format!("https://{HOST}"), "dataverseId": ORGANISATION,
                "properties": {"displayName": "Contoso Dev", "linkedEnvironmentMetadata": {
                    "instanceUrl": format!("https://{HOST}"), "resourceId": ORGANISATION,
                }},
            });
            let platform = format!("/environmentmanagement/environments/{ENVIRONMENT}");
            answer(&world.platform, &platform, &[], 200, record.clone()).await;
            let flow = format!("/providers/Microsoft.ProcessSimple/environments/{ENVIRONMENT}");
            answer(&world.flow, &flow, &[], 200, record).await;
            let caller = json!({"OrganizationId": ORGANISATION, "UserId": PERSON});
            answer(&world.dataverse, "/api/data/v9.2/WhoAmI", &[], 200, caller).await;

            let shown = json!({"name": FLOW, "properties": {
                "displayName": "Contoso Flow", "state": "Started", "workflowEntityId": FLOW,
                "definition": {"triggers": {}, "actions": {}},
                "connectionReferences": {"one": {"connectionName": "one", "id": "shared_office365"}},
            }});
            let scoped = flow.replace("ProcessSimple/", "ProcessSimple/scopes/admin/");
            for place in [&flow, &scoped] {
                let at = format!("{place}/flows/{FLOW}");
                answer(&world.flow, &at, &[], 200, shown.clone()).await;
                let owners = json!({"value": []});
                answer(&world.flow, &format!("{at}/permissions"), &[], 200, owners).await;
            }

            let file = world.config_dir().join("flow.json");
            let line = line
                .replace("contoso-dev", ENVIRONMENT)
                .replace("contoso-flow", &format!("service:{FLOW}"))
                .replace("--out flow.json", &format!("--out {}", file.display()))
                .replace("--out output.json", &format!("--out {}", file.display()));
            if line.starts_with("flow diff") {
                continue; // It reads its file first.
            }
            let mut args: Vec<&str> = line.split_whitespace().collect();
            args.push("--json");
            let run = world.run(&args).await;
            let told = run.captured.stdout.text() + &run.captured.stderr.text();
            // It refuses, or it answers in part and says what is missing.
            let refused = run.outcome.exit_code == 1 && told.contains("\"SignInNeeded\"");
            let in_part = run.outcome.exit_code == 4 && told.contains("\"not-consented\"");
            if !(refused || (in_part && IN_PART.iter().any(|name| line.starts_with(name)))) {
                wrong.push(format!("{line} without {missing:?}: {told}"));
            }
            assert!(!file.exists(), "{line}");
            for server in [&world.flow, &world.platform, &world.dataverse] {
                let requests = sent(server).await;
                assert!(
                    requests
                        .iter()
                        .all(|request| request.method.as_str() == "GET"),
                    "{line}: {requests:?}"
                );
            }
            tried += 1;
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(tried >= 28, "{tried}");
}
