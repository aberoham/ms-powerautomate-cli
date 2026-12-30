//! `paflow flow update`: puts a saved definition in the place of the one that a
//! flow has (`docs/SPEC.md` section 7.3).
//!
//! A flow with a row in Dataverse is changed there, by its version. The flow
//! service takes any version for the current one (Observed 2026-12-29), so a flow
//! that it alone has is read once more as the last thing before the request, and
//! whoever approves has to accept that a moment remains.

use std::path::PathBuf;

use clap::Args;
use serde_json::{json, Map, Value};

use crate::cli::Outcome;
use crate::commands::flow::{need_to_change, save_copy, state_unknown, ChangeArgs, UNGUARDED};
use crate::commands::saved::SavedDefinition;
use crate::commands::{Options, Session};
use crate::connection;
use crate::definition::{in_a_path, Difference};
use crate::env::Env;
use crate::error::{PaflowError, Result};
use crate::flow::{State, Surface};
use crate::routes::{WriteRequest, CHANGE_FLOW, CHANGE_WORKFLOW};
use crate::safety::{self, Answer, Consequence, Found, PlanInput, Planned, WritePlan};
use crate::subject::Subject;

/// How many of the places that change a plan names. It always says how many
/// there are.
const NAMED: usize = 40;

/// How a connection looks, which is not what it is.
const LOOKS: [&str; 3] = ["brandColor", "displayName", "iconUri"];

/// What the service writes into its record of a flow by itself.
const BY_ITSELF: [&str; 5] = [
    "definitionSummary",
    "flowTriggerUri",
    "lastModifiedTime",
    "licenseData",
    "throttleData",
];

#[derive(Debug, Clone, Args)]
pub struct UpdateArgs {
    #[command(flatten)]
    pub change: ChangeArgs,
    #[arg(
        long,
        value_name = "FILE",
        help = "The definition to put there: a file that 'flow definition' saved of this flow, as \
                you changed it. Of a flow with a row in Dataverse, save it with '--source \
                dataverse'"
    )]
    definition: PathBuf,
    #[arg(
        long,
        help = "Beside --yes: accept that a change at the last moment is not noticed, where the \
                service cannot guard against it"
    )]
    accept_unconditional: bool,
    #[arg(
        long,
        value_name = "DIR",
        help = "Save the copy in this folder, which must exist. Without it, the copy goes to \
                'backups' in the configuration folder"
    )]
    backup_dir: Option<PathBuf>,
}

fn refused(why: impl Into<String>) -> PaflowError {
    PaflowError::NotSent(why.into())
}

/// Where the two things that count stand in what a service stores of a flow.
fn definition_in(surface: Surface) -> &'static str {
    match surface {
        Surface::Service => "/definition",
        _ => "/properties/definition",
    }
}

fn references_in(surface: Surface) -> &'static str {
    match surface {
        Surface::Service => "/connectionReferences",
        _ => "/properties/connectionReferences",
    }
}

/// The connection references of what is stored. None at all is an empty list,
/// and anything but an object is an error.
fn references(surface: Surface, content: &Value) -> Result<Map<String, Value>> {
    match content.pointer(references_in(surface)) {
        None | Some(Value::Null) => Ok(Map::new()),
        Some(Value::Object(all)) => Ok(all.clone()),
        Some(_) => Err(refused(
            "the connection references are not in a form that this version knows",
        )),
    }
}

/// An update in Dataverse may add a connection, and neither removes one nor
/// points it at another (section 7.2).
fn keeps_connections(now: &Value, wanted: &Value) -> Result<()> {
    let of = |content| references(Surface::Dataverse, content);
    let (now, wanted) = (of(now)?, of(wanted)?);
    match now
        .iter()
        .find(|(name, one)| wanted.get(*name) != Some(one))
    {
        None => Ok(()),
        // In the form in which one that looks like a secret is hidden.
        Some((name, _)) => Err(refused(format!(
            "the file removes or changes the connection reference {}, and an update leaves \
             those that are there as they are",
            in_a_path(name)
        ))),
    }
}

