//! The JSON documents a command prints (`docs/SPEC.md` section 3.3), and
//! terminal sanitisation.
//!
//! The sanitiser is copied from `ms-spo-cli` (`src/output.rs`).

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::{json, Value};

use crate::error::{PaflowError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Human,
    Json,
    Plain,
}

#[derive(Debug, Clone, Copy)]
pub struct OutputOptions {
    pub format: OutputFormat,
    pub results_only: bool,
}

/// What a command prints under `--json`.
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub stdout: Value,
    /// The scope of the results, for standard error, when `stdout` leaves
    /// out one that is not plainly complete.
    pub scope: Option<Value>,
}

impl OutputOptions {
    /// `{"results", "count", "outcome"}`, or the results alone with
    /// `--results-only`. That flag cannot hide scope (R-36): an outcome that
    /// is not plainly complete then goes to standard error.
    pub fn document<T: Serialize>(
        &self,
        results: &T,
        count: usize,
        outcome: &Completeness,
    ) -> Result<Document> {
        let results = serde_json::to_value(results)?;
        let outcome_value = serde_json::to_value(outcome)?;
        if self.results_only {
            return Ok(Document {
                stdout: results,
                scope: (!outcome.is_plainly_complete())
                    .then(|| json!({ "outcome": outcome_value })),
            });
        }
        Ok(Document {
            stdout: json!({ "results": results, "count": count, "outcome": outcome_value }),
            scope: None,
        })
    }
}

/// The `outcome` of a result: how much of what was asked for it holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Completeness {
    /// Every required source was read to its end.
    pub complete: bool,
    /// `--limit` cut the results.
    pub limited: bool,
    /// The source does not hold everything that happened.
    pub lossy: bool,
    /// Records whose links contradict each other, or of which only the id is known.
    pub unresolved: u64,
    pub reasons: Vec<Reason>,
    /// How long the source keeps what is asked for, where tenants choose that.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retention: Option<String>,
    /// What the source notes of records that it lacks. Absent when that was not
    /// asked, or not answered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gaps: Option<Vec<String>>,
    pub sources: BTreeMap<String, Source>,
}

impl Completeness {
    /// Of a command that reads no service.
    pub fn local() -> Self {
        Self {
            complete: true,
            limited: false,
            lossy: false,
            unresolved: 0,
            reasons: Vec::new(),
            retention: None,
            gaps: None,
            sources: BTreeMap::new(),
        }
    }

    /// Of what was read from `sources`, of which the ones named in `required`
    /// had to be. The reasons follow from their status (section 3.3).
    pub fn of(sources: BTreeMap<String, Source>, required: &[&str], limited: bool) -> Self {
        let mut reasons = Vec::new();
        let mut whole = true;
        for name in required {
            let reason = match sources.get(*name).map(|source| source.status) {
                Some(SourceStatus::Read | SourceStatus::NotApplicable) => continue,
                Some(SourceStatus::StoppedEarly) => Reason::StoppedEarly,
                Some(SourceStatus::Failed) => Reason::SourceFailed,
                // A required source that nobody asked is not there either.
                Some(
                    SourceStatus::NotConsented
                    | SourceStatus::SignInNeeded
                    | SourceStatus::NotRequested,
                )
                | None => Reason::SourceUnavailable,
            };
            whole = false;
            if !reasons.contains(&reason) {
                reasons.push(reason);
            }
        }
        Self {
            complete: whole && !limited,
            limited,
            reasons,
            sources,
            ..Self::local()
        }
    }

    /// With a reason of its own why not all that was asked for can be there.
    pub fn short_of(mut self, reason: Reason) -> Self {
        self.complete = false;
        self.reasons.push(reason);
        self
    }

    /// Of a source that does not hold everything that happened. The caller can
    /// accept that. The result still does not pass for a whole one.
    pub fn lossy(mut self, accepted: bool) -> Self {
        self.lossy = true;
        self.complete = false;
        if !accepted {
            self.reasons.push(Reason::InherentlyLossy);
        }
        self
    }

    /// With so many records whose links contradict each other.
    pub fn unresolved(mut self, count: u64) -> Self {
        self.unresolved = count;
        if count > 0 {
            self.reasons.push(Reason::Unresolved);
        }
        self
    }

    /// 4 when a reason remains, else 0. A command that read no page of any
    /// required source fails instead, with exit 1. `--limit` is no reason.
    pub fn exit_code(&self) -> i32 {
        if self.reasons.is_empty() {
            0
        } else {
            4
        }
    }

