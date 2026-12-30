//! `paflow flow enable` and `paflow admin flow enable`: turn a flow on
//! (`docs/SPEC.md` section 7.3).
//!
//! It can start work at once, so it is approved like a deletion.

use serde_json::json;

use crate::cli::Outcome;
use crate::commands::flow::{need_to_change, state_unknown, EnableArgs, UNGUARDED};
use crate::commands::{Options, Session};
use crate::connection;
use crate::env::Env;
use crate::error::{PaflowError, Result};
use crate::flow::{State, Surface};
use crate::routes::{WriteRequest, ADMIN_START_FLOW, CHANGE_WORKFLOW, START_FLOW};
use crate::safety::{self, Answer, Consequence, Found, PlanInput, Planned, WritePlan};
use crate::subject::Subject;

/// `administrator` for the command that takes a flow of anybody.
pub async fn enable(
    env: &mut Env,
    options: &Options,
    args: EnableArgs,
    administrator: bool,
) -> Result<Outcome> {
    let session = Session::open(env, options)?;
    let approval = &args.change.approval;
    safety::allowed(
        options,
        &session.credential,
        administrator,
        approval.dry_run(),
    )?;
    let (command, start) = match administrator {
        true => ("admin flow enable", &ADMIN_START_FLOW),
        false => ("flow enable", &START_FLOW),
    };
    let typed = args.change.read(options.target(None))?;
    need_to_change(&typed, administrator)?;
    let (target, reference) = typed;
    let plan = async || {
        let subject = Subject::find(&session, &target, &reference, administrator).await?;
        subject.ordinary()?;
        subject.own()?;
        match subject.flow.state {
            State::Off if subject.on_somewhere => {
                return Err(PaflowError::NotSent(
                    "the reads do not agree whether the flow is off, so it is not plainly off"
                        .to_owned(),
                ))
            }
            State::Off => {}
            State::On => {
                let title = subject.title();
                return Ok(Planned::NotNeeded(format!("{title} is on already")));
            }
            State::Suspended => {
                return Err(PaflowError::NotSent(
                    "the service suspended the flow. Power Automate shows why, and that has to be \
                     dealt with first"
                        .to_owned(),
                ))
            }
            State::Deleted | State::Unknown => return Err(state_unknown()),
        }
        let at = &subject.at;
        let cloud = session.transport.cloud();
        let resource = at.resource.clone();
        let on_service = at.surface == Surface::Service;
        let mut warnings = vec![
            "it can run at once. A flow with a schedule did when that was tried, long before its \
             next time"
                .to_owned(),
            "what its runs do is not undone by turning it off again".to_owned(),
            "that the service turns it on does not show that it works".to_owned(),
        ];
        if administrator {
            warnings.push(
                "whoever turned it off may have had a reason, and nothing here says who did or why"
                    .to_owned(),
            );
        }
        // Whoever approves has to know what the runs can reach.
        let mut target = subject.target();
        match connection::named_in(at.surface, subject.raw()) {
            Some(names) if names.is_empty() => target.push(("connections", "none".to_owned())),
            Some(names) => target.push(("connections", names.join(", "))),
            None => {
                warnings.push("the service did not say which connections the flow uses".to_owned())
            }
        }
        let request = if on_service {
            warnings.push(UNGUARDED.to_owned());
            let ids = [at.environment.as_deref().unwrap_or_default(), &at.id];
            WriteRequest::new(cloud, start, resource, &ids, None, None)?
        } else {
            let on = json!({"statecode": 1, "statuscode": 2});
            let tag = subject.e_tag.clone();
            WriteRequest::new(cloud, &CHANGE_WORKFLOW, resource, &[&at.id], Some(&on), tag)?
        };
        let input = PlanInput {
            command,
            request,
            target,
            fingerprint: subject.fingerprint.clone(),
            effects: vec![format!(
                "Turns on {}. Its triggers start runs again, and these use the flow's connections.",
                subject.title()
            )],
            warnings,
            consequence: Consequence::of_flow(&at.id, on_service && !args.accept_unconditional)?,
            saved_definition: None,
        };
        let plan = WritePlan::new(&session, input);
        Ok(Planned::Change(Box::new(plan), subject))
    };
    let keep = |_: &mut Env, _: &Subject| Ok(None);
    let look = async |before: &Subject, _: &Answer| {
        let now = match Subject::read(&session.transport, before.at.clone()).await {
            Ok(now) => now,
            Err(error) => return Found::Unreadable(error.to_string()),
        };
        // A row that was written has another version.
        let moved = before.at.surface == Surface::Service || now.e_tag != before.e_tag;
        match now.flow.state {
            State::On if moved => Found::AsIntended,
            State::Unknown => {
                Found::Unreadable("the service did not say whether the flow is on".to_owned())
            }
            _ if now.fingerprint == before.fingerprint => Found::AsBefore,
            _ => Found::SomethingElse { ours: false },
        }
    };
    safety::run(env, options, &session, approval, plan, keep, look).await
}
