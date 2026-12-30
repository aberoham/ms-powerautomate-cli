//! Plays back what the services answered (`docs/live-tests.md`).
//!
//! `tests/live/run.py` records `paflow` on a tenant made for tests, and `tests/live/clean.py` replaces every
//! name and id. Here each command of each file in `tests/recordings` runs again, against mock servers that
//! answer from the file. It has to send the same requests in the same order, print the same and end with the
//! same exit code. A file whose name starts with `synthetic` was written by hand and proves nothing about a
//! service. Adapted from `ms-spo-cli` (`tests/recordings.rs`).

mod support;
#[path = "support/world.rs"]
mod world;

use std::path::Path;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, Request, ResponseTemplate};
use world::{content_host, sent, World, ENVIRONMENT, HOST, OTHER_HOST};

/// What `tests/live/clean.py` puts in the place of the tenant's values.
const PLACEHOLDERS: [(&str, &str); 17] = [
    ("{org}", "org:contoso.crm.dynamics.com"),
    ("{env}", ENVIRONMENT),
    ("{env_name}", "Contoso Dev"),
    ("{flow}", "00000000-0000-4000-8000-000000000032"),
    ("{flow_name}", "Contoso Flow"),
    ("{solution}", "Contoso Solution"),
    ("{bare_flow}", "00000000-0000-4000-8000-000000000033"),
    ("{run_flow}", "00000000-0000-4000-8000-000000000034"),
    ("{bound_flow}", "00000000-0000-4000-8000-000000000035"),
    ("{run}", "08580000000000000000000000001CU01"),
    (
        "{default_env}",
        "Default-00000000-0000-4000-8000-000000000002",
    ),
    ("{person}", "00000000-0000-4000-8000-000000000011"),
    ("{unknown}", "00000000-0000-4000-8000-0000000000ff"),
    ("{variable}", "contoso_greeting"),
    ("{reference}", "contoso_reference"),
    ("{first_connection}", "0000000000004000800000000000003a"),
    ("{second_connection}", "0000000000004000800000000000003b"),
];
/// Stands for the path of a saved copy.
const SAVED: &str = "(saved copy)";
/// Stands for when a definition was read.
const READ_AT: &str = "(when it was read)";
/// What `envvar_set` changes a variable from, and to.
const VALUE_TEXTS: [(&str, &str); 2] = [
    ("{first}", "paflow first text"),
    ("{second}", "paflow second text"),
];
/// What `flow_update` puts into the one `Compose` action, as `tests/live/run.py` does.
const CHANGED_TEXT: &str = "paflow put this here";
/// The headers that a request must have as recorded, or not at all.
const HEADERS: [&str; 6] = [
    "accept",
    "content-type",
    "if-match",
    "odata-maxversion",
    "odata-version",
    "prefer",
];

/// The other headers that a request can have. Their values differ from run to run, or `World` checks them.
const OTHERS: [&str; 6] = [
    "accept-encoding",
    "authorization",
    "content-length",
    "host",
    "user-agent",
    "x-ms-client-request-id",
];

fn server<'a>(world: &'a World, host: &str) -> &'a MockServer {
    match host {
        "api.flow.microsoft.com" => &world.flow,
        "api.powerplatform.com" => &world.platform,
        HOST => &world.dataverse,
        OTHER_HOST => &world.other,
        host if host == content_host() => &world.content,
        _ => panic!("no mock server stands for {host}"),
    }
}

/// The token that `World` holds for a host (R-03). A signed address gets none (R-10).
fn token(host: &str) -> Option<&'static str> {
    let token = match host {
        host if host == content_host() => return None,
        "api.flow.microsoft.com" => "Bearer canary-access-flow-service",
        "api.powerplatform.com" => "Bearer canary-access-power-platform-api",
        HOST => "Bearer canary-access-contoso",
        _ => "Bearer canary-access-second",
    };
    Some(token)
}

