//! `paflow run cancel`: stop one run that is going (`docs/SPEC.md` section 7.3).
//!
//! Only the flow service holds runs, so nothing is asked of Dataverse. There is
//! no route for an administrator (Observed 2026-12-29).

use crate::cli::Outcome;
use crate::commands::run::CancelArgs;
use crate::commands::{Options, Session};
use crate::env::Env;
use crate::error::{PaflowError, Result};
use crate::flow::{self, Place, Surface};
use crate::routes::{WriteRequest, CANCEL_RUN};
use crate::run::{Run, Runs, Status};
use crate::safety::{self, digest, Answer, Consequence, Found, PlanInput, Planned, WritePlan};
use crate::subject::owner;
use crate::token::Resource;

/// The run as the plan found it, and the flow that it belongs to.
struct Before<'a> {
    runs: Runs<'a>,
    run: Run,
}

/// What does not change while a run goes on.
fn same(one: &Run, other: &Run) -> bool {
    one.course.raw_status == other.course.raw_status && one.course.started == other.course.started
}

pub async fn cancel(env: &mut Env, options: &Options, args: CancelArgs) -> Result<Outcome> {
    let session = Session::open(env, options)?;
    let approval = &args.approval;
    safety::allowed(options, &session.credential, false, approval.dry_run())?;
    let (target, reference, wanted, _) = args.read(options.target(None))?;
    let plan = async || {
        let place = Place::find(&session, &target).await?;
        let flow = flow::find(&session, &place, &reference, Some(Surface::Service)).await?;
        let missing = |what: &str| PaflowError::NotSent(format!("the service did not say {what}"));
        let owner = owner(Surface::Service, &flow).ok_or_else(|| missing("who owns the flow"))?;
        if *owner != session.credential.oid {
            return Err(PaflowError::NotSent(
                "somebody else owns the flow, and only runs of your own are cancelled".to_owned(),
            ));
        }
        let runs = Runs::of(&session, &place, &flow)?;
        let run = runs.get(&wanted).await?;
        match run.course.status {
            Status::Running | Status::Waiting => {}
            Status::Cancelled => {
                return Ok(Planned::NotNeeded(
                    "the run is cancelled already".to_owned(),
                ))
            }
            Status::Unknown | Status::Suspended => {
                return Err(missing(
                    "in words that this version knows whether the run is going",
                ))
            }
            ended => {
                return Err(PaflowError::NotSent(format!(
                    "the run has ended: {}. What it did cannot be taken back",
                    ended.as_str()
                )))
            }
        }
        let started = run.course.started.clone();
        let started = started.ok_or_else(|| missing("when the run started"))?;
        let (environment, id) = runs.at();
        let title = match &flow.name {
            Some(name) => format!("\"{name}\""),
            None => format!("the flow {id}"),
        };
        let ids = [environment, id, run.id.as_str()];
        let cloud = session.transport.cloud();
        let resource = Resource::FlowService;
        let request = WriteRequest::new(cloud, &CANCEL_RUN, resource, &ids, None, None)?;
        let word = run.course.raw_status.clone().unwrap_or_default();
        let fields = [environment, id, run.id.as_str(), &started, &word];
        let fingerprint = digest(&fields.map(str::as_bytes));
        let target = [
            ("environment", Some(environment.to_owned())),
            ("flow", Some(id.to_owned())),
            ("name", flow.name.clone()),
            ("owner", Some(owner.as_str().to_owned())),
            ("run", Some(run.id.as_str().to_owned())),
            ("started", Some(started)),
            ("state", Some(run.course.status.as_str().to_owned())),
        ];
        let input = PlanInput {
            command: "run cancel",
            request,
            target: target
                .into_iter()
                .filter_map(|(name, value)| Some((name, value?)))
                .collect(),
            fingerprint,
            effects: vec![format!(
                "Cancels one run of {title}. The flow stays as it is, and its other runs go on."
            )],
            warnings: vec![
                "what the run has done stays done, and the rest of it is not done. Nothing here \
                 lets it go on"
                    .to_owned(),
                "how far it has got is not in this plan. 'paflow run actions' shows it".to_owned(),
            ],
            consequence: Consequence::of_run(&run.id)?,
            saved_definition: None,
        };
        let plan = WritePlan::new(&session, input);
        Ok(Planned::Change(Box::new(plan), Before { runs, run }))
    };
    let keep = |_: &mut Env, _: &Before| Ok(None);
    let look = async |before: &Before, _: &Answer| match before.runs.get(&before.run.id).await {
        Err(error) => Found::Unreadable(error.to_string()),
        Ok(now) => match now.course.status {
            Status::Cancelled => Found::AsIntended,
            Status::Unknown => {
                Found::Unreadable("the service did not say how the run stands".to_owned())
            }
            _ if same(&now, &before.run) => Found::AsBefore,
            // It ended by itself first.
            _ => Found::SomethingElse { ours: false },
        },
    };
    safety::run(env, options, &session, approval, plan, keep, look).await
}
