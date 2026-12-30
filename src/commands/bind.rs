//! `paflow connref bind` and `paflow admin connref bind`: point a connection
//! reference at another connection (`docs/SPEC.md` section 7.3).
//!
//! Every flow that uses the reference then works with that connection, so with
//! the account that it signs in with. The plan names the flows and the
//! connection.

use clap::Args;
use serde_json::json;

use crate::capability::Need;
use crate::cli::Outcome;
use crate::commands::flow::ENVIRONMENTS;
use crate::commands::variable::Users;
use crate::commands::{Options, Session, Target};
use crate::connection::{self, Connection};
use crate::credential::ResourceName;
use crate::env::Env;
use crate::error::{PaflowError, Result};
use crate::flow::Place;
use crate::ids::{EnvironmentRef, Guid};
use crate::routes::{WriteRequest, BIND_REFERENCE};
use crate::safety::{self, Answer, Approval, Consequence, Found, PlanInput, Planned, WritePlan};
use crate::solution::Organisation;
use crate::token::Resource;

#[derive(Debug, Clone, Args)]
pub struct BindArgs {
    #[arg(
        num_args = 1..=2,
        required = true,
        value_names = ["ENVIRONMENT", "REFERENCE"],
        help = "The environment, which no default stands in for, and the connection reference by \
                its name in 'connref list'"
    )]
    target: Vec<String>,
    #[arg(
        long,
        value_name = "ID",
        help = "The connection, by its id in 'connection list'. It has to be one that you have"
    )]
    connection: String,
    #[command(flatten)]
    approval: Approval,
}

fn refused(why: impl Into<String>) -> PaflowError {
    PaflowError::NotSent(why.into())
}

impl BindArgs {
    fn read(&self, target: Target) -> Result<(EnvironmentRef, &str)> {
        let (environment, name) = match &self.target[..] {
            [environment, name] => (Some(environment.as_str()), name.as_str()),
            words => (None, words.last().map_or("", String::as_str)),
        };
        if name.trim().is_empty() || self.connection.trim().is_empty() {
            return Err(PaflowError::message(
                "name a connection reference and a connection",
            ));
        }
        let place = target.typed(environment)?;
        // Connections are in another service, which knows no organisation.
        if let EnvironmentRef::Organisation(_) = place {
            return Err(refused(
                "a connection is looked up by its environment, so name that and not org:<host>",
            ));
        }
        Ok((place, name))
    }

    pub fn need(&self, target: Target, administrator: bool) -> Result<Need> {
        self.read(target)?;
        Ok(match administrator {
            true => Need::AdminChange(&[
                ENVIRONMENTS,
                &[ResourceName::PowerPlatformApi],
                &[ResourceName::Dataverse],
            ]),
            false => Need::Change(&[
                ENVIRONMENTS,
                &[ResourceName::PowerPlatformApi],
                &[ResourceName::Dataverse],
            ]),
        })
    }
}

/// The one connection of that id among those that this account has.
async fn connection(session: &Session, place: &Place, wanted: &str) -> Result<Connection> {
    let all = connection::list(session, place).await?;
    // What is missing could speak of this connection too.
    if !all.outcome.complete {
        return Err(refused(
            "the list of your connections did not come whole and in one way. Try again",
        ));
    }
    let same = |one: &Connection| one.id.eq_ignore_ascii_case(wanted);
    let mut found = all.rows.into_iter().filter(same);
    match (found.next(), found.next()) {
        (Some(one), None) => Ok(one),
        (Some(_), Some(_)) => Err(refused("the service told of that connection twice")),
        (None, _) => Err(refused(
            "you have no connection of that id in this environment. 'paflow connection list' shows \
             those that you have",
        )),
    }
}

