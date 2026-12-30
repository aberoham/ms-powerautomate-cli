//! What the documents say about commands is compared with the commands.
//! `PAFLOW_UPDATE_DOCS=1 cargo test --test documents` writes the generated pages.
//! The command reference and the check of links come from `ms-spo-cli`.

use std::path::{Path, PathBuf};

use ms_powerautomate_cli::cli;
use ms_powerautomate_cli::routes::{
    Evidence, Form, Method, Paging, Route, Service, Support, ALL, ALL_WRITES,
};
use ms_powerautomate_cli::token::Caller;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path))
        .unwrap()
        .replace("\r\n", "\n")
}

/// Compares, or writes when asked to.
fn agree(path: &str, wanted: &str) {
    if std::env::var_os("PAFLOW_UPDATE_DOCS").is_some() {
        std::fs::write(root().join(path), wanted).unwrap();
        return;
    }
    assert!(
        root().join(path).exists() && read(path) == wanted,
        "{path} is out of date; run PAFLOW_UPDATE_DOCS=1 cargo test --test documents"
    );
}

/// The options of a command, or of all commands, as a table.
fn options(command: &clap::Command, global: bool) -> String {
    let rows: Vec<String> = command
        .get_arguments()
        .filter(|one| !one.is_hide_set() && one.is_global_set() == global)
        .filter(|one| !matches!(one.get_id().as_str(), "help" | "version"))
        .map(|one| {
            let values: Vec<String> = one
                .get_value_names()
                .filter(|_| one.get_action().takes_values())
                .unwrap_or_default()
                .iter()
                .map(|name| format!("<{name}>"))
                .collect();
            let flag = one.get_long().map(|name| format!("--{name}"));
            let shown: Vec<String> = flag.into_iter().chain(values).collect();
            let mut help = one.get_help().map(ToString::to_string).unwrap_or_default();
            let mut add = |what: &str, values: Vec<String>| {
                if !values.is_empty() && one.get_action().takes_values() {
                    help.push_str(&format!(". {what}: `{}`", values.join("`, `")));
                }
            };
            let possible = one.get_possible_values().into_iter();
            let possible = possible.filter(|value| !value.is_hide_set());
            add(
                "One of",
                possible.map(|value| value.get_name().to_owned()).collect(),
            );
            let usual = one.get_default_values().iter();
            add(
                "Default",
                usual
                    .map(|value| value.to_string_lossy().into_owned())
                    .collect(),
            );
            let help = help
                .replace('|', "\\|")
                .replace('<', "&lt;")
                .replace('\n', " ");
            format!("| `{}` | {help} |\n", shown.join(" "))
        })
        .collect();
    match rows.is_empty() {
        true => String::new(),
        false => format!("| Option | |\n|---|---|\n{}\n", rows.concat()),
    }
}

fn section(command: &clap::Command, path: &str) -> String {
    let below: String = command
        .get_subcommands()
        .filter(|child| child.get_name() != "help" && !child.is_hide_set())
        .map(|child| section(child, &format!("{path} {}", child.get_name())))
        .collect();
    if !below.is_empty() {
        return below;
    }
    let about = command.get_long_about().or(command.get_about());
    let about = about.map(ToString::to_string).unwrap_or_default();
    let after = command
        .get_after_help()
        .map(|text| format!("```text\n{}\n```\n\n", text.to_string().trim()));
    format!(
        "## `{path}`\n\n{}\n\n{}{}",
        about.trim().replace('<', "&lt;"),
        options(command, false),
        after.unwrap_or_default()
    )
}

#[test]
fn the_command_reference_matches_the_commands() {
    let command = cli::command();
    let page = format!(
        "# Command reference\n\nMade from the commands' own help by `tests/documents.rs`. Do not \
         edit it.\n\n{}## Options for every command\n\n{}",
        section(&command, "paflow"),
        options(&command, true)
    );
    agree(
        "docs/command-reference.md",
        &format!("{}\n", page.trim_end()),
    );
}

