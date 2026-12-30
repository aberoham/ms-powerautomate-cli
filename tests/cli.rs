//! Offline contracts of the command line. Most run the built binary; those
//! that need an injected `Env` run in-process.

mod support;

use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;
use support::Harness;

/// Every variable the binary reads, removed so the shell running the tests
/// cannot change the result.
const VARIABLES: &[&str] = &[
    "PAFLOW_JSON",
    "PAFLOW_RESULTS_ONLY",
    "PAFLOW_PLAIN",
    "PAFLOW_CONFIG_DIR",
    "PAFLOW_ACCOUNT",
    "PAFLOW_ENV",
    "PAFLOW_SELECT",
    "PAFLOW_VERBOSE",
    "PAFLOW_TIMEOUT",
    "PAFLOW_NO_INPUT",
    "PAFLOW_NO_WRITE",
    "PAFLOW_WRAP_UNTRUSTED",
    "PAFLOW_TRACE",
    "PAFLOW_CA_BUNDLE",
    "PAFLOW_TOKEN_STORE",
];

#[test]
fn the_scrubbed_variables_cover_every_flag_variable() {
    for name in ms_powerautomate_cli::env::FLAG_VARIABLES {
        assert!(VARIABLES.contains(name), "{name}");
    }
}

/// A variable that is read but not in that list never reaches a real run.
#[test]
fn every_variable_that_the_code_reads_is_taken_from_the_environment() {
    let source = include_str!("../src/cli.rs");
    let mut names: Vec<&str> = source
        .split(['"', '`', ' ', '=', ']'])
        .filter(|word| word.starts_with("PAFLOW_") && !word.starts_with("PAFLOW_BUILD_"))
        .filter(|word| word.bytes().all(|b| b.is_ascii_uppercase() || b == b'_'))
        .collect();
    names.sort_unstable();
    names.dedup();
    assert!(names.len() >= 12, "{names:?}");
    for name in names {
        let known = ms_powerautomate_cli::env::FLAG_VARIABLES.contains(&name);
        assert!(known, "{name}");
    }
}

#[test]
fn the_variable_for_markers_works_in_the_program_itself() {
    let run = |value: &str| {
        let output = paflow()
            .env("PAFLOW_WRAP_UNTRUSTED", value)
            .args(["flow", "nothing", "--json"])
            .assert()
            .code(1);
        String::from_utf8(output.get_output().stdout.clone()).unwrap()
    };
    assert!(run("1").contains("[UNTRUSTED:"));
    assert!(!run("0").contains("[UNTRUSTED:"));
}

fn paflow() -> Command {
    let mut command = Command::new(assert_cmd::cargo::cargo_bin!("paflow"));
    for name in VARIABLES {
        command.env_remove(name);
    }
    command
}

fn stdout_of(args: &[&str]) -> String {
    let output = paflow()
        .args(args)
        .assert()
        .success()
        .stderr(predicate::str::is_empty())
        .get_output()
        .stdout
        .clone();
    String::from_utf8(output).unwrap()
}

#[test]
fn version_prints_name_version_commit_and_target() {
    let text = stdout_of(&["version"]);
    assert_eq!(text.lines().count(), 1, "{text:?}");
    let fields: Vec<&str> = text.trim_end().split(' ').collect();
    assert_eq!(fields.len(), 4, "{text:?}");
    assert_eq!(fields[..2], ["paflow", env!("CARGO_PKG_VERSION")]);
    let commit = option_env!("PAFLOW_BUILD_COMMIT")
        .filter(|commit| !commit.is_empty())
        .unwrap_or("unknown");
    assert_eq!(fields[2], commit);
    for args in [&["--version"][..], &["-V"], &["version", "--version"]] {
        assert_eq!(stdout_of(args), text, "{args:?}");
    }
}