/// The references without their looks, which can change by themselves.
fn bare(mut references: Map<String, Value>) -> Map<String, Value> {
    for one in references.values_mut().filter_map(Value::as_object_mut) {
        one.retain(|field, _| !LOOKS.contains(&field.as_str()));
    }
    references
}

/// Whether a step of the definition names this reference: by its key alone, or
/// as in `@parameters('$connections')['key']['connectionId']`.
fn names(definition: &Value, key: &str) -> bool {
    match definition {
        Value::String(text) => text == key || text.contains(&format!("['{key}']")),
        Value::Array(all) => all.iter().any(|one| names(one, key)),
        Value::Object(all) => all.values().any(|one| names(one, key)),
        _ => false,
    }
}

/// On the flow service the file has the same references as the flow, and every
/// one is still used: the service takes one away that no step names (Observed
/// 2026-12-30). Gives those of the flow, which are sent back as they are.
fn same_connections(now: &Value, wanted: &Value) -> Result<Map<String, Value>> {
    let on_service = |content| references(Surface::Service, content);
    let there = on_service(now)?;
    let (mine, theirs) = (bare(on_service(wanted)?), bare(there.clone()));
    let mut keys = mine.keys().chain(theirs.keys());
    if let Some(name) = keys.find(|name| mine.get(*name) != theirs.get(*name)) {
        return Err(refused(format!(
            "the connection reference {} is not the same in the file and in the flow, and an \
             update leaves the connections as they are",
            in_a_path(name)
        )));
    }
    let definition = &wanted["definition"];
    if let Some(name) = there.keys().find(|name| !names(definition, name)) {
        return Err(refused(format!(
            "no step in the file uses the connection reference {}, and the service would take it \
             from the flow. Do that in Power Automate",
            in_a_path(name)
        )));
    }
    Ok(there)
}

/// Those places of a comparison that an update changes, and how many others
/// there are that a person can have changed.
fn that_count(surface: Surface, all: Vec<Difference>) -> (Vec<Difference>, usize) {
    if surface != Surface::Service {
        return (all, 0);
    }
    let field = |one: &Difference| {
        let path = one.path.strip_prefix("$.").unwrap_or_default();
        let end = path.find(['.', '[']).unwrap_or(path.len());
        path[..end].to_owned()
    };
    let (counting, others): (Vec<_>, Vec<_>) =
        all.into_iter().partition(|one| field(one) == "definition");
    let others = others
        .iter()
        .map(field)
        .filter(|field| !BY_ITSELF.contains(&field.as_str()) && field != "connectionReferences");
    (counting, others.count())
}

/// What the update of a flow without a row did, from what is there after it.
fn on_service(before: &Subject, now: &Subject, wanted: &Value, answer: &Answer) -> Result<Found> {
    let of = |subject: &Subject| -> Result<(Value, Map<String, Value>)> {
        let content = crate::definition::content(Surface::Service, subject.raw())?;
        let uses = bare(references(Surface::Service, &content)?);
        Ok((content["definition"].clone(), uses))
    };
    let ((was, uses), (is, used)) = (of(before)?, of(now)?);
    let rest = |subject: &Subject| {
        let flow = &subject.flow;
        (
            flow.raw_state.clone(),
            flow.name.clone(),
            flow.owner_in_entra.clone(),
            flow.creator_in_entra.clone(),
        )
    };
    let kept = uses == used && rest(before) == rest(now);
    Ok(match (is == wanted["definition"], is == was) {
        (true, _) if kept => Found::AsIntended,
        // A request that the service refuses can still move the time of the last
        // change (Observed 2026-12-30).
        (_, true) if kept => Found::AsBefore,
        (true, _) => Found::SomethingElse {
            ours: !matches!(answer, Answer::Refused(_)),
        },
        _ => Found::SomethingElse { ours: false },
    })
}

