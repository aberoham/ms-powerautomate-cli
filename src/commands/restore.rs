//! `paflow admin flow restore`: brings back a deleted flow (`docs/SPEC.md`
//! section 7.3).
//!
//! The service does this only for a flow without a row in Dataverse, and brings
//! it back turned off, also one that was on (Observed 2026-12-29).

use crate::admin::{self, Gone};
use crate::capability::Need;
use crate::cli::Outcome;
use crate::cloud::PUBLIC;
use crate::commands::flow::{need_to_change, ChangeArgs, UNGUARDED};
use crate::commands::{Options, Session};
use crate::env::Env;
use crate::environment::Database;
use crate::error::{PaflowError, Result};
use crate::flow::{self, Flow, Place, State, Surface};
use crate::ids::{EnvironmentRef, FlowRef, Guid};
use crate::routes::{WriteRequest, ADMIN_RESTORE_FLOW};
use crate::safety::{self, Answer, Consequence, Found, PlanInput, Planned, WritePlan};
use crate::subject::{NO_DATABASE, NO_ROW};
use crate::token::Resource;

/// Which flow was deleted, as the plan found it.
struct Before {
    place: Place,
    id: String,
}

/// What it takes. An id of a row is refused before anything is asked.
pub fn need(typed: &(EnvironmentRef, FlowRef)) -> Result<Need> {
    if let FlowRef::Workflow(_) | FlowRef::Unique(_) | FlowRef::Resource(_) = &typed.1 {
        return Err(PaflowError::NotSent(
            "that is the id of a row in Dataverse, and the service restores only a flow without one"
                .to_owned(),
        ));
    }
    need_to_change(typed, true)
}

fn title(flow: &Flow) -> String {
    match &flow.name {
        Some(name) => format!("\"{name}\""),
        None => "the flow, which has no name,".to_owned(),
    }
}

pub async fn restore(env: &mut Env, options: &Options, args: ChangeArgs) -> Result<Outcome> {
    let session = Session::open(env, options)?;
    let approval = &args.approval;
    safety::allowed(options, &session.credential, true, approval.dry_run())?;
    let typed = args.read(options.target(None))?;
    need(&typed)?;
    let (target, reference) = typed;
    let plan = async || {
        let place = Place::find(&session, &target).await?;
        let (flow, content) = match admin::deleted(&session, &place, &reference).await? {
            Gone::Deleted { flow, content } => (*flow, content),
            Gone::There(flow) => {
                return Ok(Planned::NotNeeded(format!(
                    "{} is not deleted. It is {}",
                    title(&flow),
                    flow.state.as_str()
                )))
            }
        };
        if flow.workflow.is_some() || flow.hints_at_row {
            return Err(PaflowError::NotSent(
                "the flow has a row in Dataverse, and the service restores only a flow without one"
                    .to_owned(),
            ));
        }
        let missing = |what: &str| PaflowError::NotSent(format!("the service did not say {what}"));
        let id = flow.service.as_ref().ok_or_else(|| missing("its id"))?;
        let id = id.as_str().to_owned();
        let creator = flow.creator_in_entra.as_ref();
        let creator = creator
            .ok_or_else(|| missing("who made it"))?
            .as_str()
            .to_owned();
        let modified = flow.modified.clone();
        let modified = modified.ok_or_else(|| missing("when it was last changed"))?;
        match flow.managed {
            Some(false) => {}
            Some(true) => {
                return Err(PaflowError::NotSent(
                    "the flow is managed: it came with a solution, which brings it back".to_owned(),
                ))
            }
            None => return Err(missing("whether the flow is managed")),
        }
        // Dataverse has to agree that it has no row, as before any change.
        let organisation = match &place.environment(Surface::Service)?.database {
            Database::None => None,
            Database::Organisation { .. } => {
                let guid = Guid::parse(&id)
                    .ok_or_else(|| missing("an id of the flow that Dataverse could know"))?;
                let found = place.organisation(&session.transport).await?;
                flow::has_no_row(&session.transport, found.host, &guid).await?;
                Some(found.organisation_id.as_str().to_owned())
            }
            Database::Unreadable => {
                return Err(missing("clearly whether the environment has a database"))
            }
        };
        let environment = place.environment(Surface::Service)?.id.as_str().to_owned();
        let cloud = session.transport.cloud();
        let ids = [environment.as_str(), id.as_str()];
        let resource = Resource::FlowService;
        let request = WriteRequest::new(cloud, &ADMIN_RESTORE_FLOW, resource, &ids, None, None)?;
        let evidence = match organisation {
            Some(_) => NO_ROW,
            None => NO_DATABASE,
        };
        let target = [
            ("environment", Some(environment.clone())),
            ("organisation", organisation.clone()),
            ("flow", Some(id.clone())),
            ("name", flow.name.clone()),
            ("creator", Some(creator)),
            ("state", Some(flow.state.as_str().to_owned())),
            ("last changed", Some(modified)),
            ("changed on", Some(evidence.to_owned())),
        ];
        let fingerprint = safety::digest(&[id.as_bytes(), content.to_string().as_bytes()]);
        let input = PlanInput {
            command: "admin flow restore",
            request,
            target: target
                .into_iter()
                .filter_map(|(name, value)| Some((name, value?)))
                .collect(),
            fingerprint,
            effects: vec![format!(
                "Brings back {}, turned off, as the same flow with the runs that the service still \
                 keeps.",
                title(&flow)
            )],
            warnings: vec![
                UNGUARDED.to_owned(),
                "whoever owned the flow and may turn it on has it again".to_owned(),
                "paflow cannot turn it on. Somebody who may edit the flow does that in Power \
                 Automate"
                    .to_owned(),
            ],
            consequence: Consequence::Reversible,
            saved_definition: None,
        };
        let plan = WritePlan::new(&session, input);
        Ok(Planned::Change(Box::new(plan), Before { place, id }))
    };
    let keep = |_: &mut Env, _: &Before| Ok(None);
    let look = async |before: &Before, _: &Answer| {
        let unreadable = |error: PaflowError| Found::Unreadable(error.to_string());
        let id = &before.id;
        let now = match admin::one(&session, &before.place, id).await {
            Ok((flow, _)) => flow,
            // A deleted flow is not found by itself, and neither is one that is
            // hidden. The list tells them apart.
            Err(error) if error.api().map(|refusal| refusal.status) == Some(404) => {
                let reference = match FlowRef::parse(&PUBLIC, &format!("service:{id}")) {
                    Ok(reference) => reference,
                    Err(error) => return unreadable(error),
                };
                return match admin::deleted(&session, &before.place, &reference).await {
                    Ok(Gone::Deleted { .. }) => Found::AsBefore,
                    Ok(Gone::There(_)) => Found::Unreadable(
                        "the service lists the flow and does not show it".to_owned(),
                    ),
                    Err(error) => unreadable(error),
                };
            }
            Err(error) => return unreadable(error),
        };
        // It answers to other ids of a flow than the one that was asked for.
        let same = now.service.as_ref().map(|name| name.as_str());
        if !same.is_some_and(|now| now.eq_ignore_ascii_case(id)) {
            return Found::Unreadable("the service answered with another flow".to_owned());
        }
        match now.state {
            State::Off => Found::AsIntended,
            State::Deleted => Found::AsBefore,
            State::Unknown => {
                Found::Unreadable("the service did not say whether the flow is on".to_owned())
            }
            State::On | State::Suspended => Found::SomethingElse { ours: false },
        }
    };
    safety::run(env, options, &session, approval, plan, keep, look).await
}