/// `GET <host><path and query>`.
fn name(exchange: &Value) -> String {
    let part = |key: &str| exchange[key].as_str().unwrap();
    format!("{} {}{}", part("method"), part("host"), part("target"))
}

/// Answers this request once, and then writes its name to `log`.
async fn mount(world: &World, index: usize, exchange: &Value, log: &Arc<Mutex<Vec<String>>>) {
    let status = u16::try_from(exchange["status"].as_u64().unwrap()).unwrap();
    let kind = exchange["headers"]["content-type"].as_str();
    let mut answer = ResponseTemplate::new(status);
    if let Some(body) = exchange.get("response") {
        answer = answer.set_body_raw(body.to_string(), kind.unwrap_or_default());
    }
    for (name, value) in exchange["headers"].as_object().unwrap() {
        if name != "content-type" || exchange.get("response").is_none() {
            answer = answer.insert_header(name.as_str(), value.as_str().unwrap());
        }
    }
    let target = exchange["target"].as_str().unwrap().to_owned();
    let headers = exchange["requestHeaders"].clone();
    let body = exchange.get("request").cloned();
    let token = token(exchange["host"].as_str().unwrap());
    let (name, log) = (format!("{index}: {}", name(exchange)), Arc::clone(log));
    Mock::given(method(exchange["method"].as_str().unwrap()))
        .and(move |request: &Request| {
            let query = request.url.query().map(|query| format!("?{query}"));
            let asked = format!("{}{}", request.url.path(), query.unwrap_or_default());
            let same = |name: &str| {
                let found = request.headers.get_all(name).iter();
                found.eq(headers[name].as_str())
            };
            let own = request.headers.get_all("authorization").iter().eq(token);
            asked == target
                && own
                && match &body {
                    None => request.body.is_empty(),
                    Some(body) => serde_json::from_slice::<Value>(&request.body)
                        .is_ok_and(|sent| unfolded(sent) == unfolded(body.clone())),
                }
                && HEADERS.iter().all(|name| same(name))
                && request
                    .headers
                    .keys()
                    .all(|name| [&HEADERS[..], &OTHERS].concat().contains(&name.as_str()))
        })
        .respond_with(move |_: &Request| {
            log.lock().unwrap().push(name.clone());
            answer.clone()
        })
        .up_to_n_times(1)
        .mount(server(world, exchange["host"].as_str().unwrap()))
        .await;
}

