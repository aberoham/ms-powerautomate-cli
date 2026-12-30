//! `admin flow delete --saved-definition`: a definition that somebody saved
//! before, named in the plan of a deletion whose own copy has none
//! (`docs/SPEC.md` section 7.3).
//!
//! It shows that the file is about this flow. It does not show that the file is
//! true, and only by the kinds of its steps that it may be old.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::commands::Session;
use crate::definition::{self, Saved};
use crate::error::{PaflowError, Result};
use crate::flow::{self, Surface};
use crate::output::sanitize;
use crate::safety::SavedFile;
use crate::subject::{Subject, Told};

/// The largest saved definition that is read. Indented, it is larger than the
/// answer it came from.
pub const MAX_SAVED_BYTES: u64 = 256 * 1024 * 1024;

/// How often each type of trigger and of action stands somewhere.
#[derive(Debug, Default, PartialEq, Eq)]
struct Kinds {
    triggers: BTreeMap<String, usize>,
    actions: BTreeMap<String, usize>,
}

fn count(kinds: &mut BTreeMap<String, usize>, step: &Value) -> Option<()> {
    *kinds.entry(step["type"].as_str()?.to_owned()).or_default() += 1;
    Some(())
}

impl Kinds {
    /// `None` when a step does not say what it is.
    fn of_definition(definition: &Value) -> Option<Self> {
        fn walk(actions: &Value, kinds: &mut BTreeMap<String, usize>) -> Option<()> {
            let actions = match actions {
                Value::Null => return Some(()),
                actions => actions.as_object()?,
            };
            for action in actions.values() {
                count(kinds, action)?;
                walk(&action["actions"], kinds)?;
                walk(&action["else"]["actions"], kinds)?;
                walk(&action["default"]["actions"], kinds)?;
                for case in action["cases"].as_object().into_iter().flatten() {
                    walk(&case.1["actions"], kinds)?;
                }
            }
            Some(())
        }
        let mut kinds = Self::default();
        for trigger in definition["triggers"].as_object().into_iter().flatten() {
            count(&mut kinds.triggers, trigger.1)?;
        }
        walk(&definition["actions"], &mut kinds.actions)?;
        Some(kinds)
    }

    /// The service lists each step, those inside others too (Observed
    /// 2026-12-29).
    fn of_summary(summary: &Value) -> Option<Self> {
        let mut kinds = Self::default();
        for trigger in summary["triggers"].as_array()? {
            count(&mut kinds.triggers, trigger)?;
        }
        for action in summary["actions"].as_array()? {
            count(&mut kinds.actions, action)?;
        }
        Some(kinds)
    }
}

pub struct SavedDefinition {
    pub file: SavedFile,
    saved: Saved,
}

fn refused(what: &str) -> PaflowError {
    PaflowError::NotSent(format!("the file of --saved-definition {what}"))
}

fn bytes(path: &Path) -> Result<Vec<u8>> {
    let unreadable = |error: std::io::Error| refused(&format!("could not be read: {error}"));
    // Before it is opened, because opening a pipe would wait.
    if !std::fs::metadata(path).map_err(unreadable)?.is_file() {
        return Err(refused("is not a file"));
    }
    let file = std::fs::File::open(path).map_err(unreadable)?;
    if !file.metadata().map_err(unreadable)?.is_file() {
        return Err(refused("is not a file"));
    }
    let mut text = Vec::new();
    let mut file = file.take(MAX_SAVED_BYTES + 1);
    file.read_to_end(&mut text).map_err(unreadable)?;
    if text.len() as u64 > MAX_SAVED_BYTES {
        return Err(refused("is too large to be a saved definition"));
    }
    Ok(text)
}

impl SavedDefinition {
    pub fn read(session: &Session, path: &Path) -> Result<Self> {
        let text = bytes(path)?;
        let saved = Saved::parse(&text)
            .map_err(|error| refused(&format!("is not one that can be used: {error}")))?;
        // From here on, nothing that is secret in it is printed anywhere.
        let transport = &session.transport;
        definition::secrets(saved.content(), transport.redactor());
        flow::hide(transport, &json!({ "properties": saved.content() }));
        let read_at = saved.field("/read_at").and_then(|at| at.parse().ok());
        let read_at: Timestamp = read_at.ok_or_else(|| refused("does not say when it was read"))?;
        let hash = Sha256::digest(&text);
        let file = SavedFile {
            path: PathBuf::from(path),
            sha256: hash.iter().map(|byte| format!("{byte:02x}")).collect(),
            read_at: read_at.to_string(),
        };
        Ok(Self { file, saved })
    }

    /// Refuses a file about anything but this flow. Otherwise it gives what the
    /// plan has to say of the file.
    pub fn check(&self, session: &Session, subject: &Subject) -> Result<String> {
        if subject.told == Told::Definition {
            return Err(PaflowError::NotSent(
                "the copy that is saved before this deletion has the definition as it is now, so \
                 --saved-definition is not needed. Leave it out"
                    .to_owned(),
            ));
        }
        let saved = &self.saved;
        let at = &subject.at;
        let of_row = [
            "/ids/workflow",
            "/ids/unique",
            "/ids/resource",
            "/organisation",
            "/content/workflowEntityId",
            "/content/workflowUniqueId",
            "/content/resourceId",
        ];
        if saved.surface != Surface::Service || of_row.iter().any(|field| saved.states(field)) {
            return Err(refused(
                "is of a flow with a row in Dataverse, and this one has none",
            ));
        }
        let same = |field: &str, wanted: Option<&str>| {
            let found = saved.field(field);
            found.is_some() && found.map(str::to_lowercase) == wanted.map(str::to_lowercase)
        };
        let of_another = |what: &str| Err(refused(&format!("is of another {what}")));
        if !same("/tenant", Some(session.credential.tenant_id.as_str())) {
            return of_another("tenant");
        }
        let environment = at.environment.as_deref();
        if !same("/environment", environment) || !same("/content/environment/name", environment) {
            return of_another("environment");
        }
        // The content has no id of the flow. When it was made, and by whom, tells
        // a file that was put together from two flows.
        let flow = &subject.flow;
        let creator = flow.creator_in_entra.as_ref().map(|id| id.as_str());
        if !same("/ids/service", Some(&at.id))
            || !same("/content/createdTime", flow.created.as_deref())
            || !same("/content/creator/objectId", creator)
        {
            return of_another("flow, or does not say of which");
        }
        let kinds = Kinds::of_definition(&saved.content()["definition"])
            .ok_or_else(|| refused("has a step that does not say what it is"))?;
        let now: Value = serde_json::from_slice(subject.raw())?;
        let now = Kinds::of_summary(&now["properties"]["definitionSummary"])
            .filter(|_| subject.told == Told::Summary);
        let compared = match now {
            Some(now) if now != kinds => {
                return Err(refused(
                    "has steps of other kinds than the service lists for the flow now, so it is \
                     not of the flow as it is. Save it again, or leave the option out",
                ))
            }
            Some(_) => {
                "Its steps are of the same kinds as those that the service lists now. What they do \
                 was not compared"
            }
            None => {
                "The service lists no steps of the flow, so nothing tells whether the file is old"
            }
        };
        Ok(format!(
            "A file that says it is of this flow, and that it was read at {}, has a definition: {}. \
             {compared}",
            self.file.read_at,
            sanitize(&self.file.path.to_string_lossy()),
        ))
    }
}