/// `administrator` for the command that touches flows of anybody.
pub async fn bind(
    env: &mut Env,
    options: &Options,
    args: BindArgs,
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
    let plan = async || {
        let place = Place::find(&session, &target).await?;
        let bound = place.organisation(&session.transport).await?;
        let organisation = Organisation::at(&session, bound.host.clone());
        let next = connection(&session, &place, &args.connection).await?;
        let kind = organisation.reference_type().await?;
        let (first, _) = organisation.reference(name).await?;
        let uses = organisation.dependents(&first.id, kind, None).await?;
        // Last, since it is what is changed.
        let (found, tag) = organisation.reference(name).await?;
        if found.id != first.id {
            return Err(refused(
                "the reference of that name became another one meanwhile",
            ));
        }
        let is = |id: &str| id.eq_ignore_ascii_case(&next.id);
        if found.connection.as_deref().is_some_and(is) {
            return Ok(Planned::NotNeeded(format!(
                "\"{}\" is bound to this connection already",
                found.name
            )));
        }
        if found.bound.is_none() {
            return Err(refused(
                "Dataverse did not say what the reference is bound to",
            ));
        }
        if found.active != Some(true) {
            return Err(refused("the reference is not active"));
        }
        let connector = found.connector_name();
        let of = next.connector.as_deref().filter(|name| !name.is_empty());
        if connector.is_empty() || !of.is_some_and(|name| name.eq_ignore_ascii_case(connector)) {
            return Err(refused(format!(
                "the reference is for the connector {}, and the connection is one of {}",
                if connector.is_empty() {
                    "(not stated)"
                } else {
                    connector
                },
                of.unwrap_or("(not stated)"),
            )));
        }
        if next.health() == "not-connected" {
            return Err(refused(
                "the connection does not work. 'paflow connection list' says why",
            ));
        }
        let caller = (!administrator).then_some(&bound.user_id);
        let users = Users::read(&uses, caller)?;
        let title = next.title.clone();
        let title = title.unwrap_or_else(|| "a connection without a name".to_owned());
        let mut described = Vec::new();
        if let Some(environment) = &bound.environment {
            described.push(("environment", environment.as_str().to_owned()));
        }
        let now = found.connection.clone().filter(|id| !id.is_empty());
        let or_unknown = |text: &Option<String>| text.clone().unwrap_or("not stated".to_owned());
        described.extend([
            ("organisation", bound.organisation_id.as_str().to_owned()),
            ("reference", found.id.as_str().to_owned()),
            ("name", found.name.clone()),
            ("connector", connector.to_owned()),
            ("bound to", now.clone().unwrap_or_else(|| "none".to_owned())),
            ("connection", next.id.clone()),
            ("its name", title.clone()),
            ("made by", or_unknown(&next.owner)),
        ]);
        let mut warnings = users.warnings;
        if next.health() != "connected" {
            warnings.push("the service does not say whether the connection works".to_owned());
        }
        if !uses.flows.is_empty() || !uses.hidden.is_empty() {
            warnings.push(
                "the flows then do what they do as the account of that connection, those that are on \
                 too, and nothing here says whether that account may do it"
                    .to_owned(),
            );
        }
        if now.is_some() {
            warnings.push(
                "to go back, bind it to the connection that the plan names under 'bound to'. That \
                 works only for one that you have"
                    .to_owned(),
            );
        }
        let cloud = session.transport.cloud();
        let body = json!({ "connectionid": next.id });
        let request = WriteRequest::new(
            cloud,
            &BIND_REFERENCE,
            Resource::Dataverse(bound.host.clone()),
            &[found.id.as_str()],
            Some(&body),
            Some(tag.clone()),
        )?;
        // A connection can be signed in anew as somebody else and keep the rest.
        if next.changed.is_none() {
            return Err(refused(
                "the service did not say when that connection was last changed",
            ));
        }
        let state = json!([
            found.document(),
            tag,
            next.connector,
            next.statuses,
            next.owner,
            next.changed
        ]);
        let input = PlanInput {
            command: match administrator {
                true => "admin connref bind",
                false => "connref bind",
            },
            request,
            target: described,
            fingerprint: safety::digest(&[
                state.to_string().as_bytes(),
                users.fingerprint.as_bytes(),
            ]),
            effects: vec![
                format!(
                    "Binds the connection reference \"{}\" to the connection \"{title}\".",
                    found.name
                ),
                users.sentence,
            ],
            warnings,
            consequence: Consequence::of_shared(
                found.id.as_str(),
                "the start of the reference's id",
            )?,
            saved_definition: None,
        };
        let plan = WritePlan::new(&session, input);
        let before: (Place, Guid, Option<String>, String, String) =
            (place, found.id, found.connection, tag, next.id);
        Ok(Planned::Change(Box::new(plan), before))
    };
    // The plan and the result name the connection that it was bound to, and
    // there is no more to it.
    let keep = |_: &mut Env, _: &_| Ok(None);
    let look = async |before: &(Place, Guid, Option<String>, String, String), _: &Answer| {
        let (place, id, was, old_tag, wanted) = before;
        let read = async {
            let organisation = Organisation::of(&session, place).await?;
            organisation.reference(name).await
        };
        let (now, tag) = match read.await {
            Ok(now) => now,
            Err(error) => return Found::Unreadable(error.to_string()),
        };
        if now.bound.is_none() {
            return Found::Unreadable(
                "Dataverse did not say what the reference is bound to".to_owned(),
            );
        }
        let moved = tag != *old_tag;
        let bound = now.connection.as_deref();
        match bound.is_some_and(|bound| bound.eq_ignore_ascii_case(wanted)) {
            _ if now.id != *id => Found::SomethingElse { ours: false },
            true if moved => Found::AsIntended,
            _ if !moved && now.connection == *was => Found::AsBefore,
            _ => Found::SomethingElse { ours: false },
        }
    };
    safety::run(env, options, &session, approval, plan, keep, look).await
}