fn hash(bytes: &[u8]) -> String {
    use sha2::Digest;
    let hash = sha2::Sha256::digest(bytes);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A definition is sent as JSON in a string, and the spaces in it say nothing. That it is a string does.
fn unfolded(mut body: Value) -> (Value, Option<Value>) {
    let text = body.get("clientdata").and_then(Value::as_str);
    let inner = text.and_then(|text| serde_json::from_str(text).ok());
    if inner.is_some() {
        body["clientdata"] = Value::Null;
    }
    (body, inner)
}

/// The files of a scenario that stay from step to step.
struct Files(tempfile::TempDir);

impl Files {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn saved(&self) -> std::path::PathBuf {
        self.0.path().join("saved.json")
    }

    /// The saved definition with another text, made when it is first needed.
    fn changed(&self) -> std::path::PathBuf {
        let path = self.0.path().join("changed.json");
        if !path.exists() && self.saved().exists() {
            let mut envelope: Value =
                serde_json::from_slice(&std::fs::read(self.saved()).unwrap()).unwrap();
            let content = &mut envelope["content"];
            // The flow service has it one level higher.
            let content = match content.get("properties").is_some() {
                true => &mut content["properties"],
                false => content,
            };
            let actions = &mut content["definition"]["actions"];
            let mut texts = 0;
            for action in actions.as_object_mut().unwrap().values_mut() {
                if action["type"] == "Compose" && action["inputs"].is_string() {
                    action["inputs"] = CHANGED_TEXT.into();
                    texts += 1;
                }
            }
            assert_eq!(texts, 1);
            std::fs::write(&path, envelope.to_string()).unwrap();
        }
        path
    }
}

/// Runs one step. Gives the exit code, standard output and standard error, or what was wrong with
/// the requests.
async fn play(
    step: &Value,
    digest: &mut String,
    files: &Files,
) -> Result<(i32, Value, String), String> {
    let words = step["args"].as_array().unwrap();
    let changes = words.iter().any(|word| {
        [
            "disable",
            "enable",
            "delete",
            "restore",
            "cancel",
            "update",
            "set",
            "bind",
            "add-co-owner",
            "remove-co-owner",
        ]
        .map(Some)
        .contains(&word.as_str())
    });
    let admin = step["args"][0] == "admin";
    let level = match (admin, changes) {
        (true, true) => "admin-write",
        (true, false) => "admin-read",
        (false, true) => "write",
        (false, false) => "read",
    };
    let services = ["flow-service", "power-platform-api", "dataverse"];
    // `tests/live/run.py` records only an application with this.
    let world = match words.iter().any(|word| word == "{org}") {
        true => World::of_application().await,
        false => World::at_level(&services, level).await,
    };
    let log = Arc::default();
    let exchanges = step["exchanges"].as_array().unwrap();
    for (index, exchange) in exchanges.iter().enumerate() {
        mount(&world, index, exchange, &log).await;
    }
    let out = world.config_dir().join("saved.out");
    let (saved, changed) = (files.saved(), files.changed());
    let args: Vec<String> = step["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|arg| {
            let arg = arg.as_str().unwrap().to_owned();
            let fill = |arg: String, (name, value): &(&str, &str)| arg.replace(name, value);
            let texts = VALUE_TEXTS.iter().fold(arg, |arg, (name, text)| {
                let path = files.0.path().join(name);
                std::fs::write(&path, text).unwrap();
                arg.replace(name, path.to_str().unwrap())
            });
            PLACEHOLDERS
                .iter()
                .fold(texts, fill)
                .replace("{digest}", digest)
                .replace("{out}", out.to_str().unwrap())
                .replace("{saved}", saved.to_str().unwrap())
                .replace("{changed}", changed.to_str().unwrap())
        })
        .collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let run = world.run(&args).await;
    let servers = [
        &world.flow,
        &world.platform,
        &world.dataverse,
        &world.other,
        &world.content,
        &world.identity,
    ];
    let mut received = 0;
    for server in servers {
        received += sent(server).await.len();
    }
    let took_place = log.lock().unwrap().clone();
    if received != took_place.len() {
        // The caller says so. Otherwise the servers of `World` panic first.
        for server in servers {
            server.reset().await;
        }
        return Err("a request that is not in the recording".to_owned());
    }
    let recorded: Vec<String> = exchanges
        .iter()
        .enumerate()
        .map(|(index, exchange)| format!("{index}: {}", name(exchange)))
        .collect();
    if took_place != recorded {
        return Err(format!("sent {took_place:#?}, recorded {recorded:#?}"));
    }
    let printed = run.captured.stdout.text();
    let mut printed = match printed.trim() {
        "" => Value::Null,
        text => serde_json::from_str(text).map_err(|error| error.to_string())?,
    };
    // They are made from the tenant's values, so a recording cannot have them.
    if let Some(plan) = printed.pointer_mut("/results/plan") {
        for name in ["digest", "fingerprint"] {
            let made = plan[name].as_str().unwrap();
            assert_eq!(made.len(), 64, "{name}");
            // As `tests/live/run.py` does.
            if name == "digest"
                && step["args"]
                    .as_array()
                    .unwrap()
                    .contains(&"--dry-run".into())
            {
                *digest = made.to_owned();
            }
            plan[name] = "(hash)".into();
        }
        // These are of the made-up definition, so each is compared with the file here.
        if let Some(file) = plan.get("saved_definition").cloned() {
            let given = [&saved, &changed].map(|path| path.to_str().unwrap());
            let path = file["path"].as_str().unwrap();
            assert!(args.contains(&path) && given.contains(&path), "{path}");
            let text = std::fs::read(path).unwrap();
            assert_eq!(file["sha256"], hash(&text));
            let envelope: Value = serde_json::from_slice(&text).unwrap();
            assert_eq!(file["read_at"], envelope["read_at"]);
            let content = &envelope["content"];
            let body = match envelope["source"]["surface"] == "dataverse" {
                true => serde_json::json!({ "clientdata": content.to_string() }),
                false => serde_json::json!({ "properties": {
                    "definition": content["definition"],
                    "connectionReferences": content["connectionReferences"],
                } }),
            };
            let body = body.to_string();
            let withheld = serde_json::json!({
                "withheld": true, "bytes": body.len(), "sha256": hash(body.as_bytes())
            });
            assert_eq!(plan["body"], withheld);
            plan["body"]["sha256"] = "(hash)".into();
            plan["body"]["bytes"] = 1.into();
            let read_at = file["read_at"].as_str().unwrap().to_owned();
            plan["saved_definition"] =
                serde_json::json!({ "path": SAVED, "sha256": "(hash)", "read_at": READ_AT });
            for warning in plan["warnings"].as_array_mut().unwrap() {
                *warning = warning.as_str().unwrap().replace(&read_at, READ_AT).into();
            }
        }
    }
    let mut told = run.captured.stderr.text().trim().to_owned();
    // A copy is saved under another name each time.
    if let Some(saved) = printed.pointer_mut("/results/saved_copy") {
        let path = std::mem::replace(saved, SAVED.into());
        let path = path.as_str().unwrap();
        assert!(Path::new(path).is_file(), "no copy was saved");
        told = told.replace(path, SAVED);
    }
    if step["args"][1] == "definition" {
        assert_eq!(printed["results"]["file"], saved.to_str().unwrap());
        let size = std::fs::metadata(&saved).unwrap().len();
        assert_eq!(printed["results"]["bytes"], size);
        printed["results"]["file"] = SAVED.into();
        printed["results"]["bytes"] = 1.into();
    } else {
        let file = printed.pointer_mut("/results/file");
        assert_eq!(
            file.is_some(),
            out.is_file(),
            "a file, and only when it is told"
        );
        if let Some(file) = file {
            assert_eq!(*file, out.to_str().unwrap());
            *file = SAVED.into();
        }
    }
    Ok((run.outcome.exit_code, printed, told))
}

