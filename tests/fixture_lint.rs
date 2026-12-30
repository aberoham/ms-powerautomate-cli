//! The public-data lint. This is a public repository, so tracked text may
//! hold only synthetic data and well-known Microsoft constants. The lint
//! scans every tracked file, the research included. It is adapted from
//! `ms-spo-cli` (`tests/fixture_lint.rs`), and fails on:
//!
//! - a globally unique identifier (GUID), with or without its hyphens, that is neither synthetic
//!   (`00000000-0000-4000-8000-0000000000NN`) nor an allowed Microsoft
//!   constant;
//! - an email address outside `*.example`, internationalised ones included;
//! - an environment name `Default-<guid>` whose GUID is not synthetic: it is
//!   the id of a tenant, so not even an allowed constant may stand there;
//! - a host that names an organisation, in a URL or alone: a Dataverse
//!   organisation (`*.dynamics.com` and its sovereign forms), a
//!   `*.sharepoint.com` or `*.onmicrosoft.com` tenant other than `contoso`'s,
//!   or the host of one environment under
//!   `*.environment.api.powerplatform.com`;
//! - a URL whose normalised host and path are not an allowed pair;
//! - a `docs/reviews/` directory, or an absolute path into a home directory
//!   (private notes and prototypes live there), in Unix or Windows form;
//! - a file that cannot be read as UTF-8 text;
//! - any term in the file named by `PAFLOW_LINT_DENYLIST`, when that
//!   variable is set. The file lives outside the repository and lists
//!   private names and path fragments a maintainer wants kept out, one per
//!   line; blank lines and lines starting with `#` are skipped.
//!
//! Each line is scanned as written, with JSON-escaped slashes undone, and
//! percent-decoded. The report names the file, line, column and rule, never
//! the matched value: the value is the private data the lint exists to keep
//! out of public CI logs. A file path that contains a deny-list term is
//! withheld too.
//!
//! Text published outside the tree, such as an issue body, an issue comment
//! or a pull request description, gets the same check before it is posted:
//! `PAFLOW_LINT_FILES` lists files in the platform's path-list form (`:`
//! between paths on Unix, `;` on Windows), and
//! `cargo test --test fixture_lint -- --ignored` scans them with the same
//! rules and deny-list. That test is ignored by default, so CI skips it, and
//! run on its own it fails when the variable is unset. Each file is reported
//! as its position in the list, never by its path. An empty entry, or a file
//! that is missing, unreadable or not UTF-8, is a finding.
//!
//! Test inputs that must fail the lint are assembled at run time, so this
//! file passes its own scan.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Published Microsoft ids that may appear. Each is cited in
/// `docs/research/` or `docs/SPEC.md`.
const ALLOWED_GUIDS: &[&str] = &[
    "00000000-0000-0000-0000-000000000000", // default application role
    "00000003-0000-0000-c000-000000000000", // Microsoft Graph application
    "00000007-0000-0000-c000-000000000000", // Dataverse application
    "7df0a125-d3be-4c96-aa54-591f83ff541c", // Power Automate (flow service) application
    "8578e004-a5c6-46e7-913e-12f58912df43", // Power Platform API application
    "475226c6-020e-4fb2-8a90-7a972cbfc1d4", // PowerApps Service application
    "04b07795-8ddb-461a-bbee-02f9e1bf7b46", // Azure CLI
    "51f81489-12ee-4a9e-aaae-a2591f45987d", // Microsoft's Dynamics 365 sample application
    "9cee029c-6210-4654-90bb-17e6e9d36617", // client id in Microsoft's Power Platform plug-in
    "0c412cc3-0dd6-449b-987f-05b053db9457", // Microsoft's Dataverse CLI
    "c886ad2e-27f7-4874-8381-5849b8d8a090", // Power Platform Reader, built-in role
    "ff954d61-a89a-4fbe-ace9-01c367b89f87", // Power Platform Contributor, built-in role
];

/// What follows the `@` in an annotation of a property, such as
/// `ownerid@odata.bind`. It is no domain: none is a top-level domain.
const ODATA_ANNOTATIONS: &[&str] = &["odata.bind", "odata.context", "odata.count"];

/// URL schemes the lint recognises.
const SCHEMES: &[&str] = &["https://", "http://", "wss://", "ws://"];

const RULE_GUID: &str = "GUID is neither synthetic nor an allowed constant";
const RULE_EMAIL: &str = "email address outside *.example";
const RULE_ORGANISATION: &str = "host of an organisation or environment other than contoso's";
const RULE_DEFAULT_ENVIRONMENT: &str = "default environment name that holds a tenant id";
const RULE_URL: &str = "URL host and path are not an allowed pair";
const RULE_HOME: &str = "absolute path into a home directory";
const RULE_DENY: &str = "term from PAFLOW_LINT_DENYLIST";
const RULE_REVIEWS: &str = "review history is private and must stay outside the published tree";
const RULE_UNREADABLE: &str = "file could not be read; the lint fails closed";
const RULE_NOT_UTF8: &str = "file is not UTF-8 text; the lint cannot check it";
const RULE_LINK: &str = "a symbolic link cannot be checked";
const RULE_DELETED: &str =
    "file is gone here but git would still commit it; stage the deletion (git rm --cached)";
const RULE_ENCODED: &str = "text encoded too many times to be checked";
const RULE_CREDENTIAL: &str = "URL holds a code, a token or a signature";
const RULE_MISSING: &str = "named file does not exist; the lint fails closed";
const RULE_PRIVATE_PATH: &str =
    "file path holds data the lint refuses (a deny-list term, GUID, address, URL or home path)";

/// One finding. `value` is kept for de-duplication and tests and is never
/// rendered.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Finding {
    file: String,
    line: usize,
    /// 1-based character column in the line as written; 0 when the match
    /// was found only after decoding.
    column: usize,
    rule: &'static str,
    variant: &'static str,
    detail: String,
    value: String,
}

/// A deny-list term with its line number in the deny-list file.
#[derive(Debug, Clone, PartialEq, Eq)]
struct DenyTerm {
    line: usize,
    term: String,
}

#[test]
fn public_files_hold_only_synthetic_data() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let files = scanned_files(root);
    assert!(
        files.iter().any(|file| file == "docs/SPEC.md"),
        "the lint found none of the files it should scan"
    );
    let denylist = load_denylist();
    let findings = lint_files(root, &files, &denylist);
    assert!(findings.is_empty(), "{}", render(&findings, &denylist));
}

/// The files named by `PAFLOW_LINT_FILES`: text to be published outside
/// the tree. Ignored by default, because CI has no such files; run on its
/// own, it fails when the variable is unset, so a check that scanned
/// nothing can never pass.
#[test]
#[ignore = "scans the files in PAFLOW_LINT_FILES; run with -- --ignored"]
fn named_files_hold_only_synthetic_data() {
    let paths = named_paths(std::env::var_os("PAFLOW_LINT_FILES").as_deref())
        .unwrap_or_else(|message| panic!("{message}"));
    let denylist = load_denylist();
    let findings = lint_named_files(&paths, &denylist);
    assert!(findings.is_empty(), "{}", render(&findings, &denylist));
}

const NAMED_LABEL: &str = "PAFLOW_LINT_FILES entry ";

/// The paths in the variable's value. An empty value is one empty entry,
/// which `lint_named_files` reports as missing, never an empty list.
fn named_paths(value: Option<&std::ffi::OsStr>) -> Result<Vec<PathBuf>, &'static str> {
    let value = value.ok_or("PAFLOW_LINT_FILES is not set: name the files to scan")?;
    Ok(std::env::split_paths(value).collect())
}

/// Scans files outside the tree. Each is labelled by its 1-based position
/// in the list: its path lies outside the repository and can itself be
/// private, as a home directory is. A missing file or an empty entry is a
/// finding, so a mistyped path cannot pass.
fn lint_named_files(paths: &[PathBuf], denylist: &[DenyTerm]) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (index, path) in paths.iter().enumerate() {
        let label = format!("{NAMED_LABEL}{}", index + 1);
        match read_for_scan(path) {
            Ok(Some(text)) => findings.extend(scan_text(&label, &text, denylist)),
            Ok(None) => findings.push(file_finding(&label, RULE_MISSING)),
            Err(rule) => findings.push(file_finding(&label, rule)),
        }
    }
    findings
}