fn route_row(method: &str, route: &Route) -> String {
    let version = route.api_version.unwrap_or(match route.service {
        Service::RunContent => "none",
        _ => "in the path",
    });
    let form = match route.form {
        Form::Maker => "",
        Form::Admin => ", for administrators",
    };
    let callers: Vec<&str> = route
        .callers
        .iter()
        .map(|caller| match caller {
            Caller::Delegated => "person",
            Caller::Application => "application",
        })
        .collect();
    let paging = match route.paging {
        Paging::Single => "no",
        Paging::NextLink | Paging::Dataverse => "yes",
    };
    let evidence = match route.evidence {
        Evidence::Observed(day) => format!("Observed {day}"),
        Evidence::Docs(source) => format!("Docs: {source}"),
        Evidence::Community(source) => format!("Community: {source}"),
        Evidence::Assumption => "Assumption".to_owned(),
    };
    let support = match route.support {
        Support::Supported => "yes",
        Support::Unsupported => "no",
    };
    format!(
        "| `{}`{form} | {method} `{}` | {version} | {} | {paging} | {support} | {evidence} |\n",
        route.name,
        route.path,
        callers.join(", ")
    )
}

#[test]
fn the_page_of_routes_matches_the_route_table() {
    let services = [
        (Service::FlowService, "Flow service"),
        (Service::PowerPlatformApi, "Power Platform API"),
        (Service::Dataverse, "Dataverse"),
        (Service::RunContent, "Contents of runs"),
    ];
    let mut page = String::from(
        "# Routes\n\nEvery request that `paflow` can send to a service, apart from signing in. Made from \
         `src/routes.rs` by `tests/documents.rs`. Do not edit it.\n\n\
         \"Supported\" is whether Microsoft lets others call it. The evidence is explained in \
         [the specification](SPEC.md).\n",
    );
    let mut shown = 0;
    for (service, title) in services {
        let reads = ALL.iter().map(|route| ("GET", *route));
        let writes = ALL_WRITES.iter().map(|write| {
            let method = match write.method {
                Method::Patch => "**PATCH**",
                Method::Post => "**POST**",
                Method::Delete => "**DELETE**",
            };
            (method, &write.at)
        });
        let rows: Vec<String> = reads
            .chain(writes)
            .filter(|(_, route)| route.service == service)
            .map(|(method, route)| route_row(method, route))
            .collect();
        shown += rows.len();
        page.push_str(&format!(
            "\n## {title}\n\n| Route | Request | Version | Callers | Pages | Supported | Evidence |\n\
             |---|---|---|---|---|---|---|\n{}",
            rows.concat()
        ));
    }
    assert_eq!(shown, ALL.len() + ALL_WRITES.len());
    agree("docs/routes.md", &page);
}

/// The codes are read from the source, and the tables have those and no others.
#[test]
fn the_page_on_troubleshooting_explains_every_code() {
    let mut codes = std::collections::BTreeSet::new();
    for (file, start) in [
        ("src/error.rs", "pub fn metadata"),
        ("src/error.rs", "pub fn name"),
        ("src/safety.rs", "fn code(self)"),
    ] {
        let source = read(file);
        let mut found = 0;
        for after in source.split(start).skip(1) {
            let body = after.split("\n    }\n").next().unwrap();
            let words: Vec<&str> = body.split('"').skip(1).step_by(2).collect();
            assert!(words.len() > 4, "{start}: {words:?}");
            codes.extend(words.into_iter().map(str::to_owned));
            found += 1;
        }
        assert!(found > 0, "{file}: {start}");
    }
    let page = read("docs/troubleshooting.md");
    let (_, tables) = page.split_once("## Codes of errors").unwrap();
    let (tables, _) = tables.split_once("## Exit codes").unwrap();
    let mut explained = Vec::new();
    for row in tables.lines().filter(|line| line.starts_with("| `")) {
        let cells: Vec<&str> = row.split(" | ").collect();
        assert!(cells.len() == 3 && cells[1].len() > 5, "{row}");
        let names = cells[0].split('`').skip(1).step_by(2);
        explained.extend(names.filter(|name| *name != "code").map(str::to_owned));
    }
    explained.sort();
    assert_eq!(explained, codes.into_iter().collect::<Vec<_>>());
}

/// The pages at the top and in `docs/`. What is in `docs/research/` is about
/// other tools.
fn pages() -> Vec<String> {
    let mut found = Vec::new();
    for folder in ["", "docs/"] {
        for entry in std::fs::read_dir(root().join(folder)).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            if name.ends_with(".md") {
                found.push(format!("{folder}{name}"));
            }
        }
    }
    found
}

