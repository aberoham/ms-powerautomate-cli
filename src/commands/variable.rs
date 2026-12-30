//! `paflow envvar set` and `paflow admin envvar set`: give an environment
//! variable another value in one environment (`docs/SPEC.md` section 7.3).
//!
//! Every flow that uses the variable gets the value, so the plan names them.
//! Dataverse names all of them, also to somebody who may not read them
//! (Observed 2026-12-30).

use std::path::{Path, PathBuf};

use clap::Args;
use serde_json::json;

use crate::capability::Need;
use crate::cli::Outcome;
use crate::commands::flow::{place_copy, ENVIRONMENTS};
use crate::commands::saved::read_file;
use crate::commands::{Options, Session, Target};
use crate::credential::ResourceName;
use crate::env::Env;
use crate::error::{PaflowError, Result};
use crate::flow::{Flow, Place};
use crate::ids::{EnvironmentRef, Guid, WorkflowId};
use crate::routes::{is_one_version, WriteRequest, CHANGE_VARIABLE, SET_VARIABLE};
use crate::safety::{self, Answer, Approval, Consequence, Found, PlanInput, Planned, WritePlan};
use crate::solution::{Dependents, Organisation, SetValue};
use crate::token::Resource;

/// Types of a part of a solution: a variable, and the value of one.
const VARIABLE: u32 = 380;
const VALUE: u64 = 381;
/// So long can a value be (Observed 2026-12-30).
const LONGEST: usize = 2000;
/// More than the longest value takes in UTF-8.
const MOST_BYTES: u64 = 16 * 1024;
/// What a saved copy of a value calls itself.
const COPY: &str = "paflow-variable-copy/1";
/// So many flows are named in a plan.
const NAMED: usize = 40;

#[derive(Debug, Clone, Args)]
pub struct SetArgs {
    #[arg(
        num_args = 1..=2,
        required = true,
        value_names = ["ENVIRONMENT", "VARIABLE"],
        help = "The environment, which no default stands in for, and the variable by its name in \
                'envvar list'"
    )]
    target: Vec<String>,
    #[arg(
        long,
        value_name = "FILE",
        help = "A file that holds the new value as UTF-8 text. One line end at its very end is not \
                a part of the value"
    )]
    value_file: PathBuf,
    #[arg(
        long,
        value_name = "DIR",
        help = "Save the value that is replaced in this folder, which must exist. Without it, the \
                copy goes to 'backups' in the configuration folder"
    )]
    backup_dir: Option<PathBuf>,
    #[arg(
        long,
        help = "Show the value that is there and the new one in the plan. One can be a password \
                that somebody put there"
    )]
    show_values: bool,
    #[command(flatten)]
    approval: Approval,
}

impl SetArgs {
    fn read(&self, target: Target) -> Result<(EnvironmentRef, &str)> {
        let (environment, name) = match &self.target[..] {
            [environment, name] => (Some(environment.as_str()), name.as_str()),
            words => (None, words.last().map_or("", String::as_str)),
        };
        if name.trim().is_empty() {
            return Err(PaflowError::message("name a variable"));
        }
        Ok((target.typed(environment)?, name))
    }

    pub fn need(&self, target: Target, administrator: bool) -> Result<Need> {
        let (place, _) = self.read(target)?;
        Ok(match (administrator, place) {
            (true, EnvironmentRef::Organisation(_)) => {
                Need::AdminChange(&[&[ResourceName::Dataverse]])
            }
            (true, _) => Need::AdminChange(&[ENVIRONMENTS, &[ResourceName::Dataverse]]),
            (false, EnvironmentRef::Organisation(_)) => Need::Change(&[&[ResourceName::Dataverse]]),
            (false, _) => Need::Change(&[ENVIRONMENTS, &[ResourceName::Dataverse]]),
        })
    }
}