/// The production scan: the `docs/reviews/` check, then for each file its
/// path and its contents.
fn lint_files(root: &Path, files: &[String], denylist: &[DenyTerm]) -> Vec<Finding> {
    let mut findings = Vec::new();
    if root.join("docs/reviews").exists() {
        findings.push(file_finding("docs/reviews/", RULE_REVIEWS));
    }
    // A commit takes the staged text, which can differ from the file here.
    for file in staged_and_changed(root, "T") {
        findings.push(file_finding(&file, RULE_LINK));
    }
    for file in staged_and_changed(root, "AMT") {
        let staged = Command::new("git")
            .args(["cat-file", "blob", &format!(":{file}")])
            .current_dir(root)
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8(output.stdout));
        match staged {
            Some(Ok(text)) => findings.extend(scan_text(&file, &text, denylist)),
            Some(Err(_)) => findings.push(file_finding(&file, RULE_NOT_UTF8)),
            None => findings.push(file_finding(&file, RULE_UNREADABLE)),
        }
    }
    for file in files {
        if file.starts_with("docs/reviews/") {
            findings.push(file_finding(file, RULE_REVIEWS));
            continue;
        }
        if path_is_private(file, denylist) {
            findings.push(file_finding(file, RULE_PRIVATE_PATH));
        }
        // What a link says is not what it leads to.
        let path = root.join(file);
        if std::fs::symlink_metadata(&path).is_ok_and(|found| found.is_symlink()) {
            findings.push(file_finding(file, RULE_LINK));
            continue;
        }
        match read_for_scan(&path) {
            Ok(Some(text)) => findings.extend(scan_text(file, &text, denylist)),
            // Git lists it, so its last content is still what a commit holds.
            Ok(None) => findings.push(file_finding(file, RULE_DELETED)),
            Err(rule) => findings.push(file_finding(file, rule)),
        }
    }
    findings
}

/// The files whose text in git's index is not their text here. A `T` is one
/// that is a link in one place and not in the other. Git names them
/// from the top of the repository, so `root` must be that. A file that someone
/// marked `assume-unchanged` is not among them.
fn staged_and_changed(root: &Path, kinds: &str) -> Vec<String> {
    let output = Command::new("git")
        .args(["diff-files", "--name-only", "-z"])
        .arg(format!("--diff-filter={kinds}"))
        .current_dir(root)
        .output();
    match output {
        Ok(output) if output.status.success() => String::from_utf8_lossy(&output.stdout)
            .split('\0')
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect(),
        // No git, or no repository: nothing is staged.
        _ => Vec::new(),
    }
}

fn file_finding(file: &str, rule: &'static str) -> Finding {
    Finding {
        file: file.to_owned(),
        line: 0,
        column: 0,
        rule,
        variant: "",
        detail: String::new(),
        value: String::new(),
    }
}

/// Reads a file as UTF-8 text. A missing file is `Ok(None)`; any other
/// failure is an error, so the lint never passes a file it did not read.
fn read_for_scan(path: &Path) -> Result<Option<String>, &'static str> {
    match std::fs::read(path) {
        Ok(bytes) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| RULE_NOT_UTF8),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(RULE_UNREADABLE),
    }
}

/// Whether a file path itself holds something the lint refuses: a
/// deny-list term, or a match for any built-in rule. Such a path is a
/// finding of its own and is never shown.
fn path_is_private(file: &str, denylist: &[DenyTerm]) -> bool {
    !scan_text(file, file, denylist).is_empty()
}

/// Whether `file` is a label made by `lint_named_files`. Such a label holds
/// no path, so it is always shown, even when a deny-list term matches it. No
/// scanned repository path can take this form.
fn is_named_label(file: &str) -> bool {
    file.strip_prefix(NAMED_LABEL)
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()))
}

/// The failure report: file, line, column and rule, never the matched
/// value, and no path that holds refused data.
fn render(findings: &[Finding], denylist: &[DenyTerm]) -> String {
    let mut sorted = findings.to_vec();
    sorted.sort();
    sorted.dedup();
    let lines: Vec<String> = sorted
        .iter()
        .map(|finding| {
            let file = if !is_named_label(&finding.file) && path_is_private(&finding.file, denylist)
            {
                "[path withheld: it holds data the lint refuses]".to_owned()
            } else {
                finding.file.clone()
            };
            let place = match (finding.line, finding.column) {
                (0, _) => file,
                (line, 0) => format!("{file}:{line}"),
                (line, column) => format!("{file}:{line}:{column}"),
            };
            format!(
                "  {place}: {}{}{}",
                finding.rule, finding.detail, finding.variant
            )
        })
        .collect();
    format!(
        "public-data lint: {} finding(s). Matched values are not shown; open each \
         location to see them.\n{}",
        lines.len(),
        lines.join("\n")
    )
}

/// Tracked files, plus untracked files git does not ignore, so a new file
/// is checked before it is committed. Without git, the tree is
/// walked instead.
fn scanned_files(root: &Path) -> Vec<String> {
    let listed = Command::new("git")
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .current_dir(root)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| {
            output
                .stdout
                .split(|byte| *byte == 0)
                .filter(|name| !name.is_empty())
                .map(|name| {
                    String::from_utf8(name.to_vec())
                        .unwrap_or_else(|_| panic!("a tracked file name is not UTF-8"))
                })
                .collect::<BTreeSet<_>>()
        });
    let all = listed.unwrap_or_else(|| walk(root));
    all.into_iter().collect()
}

fn walk(root: &Path) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut pending: Vec<PathBuf> = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        let entries = std::fs::read_dir(&directory)
            .unwrap_or_else(|_| panic!("the lint could not list a directory; it fails closed"));
        for entry in entries {
            let entry =
                entry.unwrap_or_else(|_| panic!("the lint could not list a directory entry"));
            let path = entry.path();
            let relative = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if ["target", ".git", "research"].contains(&relative.as_str()) {
                continue;
            }
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => pending.push(path),
                _ => {
                    found.insert(relative);
                }
            }
        }
    }
    found
}

fn load_denylist() -> Vec<DenyTerm> {
    let Some(path) = std::env::var_os("PAFLOW_LINT_DENYLIST").filter(|value| !value.is_empty())
    else {
        return Vec::new();
    };
    let contents = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("PAFLOW_LINT_DENYLIST names a file that cannot be read"));
    parse_denylist(&contents)
}

/// Terms, lower-cased, each with its 1-based line in the deny-list file.
fn parse_denylist(contents: &str) -> Vec<DenyTerm> {
    contents
        .lines()
        .enumerate()
        .map(|(index, line)| (index + 1, line.trim()))
        .filter(|(_, line)| !line.is_empty() && !line.starts_with('#'))
        .map(|(line, term)| DenyTerm {
            line,
            term: term.to_lowercase(),
        })
        .collect()
}

/// The forms of a line the lint scans: as written, and then with JSON's `\/`
/// undone and percent-encoding decoded, in turn, until neither changes it, or
/// `ROUNDS` times.
fn variants(line: &str) -> Vec<(&'static str, String)> {
    let mut forms = vec![("", line.to_owned())];
    let mut current = line.to_owned();
    for _ in 0..ROUNDS {
        let before = current.clone();
        let unescaped = current.replace("\\/", "/");
        if unescaped != current {
            forms.push((" (in JSON-escaped text)", unescaped.clone()));
            current = unescaped;
        }
        let decoded = percent_decode_lossy(&current);
        if decoded != current {
            forms.push((" (in percent-decoded text)", decoded.clone()));
            current = decoded;
        }
        if current == before {
            return forms;
        }
    }
    forms.push((STILL_ENCODED, current));
    forms
}

