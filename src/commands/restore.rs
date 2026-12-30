//! `paflow admin flow restore`: brings back a deleted flow (`docs/SPEC.md`
//! section 7.3).
//!
//! The service does this only for a flow without a row in Dataverse, and brings
//! it back turned off, also one that was on (Observed 2026-12-29).

use crate::admin::{self, Gone};
use crate::capability::Need;
use crate::cli::Outcome;
use crate::commands::flow::{need_to_change, ChangeArgs};
use crate::commands::{Options, Session};
use crate::env::Env;
use crate::error::{PaflowError, Result};
use crate::flow::{Flow, Place, State, Surface};
use crate::ids::{EnvironmentRef, FlowRef};
use crate::routes::{WriteRequest, ADMIN_RESTORE_FLOW};
use crate::safety::{self, Answer, Consequence, Found, PlanInput, Planned, WritePlan};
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
        let environment = place.environment(Surface::Service)?.id.as_str().to_owned();
        let cloud = session.transport.cloud();
        let ids = [environment.as_str(), id.as_str()];
        let resource = Resource::FlowService;
        let request = WriteRequest::new(cloud, &ADMIN_RESTORE_FLOW, resource, &ids, None, None)?;
        let creator = flow.creator_in_entra.as_ref();
        let target = [
            ("environment", Some(environment.clone())),
            ("flow", Some(id.clone())),
            ("name", flow.name.clone()),
            ("creator", creator.map(|id| id.as_str().to_owned())),
            ("state", Some(flow.state.as_str().to_owned())),
            ("last changed", flow.modified.clone()),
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
                "whoever owned the flow and may turn it on has it again".to_owned(),
                "paflow cannot turn it on. Somebody who may edit the flow does that in Power \
                 Automate"
                    .to_owned(),
            ],
            consequence: Consequence::Reversible,
        };
        let plan = WritePlan::new(&session, input);
        Ok(Planned::Change(Box::new(plan), Before { place, id }))
    };
    let keep = |_: &mut Env, _: &Before| Ok(None);
    let look = async |before: &Before, _: &Answer| {
        // By itself, a deleted flow is not found.
        match admin::one(&session, &before.place, &before.id).await {
            Ok((flow, _)) => match flow.state {
                State::Off => Found::AsIntended,
                State::Deleted => Found::AsBefore,
                _ => Found::SomethingElse { ours: false },
            },
            Err(error) if error.api().map(|refusal| refusal.status) == Some(404) => Found::AsBefore,
            Err(error) => Found::Unreadable(error.to_string()),
        }
    };
    safety::run(env, options, &session, approval, plan, keep, look).await
}
