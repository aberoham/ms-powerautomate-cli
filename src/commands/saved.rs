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

/// How often each type of step stands somewhere.
type Kinds = BTreeMap<String, usize>;

fn count(kinds: &mut Kinds, step: &Value) -> Option<()> {
    *kinds.entry(step["type"].as_str()?.to_owned()).or_default() += 1;
    Some(())
}

/// What an object holds, and nothing when it is not there. `None` for anything
/// that is not an object.
fn members(value: &Value) -> Option<Vec<&Value>> {
    match value {
        Value::Null => Some(Vec::new()),
        value => Some(value.as_object()?.values().collect()),
    }
}

/// The triggers and the actions of a definition. `None` when one of them does
/// not say what it is, or when steps stand in something that is not an object.
fn kinds_of(definition: &Value) -> Option<[Kinds; 2]> {
    fn walk(holder: &Value, kinds: &mut Kinds) -> Option<()> {
        members(holder)?;
        for action in members(&holder["actions"])? {
            count(kinds, action)?;
            walk(action, kinds)?;
            walk(&action["else"], kinds)?;
            walk(&action["default"], kinds)?;
            for case in members(&action["cases"])? {
                walk(case, kinds)?;
            }
        }
        Some(())
    }
    let [mut triggers, mut actions] = [Kinds::new(), Kinds::new()];
    for trigger in members(&definition["triggers"])? {
        count(&mut triggers, trigger)?;
    }
    walk(definition, &mut actions)?;
    Some([triggers, actions])
}

/// Those that the service lists: each step, also one inside another (Observed
/// 2026-12-29). `None` when there is no list. A list that is there and cannot be
/// read refuses the file, since a difference could hide in it.
fn listed(steps: &Value) -> Result<Option<Kinds>> {
    if steps.is_null() {
        return Ok(None);
    }
    let read = |steps: &Value| {
        let mut kinds = Kinds::new();
        for step in steps.as_array()? {
            count(&mut kinds, step)?;
        }
        Some(kinds)
    };
    match read(steps) {
        Some(kinds) => Ok(Some(kinds)),
        None => Err(refused(
            "cannot be compared with the flow: the service lists a step without saying what it is. \
             Leave the option out",
        )),
    }
}

pub struct SavedDefinition {
    pub file: SavedFile,
    pub saved: Saved,
}

fn refused(what: &str) -> PaflowError {
    PaflowError::NotSent(format!("the file with the saved definition {what}"))
}

/// A file that a person named, up to a size. `refused` says which file it is.
pub fn read_file(
    path: &Path,
    largest: u64,
    refused: impl Fn(&str) -> PaflowError,
) -> Result<Vec<u8>> {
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
    let mut file = file.take(largest + 1);
    file.read_to_end(&mut text).map_err(unreadable)?;
    if text.len() as u64 > largest {
        return Err(refused("is too large"));
    }
    Ok(text)
}

impl SavedDefinition {
    pub fn read(session: &Session, path: &Path) -> Result<Self> {
        let text = read_file(path, MAX_SAVED_BYTES, refused)?;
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
        let definition = &saved.content()["definition"];
        if !definition.is_object() {
            return Err(refused("has no definition"));
        }
        let [triggers, actions] = kinds_of(definition)
            .ok_or_else(|| refused("has a step that does not say what it is"))?;
        let now: Value = serde_json::from_slice(subject.raw())?;
        let now = &now["properties"]["definitionSummary"];
        let now = match subject.told {
            Told::Summary => [listed(&now["triggers"])?, listed(&now["actions"])?],
            _ => [None, None],
        };
        let differs =
            |saved: &Kinds, now: &Option<Kinds>| now.as_ref().is_some_and(|now| now != saved);
        if differs(&triggers, &now[0]) || differs(&actions, &now[1]) {
            return Err(refused(
                "has steps of other kinds than the service lists for the flow now, so it is not of \
                 the flow as it is. Save it again, or leave the option out",
            ));
        }
        let compared = match now {
            [Some(_), Some(_)] => {
                "Its steps are of the same kinds as those that the service lists now. What they do \
                 was not compared"
            }
            [None, None] => {
                "The service lists no steps of the flow, so nothing tells whether the file is old"
            }
            _ => {
                "The service lists only a part of the steps, and those are of the same kinds. \
                 Nothing tells whether the rest of the file is old"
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