/// How often a line is decoded. Nothing public is encoded this deeply.
const ROUNDS: usize = 8;
const STILL_ENCODED: &str = " (still encoded)";

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) =
                (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
            {
                output.push(high * 16 + low);
                index += 3;
                continue;
            }
        }
        output.push(bytes[index]);
        index += 1;
    }
    output
}

fn percent_decode_lossy(text: &str) -> String {
    String::from_utf8_lossy(&percent_decode(text)).into_owned()
}

fn scan_text(file: &str, text: &str, denylist: &[DenyTerm]) -> Vec<Finding> {
    let mut findings: Vec<Finding> = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let mut seen: BTreeSet<(&'static str, String)> = BTreeSet::new();
        for (variant, form) in variants(line) {
            let raw = variant.is_empty();
            if variant == STILL_ENCODED {
                findings.push(Finding {
                    line: index + 1,
                    ..file_finding(file, RULE_ENCODED)
                });
                continue;
            }
            let mut found = |rule: &'static str, start: usize, value: String, detail: String| {
                if !seen.insert((rule, value.clone())) {
                    return;
                }
                findings.push(Finding {
                    file: file.to_owned(),
                    line: index + 1,
                    column: if raw {
                        form[..start].chars().count() + 1
                    } else {
                        0
                    },
                    rule,
                    variant,
                    detail,
                    value,
                });
            };
            for (start, guid) in guids(&form).into_iter().chain(compact_guids(&form)) {
                if !guid_allowed(&guid) {
                    found(RULE_GUID, start, guid, String::new());
                }
            }
            for (start, address) in email_addresses(&form) {
                if !email_allowed(&address) {
                    found(RULE_EMAIL, start, address, String::new());
                }
            }
            for (start, name) in default_environments(&form) {
                found(RULE_DEFAULT_ENVIRONMENT, start, name, String::new());
            }
            for (start, url) in urls(&form) {
                if let UrlMatch::Url(url) = url {
                    if holds_credential(&url, &form[start..]) {
                        found(RULE_CREDENTIAL, start, url.clone(), String::new());
                    }
                    if !url_allowed(&url) {
                        found(RULE_URL, start, url, String::new());
                    }
                }
            }
            for (start, host) in organisation_hosts(&form) {
                if !is_synthetic_organisation(&host) {
                    found(RULE_ORGANISATION, start, host, String::new());
                }
            }
            for (start, path) in home_paths(&form) {
                found(RULE_HOME, start, path, String::new());
            }
            let lower = form.to_lowercase();
            for deny in denylist {
                if let Some(start) = lower.find(&deny.term) {
                    // `lower` can differ in length from `form`; the column is
                    // approximate for non-ASCII text.
                    let start = form.char_indices().nth(lower[..start].chars().count());
                    found(
                        RULE_DENY,
                        start.map_or(0, |(byte, _)| byte),
                        deny.term.clone(),
                        format!(" (deny-list line {})", deny.line),
                    );
                }
            }
        }
    }
    findings
}

// GUIDs.

/// GUID-shaped runs. Any character except a hex digit delimits one, so a
/// GUID inside `Reports-<guid>-x.zip` is found.
fn guids(line: &str) -> Vec<(usize, String)> {
    const SHAPE: [usize; 5] = [8, 4, 4, 4, 12];
    let bytes = line.as_bytes();
    let mut found = Vec::new();
    let mut start = 0;
    while start + 36 <= bytes.len() {
        let boundary_before = start == 0 || !bytes[start - 1].is_ascii_hexdigit();
        let boundary_after = bytes
            .get(start + 36)
            .is_none_or(|byte| !byte.is_ascii_hexdigit());
        let mut position = start;
        let mut shaped = true;
        for (group, length) in SHAPE.iter().enumerate() {
            if group > 0 {
                shaped &= bytes[position] == b'-';
                position += 1;
            }
            shaped &= bytes[position..position + length]
                .iter()
                .all(u8::is_ascii_hexdigit);
            position += length;
        }
        if shaped && boundary_before && boundary_after {
            found.push((start, line[start..start + 36].to_owned()));
            start += 36;
        } else {
            start += 1;
        }
    }
    found
}

/// Runs of exactly 32 hex digits, as a GUID is written in the host of an
/// environment, given back with hyphens.
fn compact_guids(line: &str) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    let mut start = 0;
    for run in line.split(|c: char| !c.is_ascii_alphanumeric()) {
        if run.len() == 32 && run.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            let groups = [
                &run[..8],
                &run[8..12],
                &run[12..16],
                &run[16..20],
                &run[20..],
            ];
            found.push((start, groups.join("-")));
        }
        start += run.len();
        start += line[start..].chars().next().map_or(0, char::len_utf8);
    }
    found
}

fn is_synthetic(guid: &str) -> bool {
    guid.to_ascii_lowercase()
        .strip_prefix("00000000-0000-4000-8000-0000000000")
        .is_some_and(|tail| tail.len() == 2)
}

fn guid_allowed(guid: &str) -> bool {
    is_synthetic(guid) || ALLOWED_GUIDS.contains(&guid.to_ascii_lowercase().as_str())
}

/// Every `Default-<guid>` whose GUID is not synthetic.
fn default_environments(line: &str) -> Vec<(usize, String)> {
    const PREFIX: &str = "default-";
    guids(line)
        .into_iter()
        .filter(|(at, guid)| {
            !is_synthetic(guid)
                && line.as_bytes()[..*at]
                    .to_ascii_lowercase()
                    .ends_with(PREFIX.as_bytes())
        })
        .map(|(at, guid)| (at - PREFIX.len(), format!("{PREFIX}{guid}")))
        .collect()
}

// Email addresses.

fn is_local_part_char(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '.' | '_' | '%' | '+' | '-')
}

fn is_domain_char(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '.' | '-')
}

/// Address-shaped runs around `@` or the full-width `＠`. Non-ASCII local
/// parts and domains count, so internationalised addresses are checked.
fn email_addresses(line: &str) -> Vec<(usize, String)> {
    let characters: Vec<(usize, char)> = line.char_indices().collect();
    let mut found = Vec::new();
    for (position, &(_, character)) in characters.iter().enumerate() {
        if character != '@' && character != '\u{FF20}' {
            continue;
        }
        let mut first = position;
        while first > 0 && is_local_part_char(characters[first - 1].1) {
            first -= 1;
        }
        let mut last = position + 1;
        while last < characters.len() && is_domain_char(characters[last].1) {
            last += 1;
        }
        while first < position && characters[first].1 == '.' {
            first += 1;
        }
        let local: String = characters[first..position]
            .iter()
            .map(|(_, character)| *character)
            .collect();
        let domain: String = characters[position + 1..last]
            .iter()
            .map(|(_, character)| *character)
            .collect::<String>()
            .trim_end_matches(['.', '-'])
            .to_owned();
        if local.is_empty() || !domain.contains('.') {
            continue;
        }
        let top_level = domain.rsplit('.').next().unwrap_or_default();
        if top_level.chars().count() < 2 || !top_level.chars().any(char::is_alphabetic) {
            continue;
        }
        found.push((characters[first].0, format!("{local}@{domain}")));
    }
    found
}

fn email_allowed(address: &str) -> bool {
    let domain = address
        .rsplit_once('@')
        .map(|(_, domain)| domain.to_lowercase())
        .unwrap_or_default();
    domain == "example"
        || (domain.ends_with(".example") && domain.is_ascii())
        || ODATA_ANNOTATIONS.contains(&domain.as_str())
}

// URLs.

#[derive(Debug, Clone, PartialEq, Eq)]
enum UrlMatch {
    /// A documented placeholder such as `https://<host>/` or
    /// `https://${HOST}/`.
    Placeholder,
    Url(String),
}

fn is_url_stop(character: char) -> bool {
    character.is_whitespace()
        || matches!(
            character,
            '"' | '\'' | '<' | '>' | '`' | '(' | ')' | '[' | ']' | '{' | '}' | '|'
        )
}

