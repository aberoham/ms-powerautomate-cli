//! `paflow flow update`: puts a saved definition in the place of the one that a
//! flow has (`docs/SPEC.md` section 7.3).
//!
//! Only a flow with a row in Dataverse. The flow service takes any version for
//! the current one (Observed 2026-12-29), so nothing there would notice somebody
//! else's change.

use std::path::PathBuf;

use clap::Args;
use serde_json::{json, Map, Value};

use crate::cli::Outcome;
use crate::commands::flow::{need_to_update, save_copy, state_unknown, ChangeArgs};
use crate::commands::saved::SavedDefinition;
use crate::commands::{Options, Session};
use crate::connection;
use crate::definition::in_a_path;
use crate::env::Env;
use crate::error::{PaflowError, Result};
use crate::flow::{State, Surface};
use crate::routes::{WriteRequest, CHANGE_WORKFLOW};
use crate::safety::{self, Answer, Consequence, Found, PlanInput, Planned, WritePlan};
use crate::subject::Subject;

/// How many of the places that change a plan names. It always says how many
/// there are.
const NAMED: usize = 40;

#[derive(Debug, Clone, Args)]
pub struct UpdateArgs {
    #[command(flatten)]
    pub change: ChangeArgs,
    #[arg(
        long,
        value_name = "FILE",
        help = "The definition to put there: a file that 'flow definition --source dataverse' \
                saved of this flow, as you changed it"
    )]
    definition: PathBuf,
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

/// The connection references of what Dataverse stores. None at all is an empty
/// list, and anything but an object is an error.
fn references(content: &Value) -> Result<Map<String, Value>> {
    match content.pointer("/properties/connectionReferences") {
        None | Some(Value::Null) => Ok(Map::new()),
        Some(Value::Object(all)) => Ok(all.clone()),
        Some(_) => Err(refused(
            "the connection references are not in a form that this version knows",
        )),
    }
}

/// An update may add a connection, and neither removes one nor points it at
/// another (section 7.2).
fn keeps_connections(now: &Value, wanted: &Value) -> Result<()> {
    let (now, wanted) = (references(now)?, references(wanted)?);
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

pub async fn update(env: &mut Env, options: &Options, args: UpdateArgs) -> Result<Outcome> {
    let session = Session::open(env, options)?;
    let approval = &args.change.approval;
    safety::allowed(options, &session.credential, false, approval.dry_run())?;
    let typed = args.change.read(options.target(None))?;
    need_to_update(&typed)?;
    let (target, reference) = typed;
    let tenant = session.credential.tenant_id.clone();
    let plan =
        async || {
            // Before the flow, so that the read of the flow stays the last one.
            let file = SavedDefinition::read(&session, &args.definition)?;
            let subject = Subject::find(&session, &target, &reference, false).await?;
            subject.ordinary()?;
            subject.own()?;
            let at = &subject.at;
            if at.surface != Surface::Dataverse {
                return Err(refused(
                    "the flow has no row in Dataverse, and the flow service does not notice when \
                 somebody else changed a flow meanwhile. Change it in Power Automate",
                ));
            }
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
            if file.saved.surface != Surface::Dataverse {
                return Err(refused(
                "the file has the definition as the flow service gives it, and Dataverse stores \
                 another form. Save it with 'paflow flow definition --source dataverse'",
            ));
            }
            let now = subject.definition(tenant.clone());
            let compared = file.saved.compare(&now);
            let compared = compared.map_err(|error| refused(error.to_string()))?;
            let wanted = file.saved.content();
            if !wanted
                .pointer("/properties/definition")
                .is_some_and(Value::is_object)
            {
                return Err(refused("the file has no definition"));
            }
            if compared.content.is_empty() {
                let title = subject.title();
                return Ok(Planned::NotNeeded(format!(
                    "{title} has this definition already"
                )));
            }
            keeps_connections(&now.content()?, wanted)?;
            let tag = subject.e_tag.clone();
            let tag = tag.ok_or_else(|| {
                refused("the service did not say which version of the flow it holds")
            })?;
            let body = json!({ "clientdata": serde_json::to_string(wanted)? });
            let cloud = session.transport.cloud();
            let resource = at.resource.clone();
            let request = WriteRequest::new(
                cloud,
                &CHANGE_WORKFLOW,
                resource,
                &[&at.id],
                Some(&body),
                Some(tag),
            )?
            .withheld();
            let count = compared.content.len();
            let mut effects = vec![format!(
                "Replaces the definition of {}. It differs in {count} {}:",
                subject.title(),
                if count == 1 { "place" } else { "places" }
            )];
            for one in compared.content.iter().take(NAMED) {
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
            let mut target = subject.target();
            // In the target, so that the digest covers it: only one of the services
            // may have said that the flow is on.
            let when = match on {
                true => "to the next run, because the flow is on",
                false => "once the flow is turned on",
            };
            target.push(("applies", when.to_owned()));
            match connection::named_in(Surface::Dataverse, &request.body) {
                Some(names) if names.is_empty() => target.push(("connections", "none".to_owned())),
                Some(names) => target.push(("connections", names.join(", "))),
                None => warnings
                    .push("the file does not say which connections the flow uses".to_owned()),
            }
            let input = PlanInput {
                command: "flow update",
                request,
                target,
                fingerprint: subject.fingerprint.clone(),
                effects,
                warnings,
                consequence: Consequence::of_flow(&at.id, false)?,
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
    let look = async |(before, wanted): &(Subject, Value), _: &Answer| {
        let unreadable = |error: PaflowError| Found::Unreadable(error.to_string());
        let now = match Subject::read(&session.transport, before.at.clone()).await {
            Ok(now) => now,
            Err(error) => return unreadable(error),
        };
        if now.fingerprint == before.fingerprint {
            return Found::AsBefore;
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
