//! What the documents say about commands is compared with the commands.
//! The check of links comes from `ms-spo-cli`.

use std::path::{Path, PathBuf};

use ms_powerautomate_cli::cli;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path))
        .unwrap()
        .replace("\r\n", "\n")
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
    for (page, least) in [("SKILL.md", 25), ("README.md", 10)] {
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