/// Every URL in the line, nested ones in a query or fragment included,
/// since the search resumes right after each scheme.
fn urls(line: &str) -> Vec<(usize, UrlMatch)> {
    let lower = line.to_ascii_lowercase();
    let mut found = Vec::new();
    let mut search = 0;
    while search < lower.len() {
        let next = SCHEMES
            .iter()
            .filter_map(|scheme| {
                lower[search..]
                    .find(scheme)
                    .map(|offset| (search + offset, scheme.len()))
            })
            .min();
        let Some((start, scheme_length)) = next else {
            break;
        };
        let after = &line[start + scheme_length..];
        if after.is_empty()
            || after.starts_with(['<', '{'])
            || after.starts_with("${")
            || (after.starts_with(is_url_stop) && !after.starts_with('['))
        {
            found.push((start, UrlMatch::Placeholder));
        } else {
            // A bracketed IPv6 host is a host, not a template: read past it.
            let skip = if after.starts_with('[') {
                after.find(']').map_or(after.len(), |close| close + 1)
            } else {
                0
            };
            let end = after[skip..]
                .find(is_url_stop)
                .map_or(line.len(), |offset| start + scheme_length + skip + offset);
            let url = line[start..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '*']);
            found.push((start, UrlMatch::Url(url.to_owned())));
        }
        search = start + scheme_length;
    }
    found
}

/// A URL's lower-cased host and its normalised path segments, or `None`
/// when either cannot be read safely: a host with characters outside
/// `[a-z0-9.-]` (including `%`, `$` and non-ASCII), a non-numeric port, a
/// path that does not percent-decode to UTF-8, or a `..` above the root.
fn host_and_segments(url: &str) -> Option<(String, Vec<String>)> {
    let after_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority_end = after_scheme
        .find(['/', '?', '#', '\\'])
        .unwrap_or(after_scheme.len());
    let authority = &after_scheme[..authority_end];
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let (host, port) = match host_port.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (host_port, None),
    };
    if port.is_some_and(|port| !port.is_empty() && !port.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return None;
    }
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty()
        || !host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-')
    {
        return None;
    }
    let rest = &after_scheme[authority_end..];
    let raw_path = rest.split(['?', '#']).next().unwrap_or_default();
    let decoded = String::from_utf8(percent_decode(raw_path)).ok()?;
    if decoded.contains('%') {
        return None; // encoded twice
    }
    let mut segments: Vec<String> = Vec::new();
    for segment in decoded.split(['/', '\\']) {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            other => segments.push(other.to_owned()),
        }
    }
    Some((host, segments))
}

/// Suffixes below which a host names one organisation, tenant or environment.
const ORGANISATION_SUFFIXES: &[&str] = &[
    ".dynamics.com",
    ".dynamics.cn",
    ".microsoftdynamics.us",
    ".sharepoint.com",
    ".onmicrosoft.com",
    ".environment.api.powerplatform.com",
    ".environment.api.powerplatformusercontent.com",
    ".environment.api.gov.powerplatform.microsoft.us",
    ".environment.api.high.powerplatform.microsoft.us",
    ".environment.api.appsplatform.us",
];

/// A label that names a region or a service rather than an organisation:
/// `crm`, `crm4`, `api`, or `crmN` as documentation writes it.
fn is_regional(label: &str) -> bool {
    label == "api"
        || label
            .strip_prefix("crm")
            .is_some_and(|rest| rest == "n" || rest.bytes().all(|byte| byte.is_ascii_digit()))
}

/// The hosts of the synthetic organisation, Microsoft's own discovery hosts,
/// and a suffix that stands after a placeholder, as in
/// `<org>.crm4.dynamics.com`.
fn is_synthetic_organisation(host: &str) -> bool {
    let after_placeholder = host.starts_with('.');
    let host = host.trim_start_matches('.');
    let Some((name, suffix)) = ORGANISATION_SUFFIXES
        .iter()
        .find_map(|suffix| Some((host.strip_suffix(suffix)?, *suffix)))
    else {
        return after_placeholder;
    };
    let labels: Vec<&str> = name.split('.').collect();
    match suffix {
        ".sharepoint.com" => matches!(name, "contoso" | "contoso-my" | "contoso-admin"),
        ".onmicrosoft.com" => name == "contoso",
        // The id of a synthetic environment without its dashes, and a dot before
        // its last two characters.
        ".environment.api.powerplatformusercontent.com" => {
            let id = name.strip_prefix("default").unwrap_or(name);
            id.strip_prefix("000000000000400080000000000000.")
                .is_some_and(|end| end.len() == 2 && end.bytes().all(|b| b.is_ascii_hexdigit()))
        }
        _ if suffix.starts_with(".environment.") => false,
        _ => {
            let named = matches!(labels[0], "contoso" | "globaldisco");
            // With no name and no placeholder before it, only the region
            // itself passes: an organisation could be called `crm123`.
            (named || after_placeholder || labels.len() == 1)
                && labels[usize::from(named)..]
                    .iter()
                    .all(|label| is_regional(label))
        }
    }
}

/// Every host in the line that ends in one of the suffixes, with or without
/// a scheme. A suffix with nothing before it, as after a placeholder, is not
/// a host.
fn organisation_hosts(line: &str) -> Vec<(usize, String)> {
    let lower = line.to_ascii_lowercase();
    let mut found = Vec::new();
    for suffix in ORGANISATION_SUFFIXES {
        for (at, _) in lower.match_indices(suffix) {
            let start = lower[..at]
                .rfind(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '.' | '_')))
                .map_or(0, |found| {
                    found + lower[found..].chars().next().map_or(1, char::len_utf8)
                });
            // In an encoded address, `%2F` ends just before the host.
            let escaped = lower[..start].ends_with('%')
                && lower[start..at]
                    .bytes()
                    .take(2)
                    .filter(u8::is_ascii_hexdigit)
                    .count()
                    == 2;
            let start = if escaped { start + 2 } else { start };
            let host = &lower[start..at + suffix.len()];
            // `-my` and `-admin` stand after a placeholder, as in
            // `<tenant>-my.sharepoint.com`.
            let ending = ["-my.sharepoint.com", "-admin.sharepoint.com"].contains(&host);
            let trimmed = host.trim_start_matches('-');
            if start < at && !ending {
                found.push((start + host.len() - trimmed.len(), trimmed.to_owned()));
            }
        }
    }
    found
}

/// A delegated permission written as a Graph resource URI, such as
/// `Sites.Read.All`, or `.default`.
fn is_scope_segment(scope: &str) -> bool {
    scope == ".default"
        || (scope.contains('.')
            && scope.split('.').all(|part| {
                !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_alphabetic())
            }))
}

/// Public projects that the documentation names: the front page, or one issue.
const CITED_REPOSITORIES: &[&str] = &[
    "adbertram/Microsoft-Power-Automate-CLI",
    "andrewcharlwood/power-automate-mcp",
    "civala-ai/power-automate-mcp-server",
    "diogotoporcov/power-automate-mcp",
    "kaael1/mcp-power-automate",
    "karenrebecag/PowerAutomate_MCP",
    "Mr-M-tastic/Power-Automate-MCP",
    "ninihen1/power-automate-mcp-skills",
    "osodevops/ms-teams-cli",
    "pnp/cli-microsoft365",
    "rcb0727/powerplatform-mcp-docs",
    "rlrghb/olkcli",
    "rust-lang/crates.io-index",
    "rustsec/advisory-db",
    "tomdam/flowforger",
    "user-vik/power-automate-mcp-server",
    "Wals-pro/claude-power-automate",
];

/// Repositories whose `/github/…` Shields badges may appear in the README.
const SHIELDS_REPOSITORIES: &[(&str, &str)] = &[("aberoham", "ms-powerautomate-cli")];

/// A Shields `/github/…` badge passes only when an allowed owner and its
/// repository appear as consecutive path segments. Any other badge is refused.
fn is_own_shields_badge(segments: &[String]) -> bool {
    segments.first().map(String::as_str) == Some("github")
        && segments[1..].windows(2).any(|pair| {
            SHIELDS_REPOSITORIES.iter().any(|(owner, repository)| {
                pair[0].eq_ignore_ascii_case(owner) && pair[1].eq_ignore_ascii_case(repository)
            })
        })
}