    /// For a person: why this may not be everything. Empty when nothing has to be
    /// said. `--plain` and `--json` give the whole outcome.
    pub fn in_words(&self) -> Vec<String> {
        if self.is_plainly_complete() {
            return Vec::new();
        }
        let mut words = Vec::new();
        if self.limited {
            words.push("--limit ended the list, and there may be more".to_owned());
        }
        for (name, source) in &self.sources {
            let status = match source.status {
                SourceStatus::Read | SourceStatus::NotRequested => None,
                SourceStatus::Failed => Some("could not be read"),
                SourceStatus::StoppedEarly => Some("was not read to its end"),
                SourceStatus::NotApplicable => Some("does not apply"),
                SourceStatus::NotConsented => Some("was never given to this sign-in"),
                SourceStatus::SignInNeeded => Some("needs a new sign-in"),
            };
            let reason = source.reason.as_deref();
            words.extend(match (status, reason) {
                (Some(status), Some(reason)) => Some(format!("{name} {status}: {reason}")),
                (Some(status), None) => Some(format!("{name} {status}")),
                (None, reason) => reason.map(|reason| format!("{name}: {reason}")),
            });
        }
        if self.lossy {
            words.push("the source does not hold everything that happened".to_owned());
        }
        if self.unresolved > 0 {
            let count = self.unresolved;
            words.push(format!("records that could not be resolved: {count}"));
        }
        let told_of = |status| self.sources.values().any(|source| source.status == status);
        for reason in &self.reasons {
            let told = match reason {
                Reason::BeyondRetention => "it was asked for more than the source keeps",
                Reason::IngestionGap => "the source notes that it lacks records",
                // The others stand with their source above, but for a source of
                // which something else was not read, or that nobody asked.
                Reason::StoppedEarly if !told_of(SourceStatus::StoppedEarly) => {
                    "a part of what was asked for, besides the list itself, was not read to its end"
                }
                Reason::SourceFailed if !told_of(SourceStatus::Failed) => {
                    "a source could not be read"
                }
                Reason::SourceUnavailable
                    if !told_of(SourceStatus::NotConsented)
                        && !told_of(SourceStatus::SignInNeeded) =>
                {
                    "a source could not be asked"
                }
                _ => continue,
            };
            words.push(told.to_owned());
        }
        words.extend(self.gaps.iter().flatten().cloned());
        if let Some(kept) = &self.retention {
            words.push(format!("how long the source keeps them: {kept}"));
        }
        if words.is_empty() {
            words.push("a part is missing".to_owned());
        }
        words
    }

    /// Whether all that has to be said is that a source does not apply.
    pub fn lacks_nothing(&self) -> bool {
        self.complete
            && !self.lossy
            && self.unresolved == 0
            && self.sources.values().all(|source| match source.status {
                SourceStatus::Read | SourceStatus::NotRequested => source.reason.is_none(),
                status => status == SourceStatus::NotApplicable,
            })
    }

    /// Whether nothing at all has to be said about the scope.
    pub fn is_plainly_complete(&self) -> bool {
        self.complete
            && !self.limited
            && !self.lossy
            && self.unresolved == 0
            && self.reasons.is_empty()
            && self.sources.values().all(|source| {
                source.reason.is_none()
                    && matches!(
                        source.status,
                        SourceStatus::Read | SourceStatus::NotRequested
                    )
            })
    }
}

/// Why a result is not whole. Each is raised on its own and all are
/// reported; section 3.3 of the specification says when.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    SourceUnavailable,
    SourceFailed,
    StoppedEarly,
    Unresolved,
    InherentlyLossy,
    IngestionGap,
    BeyondRetention,
}

/// What was read from one source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Source {
    pub status: SourceStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pages: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<u64>,
    /// What this source can contain for this caller.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub covers: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SourceStatus {
    Read,
    Failed,
    StoppedEarly,
    NotApplicable,
    NotConsented,
    SignInNeeded,
    NotRequested,
}

impl SourceStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Failed => "failed",
            Self::StoppedEarly => "stopped-early",
            Self::NotApplicable => "not-applicable",
            Self::NotConsented => "not-consented",
            Self::SignInNeeded => "sign-in-needed",
            Self::NotRequested => "not-requested",
        }
    }
}

/// The failure document: `{"error": {"code", "status", "message"}}`, with
/// the error's message as the caller made it safe to show. A refusal from a
/// service adds `route` and `request_ids`, and the service's own `service_code`.
pub fn error_value(error: &PaflowError, message: &str) -> Value {
    let (code, status) = error.metadata();
    let mut fields = json!({
        "code": code,
        "status": status,
        "message": message,
    });
    if let Some(refusal) = error.api() {
        fields["service_code"] = json!(refusal.code);
    }
    if let Some((route, ids)) = error.answered() {
        fields["route"] = json!(route);
        fields["request_ids"] = ids
            .iter()
            .map(|(name, id)| (name.clone(), json!(id)))
            .collect::<serde_json::Map<_, _>>()
            .into();
    }
    json!({ "error": fields })
}