/// With `PAFLOW_UPDATE_RECORDINGS=output` a recording takes on what `paflow` prints now. What a service
/// answered never changes that way, and neither do the requests. Read the difference before you commit it.
#[tokio::test]
async fn every_recording_plays_back() {
    let update = match std::env::var("PAFLOW_UPDATE_RECORDINGS").as_deref() {
        Err(_) => false,
        Ok("output") => true,
        Ok(_) => panic!("PAFLOW_UPDATE_RECORDINGS can only be output"),
    };
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/recordings");
    let mut paths: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|end| end == "json"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty());
    for path in paths {
        let file = path.file_name().unwrap().to_str().unwrap().to_owned();
        let mut recording: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            recording["synthetic"],
            file.starts_with("synthetic"),
            "{file}"
        );
        assert!(!recording["steps"].as_array().unwrap().is_empty(), "{file}");
        let (mut digest, files) = (String::new(), Files::new());
        for (number, step) in recording["steps"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .enumerate()
        {
            let shown = format!("{file}, step {}: paflow {}", number + 1, step["args"]);
            let (exit, printed, told) = play(step, &mut digest, &files)
                .await
                .unwrap_or_else(|why| panic!("{shown}: {why}"));
            // An exit code is a promise to scripts, so that is changed by hand.
            assert_eq!(exit, step["exit"], "{shown}\n{printed:#}{told}");
            if update {
                step["stdout"] = printed;
                step["stderr"] = told.into();
                continue;
            }
            assert!(
                printed == step["stdout"],
                "{shown}\nprinted now: {printed:#}\nrecorded: {:#}",
                step["stdout"]
            );
            assert_eq!(told, step["stderr"], "{shown}");
        }
        if update {
            let mut text = Vec::new();
            let indent = serde_json::ser::PrettyFormatter::with_indent(b" ");
            let mut out = serde_json::Serializer::with_formatter(&mut text, indent);
            serde::Serialize::serialize(&recording, &mut out).unwrap();
            text.push(b'\n');
            std::fs::write(path, text).unwrap();
        }
    }
}