/// Microsoft's service hosts and the pages of its documentation. A path
/// below them can hold an id, which the GUID rule reads. The host of one
/// region or environment is not here.
const MICROSOFT_HOSTS: &[&str] = &[
    "aka.ms",
    "api.bap.microsoft.com",
    "api.flow.microsoft.com",
    "api.powerapps.com",
    "api.powerplatform.com",
    "apihub.azure.com",
    "devblogs.microsoft.com",
    "flow.microsoft.com",
    "gov.service.flow.microsoft.us",
    "high.service.flow.microsoft.us",
    "learn.microsoft.com",
    "make.powerautomate.com",
    "management.azure.com",
    "schema.management.azure.com",
    "service.flow.appsplatform.us",
    "service.flow.microsoft.com",
    "service.powerapps.com",
    "service.powerautomate.cn",
];

fn is_cited_page(segments: &[String]) -> bool {
    let page = match segments {
        [_, _] => segments,
        [_, _, kind, number]
            if kind == "issues" && number.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            &segments[..2]
        }
        _ => return false,
    };
    CITED_REPOSITORIES
        .iter()
        .any(|cited| page.join("/").eq_ignore_ascii_case(cited))
}

/// Names whose value in a query or a fragment is a credential.
const CREDENTIAL_NAMES: &[&str] = &[
    "access_token",
    "client_secret",
    "code",
    "id_token",
    "refresh_token",
    "sig",
];

/// Whether an address carries a credential. A real sign-in code arrives on
/// localhost, so that is checked too. `rest` is the line from the address on:
/// a query can go on after a bracket, where `urls` ends the address.
fn holds_credential(url: &str, rest: &str) -> bool {
    let synthetic = host_and_segments(url)
        .is_some_and(|(host, _)| host == "example" || host.ends_with(".example"));
    let end = rest
        .find(|character: char| {
            // An apostrophe may stand in an address, so it does not end one.
            character.is_whitespace() || matches!(character, '"' | '<' | '>' | '`')
        })
        .unwrap_or(rest.len());
    // Decoded after it was cut, because what is decoded can hold a space.
    let holds = |text: &str| {
        text.split_once(['?', '#']).is_some_and(|(_, query)| {
            query
                .split(['&', '#', ';', '?'])
                .filter_map(|pair| pair.split_once('='))
                .any(|(name, _)| CREDENTIAL_NAMES.contains(&name.to_ascii_lowercase().as_str()))
        })
    };
    !synthetic && variants(&rest[..end]).iter().any(|(_, text)| holds(text))
}

fn url_allowed(url: &str) -> bool {
    let Some((host, segments)) = host_and_segments(url) else {
        return false;
    };
    let owned_by = |name: &str| {
        segments
            .first()
            .is_some_and(|segment| segment.eq_ignore_ascii_case(name))
    };
    if host == "example" || host.ends_with(".example") {
        return true;
    }
    match host.as_str() {
        "localhost" | "127.0.0.1" => true,
        // The first segment names a tenant, by its id or by its domain.
        "login.microsoftonline.com" => segments.first().is_none_or(|tenant| {
            matches!(tenant.as_str(), "common" | "organizations" | "consumers")
                || is_synthetic(tenant)
        }),
        // The last line of a pull request that an agent wrote.
        "claude.com" => segments == ["claude-code"] && !url.contains(['?', '#']),
        "graph.microsoft.com" => {
            segments.is_empty()
                || segments[0] == "v1.0"
                || (segments.len() == 1 && is_scope_segment(&segments[0]))
        }
        "github.com" => {
            owned_by("aberoham")
                || owned_by("microsoft")
                // The archive that the CI workflow downloads and checks.
                || segments.join("/").starts_with("rhysd/actionlint/releases/")
                // `contrib/fetch-research.sh` names the repository in a variable.
                || segments == ["$repo.git"]
                || is_cited_page(&segments)
        }
        "img.shields.io" => is_own_shields_badge(&segments),
        other => {
            MICROSOFT_HOSTS.contains(&other)
                || ORGANISATION_SUFFIXES
                    .iter()
                    .any(|suffix| other.ends_with(suffix))
                    && is_synthetic_organisation(other)
        }
    }
}

// Home directories.

fn is_name_char(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '.' | '_' | '-')
}

fn name_after(text: &str) -> Option<String> {
    let name: String = text.chars().take_while(|c| is_name_char(*c)).collect();
    (!name.is_empty()).then_some(name)
}

/// Absolute paths into a home directory: `/Users/<name>` and
/// `/home/<name>`, and `X:\Users\<name>` in any case, with any drive
/// letter, with `/`, `\` or an escaped `\\` as separator. A placeholder such
/// as `/Users/<you>` passes.
fn home_paths(line: &str) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    for prefix in ["/Users/", "/home/"] {
        for (start, _) in line.match_indices(prefix) {
            if let Some(name) = name_after(&line[start + prefix.len()..]) {
                found.push((start, format!("{prefix}{name}")));
            }
        }
    }
    let bytes = line.as_bytes();
    for (start, _) in line.match_indices(':') {
        if start == 0 || !bytes[start - 1].is_ascii_alphabetic() {
            continue;
        }
        if start >= 2 && bytes[start - 2].is_ascii_alphanumeric() {
            continue; // part of a longer word, such as `https:`
        }
        let mut rest = &line[start + 1..];
        let separator = |text: &str| -> Option<usize> {
            if text.starts_with("\\\\") {
                Some(2)
            } else if text.starts_with(['\\', '/']) {
                Some(1)
            } else {
                None
            }
        };
        let Some(skip) = separator(rest) else {
            continue;
        };
        rest = &rest[skip..];
        if !rest
            .as_bytes()
            .get(..5)
            .is_some_and(|word| word.eq_ignore_ascii_case(b"users"))
        {
            continue;
        }
        rest = &rest[5..]; // the five bytes are ASCII, so this is a boundary
        let Some(skip) = separator(rest) else {
            continue;
        };
        if let Some(name) = name_after(&rest[skip..]) {
            found.push((start - 1, format!("users path {name}")));
        }
    }
    found
}

// Tests of the lint itself. Inputs that must be refused are joined from
// pieces, so the literal text of this file stays clean.

fn join(parts: &[&str]) -> String {
    parts.concat()
}

fn values(findings: &[Finding]) -> Vec<&str> {
    findings.iter().map(|f| f.value.as_str()).collect()
}

#[test]
fn synthetic_and_constant_guids_pass_and_others_fail() {
    assert!(guid_allowed("00000000-0000-4000-8000-000000000001"));
    assert!(guid_allowed("00000000-0000-4000-8000-0000000000AB"));
    assert!(guid_allowed("7DF0A125-D3BE-4C96-AA54-591F83FF541C"));
    let real_looking = join(&["3f2a9c1e", "-7b4d-4e0a-9c8f-", "1a2b3c4d5e6f"]);
    assert!(!guid_allowed(&real_looking));
    let near_synthetic = join(&["00000000-0000-4000-8000-", "000000000123"]);
    assert!(!guid_allowed(&near_synthetic));
}

#[test]
fn guid_detection_needs_the_whole_shape_and_a_non_hex_boundary() {
    let guid = "00000000-0000-4000-8000-000000000001";
    assert_eq!(guids(guid), [(0, guid.to_owned())]);
    assert!(guids("00000000-0000-4000-8000-00000000000").is_empty());
    assert!(guids("a00000000-0000-4000-8000-000000000001").is_empty());
    assert!(guids("00000000-0000-4000-8000-000000000001f").is_empty());
    assert!(guids("0000000-0000-4000-8000-000000000001").is_empty());
    let compact = join(&["id é ", "3f2a9c1e7b4d4e0a", "9c8f1a2b3c4d5e6f", "."]);
    assert_eq!(scan_text("f", &compact, &[]).len(), 1);
    assert!(scan_text("f", "00000000000040008000000000000001", &[]).is_empty());
    let real = join(&["3f2a9c1e", "-7b4d-4e0a-9c8f-", "1a2b3c4d5e6f"]);
    for text in [
        join(&["case-", &real]),
        join(&["Reports-", &real, "-x.zip"]),
        join(&["{", &real, "}"]),
        join(&["id_", &real]),
    ] {
        assert_eq!(
            values(&scan_text("f", &text, &[])),
            [real.as_str()],
            "{text}"
        );
    }
}