/// The command lines in a page: code spans, and lines of code blocks, that
/// start with `paflow`, with variables before it left out.
fn command_lines(page: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut in_block = false;
    let mut add = |text: &str| {
        let words: Vec<&str> = text
            .split_whitespace()
            .skip_while(|word| word.starts_with("PAFLOW_"))
            .take_while(|word| !["#", "|", ">", "&&"].contains(word))
            .collect();
        if words.len() > 1 && words[0] == "paflow" {
            found.push(words[1..].join(" "));
        }
    };
    for line in page.lines() {
        if line.trim_start().starts_with("```") {
            in_block = !in_block;
        } else if in_block {
            add(line);
        } else {
            let escaped = line.replace("\\|", "\u{1}");
            escaped
                .split('`')
                .skip(1)
                .step_by(2)
                .for_each(|span| add(&span.replace('\u{1}', "|")));
        }
    }
    found
}

/// What is wrong with a command line: a command or an option that does not
/// exist.
fn fault(line: &str) -> Option<String> {
    let mut tree = cli::command();
    tree.build();
    let mut at = &tree;
    let mut words = line.split(' ').peekable();
    while let Some(next) = words.peek().and_then(|word| at.find_subcommand(word)) {
        at = next;
        words.next();
    }
    if at.has_subcommands() && words.peek().is_some_and(|word| !word.starts_with('-')) {
        return Some(format!("no such command: {line}"));
    }
    words
        .map(|word| word.trim_matches(['[', ']', '"', '\'']))
        .filter_map(|word| word.strip_prefix("--"))
        .map(|word| word.split('=').next().unwrap_or(word))
        .find(|name| {
            !at.get_arguments()
                .any(|argument| argument.get_long() == Some(name))
        })
        .map(|name| format!("no option --{name}: {line}"))
}

#[test]
fn the_guide_for_agents_and_the_readme_name_only_what_exists() {
    for (page, least) in [
        ("SKILL.md", 25),
        ("README.md", 10),
        ("docs/troubleshooting.md", 10),
    ] {
        let lines = command_lines(&read(page));
        assert!(lines.len() >= least, "{page}: {}", lines.len());
        let faults: Vec<String> = lines.iter().filter_map(|line| fault(line)).collect();
        assert_eq!(faults, Vec::<String>::new(), "{page}");
    }
    for wrong in [
        "flow lists <env>",
        "flow list <env> [--stat on]",
        "admin run get",
    ] {
        assert!(fault(wrong).is_some(), "{wrong}");
    }
}

/// Whoever adds a command that changes something also tells agents about it.
#[test]
fn the_guide_for_agents_names_each_command_that_changes_something() {
    fn writes(command: &clap::Command, path: &str, found: &mut Vec<String>) {
        if command
            .get_arguments()
            .any(|one| one.get_id() == "expect_digest")
        {
            found.push(path.trim_start().to_owned());
        }
        for child in command.get_subcommands() {
            writes(child, &format!("{path} {}", child.get_name()), found);
        }
    }
    let mut found = Vec::new();
    writes(&cli::command(), "", &mut found);
    assert!(found.len() >= 4, "{found:?}");
    let guide = read("SKILL.md");
    for name in found {
        assert!(guide.contains(&format!("`{name}`")), "{name}");
    }
}

#[test]
fn links_between_documents_lead_somewhere() {
    for file in pages() {
        let text = read(&file);
        let links = text.split("](").skip(1);
        for target in links
            .filter_map(|rest| rest.split_once(')'))
            .map(|found| found.0)
        {
            if target.starts_with("http") {
                continue;
            }
            let (path, anchor) = target.split_once('#').unwrap_or((target, ""));
            let path = match path.is_empty() {
                true => file.clone(),
                false => {
                    let here = Path::new(&file).parent().unwrap();
                    here.join(path).display().to_string()
                }
            };
            assert!(root().join(&path).exists(), "{file}: {target}");
            let is_there = anchor.is_empty()
                || read(&path)
                    .lines()
                    .filter(|line| line.starts_with('#'))
                    .any(|line| anchor_of(line) == anchor);
            assert!(is_there, "{file}: {target}");
        }
    }
}

/// As GitHub makes one of a heading.
fn anchor_of(heading: &str) -> String {
    heading
        .trim_start_matches('#')
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
        .map(|c| if c == ' ' { '-' } else { c })
        .collect()
}