/// The player itself: a request that a recording lacks, or has and is not sent, fails.
#[tokio::test]
async fn another_request_than_the_recorded_ones_is_refused() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/recordings");
    let text = std::fs::read(folder.join("synthetic_env_list.json")).unwrap();
    let recording: Value = serde_json::from_slice(&text).unwrap();
    let step = &recording["steps"][0];
    let files = Files::new();
    assert!(play(step, &mut String::new(), &files).await.is_ok());

    let mut fewer = step.clone();
    fewer["exchanges"].as_array_mut().unwrap().pop();
    assert!(play(&fewer, &mut String::new(), &files)
        .await
        .unwrap_err()
        .contains("not in the rec"));

    let mut more = step.clone();
    let again = step["exchanges"][0].clone();
    more["exchanges"].as_array_mut().unwrap().push(again);
    assert!(play(&more, &mut String::new(), &files)
        .await
        .unwrap_err()
        .contains("recorded"));

    let mut other = step.clone();
    other["exchanges"][0]["requestHeaders"]["prefer"] = "respond-async".into();
    assert!(play(&other, &mut String::new(), &files).await.is_err());
}

/// The names in the recordings were made up, so it is known what has to be marked.
#[test]
fn every_name_in_a_recording_is_marked_and_every_id_is_not() {
    use ms_powerautomate_cli::untrusted::Marker;
    fn compare(before: &Value, after: &Value, key: &str, seen: &mut [usize; 2]) {
        match (before, after) {
            (Value::String(before), Value::String(after)) => {
                let id = after.get(11..27).unwrap_or_default();
                let is_marked = *after == format!("[UNTRUSTED:{id}]{before}[/UNTRUSTED:{id}]");
                assert!(is_marked || before == after, "{key}: {after}");
                let names = ["Contoso Flow", "Contoso Solution", "Made-up name", "value "];
                if names.iter().any(|name| before.contains(name)) {
                    assert!(is_marked, "{key}: {after}");
                    seen[0] += 1;
                }
                if ["id", "state", "status"].contains(&key) {
                    assert!(!is_marked, "{key}: {after}");
                    seen[1] += 1;
                }
            }
            (Value::Array(before), Value::Array(after)) => {
                assert_eq!(before.len(), after.len());
                for (before, after) in before.iter().zip(after) {
                    compare(before, after, key, seen);
                }
            }
            (Value::Object(before), Value::Object(after)) => {
                for (key, value) in before {
                    compare(value, &after[key], key, seen);
                }
            }
            _ => assert_eq!(before, after),
        }
    }
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/recordings");
    let mut seen = [0, 0];
    for entry in std::fs::read_dir(folder).unwrap() {
        let text = std::fs::read(entry.unwrap().path()).unwrap();
        let recording: Value = serde_json::from_slice(&text).unwrap();
        for step in recording["steps"].as_array().unwrap() {
            let mut marked = step["stdout"].clone();
            Marker::new().unwrap().document(&mut marked);
            compare(&step["stdout"], &marked, "", &mut seen);
        }
    }
    assert!(seen.iter().all(|count| *count > 100), "{seen:?}");
}
