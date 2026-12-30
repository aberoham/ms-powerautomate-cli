//! `paflow admin flow add-co-owner` and `remove-co-owner`: give one person a
//! flow of somebody else beside its owner, or take it back (`docs/SPEC.md`
//! section 7.3).
//!
//! The flow service writes the share into Dataverse itself (Observed
//! 2026-12-29), so both are read before and after. Only a flow with a row was
//! tried, and only a person whom Dataverse knows.

use clap::Args;
use serde_json::{json, Value};

use crate::capability::Need;
use crate::cli::Outcome;
use crate::commands::flow::{need_to_change, state_unknown, EnableArgs, ENVIRONMENTS, UNGUARDED};
use crate::commands::{Options, Session, Target};
use crate::connection::{self, Owner};
use crate::credential::ResourceName;
use crate::env::Env;
use crate::error::{PaflowError, Result};
use crate::flow::{Place, State, Surface};
use crate::ids::{EnvironmentRef, FlowRef, Guid, WorkflowId};
use crate::routes::{WriteRequest, ADMIN_CHANGE_PERMISSIONS};
use crate::safety::{self, Answer, Consequence, Found, PlanInput, Planned, WritePlan};
use crate::solution::Organisation;
use crate::subject::Subject;
use crate::token::Resource;

/// The role of a co-owner, in the service's words.
const CO_OWNER: &str = "CanEdit";
/// What a co-owner gets in Dataverse (Observed 2026-12-29). A share with fewer
/// rights has the same role on the flow service.
const RIGHTS: [&str; 8] = [
    "ReadAccess",
    "WriteAccess",
    "AppendAccess",
    "AppendToAccess",
    "CreateAccess",
    "DeleteAccess",
    "ShareAccess",
    "AssignAccess",
];

/// One person, by both of their ids.
struct Who {
    entra: Guid,
    there: Guid,
}

#[derive(Debug, Clone, Args)]
pub struct CoOwnerArgs {
    #[command(flatten)]
    pub enable: EnableArgs,
    #[arg(
        long,
        value_name = "ID",
        help = "The person, by the object id that Entra gives them. 'flow owners' shows it"
    )]
    user: String,
}

impl CoOwnerArgs {
    fn person(&self) -> Result<Guid> {
        Guid::parse(&self.user).ok_or_else(|| {
            PaflowError::message("--user takes the object id of a person in Entra, not a name")
        })
    }

    /// Both services, always: each is read for the other's half of a share.
    pub fn need(&self, target: Target) -> Result<Need> {
        need_to_change(&self.enable.change.read(target)?, true)?;
        self.person()?;
        Ok(Need::AdminChange(&[
            ENVIRONMENTS,
            &[ResourceName::FlowService],
            &[ResourceName::Dataverse],
        ]))
    }
}

/// What both services say of one person and one flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Has {
    Nothing,
    CoOwner,
    Owner,
    /// Something else, such as a share to read, or one that one service does not know.
    Other,
}

struct Shares {
    has: Has,
    /// Everybody else, in an order that is the same each time.
    others: Vec<String>,
    /// All of it, for the digest.
    whole: Vec<String>,
}

impl Shares {
    async fn read(session: &Session, place: &Place, row: &WorkflowId, who: &Who) -> Result<Self> {
        let flow = FlowRef::Workflow(row.clone());
        let (_, found) = connection::owners(session, place, &flow, true).await?;
        if !found.outcome.complete {
            return Err(PaflowError::NotSent(
                "the services did not say in full who has the flow. 'paflow admin flow owners' shows \
                 what is missing"
                    .to_owned(),
            ));
        }
        Ok(Self::of(&found.rows, who))
    }

