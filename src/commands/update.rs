//! `paflow flow update`: puts a saved definition in the place of the one that a
//! flow has (`docs/SPEC.md` section 7.3).
//!
//! A flow with a row in Dataverse is changed there, by its version. The flow
//! service takes any version for the current one (Observed 2026-12-29), so a flow
//! that it alone has is read once more as the last thing before the request, and
//! whoever approves has to accept that a moment remains.

use std::collections::BTreeSet;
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

/// What the service writes into its record of a flow by itself, much of it from the
/// definition.
const BY_ITSELF: [&str; 8] = [
    "definitionSummary",
    "flowTriggerUri",
    "lastModifiedTime",
    "licenseData",
    "provisioningMethod",
    "referencedResources",
    "throttleData",
    "triggerSchema",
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

/// The connection references that the steps in `holder` name: by the key alone, or
/// as in `@parameters('$connections')['key']['connectionId']`. Only a step that
/// calls a connector uses one, whatever else has a field of that name.
fn used_in(holder: &Value, found: &mut BTreeSet<String>) {
    let members = |value: &Value| -> Vec<Value> {
        let all = value.as_object();
        all.map_or_else(Vec::new, |all| all.values().cloned().collect())
    };
    let steps = [&holder["triggers"], &holder["actions"]];
    for step in steps.into_iter().flat_map(members) {
        let calls = |kind: &str| kind.to_ascii_lowercase().contains("apiconnection");
        if step["type"].as_str().is_some_and(calls) {
            let host = &step["inputs"]["host"];
            let keys = ["connectionName", "connectionReferenceName"];
            let named = keys.iter().filter_map(|key| host[*key].as_str());
            found.extend(named.map(str::to_owned));
            let by_parameter = host["connection"]["name"].as_str();
            let rest = by_parameter.and_then(|text| text.split_once("$connections')['"));
            found.extend(rest.and_then(|(_, rest)| Some(rest.split_once("']")?.0.to_owned())));
        }
        // What stands inside it: a loop or a scope, and the ways of a condition.
        used_in(&step, found);
        used_in(&step["else"], found);
        used_in(&step["default"], found);
        for case in members(&step["cases"]) {
            used_in(&case, found);
        }
    }
}

/// The connection references that are sent to the flow service.
struct Sent {
    /// `None` when neither the flow nor the file says anything of them. Then they
    /// are left out, and the service keeps what it has (Observed 2026-12-30).
    all: Option<Map<String, Value>>,
    /// Those that the file adds.
    added: Vec<String>,
    /// Those that no step of the flow as it is names in a form that is known.
    unclear: Vec<String>,
}

/// On the flow service the file keeps every reference of the flow as it is, and
/// each is still used: the service takes one away that no step names (Observed
/// 2026-12-30). The file can have more, as when one was lost and is put back.
fn connections_to_send(now: &Value, wanted: &Value) -> Result<Sent> {
    let on_service = |content| references(Surface::Service, content);
    let (there, file) = (on_service(now)?, on_service(wanted)?);
    let (theirs, mine) = (bare(there.clone()), bare(file.clone()));
    if let Some((name, _)) = theirs
        .iter()
        .find(|(name, one)| mine.get(*name) != Some(one))
    {
        return Err(refused(format!(
            "the file removes or changes the connection reference {}, and an update leaves those \
             that are there as they are",
            in_a_path(name)
        )));
    }
    let [mut used, mut was_used] = [BTreeSet::new(), BTreeSet::new()];
    used_in(&wanted["definition"], &mut used);
    used_in(&now["definition"], &mut was_used);
    if let Some(name) = used.iter().find(|name| !file.contains_key(*name)) {
        return Err(refused(format!(
            "a step in the file uses the connection reference {}, and neither the file nor the \
             service says which connection that is",
            in_a_path(name)
        )));
    }
    let added: Vec<String> = file
        .keys()
        .filter(|name| !there.contains_key(*name))
        .cloned()
        .collect();
    let unused = |name: &&String| !used.contains(*name);
    let sure = |name: &&String| was_used.contains(*name) || added.contains(*name);
    if let Some(name) = file.keys().filter(unused).find(sure) {
        return Err(refused(format!(
            "no step in the file uses the connection reference {}, and the service would take it \
             from the flow. Do that in Power Automate",
            in_a_path(name)
        )));
    }
    let unclear = file.keys().filter(unused).map(|name| in_a_path(name));
    let unclear = unclear.collect();
    let stated = |content: &Value| {
        let at = content.pointer(references_in(Surface::Service));
        at.is_some_and(|one| !one.is_null())
    };
    let all = (stated(now) || !added.is_empty()).then(|| {
        // Those of the flow as they are, also in their looks.
        let mut all = file;
        all.extend(there);
        all
    });
    Ok(Sent {
        all,
        added,
        unclear,
    })
}

/// Those places of a comparison that stand in the definition, and whether there
/// are others that a person can have changed.
fn that_count(surface: Surface, all: Vec<Difference>) -> (Vec<Difference>, bool) {
    if surface != Surface::Service {
        return (all, false);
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
        .any(|field| !BY_ITSELF.contains(&field.as_str()) && field != "connectionReferences");
    (counting, others)
}

/// What the update of a flow without a row did, from what is there after it.
fn on_service(before: &Subject, now: &Subject, wanted: &Wanted, answer: &Answer) -> Result<Found> {
    /// The definition, the references, and all the rest that the service does not
    /// work out by itself.
    fn parts(subject: &Subject) -> Result<(Value, Map<String, Value>, Value)> {
        let mut content = crate::definition::content(Surface::Service, subject.raw())?;
        let uses = bare(references(Surface::Service, &content)?);
        let definition = content["definition"].take();
        if let Some(fields) = content.as_object_mut() {
            fields.retain(|name, _| {
                !BY_ITSELF.contains(&name.as_str())
                    && !["definition", "connectionReferences"].contains(&name.as_str())
            });
        }
        Ok((definition, uses, content))
    }
    let ((was, uses, rest), (is, used, left)) = (parts(before)?, parts(now)?);
    let intended = wanted.references.as_ref().unwrap_or(&uses);
    let right = is == wanted.content["definition"];
    Ok(if right && used == *intended && rest == left {
        Found::AsIntended
    } else if is == was && used == uses && rest == left {
        // A request that the service refuses can still move the time of the last
        // change (Observed 2026-12-30).
        Found::AsBefore
    } else {
        // Something that was asked for came to be. After a refusal it can be
        // somebody else's as well.
        let came = is != was || (used == *intended && used != uses);
        Found::SomethingElse {
            ours: right && came && !matches!(answer, Answer::Refused(_)),
        }
    })
}

/// What is there when the update did what it was to do.
struct Wanted {
    content: Value,
    /// On the flow service, without their looks.
    references: Option<Map<String, Value>>,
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
            let connections = match unguarded {
                true => Some(connections_to_send(&now.content()?, wanted)?),
                false => None,
            };
            let added = connections.as_ref().map_or(&[][..], |one| &one.added);
            let (places, others) = that_count(at.surface, compared.content);
            if places.is_empty() && added.is_empty() {
                let title = subject.title();
                return Ok(Planned::NotNeeded(format!(
                    "{title} has this definition already"
                )));
            }
            let cloud = session.transport.cloud();
            let resource = at.resource.clone();
            let request = match &connections {
                None => {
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
                Some(connections) => {
                    // The references go along as they are. An empty list took them from
                    // the flow although the service refused the request (Observed
                    // 2026-12-30).
                    let mut body = json!({ "properties": { "definition": wanted["definition"] } });
                    if let Some(all) = &connections.all {
                        body["properties"]["connectionReferences"] = json!(all);
                    }
                    let ids = [at.environment.as_deref().unwrap_or_default(), &at.id];
                    WriteRequest::new(cloud, &CHANGE_FLOW, resource, &ids, Some(&body), None)?
                }
            }
            .withheld();
            let count = places.len();
            let title = subject.title();
            let mut effects = vec![match count {
                0 => format!("Sends the definition of {title} as it is, with more connections:"),
                1 => format!("Replaces the definition of {title}. It differs in 1 place:"),
                _ => format!("Replaces the definition of {title}. It differs in {count} places:"),
            }];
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
            for name in added {
                effects.push(format!("adds the connection reference {}", in_a_path(name)));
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
            for name in connections.iter().flat_map(|one| &one.unclear) {
                warnings.push(format!(
                "it is not clear which step uses the connection reference {name}, and the service \
                 takes away one that no step uses"
            ));
            }
            if others {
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
            let wanted = Wanted {
                content: wanted.clone(),
                references: connections.and_then(|one| one.all).map(bare),
            };
            let plan = WritePlan::new(&session, input);
            Ok(Planned::Change(Box::new(plan), (subject, wanted)))
        };
    let folder = args.backup_dir.clone();
    let of = tenant.clone();
    let keep =
        |env: &mut Env, before: &(Subject, Wanted)| save_copy(env, &before.0, of, folder).map(Some);
    let look = async |(before, wanted): &(Subject, Wanted), answer: &Answer| {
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
            Ok(content) if content == wanted.content && now.e_tag != before.e_tag => {
                Found::AsIntended
            }
            Ok(_) => Found::SomethingElse { ours: false },
            Err(error) => unreadable(error),
        }
    };
    safety::run(env, options, &session, approval, plan, keep, look).await
}