/// The new value. It is never an argument, because a shell keeps those.
fn value_in(path: &Path) -> Result<String> {
    let refused = |why: &str| PaflowError::NotSent(format!("the file with the new value {why}"));
    let bytes = read_file(path, MOST_BYTES, refused)?;
    let mut text = String::from_utf8(bytes).map_err(|_| refused("is not UTF-8 text"))?;
    if text.starts_with('\u{feff}') {
        return Err(refused(
            "starts with a byte order mark, which would be a part of the value",
        ));
    }
    if text.ends_with('\n') {
        text.pop();
        if text.ends_with('\r') {
            text.pop();
        }
    }
    Ok(text)
}

/// Dataverse takes any text for any type (Observed 2026-12-30), so the type is
/// looked at here.
fn fits(kind: &str, value: &str) -> std::result::Result<(), &'static str> {
    if value.is_empty() {
        return Err("the value is empty, and Dataverse keeps an empty one as none");
    }
    if value.encode_utf16().count() > LONGEST {
        return Err("the value is longer than the 2000 characters that Dataverse keeps");
    }
    match kind {
        "string" => Ok(()),
        "number" => match serde_json::from_str::<serde_json::Number>(value) {
            Ok(_) if value.trim() == value => Ok(()),
            _ => Err("the variable is a number, and the value is none"),
        },
        "boolean" => match value {
            "yes" | "no" => Ok(()),
            _ => Err("the variable is a boolean, and its value is 'yes' or 'no'"),
        },
        "json" => match serde_json::from_str::<serde_json::Value>(value) {
            Ok(_) => Ok(()),
            Err(_) => Err("the variable is JSON, and the value is not"),
        },
        "secret" | "data-source" => Err(
            "a variable of that type names something elsewhere, and setting one was never tried",
        ),
        _ => Err("Dataverse did not say in words that this version knows what type it is"),
    }
}

/// Who uses something that several flows share, for its plan.
pub struct Users {
    pub sentence: String,
    pub warnings: Vec<String>,
    /// All that the plan rests on.
    pub fingerprint: String,
}

impl Users {
    /// `caller` where only their own flows may be touched.
    pub fn read(found: &Dependents, caller: Option<&Guid>) -> Result<Self> {
        let theirs = |flow: &&Flow| flow.owner.as_ref() != caller;
        if caller.is_some() {
            let strange = found.flows.iter().filter(theirs).count() + found.hidden.len();
            if strange > 0 || !found.others.is_empty() {
                return Err(PaflowError::NotSent(format!(
                    "flows of other people, or other things, use it too: {}. Only your own flows \
                     are changed, and an administrator has 'paflow admin' for this",
                    strange + found.others.values().sum::<usize>()
                )));
            }
        }
        let named: Vec<String> = found
            .flows
            .iter()
            .take(NAMED)
            .map(|flow| {
                let name = flow.name.as_deref().unwrap_or("a flow without a name");
                format!("\"{name}\" ({})", flow.state.as_str())
            })
            .collect();
        let mut sentence = match found.flows.len() + found.hidden.len() {
            0 => "No flow uses it.".to_owned(),
            1 => "1 flow uses it".to_owned(),
            count => format!("{count} flows use it"),
        };
        if !named.is_empty() {
            sentence.push_str(&format!(": {}", named.join(", ")));
            if found.flows.len() > NAMED {
                sentence.push_str(&format!(", and {} more", found.flows.len() - NAMED));
            }
            sentence.push('.');
        } else if !found.hidden.is_empty() {
            sentence.push('.');
        }
        let mut warnings = Vec::new();
        if !found.hidden.is_empty() {
            warnings.push(format!(
                "of those that use it, this account may not read {}. They are not named",
                found.hidden.len()
            ));
        }
        for (kind, count) in &found.others {
            let what = match kind {
                29 => "classic workflows or business rules".to_owned(),
                300 => "canvas apps".to_owned(),
                other => format!("parts of the type {other}"),
            };
            warnings.push(format!("other things use it too: {count} {what}"));
        }
        let has_version = |flow: &Flow| flow.tag.as_deref().is_some_and(is_one_version);
        if !found.flows.iter().all(has_version) {
            return Err(PaflowError::NotSent(
                "Dataverse did not say which version it holds of each flow that uses it".to_owned(),
            ));
        }
        let flows: Vec<_> = found
            .flows
            .iter()
            // Who changed what one does since a plan was approved made another plan.
            .map(|flow| {
                json!([
                    flow.workflow.as_ref().map(WorkflowId::as_str),
                    flow.name,
                    flow.owner,
                    flow.raw_state,
                    flow.modified,
                    flow.tag
                ])
            })
            .collect();
        let all: Vec<_> = found.all.iter().collect();
        let fingerprint = json!([flows, all, found.hidden, found.others]).to_string();
        Ok(Self {
            sentence,
            warnings,
            fingerprint,
        })
    }
}