    fn of(rows: &[Owner], who: &Who) -> Self {
        let is = |id: &Option<String>, known: &Guid| {
            let id = id.as_deref();
            id.is_some_and(|id| id.eq_ignore_ascii_case(known.as_str()))
        };
        // By either id: a row that has only one of the two is no plain case.
        let theirs = |row: &&Owner| is(&row.entra, &who.entra) || is(&row.dataverse, &who.there);
        let (mine, others): (Vec<&Owner>, Vec<&Owner>) = rows.iter().partition(theirs);
        let list = |rows: &[&Owner]| {
            let mut all: Vec<String> = rows.iter().map(|row| row.document().to_string()).collect();
            all.sort();
            all
        };
        let whole = |row: &Owner| {
            let same = is(&row.entra, &who.entra) && is(&row.dataverse, &who.there);
            let all = RIGHTS
                .iter()
                .all(|right| row.access.iter().any(|had| had == right));
            same && row.kind.as_deref() == Some("User") && all && row.access.len() == RIGHTS.len()
        };
        let has = match mine[..] {
            [] => Has::Nothing,
            [row] => match row.role.as_deref() {
                Some("Owner") => Has::Owner,
                Some(CO_OWNER) if whole(row) => Has::CoOwner,
                _ => Has::Other,
            },
            _ if mine.iter().any(|row| row.role.as_deref() == Some("Owner")) => Has::Owner,
            _ => Has::Other,
        };
        Self {
            has,
            others: list(&others),
            whole: list(&rows.iter().collect::<Vec<_>>()),
        }
    }
}

/// What the plan found, to look at again.
struct Before {
    place: Place,
    row: WorkflowId,
    who: Who,
    others: Vec<String>,
}

fn body(add: bool, who: &Guid) -> Value {
    let id = who.as_str();
    match add {
        true => json!({"put": [{"properties": {
            "principal": {"id": id, "type": "User"}, "roleName": CO_OWNER,
        }}]}),
        false => json!({"delete": [{"id": id}]}),
    }
}