/// Unicode's Default_Ignorable_Code_Point ranges (DerivedCoreProperties.txt).
/// Renderers normally draw nothing for these code points: zero-width spaces
/// and joiners, the soft hyphen, Hangul fillers, variation selectors, tag
/// characters and the bidirectional controls. In tenant text they can hide
/// characters or reorder what the terminal shows, so terminal output removes
/// them.
const DEFAULT_IGNORABLE: &[(char, char)] = &[
    ('\u{00AD}', '\u{00AD}'),
    ('\u{034F}', '\u{034F}'),
    ('\u{061C}', '\u{061C}'),
    ('\u{115F}', '\u{1160}'),
    ('\u{17B4}', '\u{17B5}'),
    ('\u{180B}', '\u{180F}'),
    ('\u{200B}', '\u{200F}'),
    ('\u{202A}', '\u{202E}'),
    ('\u{2060}', '\u{206F}'),
    ('\u{3164}', '\u{3164}'),
    ('\u{FE00}', '\u{FE0F}'),
    ('\u{FEFF}', '\u{FEFF}'),
    ('\u{FFA0}', '\u{FFA0}'),
    ('\u{FFF0}', '\u{FFF8}'),
    ('\u{1BCA0}', '\u{1BCA3}'),
    ('\u{1D173}', '\u{1D17A}'),
    ('\u{E0000}', '\u{E0FFF}'),
];

pub(crate) fn is_default_ignorable(character: char) -> bool {
    DEFAULT_IGNORABLE
        .iter()
        .any(|&(first, last)| (first..=last).contains(&character))
}

/// Makes tenant text safe to print on one terminal line. Control and
/// invisible characters are removed, and line breaks, tabs and Unicode
/// spaces become one ordinary space. Visible non-ASCII text, such as accented
/// or non-Latin names, is kept: it is ordinary data.
pub fn sanitize(value: &str) -> String {
    value
        .chars()
        .filter_map(|character| match character {
            '\n' | '\t' | '\u{2028}' | '\u{2029}' => Some(' '),
            value if value.is_control() || is_default_ignorable(value) => None,
            value if value.is_whitespace() => Some(' '),
            value => Some(value),
        })
        .collect()
}

/// Writes the characters that a terminal does not show, or that change how it
/// shows others, as JSON escapes. `json` is serialised, so they stand inside
/// strings alone, and a reader gets the same document.
pub fn escape_invisible(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for character in json.chars() {
        let hidden = matches!(character, '\u{7f}'..='\u{9f}' | '\u{2028}' | '\u{2029}')
            || is_default_ignorable(character);
        if hidden {
            for unit in character.encode_utf16(&mut [0; 2]) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        } else {
            out.push(character);
        }
    }
    out
}