#[test]
fn addresses_are_extracted_exactly_and_only_example_passes() {
    assert_eq!(
        email_addresses("to alex@contoso.example."),
        [(3, "alex@contoso.example".to_owned())]
    );
    let outside = join(&["alex", "@", "contoso.com"]);
    assert_eq!(
        email_addresses(&format!("mail {outside}, please")),
        [(5, outside.clone())]
    );
    assert!(!email_allowed(&outside));
    assert!(email_allowed("sam@fabrikam.example"));
    assert!(email_allowed("ownerid@odata.bind"));
    let nested = join(&["alex", "@", "mail.odata.context"]);
    assert!(!email_allowed(&nested));
    assert!(email_allowed("SAM@FABRIKAM.EXAMPLE"));
    let lookalike = join(&["alex", "@", "contoso.example.net"]);
    assert!(!email_allowed(&lookalike));
}

#[test]
fn internationalised_and_encoded_addresses_are_checked() {
    let idn = join(&["josé", "@", "bücher.de"]);
    assert_eq!(values(&scan_text("f", &idn, &[])), [idn.as_str()]);
    let wide = join(&["alex", "\u{FF20}", "contoso.com"]);
    assert_eq!(scan_text("f", &wide, &[]).len(), 1);
    let encoded = join(&["mailto:alex", "%40", "contoso.com"]);
    let findings = scan_text("f", &encoded, &[]);
    assert_eq!(
        values(&findings),
        [join(&["alex", "@", "contoso.com"]).as_str()]
    );
    assert_eq!(findings[0].column, 0);
}

#[test]
fn things_with_an_at_sign_that_are_not_addresses_are_ignored() {
    for text in [
        "\"@odata.nextLink\"",
        "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
        "crate@1.2.3",
        "user@localhost",
        "@ alone",
    ] {
        assert!(email_addresses(text).is_empty(), "{text}");
    }
}

#[test]
fn urls_pass_only_on_allowed_host_and_path_pairs() {
    let url = |rest: &str| join(&["https", "://", rest]);
    for allowed in [
        "api.flow.microsoft.com/providers/Microsoft.ProcessSimple/environments",
        "api.powerplatform.com:443/.default",
        "service.flow.microsoft.com//.default",
        "graph.microsoft.com/v1.0/sites/root",
        "graph.microsoft.com/User.Read.All",
        "login.microsoftonline.com/organizations/oauth2/v2.0/token",
        "contoso.crm4.dynamics.com/api/data/v9.2/workflows",
        "contoso.api.crm.dynamics.com/",
        "learn.microsoft.com/rest/api/power-platform",
        "github.com/Aberoham/ms-powerautomate-cli/pulls",
        "img.shields.io/github/actions/workflow/status/aberoham/ms-powerautomate-cli/ci.yml",
        "img.shields.io/github/v/release/aberoham/ms-powerautomate-cli",
        "img.shields.io/github/license/aberoham/ms-powerautomate-cli",
        "github.com/microsoft/Dataverse-skills",
        "github.com/pnp/cli-microsoft365",
        "github.com/pnp/cli-microsoft365/issues/5715",
        "contoso.example/path",
        "localhost:8400/callback",
        "127.0.0.1/x",
    ] {
        assert!(url_allowed(&url(allowed)), "{allowed}");
    }
    for refused in [
        "graph.microsoft.com/beta/security/cases",
        "graph.microsoft.com/v1.0/../beta/security",
        "graph.microsoft.com/v1.0/%252e%252e/beta",
        "github.com/someone-else/repo",
        "img.shields.io/badge/x",
        "img.shields.io/github/license/aberoham/other-repository",
        "img.shields.io/github/stars/other-owner/aberoham",
        "github.com/aberoham/../someone-else",
        "github.com/pnp/cli-microsoft365/issues/5715/x",
        "github.com/someone-else/repo/issues/1",
        "unitedstates-002.azure-apihub.net/x",
        "prod-00.westus.logic.azure.com/workflows/x",
        "europe.api.flow.microsoft.com/providers",
        "login.microsoftonline.com/fabrikam.example/oauth2/v2.0/token",
        "api.flow.microsoft.com.evil.test/",
        "[::1]/x",
        "contoso.com/",
        "example.com/",
        "dynamics.com/",
        "intranet$corp.test/",
        "intranet%2ecorp.test/",
        "bücher.de/",
        "api.flow.microsoft.com:x443/",
    ] {
        assert!(!url_allowed(&url(refused)), "{refused}");
    }
    let other = url(&join(&["fabrikam", ".crm.dynamics.com/api"]));
    assert!(!url_allowed(&other));
    let with_user_information = url(&join(&["user", "@", "contoso.com.evil.test/"]));
    assert!(!url_allowed(&with_user_information));
}

#[test]
fn only_the_synthetic_organisations_hosts_pass() {
    let refused = |text: &str| -> Vec<String> {
        organisation_hosts(text)
            .into_iter()
            .map(|(_, host)| host)
            .filter(|host| !is_synthetic_organisation(host))
            .collect()
    };
    for text in [
        "Contoso.crm.dynamics.com, contoso.api.crm11.dynamics.com/api, contoso.dynamics.com",
        "<org>.crm4.dynamics.com, *.crmN.dynamics.com, {org}.{region}.dynamics.com, crm.dynamics.com",
        "globaldisco.crm9.dynamics.com",
        "contoso-my.sharepoint.com and contoso.onmicrosoft.com",
        "<tenant>-my.sharepoint.com and <tenant>-admin.sharepoint.com",
        "{prefix}.{shard}.environment.api.powerplatform.com",
        "https://000000000000400080000000000000.31.environment.api.powerplatformusercontent.com/x",
    ] {
        assert!(refused(text).is_empty(), "{text}: {:?}", refused(text));
    }
    for host in [
        join(&["fabrikam", ".crm.dynamics.com"]),
        join(&["fabrikam", ".api.crm4.dynamics.com"]),
        join(&["fabrikam", ".crm.dynamics.cn"]),
        join(&["fabrikam", ".crm.microsoftdynamics.us"]),
        join(&["contoso.fabrikam", ".crm.dynamics.com"]),
        join(&["org1a2b3c4d", ".crm.dynamics.com"]),
        join(&["crm123", ".crm4.dynamics.com"]),
        join(&["api", ".crm4.dynamics.com"]),
        join(&[
            "0123456789abcdef.01",
            ".environment.api.powerplatformusercontent.com",
        ]),
        join(&[
            "0123456789abcdef.01",
            ".environment.api.gov.powerplatform.microsoft.us",
        ]),
        join(&["fabrikam", ".sharepoint.com"]),
        join(&["fabrikam", ".onmicrosoft.com"]),
        join(&["0123456789abcdef.01", ".environment.api.powerplatform.com"]),
    ] {
        assert_eq!(refused(&format!("at {host}/x")), [host.as_str()]);
        assert_eq!(refused(&format!("at --{host}/x")), [host.as_str()]);
        assert_eq!(
            scan_text("docs/research/x.md", &host, &[]).len(),
            1,
            "{host}"
        );
    }
}

