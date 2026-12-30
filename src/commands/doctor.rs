//! `paflow doctor`: what this sign-in can do, and how that is known
//! (`docs/SPEC.md` section 6.3). It reads and never writes.

use clap::Args;
use serde_json::{json, Value};

use crate::admin;
use crate::capability::{Need, Seen, Status};
use crate::cli::Outcome;
use crate::commands::{default_environment, finish_table, Options, Session, Table};
use crate::credential::{Credential, ResourceName, State};
use crate::env::Env;
use crate::environment::{self, Database, OrgBinding, Source};
use crate::error::{PaflowError, Result};
use crate::flow::{self, Place, Surface};
use crate::ids::{EnvironmentRef, FlowRef, RunId};
use crate::output::Completeness;
use crate::probe::{Finding, Probe};

#[derive(Debug, Clone, Args)]
pub struct DoctorArgs {
    #[arg(
        long = "for",
        value_name = "COMMAND",
        help = "Check one command, given in quotes as you would type it, without running it"
    )]
    pub command: Option<String>,
    #[arg(
        long,
        value_enum,
        conflicts_with = "command",
        help = "Read one fixed set of things in an environment and print the shape of the answers, \
                with no name, id or count of yours in it"
    )]
    pub probe: Option<Probe>,
    #[arg(
        long,
        requires = "probe",
        help = "The flow that a probe looks at, named as in 'flow get'"
    )]
    pub flow: Option<String>,
    #[arg(
        long,
        requires = "probe",
        help = "The run that a probe looks at, by its id from 'run list'"
    )]
    pub run: Option<String>,
}

struct Check {
    section: &'static str,
    check: String,
    status: Status,
    evidence: String,
}

#[derive(Default)]
struct Report(Vec<Check>);

impl Report {
    fn add(
        &mut self,
        section: &'static str,
        check: impl Into<String>,
        (status, evidence): (Status, String),
    ) {
        self.0.push(Check {
            section,
            check: check.into(),
            status,
            evidence,
        });
    }
}

/// What a failed read shows. A refusal is an answer. A timeout, a busy
/// service or a lookup that broke is not.
fn verdict(error: &PaflowError) -> (Status, String) {
    let refused = matches!(
        error,
        PaflowError::SignInNeeded { .. }
            | PaflowError::NoDataverse
            | PaflowError::EnvironmentNotFound(_)
    ) || error
        .api()
        .is_some_and(|api| matches!(api.status, 401 | 403))
        || error
            .oauth()
            .and_then(|_| State::from_refusal(error))
            .is_some();
    let status = if refused {
        Status::Missing
    } else {
        Status::Unknown
    };
    (status, error.to_string())
}

pub async fn run(
    env: &mut Env,
    options: &Options,
    credential: Credential,
    args: DoctorArgs,
    commands: &[(String, Need)],
    asked: Option<Need>,
) -> Result<Outcome> {
    if let Some(which) = args.probe {
        let about = (args.flow.as_deref(), args.run.as_deref());
        return probe(env, options, credential, which, about).await;
    }
    let mut table = Table::new(options, &["SECTION", "CHECK", "STATUS", "EVIDENCE"])?;
    // The variable is a default for other commands. It does not turn the whole
    // report into one about an environment.
    let target = options
        .env
        .as_deref()
        .filter(|_| options.env_is_flag)
        .map(|text| EnvironmentRef::parse(&crate::cloud::PUBLIC, text))
        .transpose()?;
    let session = Session::of(env, options, credential)?;
    let mut report = Report::default();
    match (asked, args.command, target) {
        (Some(need), Some(command), _) => {
            report.add(
                "Commands",
                command.trim(),
                need.judge(&session.credential, &Seen::new()),
            );
        }
        (_, _, Some(EnvironmentRef::Organisation(host))) => {
            let bound = OrgBinding::direct(&session.transport, &host).await;
            report.add(
                "Dataverse",
                "organisation",
                match bound {
                    Ok(_) => (
                        Status::Have,
                        format!("{host} answered. It is not tied to an environment"),
                    ),
                    Err(error) => verdict(&error),
                },
            );
            let place = Place::organisation_alone(host);
            flows_there(&session, &place, &mut report).await;
        }
        (_, _, Some(EnvironmentRef::IdOrName(wanted))) => {
            one_environment(&session, &wanted, &mut report).await;
        }
        (_, _, None) => {
            let seen = everything(&session, &mut report).await;
            for (command, need) in commands {
                report.add("Commands", command, need.judge(&session.credential, &seen));
            }
        }
    }
    let results: Vec<Value> = report
        .0
        .iter()
        .map(|check| {
            table.push(vec![
                check.section.to_owned(),
                check.check.clone(),
                check.status.as_str().to_owned(),
                check.evidence.clone(),
            ]);
            json!({
                "section": check.section,
                "check": check.check,
                "status": check.status,
                "evidence": check.evidence,
            })
        })
        .collect();
    let title = format!(
        "{}, signed in as {}, access level {}, cloud {}. Credentials in {}",
        session.credential.account,
        match session.credential.is_application() {
            true => "an application",
            false => "a person",
        },
        session.credential.access.as_str(),
        session.credential.cloud,
        env.credentials.kind(),
    );
    let outcome = Completeness::local();
    finish_table(env, options, &title, &table, &json!(results), &outcome)
}