/// As `sanitize`, but keeps line breaks and tabs for multi-line fields; the
/// Unicode line and paragraph separators become line breaks.
pub fn sanitize_multiline(value: &str) -> String {
    value
        .chars()
        .filter_map(|character| match character {
            '\n' | '\t' => Some(character),
            '\u{2028}' | '\u{2029}' => Some('\n'),
            value if value.is_control() || is_default_ignorable(value) => None,
            value if value.is_whitespace() => Some(' '),
            value => Some(value),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(results_only: bool) -> OutputOptions {
        OutputOptions {
            format: OutputFormat::Json,
            results_only,
        }
    }

    fn source(status: SourceStatus) -> Source {
        Source {
            status,
            reason: None,
            pages: None,
            items: None,
            covers: None,
        }
    }

    #[test]
    fn invisible_characters_are_escaped_and_the_document_stays_the_same() {
        let name = "a\u{202e}b\u{9b}c\u{2028}d\u{e0001}é\u{fe0f}\"\n";
        let json = serde_json::to_string(&json!({ name: name })).unwrap();
        let shown = escape_invisible(&json);
        assert_eq!(sanitize(&shown), shown);
        assert!(shown.contains("\\udb40\\udc01") && shown.contains('é'));
        let read: Value = serde_json::from_str(&shown).unwrap();
        assert_eq!(read[name], name);
    }

    #[test]
    fn the_envelope_has_results_count_and_outcome() {
        let mut outcome = Completeness::local();
        outcome.sources.insert(
            "flow-service".into(),
            Source {
                pages: Some(1),
                items: Some(0),
                covers: Some("flows you own".into()),
                ..source(SourceStatus::Read)
            },
        );
        outcome
            .sources
            .insert("dataverse".into(), source(SourceStatus::NotRequested));
        let empty: [&str; 0] = [];
        let document = options(false).document(&empty, 0, &outcome).unwrap();
        assert_eq!(
            document.stdout,
            json!({
                "results": [],
                "count": 0,
                "outcome": {
                    "complete": true,
                    "limited": false,
                    "lossy": false,
                    "unresolved": 0,
                    "reasons": [],
                    "sources": {
                        "flow-service": {
                            "status": "read", "pages": 1, "items": 0, "covers": "flows you own"
                        },
                        "dataverse": {"status": "not-requested"},
                    },
                },
            })
        );
        assert_eq!(document.scope, None);
        let bare = options(true).document(&empty, 0, &outcome).unwrap();
        assert_eq!(bare.stdout, json!([]));
        assert_eq!(bare.scope, None, "nothing was hidden");
    }

    #[test]
    fn the_error_document_has_code_status_and_message() {
        let value = error_value(&PaflowError::message("x").context("y"), "parsing: bad flag");
        assert_eq!(
            value,
            json!({"error": {"code": "CommandFailed", "status": 0, "message": "parsing: bad flag"}})
        );
    }

    #[test]
    fn terminal_sanitization_removes_control_characters() {
        assert_eq!(sanitize("hello\nworld\x1b[31m"), "hello world[31m");
    }

    #[test]
    fn terminal_sanitization_removes_invisible_and_reordering_characters() {
        assert_eq!(sanitize("orders-api\u{200b}"), "orders-api");
        assert_eq!(sanitize("\u{feff}Ad\u{00ad}min\u{2060}"), "Admin");
        assert_eq!(sanitize("evil\u{202e}gpj.exe"), "evilgpj.exe");
        assert_eq!(sanitize("a\u{2066}b\u{2069}c"), "abc");
        assert_eq!(sanitize("\u{3164}\u{e0041}"), "");
        assert_eq!(sanitize("line\u{2028}break\u{a0}space"), "line break space");
    }

    #[test]
    fn terminal_sanitization_keeps_visible_non_ascii_names() {
        for name in ["José Müller", "Zoë Łukasz", "王小明", "Ñandú"] {
            assert_eq!(sanitize(name), name);
            assert_eq!(sanitize_multiline(name), name);
        }
    }

    #[test]
    fn each_whitespace_and_invisible_character_has_a_fixed_result() {
        let cases = [
            ('\r', "", ""),
            ('\n', " ", "\n"),
            ('\t', " ", "\t"),
            ('\u{0085}', "", ""),
            ('\u{2028}', " ", "\n"),
            ('\u{2029}', " ", "\n"),
            ('\u{00a0}', " ", " "),
            ('\u{3000}', " ", " "),
            ('\u{200b}', "", ""),
        ];
        for (character, single, multi) in cases {
            let input = format!("a{character}b");
            assert_eq!(sanitize(&input), format!("a{single}b"), "{character:?}");
            assert_eq!(
                sanitize_multiline(&input),
                format!("a{multi}b"),
                "{character:?}"
            );
        }
    }

    /// The Default_Ignorable_Code_Point lines of Unicode's
    /// DerivedCoreProperties.txt, copied as published rather than merged, so
    /// the production table is checked against an independent statement.
    const UNICODE_DEFAULT_IGNORABLE: &str = "00AD 034F 061C 115F..1160 17B4..17B5 \
        180B..180D 180E 180F 200B..200F 202A..202E 2060..2064 2065 2066..206F 3164 \
        FE00..FE0F FEFF FFA0 FFF0..FFF8 1BCA0..1BCA3 1D173..1D17A E0000 E0001 \
        E0002..E001F E0020..E007F E0080..E00FF E0100..E01EF E01F0..E0FFF";

    #[test]
    fn the_ignorable_table_matches_unicode_at_every_code_point() {
        let mut expected = std::collections::BTreeSet::new();
        for entry in UNICODE_DEFAULT_IGNORABLE.split_whitespace() {
            let (first, last) = entry.split_once("..").unwrap_or((entry, entry));
            let first = u32::from_str_radix(first, 16).unwrap();
            let last = u32::from_str_radix(last, 16).unwrap();
            expected.extend(first..=last);
        }
        assert_eq!(expected.len(), 4_174);
        for code_point in 0..=0x10_FFFF_u32 {
            if let Some(character) = char::from_u32(code_point) {
                assert_eq!(
                    is_default_ignorable(character),
                    expected.contains(&code_point),
                    "U+{code_point:04X}"
                );
            }
        }
    }
}