#[test]
fn a_default_environment_passes_only_with_a_synthetic_id() {
    let synthetic = "/environments/Default-00000000-0000-4000-8000-000000000002/flows";
    assert!(scan_text("f", synthetic, &[]).is_empty());
    assert!(scan_text("f", "Default-<tenant id>", &[]).is_empty());
    let real = join(&["3f2a9c1e", "-7b4d-4e0a-9c8f-", "1a2b3c4d5e6f"]);
    // An allowed Microsoft id is no tenant either.
    for guid in [real.as_str(), "00000003-0000-0000-c000-000000000000"] {
        for prefix in ["Default-", "default-"] {
            let text = join(&["at ", prefix, guid]);
            let rules: Vec<&str> = scan_text("f", &text, &[]).iter().map(|f| f.rule).collect();
            assert!(rules.contains(&RULE_DEFAULT_ENVIRONMENT), "{rules:?}");
        }
    }
}

#[test]
fn urls_are_cut_at_markdown_and_quote_boundaries_and_nested_ones_are_found() {
    let text = join(&[
        "[docs](",
        "https",
        "://github.com/aberoham/ms-powerautomate-cli). and \"",
        "http",
        "://localhost/callback\"",
    ]);
    let found: Vec<UrlMatch> = urls(&text).into_iter().map(|(_, url)| url).collect();
    assert_eq!(
        found,
        [
            UrlMatch::Url(join(&[
                "https",
                "://github.com/aberoham/ms-powerautomate-cli"
            ])),
            UrlMatch::Url(join(&["http", "://localhost/callback"])),
        ]
    );
    let nested = join(&[
        "https",
        "://login.microsoftonline.com/common?redirect=",
        "https",
        "://intranet.corp.test/y",
    ]);
    let findings = scan_text("f", &nested, &[]);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].rule, RULE_URL);
    let escaped = join(&["\"", "https", ":\\/\\/intranet.corp.test\\/y\""]);
    assert_eq!(scan_text("f", &escaped, &[]).len(), 1);
    let encoded = join(&[
        "https",
        "://aka.ms/x?u=",
        "https",
        "%3A%2F%2Fintranet.corp.test%2Fy",
    ]);
    assert_eq!(scan_text("f", &encoded, &[]).len(), 1);
}

#[test]
fn only_documented_placeholders_skip_the_url_check() {
    for rest in ["<host>/x", "{host}/x", "${HOST}/x", ""] {
        let line = join(&["https", "://", rest]);
        assert_eq!(urls(&line), [(0, UrlMatch::Placeholder)], "{rest}");
    }
    for rest in ["$HOST/x", "%HOST%/x"] {
        let line = join(&["https", "://", rest]);
        assert_eq!(scan_text("f", &line, &[]).len(), 1, "{rest}");
    }
}

#[test]
fn home_directory_paths_are_refused_in_every_form() {
    let refused = [
        join(&["/", "Users", "/", "someone", "/notes.md"]),
        join(&["/", "home", "/", "dev/proto.py"]),
        join(&["C", ":\\", "Users", "\\", "someone"]),
        join(&["\"C", ":\\\\", "Users", "\\\\", "someone\""]),
        join(&["c", ":/", "users", "/", "someone"]),
        join(&["D", ":\\", "USERS", "\\", "someone"]),
        join(&["/", "Users", "/", "zoë/x"]),
    ];
    for text in &refused {
        assert_eq!(home_paths(text).len(), 1, "{text}");
        assert_eq!(scan_text("f", text, &[]).len(), 1, "{text}");
    }
    for text in [
        "/Users/<you>/Library",
        "/home/$USER/x",
        "C:\\Users\\<you>",
        "https://example/x",
        "%USERPROFILE%\\x",
    ] {
        assert!(home_paths(text).is_empty(), "{text}");
    }
}

#[test]
fn a_bracketed_host_is_checked_not_skipped() {
    let line = join(&["see ", "https", "://[2001:db8::1]/x"]);
    assert_eq!(urls(&line).len(), 1);
    assert!(matches!(urls(&line)[0].1, UrlMatch::Url(_)));
    assert_eq!(scan_text("f", &line, &[]).len(), 1);
}

#[test]
fn multibyte_text_after_a_drive_letter_does_not_panic() {
    for text in [
        join(&["D", ":/abcdé/fixture"]),
        join(&["D", ":\\é", "users"]),
        join(&["x", ":/", "usé"]),
    ] {
        assert!(home_paths(&text).is_empty(), "{text}");
        assert!(scan_text("f", &text, &[]).is_empty(), "{text}");
    }
    let named = join(&["D", ":/", "Users", "/", "zoë"]);
    assert!(!home_paths(&named).is_empty());
}

/// A file whose name holds refused data and whose contents are clean is
/// still a finding, through the production scan loop.
#[test]
fn a_refused_file_name_with_clean_contents_fails_the_scan() {
    let dir = tempfile::tempdir().unwrap();
    let guid = join(&["3f2a9c1e", "-7b4d-4e0a-9c8f-", "1a2b3c4d5e6f"]);
    let name = join(&["fixture-", &guid, ".json"]);
    std::fs::write(dir.path().join(&name), "{}").unwrap();
    std::fs::write(dir.path().join("clean.json"), "{}").unwrap();
    let findings = lint_files(dir.path(), &[name, "clean.json".to_owned()], &[]);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].rule, RULE_PRIVATE_PATH);
    assert!(!render(&findings, &[]).contains(&guid));
}

/// With no deny list, a file whose name holds a value a built-in rule
/// refuses is reported without showing the name.
#[test]
fn a_path_holding_refused_data_is_withheld_with_an_empty_deny_list() {
    let guid = join(&["3f2a9c1e", "-7b4d-4e0a-9c8f-", "1a2b3c4d5e6f"]);
    let address = join(&["alex", "@", "contoso.com"]);
    for name in [
        join(&["tests/fixtures/", &guid, ".json"]),
        join(&["docs/", &address, ".md"]),
    ] {
        assert!(path_is_private(&name, &[]));
        let mut findings = scan_text(&name, &join(&["id ", &guid, "\n"]), &[]);
        findings.push(file_finding(&name, RULE_PRIVATE_PATH));
        let report = render(&findings, &[]);
        assert!(!report.contains(&guid), "{report}");
        assert!(!report.contains(&address), "{report}");
        assert!(report.contains("[path withheld"), "{report}");
    }
    assert!(!path_is_private("tests/fixtures/flows/list.json", &[]));
}

#[test]
fn deny_list_terms_keep_their_file_line_numbers() {
    let parsed = parse_denylist(&join(&[
        "# private terms\n\n",
        "First-Term\n",
        "  \n",
        "second\n",
    ]));
    assert_eq!(
        parsed,
        [
            DenyTerm {
                line: 3,
                term: "first-term".into()
            },
            DenyTerm {
                line: 5,
                term: "second".into()
            },
        ]
    );
}

/// A complete file with several rules firing on one line: the rendered
/// report names locations and rules and never a matched value, a deny-list
/// term, or a path that contains one.
#[test]
fn the_report_never_shows_matched_values_or_deny_list_terms() {
    let term = join(&["private", "-name"]);
    let address = join(&["alex", "@", "private-name.test"]);
    let guid = join(&["3f2a9c1e", "-7b4d-4e0a-9c8f-", "1a2b3c4d5e6f"]);
    let url = join(&["https", "://private-name.test/notes"]);
    let home = join(&["/", "Users", "/", "private-name"]);
    let file = join(&[
        "line one is clean\n",
        "see ",
        &address,
        " and ",
        &guid,
        " at ",
        &url,
        " in ",
        &home,
        "\n",
    ]);
    let denylist = parse_denylist(&join(&["# comment\n", &term, "\n"]));
    let path = join(&["docs/", &term, ".md"]);
    let mut findings = scan_text(&path, &file, &denylist);
    let rules: BTreeSet<&str> = findings.iter().map(|f| f.rule).collect();
    assert_eq!(
        rules,
        BTreeSet::from([RULE_EMAIL, RULE_GUID, RULE_URL, RULE_HOME, RULE_DENY])
    );
    assert!(findings.iter().all(|f| f.line == 2));
    findings.push(file_finding(&path, RULE_PRIVATE_PATH));
    let report = render(&findings, &denylist);
    for secret in [&term, &address, &guid, &url, &home, &path] {
        assert!(
            !report.to_lowercase().contains(&secret.to_lowercase()),
            "{report}"
        );
    }
    assert!(report.contains("deny-list line 2"), "{report}");
    assert!(report.contains("[path withheld"), "{report}");
    assert!(report.contains(":2:5: email address"), "{report}");
}