/// Says what a service answered, and nothing about the tenant: not even which
/// environment or account was used.
async fn probe(
    env: &mut Env,
    options: &Options,
    credential: Credential,
    which: Probe,
    (reference, run): (Option<&str>, Option<&str>),
) -> Result<Outcome> {
    let mut table = Table::new(options, &["ABOUT", "FOUND"])?;
    let default = default_environment(env, &credential)?;
    let target = options.target(default.as_deref()).place(None)?;
    let reference = reference
        .map(|text| FlowRef::parse(&crate::cloud::PUBLIC, text))
        .transpose()?;
    let run = run.map(RunId::parse).transpose()?;
    let (one_flow, one_run) = which.wants();
    if (one_flow && reference.is_none()) || (one_run && run.is_none()) {
        return Err(PaflowError::message(match one_run {
            true => "this probe looks at one run of a flow; add --flow and --run",
            false => "this probe looks at one flow; add --flow",
        }));
    }
    let session = Session::of(env, options, credential)?;
    let findings = match Place::find(&session, &target).await {
        Ok(place) => {
            crate::probe::run(&session, &place, which, reference.as_ref(), run.as_ref()).await
        }
        // Its own words can hold ids and names.
        Err(error) => vec![Finding {
            about: "the environment",
            lines: vec![crate::probe::failed(&error)],
        }],
    };
    for finding in &findings {
        for line in &finding.lines {
            table.push(vec![finding.about.to_owned(), line.clone()]);
        }
    }
    let results: Vec<Value> = findings.iter().map(Finding::document).collect();
    let outcome = Completeness::local();
    finish_table(
        env,
        options,
        "Shapes only",
        &table,
        &json!(results),
        &outcome,
    )
}

async fn everything(session: &Session, report: &mut Report) -> Seen {
    let mut seen = Seen::new();
    for source in [Source::FlowService, Source::PowerPlatformApi] {
        let name = source.name();
        let state = session.credential.state(name);
        let found = match state {
            State::Have => match environment::list(&session.transport, source, Some(1)).await {
                Ok(list) if list.rows.is_empty() && !list.outcome.reasons.is_empty() => (
                    Status::Unknown,
                    "it answered, and broke off before the first environment".to_owned(),
                ),
                Ok(list) => {
                    // Whether it answers is the question, and one row is
                    // enough for it. A count would need the whole list.
                    let what = if list.rows.is_empty() {
                        "no environment"
                    } else {
                        "environments"
                    };
                    let note = match source {
                        Source::FlowService => ". Microsoft does not support other programs here",
                        Source::PowerPlatformApi => "",
                    };
                    (Status::Have, format!("answered, and lists {what}{note}"))
                }
                Err(error) => verdict(&error),
            },
            _ => (Status::Missing, state.explanation().to_owned()),
        };
        seen.insert(name, found.0);
        report.add("Services", name.as_str(), found);
    }
    let state = session.credential.state(ResourceName::Dataverse);
    let dataverse = match state {
        State::Have if session.credential.is_application() => (
            Status::Unknown,
            "depends on the organisation: paflow doctor --env org:<host>. Each needs an application \
             user for this application, with a security role. The commands below are judged with \
             org:<host> as their target, where they take it"
                .to_owned(),
        ),
        State::Have | State::Deferred => (
            Status::Unknown,
            "depends on the environment: paflow doctor --env <environment>".to_owned(),
        ),
        _ => (Status::Missing, state.explanation().to_owned()),
    };
    report.add("Services", ResourceName::Dataverse.as_str(), dataverse);
    if session.credential.is_application() {
        report.add(
            "Services",
            "management application",
            (
                Status::Unknown,
                "not looked at. It is an application that an administrator registered with Power \
                 Platform, so that it can call the administration of the whole tenant. paflow \
                 needs none and never registers one"
                    .to_owned(),
            ),
        );
    }
    seen
}