#[test]
fn version_json_has_the_envelope() {
    let value: Value = serde_json::from_str(&stdout_of(&["version", "--json"])).unwrap();
    assert_eq!(value["count"], 1);
    assert_eq!(value["outcome"]["complete"], true);
    assert_eq!(value["results"]["version"], env!("CARGO_PKG_VERSION"));
    assert!(value["results"]["target"].is_string());
    let bare = stdout_of(&["--json", "--results-only", "version"]);
    let bare: Value = serde_json::from_str(&bare).unwrap();
    assert_eq!(bare, value["results"]);
}

#[test]
fn help_names_every_command_flag_and_exit_code() {
    let text = stdout_of(&["--help"]);
    for word in [
        "version",
        "--json",
        "--results-only",
        "--plain",
        "4 finished but incomplete",
        "130 interrupted",
    ] {
        assert!(text.contains(word), "{word}: {text}");
    }
    stdout_of(&["version", "--help"]);
}

#[test]
fn an_unknown_command_or_flag_exits_1_and_is_not_repeated() {
    let marker = ["sample", "private"].concat();
    for args in [
        vec![marker.clone()],
        vec!["version".into(), marker.clone()],
        vec!["version".into(), format!("--{marker}")],
        vec![],
    ] {
        paflow()
            .args(&args)
            .assert()
            .code(1)
            .stdout(predicate::str::is_empty())
            .stderr(predicate::str::is_empty().not())
            .stderr(predicate::str::contains(&marker).not());
        let output = paflow().args(&args).arg("--json").assert().code(1);
        let value: Value = serde_json::from_slice(&output.get_output().stdout).unwrap();
        assert_eq!(value["error"]["code"], "CommandFailed", "{args:?}");
        assert_eq!(value["error"]["status"], 0);
        assert!(!value.to_string().contains(&marker), "{value}");
    }
}

/// Clap drops terminal codes from a value it quotes, so the value cannot be
/// found in the message as it was typed.
#[test]
fn a_refused_value_with_terminal_codes_is_not_repeated() {
    for value in [
        "--json=\u{1b}[31mcanary\u{1b}[0m-0001",
        "--json=canary-0001",
    ] {
        for args in [&["version", value][..], &["version", value, "--json"]] {
            let output = paflow().args(args).assert().code(1).get_output().clone();
            let printed = [output.stdout, output.stderr].concat();
            let printed = String::from_utf8(printed).unwrap();
            assert!(!printed.contains("canary"), "{printed}");
            assert!(printed.contains("--help"), "{printed}");
        }
    }
}

#[tokio::test]
async fn variables_set_flag_defaults_and_a_flag_wins() {
    let harness = Harness::new();
    for (variables, args, json) in [
        (&[("PAFLOW_JSON", "true")][..], &["version"][..], true),
        (&[("PAFLOW_JSON", "1")], &["version", "--plain"], false),
        (&[("PAFLOW_PLAIN", "true")], &["version", "--json"], true),
        (&[("PAFLOW_JSON", "0")], &["version"], false),
    ] {
        let run = harness
            .run_with(args, |env| {
                for (name, value) in variables {
                    env.vars.insert((*name).into(), value.into());
                }
            })
            .await;
        assert_eq!(run.outcome.exit_code, 0);
        let text = run.captured.stdout.text();
        assert_eq!(
            text.starts_with('{'),
            json,
            "{variables:?} {args:?}: {text}"
        );
    }
    // The version command needs no configuration and writes none.
    assert_eq!(std::fs::read_dir(harness.root()).unwrap().count(), 0);
}

#[tokio::test]
async fn a_variable_that_is_not_a_boolean_is_named_and_its_value_is_not() {
    let run = Harness::new()
        .run_with(&["version"], |env| {
            env.vars.insert("PAFLOW_PLAIN".into(), "canary-0001".into());
        })
        .await;
    assert_eq!(run.outcome.exit_code, 1);
    let text = run.captured.stderr.text();
    assert!(
        text.contains("PAFLOW_PLAIN must be true or false"),
        "{text}"
    );
    assert!(!text.contains("canary"), "{text}");
}