#[test]
fn unreadable_and_non_utf8_files_fail_closed() {
    let dir = tempfile::tempdir().unwrap();
    let binary = dir.path().join("binary.json");
    std::fs::write(&binary, [0xff, 0xfe, 0x00, 0x41]).unwrap();
    assert_eq!(read_for_scan(&binary), Err(RULE_NOT_UTF8));
    assert_eq!(read_for_scan(dir.path()), Err(RULE_UNREADABLE));
    assert_eq!(read_for_scan(&dir.path().join("missing")), Ok(None));
    let text = dir.path().join("text.md");
    std::fs::write(&text, "fine").unwrap();
    assert_eq!(read_for_scan(&text), Ok(Some("fine".into())));
}

#[test]
fn named_files_are_reported_by_position_never_by_path() {
    let term = join(&["private", "-name"]);
    let address = join(&["alex", "@", "private-name.test"]);
    let dir = tempfile::tempdir().unwrap();
    let clean = dir.path().join("clean.md");
    std::fs::write(&clean, "nothing private here\n").unwrap();
    let draft = dir.path().join(join(&[&term, "-draft.md"]));
    std::fs::write(&draft, join(&["intro\nwrite to ", &address, "\n"])).unwrap();
    let denylist = parse_denylist(&term);

    let findings = lint_named_files(&[clean.clone(), draft.clone()], &denylist);
    let rules: BTreeSet<&str> = findings.iter().map(|f| f.rule).collect();
    assert_eq!(rules, BTreeSet::from([RULE_EMAIL, RULE_DENY]));
    assert!(findings
        .iter()
        .all(|f| f.file == "PAFLOW_LINT_FILES entry 2" && f.line == 2));

    let report = render(&findings, &denylist);
    let draft_path = draft.to_string_lossy().to_lowercase();
    for secret in [term.as_str(), address.as_str(), draft_path.as_str()] {
        assert!(!report.to_lowercase().contains(secret), "{report}");
    }
    assert!(report.contains("PAFLOW_LINT_FILES entry 2:2:"), "{report}");
    assert!(lint_named_files(&[clean], &denylist).is_empty());
}

#[test]
fn an_unset_or_empty_file_list_never_passes() {
    assert!(named_paths(None).is_err());

    let empty = named_paths(Some(std::ffi::OsStr::new(""))).unwrap();
    let findings = lint_named_files(&empty, &[]);
    let found: Vec<(&str, &str)> = findings.iter().map(|f| (f.file.as_str(), f.rule)).collect();
    assert_eq!(found, [("PAFLOW_LINT_FILES entry 1", RULE_MISSING)]);

    let dir = tempfile::tempdir().unwrap();
    let spaced = dir.path().join("a draft with spaces.md");
    std::fs::write(&spaced, "clean\n").unwrap();
    let joined = std::env::join_paths([spaced.as_path(), Path::new("")]).unwrap();
    let paths = named_paths(Some(&joined)).unwrap();
    assert_eq!(paths.first(), Some(&spaced));
    let findings = lint_named_files(&paths, &[]);
    let found: Vec<(&str, &str)> = findings.iter().map(|f| (f.file.as_str(), f.rule)).collect();
    assert_eq!(found, [("PAFLOW_LINT_FILES entry 2", RULE_MISSING)]);
}

#[test]
fn a_deny_list_term_never_hides_a_named_file_position() {
    let dir = tempfile::tempdir().unwrap();
    let draft = dir.path().join("draft.md");
    std::fs::write(&draft, "an entry\n").unwrap();
    let denylist = parse_denylist("entry");
    let findings = lint_named_files(&[draft], &denylist);
    let report = render(&findings, &denylist);
    assert!(report.contains("PAFLOW_LINT_FILES entry 1:1:"), "{report}");
    assert!(!report.contains("[path withheld"), "{report}");
    assert!(!is_named_label("PAFLOW_LINT_FILES entry "));
    assert!(!is_named_label("PAFLOW_LINT_FILES entry 1/docs"));
}

#[test]
fn a_named_file_that_cannot_be_read_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    let binary = dir.path().join("binary.md");
    std::fs::write(&binary, [0xff, 0xfe, 0x00, 0x41]).unwrap();
    let paths = [
        dir.path().join("missing.md"),
        dir.path().to_path_buf(),
        binary,
    ];
    let findings = lint_named_files(&paths, &[]);
    let found: Vec<(&str, &str)> = findings.iter().map(|f| (f.file.as_str(), f.rule)).collect();
    assert_eq!(
        found,
        [
            ("PAFLOW_LINT_FILES entry 1", RULE_MISSING),
            ("PAFLOW_LINT_FILES entry 2", RULE_UNREADABLE),
            ("PAFLOW_LINT_FILES entry 3", RULE_NOT_UTF8),
        ]
    );
}

#[test]
fn every_committed_file_is_scanned() {
    let files = scanned_files(Path::new(env!("CARGO_MANIFEST_DIR")));
    for file in ["Cargo.toml", "docs/research/prior-art.md", "src/main.rs"] {
        assert!(files.iter().any(|scanned| scanned == file), "{file}");
    }
    assert!(!files.iter().any(|file| file.starts_with("target/")));
}

#[test]
fn a_url_with_a_credential_is_found_however_it_is_written() {
    let found = |text: &str| !scan_text("f", text, &[]).is_empty();
    let http = join(&["http", "://"]);
    for rest in [
        "api.flow.microsoft.com/x?a=1&sig=value",
        "localhost:8400/callback?code=value",
        "127.0.0.1/callback#state=1&code=value",
        "localhost/callback?state=(ok)&code=value",
        "localhost/callback?%63ode=value",
        "localhost/callback?state=a%20b&%63ode=value",
        "localhost/callback?state=it's&%63ode=value",
        "localhost/callback?state=a%20b&code%3Dvalue",
        "localhost/callback?state=a%20b%26code=value",
        "localhost/callback%3Fa=b%20c&code=value",
        "localhost/callback?%252563ode=value",
        "claude.com/claude-code?access_token=value",
        "claude.com/claude-code?anything=value",
    ] {
        assert!(found(&format!("{http}{rest}")), "{rest}");
    }
    // Both kinds of escape at once.
    let slashes = http.replace('/', "\\/");
    assert!(found(&format!("{slashes}localhost/callback?%63ode=value")));
    assert!(!found(&format!("{http}localhost/callback?state=1")));
    assert!(!found(&format!(
        "{http}contoso.example/callback?code=value"
    )));
}

#[test]
fn an_address_encoded_three_times_is_found() {
    let text = join(&["alex", "%2525", "40invalid.test"]);
    assert_eq!(scan_text("f", &text, &[]).len(), 1);
    let endless = format!("%{}41", "25".repeat(1000));
    assert_eq!(scan_text("f", &endless, &[])[0].rule, RULE_ENCODED);
}

#[test]
fn staged_text_is_scanned_when_the_file_was_changed_after() {
    let dir = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let done = Command::new("git")
            .args(args)
            .current_dir(dir.path())
            // A hook sets these, and they would name another repository.
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .output()
            .unwrap();
        assert!(done.status.success(), "{args:?}");
    };
    let file = dir.path().join("a.md");
    git(&["init", "-q"]);
    std::fs::write(&file, join(&["alex", "@invalid.test"])).unwrap();
    git(&["add", "a.md"]);
    std::fs::write(&file, "nothing").unwrap();
    assert_eq!(lint_files(dir.path(), &["a.md".to_owned()], &[]).len(), 1);
}

/// Git still commits a file whose copy here was deleted.
#[test]
fn a_listed_file_that_is_gone_is_a_finding() {
    let dir = tempfile::tempdir().unwrap();
    let findings = lint_files(dir.path(), &["gone.md".to_owned()], &[]);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].rule, RULE_DELETED);
}