/// What `look` needs to find the value again.
struct Before {
    place: Place,
    organisation: Guid,
    id: Guid,
    name: String,
    kind: &'static str,
    value: Option<String>,
    set: Option<SetValue>,
}

/// `administrator` for the command that touches flows of anybody.
pub async fn set(
    env: &mut Env,
    options: &Options,
    args: SetArgs,
    administrator: bool,
) -> Result<Outcome> {
    let session = Session::open(env, options)?;
    let approval = &args.approval;
    safety::allowed(
        options,
        &session.credential,
        administrator,
        approval.dry_run(),
    )?;
    args.need(options.target(None), administrator)?;
    let (target, name) = args.read(options.target(None))?;
    let wanted = value_in(&args.value_file)?;
    let wanted = wanted.as_str();
    let plan = async || {
        let place = Place::find(&session, &target).await?;
        let bound = place.organisation(&session.transport).await?;
        let organisation = Organisation::at(&session, bound.host.clone());
        let (found, set) = organisation.variable(name).await?;
        fits(found.kind, wanted).map_err(|why| PaflowError::NotSent(why.to_owned()))?;
        if found.value.as_deref() == Some(wanted) {
            return Ok(Planned::NotNeeded(format!(
                "\"{}\" has this value here already",
                found.name
            )));
        }
        let uses = organisation
            .dependents(&found.id, VARIABLE, Some(VALUE))
            .await?;
        let caller = (!administrator).then_some(&bound.user_id);
        let users = Users::read(&uses, caller)?;
        let shown = |value: Option<&str>| match (value, args.show_values) {
            (None, _) => "none".to_owned(),
            (Some(value), true) => value.to_owned(),
            (Some(_), false) => "not shown. --show-values does".to_owned(),
        };
        let mut described = Vec::new();
        if let Some(environment) = &bound.environment {
            described.push(("environment", environment.as_str().to_owned()));
        }
        described.extend([
            ("organisation", bound.organisation_id.as_str().to_owned()),
            ("variable", found.id.as_str().to_owned()),
            ("name", found.name.clone()),
            ("type", found.kind.to_owned()),
            ("set by", found.from().to_owned()),
        ]);
        let values = [
            (
                "value now",
                shown(found.value.as_deref().or(found.default.as_deref())),
            ),
            ("new value", shown(Some(wanted))),
        ];
        let mut warnings = users.warnings;
        if !uses.flows.is_empty() || !uses.hidden.is_empty() {
            warnings.push(
                "a flow that is on takes the new value by itself, though not at once. It took up to a \
                 minute when that was tried"
                    .to_owned(),
            );
        }
        warnings.push("nothing here says whether the flows work with the new value".to_owned());
        let cloud = session.transport.cloud();
        let resource = Resource::Dataverse(bound.host.clone());
        let request = match &set {
            Some(row) => {
                let body = json!({ "value": wanted });
                let tag = Some(row.tag.clone());
                let ids = [row.id.as_str()];
                WriteRequest::new(cloud, &CHANGE_VARIABLE, resource, &ids, Some(&body), tag)?
            }
            None => {
                let of = format!("/environmentvariabledefinitions({})", found.id.as_str());
                let body =
                    json!({ "value": wanted, "EnvironmentVariableDefinitionId@odata.bind": of });
                WriteRequest::new(cloud, &SET_VARIABLE, resource, &[], Some(&body), None)?
            }
        };
        let state = json!([
            found.id,
            found.name,
            found.kind,
            found.managed,
            found.value,
            found.default,
            set.as_ref().map(|row| (row.id.as_str(), &row.tag)),
        ]);
        let input = PlanInput {
            command: match administrator {
                true => "admin envvar set",
                false => "envvar set",
            },
            request: request.hidden(),
            target: described,
            fingerprint: safety::digest(&[
                state.to_string().as_bytes(),
                users.fingerprint.as_bytes(),
            ]),
            effects: vec![
                format!(
                    "Gives the variable \"{}\" another value in this environment.",
                    found.name
                ),
                users.sentence,
            ],
            warnings,
            consequence: Consequence::of_shared(
                found.id.as_str(),
                "the start of the variable's id",
            )?,
            saved_definition: None,
        };
        let before = Before {
            place,
            organisation: bound.organisation_id.clone(),
            id: found.id,
            name: found.name,
            kind: found.kind,
            value: found.value,
            set,
        };
        let plan = WritePlan::new(&session, input).telling(values);
        Ok(Planned::Change(Box::new(plan), before))
    };
    let folder = args.backup_dir.clone();
    let keep = |env: &mut Env, before: &Before| {
        // A first value replaces none.
        let Some(value) = &before.value else {
            return Ok(None);
        };
        let copy = json!({
            "format": COPY,
            "saved_at": env.clock.now().to_string(),
            "organisation": before.organisation,
            "variable": before.id,
            "name": before.name,
            "type": before.kind,
            "value": value,
        });
        let mut bytes = serde_json::to_vec_pretty(&copy)?;
        bytes.push(b'\n');
        place_copy(env, &bytes, folder).map(Some)
    };
    let look = async |before: &Before, _: &Answer| {
        let read = async {
            let organisation = Organisation::of(&session, &before.place).await?;
            organisation.variable(name).await
        };
        let (now, set) = match read.await {
            Ok(now) => now,
            Err(error) => return Found::Unreadable(error.to_string()),
        };
        // A value that was written has another version.
        let moved = set != before.set;
        match now.value.as_deref() == Some(wanted) {
            _ if now.id != before.id => Found::SomethingElse { ours: false },
            true if moved => Found::AsIntended,
            _ if !moved && now.value == before.value => Found::AsBefore,
            _ => Found::SomethingElse { ours: false },
        }
    };
    safety::run(env, options, &session, approval, plan, keep, look).await
}

#[cfg(test)]
mod tests {
    use super::fits;

    #[test]
    fn a_value_has_to_be_of_the_type_of_the_variable() {
        let long = "é".repeat(2000);
        for (kind, value) in [
            ("string", " x "),
            ("string", long.as_str()),
            ("number", "-2.5"),
            ("number", "1e3"),
            ("boolean", "no"),
            ("json", "{\"a\": 1}"),
        ] {
            assert!(fits(kind, value).is_ok(), "{kind} {value}");
        }
        let longer = "é".repeat(2001);
        for (kind, value) in [
            ("string", ""),
            ("string", longer.as_str()),
            ("number", "abc"),
            ("number", "1 "),
            ("number", "NaN"),
            ("boolean", "true"),
            ("json", "{"),
            ("secret", "x"),
            ("data-source", "x"),
            ("unknown", "x"),
        ] {
            assert!(fits(kind, value).is_err(), "{kind} {value}");
        }
    }
}