pub async fn update(env: &mut Env, options: &Options, args: UpdateArgs) -> Result<Outcome> {
    let session = Session::open(env, options)?;
    let approval = &args.change.approval;
    safety::allowed(options, &session.credential, false, approval.dry_run())?;
    let typed = args.change.read(options.target(None))?;
    need_to_change(&typed, false)?;
    let (target, reference) = typed;
    let tenant = session.credential.tenant_id.clone();
    let plan =
        async || {
            // Before the flow, so that the read of the flow stays the last one.
            let file = SavedDefinition::read(&session, &args.definition)?;
            let subject = Subject::find(&session, &target, &reference, false).await?;
            subject.ordinary()?;
            let (subject, shared) = subject.own_or_shared(&session.transport).await?;
            let at = &subject.at;
            match subject.flow.managed {
                Some(false) => {}
                Some(true) => return Err(refused(
                    "the flow is managed: it came with a solution, and is changed where that is \
                     made",
                )),
                None => {
                    return Err(refused(
                        "the service did not say whether the flow is managed",
                    ))
                }
            }
            let on = match subject.flow.state {
                State::On => true,
                State::Off => subject.on_somewhere,
                State::Suspended => return Err(refused(
                    "the service suspended the flow. Power Automate shows why, and that has to be \
                     dealt with first",
                )),
                State::Deleted | State::Unknown => return Err(state_unknown()),
            };
            let unguarded = at.surface == Surface::Service;
            if file.saved.surface != at.surface {
                return Err(refused(match unguarded {
                false => {
                    "the file has the definition as the flow service gives it, and Dataverse \
                     stores another form. Save it with 'paflow flow definition --source dataverse'"
                }
                true => {
                    "the file has the definition as Dataverse stores it, and this flow has no row \
                     there. Save it with 'paflow flow definition'"
                }
            }));
            }
            let now = subject.definition(tenant.clone());
            let compared = file.saved.compare(&now);
            let compared = compared.map_err(|error| refused(error.to_string()))?;
            let wanted = file.saved.content();
            if !wanted
                .pointer(definition_in(at.surface))
                .is_some_and(Value::is_object)
            {
                return Err(refused("the file has no definition"));
            }
            // Another connection is no small thing to pass over in silence, so it is
            // refused also when the definition is the same.
            let there = match unguarded {
                true => same_connections(&now.content()?, wanted)?,
                false => Map::new(),
            };
            let (places, others) = that_count(at.surface, compared.content);
            if places.is_empty() {
                let title = subject.title();
                return Ok(Planned::NotNeeded(format!(
                    "{title} has this definition already"
                )));
            }
            let cloud = session.transport.cloud();
            let resource = at.resource.clone();
            let request = match unguarded {
                false => {
                    keeps_connections(&now.content()?, wanted)?;
                    let tag = subject.e_tag.clone();
                    let tag = tag.ok_or_else(|| {
                        refused("the service did not say which version of the flow it holds")
                    })?;
                    let body = json!({ "clientdata": serde_json::to_string(wanted)? });
                    let ids = [at.id.as_str()];
                    WriteRequest::new(
                        cloud,
                        &CHANGE_WORKFLOW,
                        resource,
                        &ids,
                        Some(&body),
                        Some(tag),
                    )?
                }
                true => {
                    // Always with the references. Without them the service took them
                    // from the flow although it refused the request (Observed
                    // 2026-12-30).
                    let body = json!({ "properties": {
                    "definition": wanted["definition"],
                    "connectionReferences": there,
                } });
                    let ids = [at.environment.as_deref().unwrap_or_default(), &at.id];
                    WriteRequest::new(cloud, &CHANGE_FLOW, resource, &ids, Some(&body), None)?
                }
            }
            .withheld();
            let count = places.len();
            let mut effects = vec![format!(
                "Replaces the definition of {}. It differs in {count} {}:",
                subject.title(),
                if count == 1 { "place" } else { "places" }
            )];
            for one in places.iter().take(NAMED) {
                // The comparison goes from the file to the flow, and the change from
                // the flow to the file.
                let what = match one.kind() {
                    "added" => "removes",
                    "removed" => "adds",
                    _ => "changes",
                };
                effects.push(format!("{what} {}", one.path));
            }
            if count > NAMED {
                effects.push(format!(
                    "and {} more, which are not named here. 'paflow flow diff' lists all",
                    count - NAMED
                ));
            }
            let mut warnings = vec![
                "the plan names the places and not what stands there. 'paflow flow diff \
             --show-values' shows that"
                    .to_owned(),
                format!(
                "the file says that it was read at {}. Whatever was changed in the flow since then \
                 is replaced too",
                file.file.read_at
            ),
                "that the service takes a definition does not show that it works".to_owned(),
                "when the service refuses it, the reason that it gives can quote the definition"
                    .to_owned(),
            ];
            if shared {
                warnings.push(
                "somebody else owns the flow, and you are a co-owner. It changes for everybody who \
                 has it"
                    .to_owned(),
            );
            }
            if on {
                warnings.push(
                    "the flow is on, so its next run already uses the new definition".to_owned(),
                );
            }
            if compared.state.is_some() || compared.name.is_some() {
                warnings.push(
                    "the file also has another name or state than the flow. Those are not changed"
                        .to_owned(),
                );
            }
            if others > 0 {
                warnings.push(
                "the file also differs from the flow outside the definition. That is not changed"
                    .to_owned(),
            );
            }
            let mut target = subject.target();
            // In the target, so that the digest covers it: only one of the services
            // may have said that the flow is on.
            let when = match on {
                true => "to the next run, because the flow is on",
                false => "once the flow is turned on",
            };
            target.push(("applies", when.to_owned()));
            match connection::named_in(at.surface, &request.body) {
                Some(names) if names.is_empty() => target.push(("connections", "none".to_owned())),
                Some(names) => target.push(("connections", names.join(", "))),
                None => warnings
                    .push("the file does not say which connections the flow uses".to_owned()),
            }
            if unguarded {
                warnings.push(UNGUARDED.to_owned());
            }
            let consequence =
                Consequence::of_flow(&at.id, unguarded && !args.accept_unconditional)?;
            let input = PlanInput {
                command: "flow update",
                request,
                target,
                fingerprint: subject.fingerprint.clone(),
                effects,
                warnings,
                consequence,
                saved_definition: Some(file.file.clone()),
            };
            let wanted = wanted.clone();
            let plan = WritePlan::new(&session, input);
            Ok(Planned::Change(Box::new(plan), (subject, wanted)))
        };
    let folder = args.backup_dir.clone();
    let of = tenant.clone();
    let keep =
        |env: &mut Env, before: &(Subject, Value)| save_copy(env, &before.0, of, folder).map(Some);
    let look = async |(before, wanted): &(Subject, Value), answer: &Answer| {
        let unreadable = |error: PaflowError| Found::Unreadable(error.to_string());
        let now = match Subject::read(&session.transport, before.at.clone()).await {
            Ok(now) => now,
            Err(error) => return unreadable(error),
        };
        if now.fingerprint == before.fingerprint {
            return Found::AsBefore;
        }
        if before.at.surface == Surface::Service {
            return on_service(before, &now, wanted, answer).unwrap_or_else(unreadable);
        }
        match now.definition(tenant.clone()).content() {
            // A row that was written has another version.
            Ok(content) if content == *wanted && now.e_tag != before.e_tag => Found::AsIntended,
            Ok(_) => Found::SomethingElse { ours: false },
            Err(error) => unreadable(error),
        }
    };
    safety::run(env, options, &session, approval, plan, keep, look).await
}
