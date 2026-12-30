//! `paflow run cancel`: stop one run that is going (`docs/SPEC.md` section 7.3).
//!
//! Only the flow service holds runs, so nothing is asked of Dataverse. There is
//! no route for an administrator (Observed 2026-12-29).

use crate::cli::Outcome;
use crate::commands::run::CancelArgs;
use crate::commands::{Options, Session};
use crate::env::Env;
use crate::error::{PaflowError, Result};
use crate::routes::{WriteRequest, CANCEL_RUN};
use crate::run::{Run, Runs, Status};
use crate::safety::{self, digest, Answer, Consequence, Found, PlanInput, Planned, WritePlan};
use crate::subject::Subject;
use crate::token::Resource;

/// The run as the plan found it, and the flow that it belongs to.
struct Before<'a> {
    runs: Runs<'a>,
    run: Run,
}

pub async fn cancel(env: &mut Env, options: &Options, args: CancelArgs) -> Result<Outcome> {
    let session = Session::open(env, options)?;
    let approval = &args.approval;
    safety::allowed(options, &session.credential, false, approval.dry_run())?;
    let (target, reference, wanted, _) = args.read(options.target(None))?;
    let plan = async || {
        // By the rules of every change: whose flow it is, and that the reads
        // agree on which one is meant.
        let subject = Subject::find(&session, &target, &reference, false).await?;
        subject.ordinary()?;
        subject.own()?;
        let missing = |what: &str| PaflowError::NotSent(format!("the service did not say {what}"));
        let environment = subject.at.environment.as_deref();
        let environment = environment.ok_or_else(|| missing("which environment the flow is in"))?;
        // The flow service takes the id of the row as well (Observed 2026-12-29).
        let id = subject.at.id.as_str();
        let runs = Runs::at(&session, environment, id);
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
        let ids = [environment, id, run.id.as_str()];
        let cloud = session.transport.cloud();
        let resource = Resource::FlowService;
        let request = WriteRequest::new(cloud, &CANCEL_RUN, resource, &ids, None, None)?;
        let word = run.course.raw_status.clone().unwrap_or_default();
        let fields = [environment, id, run.id.as_str(), &started, &word];
        let fingerprint = digest(&fields.map(str::as_bytes));
        // Which flow it is. How the flow itself stands does not matter here.
        let mut target = subject.target();
        target.retain(|(name, _)| !["managed", "state", "changed on"].contains(name));
        target.extend([
            ("run", run.id.as_str().to_owned()),
            ("started", started),
            ("state", run.course.status.as_str().to_owned()),
        ]);
        let input = PlanInput {
            command: "run cancel",
            request,
            target,
            fingerprint,
            effects: vec![format!(
                "Cancels one run of {}. The flow stays as it is, and its other runs go on.",
                subject.title()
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
        // The service never moves the start of a run.
        Ok(now) if now.course.started != before.run.course.started => {
            Found::Unreadable("the service answered with another run".to_owned())
        }
        Ok(now) => match now.course.status {
            Status::Cancelled => Found::AsIntended,
            // From one to the other a run goes by itself.
            Status::Running | Status::Waiting => Found::AsBefore,
            Status::Unknown | Status::Suspended => {
                Found::Unreadable("the service did not say how the run stands".to_owned())
            }
            // It ended by itself first.
            _ => Found::SomethingElse { ours: false },
        },
    };
    safety::run(env, options, &session, approval, plan, keep, look).await
}