async fn one_environment(session: &Session, wanted: &str, report: &mut Report) {
    let source = match Source::choose(&session.credential) {
        Ok(source) => source,
        Err(error) => return report.add("Environment", "record", verdict(&error)),
    };
    let found = match environment::find(&session.transport, source, wanted).await {
        Ok(found) => found,
        Err(error) => {
            report.add("Environment", "record", verdict(&error));
            return;
        }
    };
    let named = format!("{}, from {}", found.title(), source.name().as_str());
    report.add("Environment", "record", (Status::Have, named));
    let database = match &found.database {
        Database::Organisation { host, .. } => (Status::Have, host.to_string()),
        Database::None => (
            Status::Missing,
            "the record names none, so there are no solutions here".to_owned(),
        ),
        Database::Unreadable => (
            Status::Unknown,
            "the record speaks of one in a form this version does not know".to_owned(),
        ),
    };
    report.add("Dataverse", "database", database);
    if let Database::Organisation { id, .. } = &found.database {
        let bound = match OrgBinding::of(&session.transport, &found).await {
            Ok(_) => (
                Status::Have,
                match id {
                    Some(_) => "it answered this account, and is the one in the record",
                    None => "it answered this account; the record gives no id to compare",
                }
                .to_owned(),
            ),
            Err(error) => verdict(&error),
        };
        report.add("Dataverse", "organisation", bound);
    }
    flows_there(session, &Place::of(found), report).await;
}

/// Whether flows can be listed, on each service that the place has.
async fn flows_there(session: &Session, place: &Place, report: &mut Report) {
    let environment = place.environment.as_ref();
    let has_rows = environment.is_none_or(|found| found.database != Database::None);
    for (surface, section, here) in [
        (Surface::Dataverse, "Dataverse", has_rows),
        (Surface::Service, "Flow service", environment.is_some()),
    ] {
        if !here {
            continue;
        }
        let state = session.credential.state(surface.name());
        let found = match state {
            State::Have | State::Deferred => {
                match flow::answers(&session.transport, place, surface).await {
                    Ok(Some(true)) => (Status::Have, "a list was answered".to_owned()),
                    Ok(None) => (
                        Status::Unknown,
                        "it answered, and broke off before the first flow".to_owned(),
                    ),
                    // Shared flows are in another list of the flow service.
                    Ok(Some(false)) => (
                        Status::Have,
                        match surface {
                            Surface::Service => {
                                "a list of your own flows was answered, and it is empty. It can lack \
                                 flows, such as those that others share with you: see 'paflow flow \
                                 list'"
                            }
                            _ => {
                                "a list was answered, with no flow in it that this account can see"
                            }
                        }
                        .to_owned(),
                    ),
                    Err(error) => verdict(&error),
                }
            }
            _ => (Status::Missing, state.explanation().to_owned()),
        };
        report.add(section, "flows", found);
    }
    let level = session.credential.access;
    if environment.is_some() && level.reads_as_administrator() {
        let limit = Some(1);
        let list = match admin::allowed(&session.credential) {
            Ok(()) => admin::list(session, place, admin::Which::Present, limit).await,
            Err(error) => {
                let found = (Status::Missing, error.to_string());
                report.add("Flow service", "flows of everybody", found);
                return;
            }
        };
        let found = match list {
            Ok(list) if list.rows.is_empty() && !list.outcome.reasons.is_empty() => (
                Status::Unknown,
                "it answered, and broke off before the first flow".to_owned(),
            ),
            Ok(list) => (
                Status::Have,
                match list.rows.is_empty() {
                    true => "the administrators' list was answered, and it is empty".to_owned(),
                    false => "the administrators' list was answered, so administrative reads work"
                        .to_owned(),
                },
            ),
            Err(error) => verdict(&error),
        };
        report.add("Flow service", "flows of everybody", found);
    }
}