/// `add`, or take back.
pub async fn change(
    env: &mut Env,
    options: &Options,
    args: CoOwnerArgs,
    add: bool,
) -> Result<Outcome> {
    let session = Session::open(env, options)?;
    let approval = &args.enable.change.approval;
    safety::allowed(options, &session.credential, true, approval.dry_run())?;
    args.need(options.target(None))?;
    let entra = args.person()?;
    let (target, reference): (EnvironmentRef, FlowRef) =
        args.enable.change.read(options.target(None))?;
    let refused = |why: &str| Err(PaflowError::NotSent(why.to_owned()));
    let plan = async || {
        let subject = Subject::find(&session, &target, &reference, true).await?;
        if subject.at.surface != Surface::Dataverse {
            return refused(
                "the flow has no row in Dataverse, and giving such a flow a co-owner was never tried",
            );
        }
        subject.ordinary()?;
        match subject.flow.state {
            State::On | State::Off => {}
            State::Suspended => {
                return refused(
                    "a service suspended the flow. Power Automate shows why, and that has to be \
                     dealt with first",
                )
            }
            State::Deleted | State::Unknown => return Err(state_unknown()),
        }
        let place = Place::find(&session, &target).await?;
        let row = subject.flow.workflow.clone();
        let row = row.ok_or(PaflowError::FlowNotFound)?;
        // A name can mean another environment by now.
        let environment = place.environment(Surface::Service)?.id.as_str().to_owned();
        let found = place.organisation(&session.transport).await?;
        let found = (
            Some(environment.as_str()),
            Some(found.organisation_id.as_str()),
        );
        let at = &subject.at;
        if found != (at.environment.as_deref(), at.organisation.as_deref()) {
            return refused("the environment is another one than a moment ago");
        }
        let organisation = Organisation::of(&session, &place).await?;
        let Some(person) = organisation.person(&entra).await? else {
            return refused(
                "Dataverse shows no person with that id in this environment, so the plan could not say \
                 who it is",
            );
        };
        if add && person.disabled != Some(false) {
            return refused("Dataverse does not say that this person's account is enabled there");
        }
        let name = person.name.clone();
        let Some(name) = name.filter(|name| !name.trim().is_empty()) else {
            return refused("Dataverse did not say the name of this person");
        };
        let who = Who {
            entra: entra.clone(),
            there: person.id.clone(),
        };
        // Last, because it is what the request changes.
        let shares = Shares::read(&session, &place, &row, &who).await?;
        let title = subject.title();
        match (add, shares.has) {
            (true, Has::CoOwner) => {
                return Ok(Planned::NotNeeded(format!(
                    "\"{name}\" is a co-owner of {title} already"
                )))
            }
            (false, Has::Nothing) => {
                return Ok(Planned::NotNeeded(format!(
                    "{title} is not shared with \"{name}\""
                )))
            }
            (true, Has::Nothing) | (false, Has::CoOwner) => {}
            (_, Has::Owner) => return refused("this person owns the flow"),
            (_, Has::Other) => {
                return refused(
                    "this person has the flow in another way than as a co-owner in both services. \
                     'paflow admin flow owners' shows how, and this command does not change it",
                )
            }
        }
        let mut described = subject.target();
        // The one change of a flow with a row that the flow service makes.
        described.retain(|(name, _)| *name != "changed on");
        described.push(("person", name.clone()));
        described.push(("person's id", entra.as_str().to_owned()));
        let mut warnings = Vec::new();
        match connection::named_in(subject.at.surface, subject.raw()) {
            Some(names) if names.is_empty() => described.push(("connections", "none".to_owned())),
            Some(names) => described.push(("connections", names.join(", "))),
            None if add => return refused(
                "Dataverse did not say which connections the flow uses, and a co-owner could use \
                     them",
            ),
            None => {
                warnings.push("the service did not say which connections the flow uses".to_owned())
            }
        }
        let effect = match add {
            true => {
                warnings.extend([
                    "a co-owner can read, change, turn on, share and delete the flow, and see its runs \
                     with what was in them"
                        .to_owned(),
                    "what they change runs with the connections that the flow uses".to_owned(),
                    "taking it back does not undo what they did, or whom they gave the flow to"
                        .to_owned(),
                ]);
                format!(
                    "Makes \"{name}\" a co-owner of {title}, in the flow service and in Dataverse."
                )
            }
            false => {
                warnings.extend([
                    "they keep what a team, a security role or an app gives them".to_owned(),
                    "if the flow uses a connection of theirs, nothing here says so, or whether the flow \
                     keeps working"
                        .to_owned(),
                ]);
                format!("Takes {title} from its co-owner \"{name}\", in the flow service and in Dataverse.")
            }
        };
        warnings.push(UNGUARDED.to_owned());
        // It reads a flow by the id of the row too, and changes who has it by its
        // own alone (Observed 2026-12-30).
        let Some(own) = &subject.in_service else {
            return refused("the flow service did not say by which id it knows the flow");
        };
        // The row has that id as its `resourceid`. Without one the flow was never
        // on, and the id is that of the row.
        let resource = subject.flow.resource.as_ref().map(Guid::as_str);
        let expected = resource.unwrap_or(row.as_str());
        if !expected.eq_ignore_ascii_case(own.as_str()) {
            return refused(
                "the flow service knows the flow by an id that its row in Dataverse does not have, so it \
                 is not certain that they are the same flow",
            );
        }
        let ids = [environment.as_str(), own.as_str()];
        let request = WriteRequest::new(
            session.transport.cloud(),
            &ADMIN_CHANGE_PERMISSIONS,
            Resource::FlowService,
            &ids,
            Some(&body(add, &entra)),
            None,
        )?;
        let whole = json!([shares.whole, who.there.as_str(), name]).to_string();
        let input = PlanInput {
            command: match add {
                true => "admin flow add-co-owner",
                false => "admin flow remove-co-owner",
            },
            request,
            target: described,
            fingerprint: safety::digest(&[subject.fingerprint.as_bytes(), whole.as_bytes()]),
            effects: vec![effect],
            warnings,
            consequence: Consequence::of_flow(&subject.at.id, !args.enable.accept_unconditional)?,
            saved_definition: None,
        };
        let before = Before {
            place,
            row,
            who,
            others: shares.others,
        };
        let plan = WritePlan::new(&session, input);
        Ok(Planned::Change(Box::new(plan), before))
    };
    let keep = |_: &mut Env, _: &Before| Ok(None);
    let look = async |before: &Before, _: &Answer| {
        let now = match Shares::read(&session, &before.place, &before.row, &before.who).await {
            Ok(now) => now,
            Err(error) => return Found::Unreadable(error.to_string()),
        };
        // The request names one person. Whoever else came or went did so by
        // something that nobody understands yet.
        if now.others != before.others {
            return Found::SomethingElse { ours: false };
        }
        match (add, now.has) {
            (true, Has::CoOwner) | (false, Has::Nothing) => Found::AsIntended,
            (true, Has::Nothing) | (false, Has::CoOwner) => Found::AsBefore,
            // One service can know it before the other does.
            (_, Has::Other) => Found::Halfway,
            (_, Has::Owner) => Found::SomethingElse { ours: false },
        }
    };
    safety::run(env, options, &session, approval, plan, keep, look).await
}
