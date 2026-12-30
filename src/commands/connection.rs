//! `paflow connection …`, `paflow flow connections` and `paflow flow owners`.

use std::io::Write;

use clap::{Args, Subcommand};
use serde_json::{json, Value};

use crate::capability::Need;
use crate::cli::Outcome;
use crate::commands::flow::{open_admin, open_any, OnlyFlow};
use crate::commands::solution::{open, yes, In};
use crate::commands::{default_environment, finish_table, Options, Session, Table, Target};
use crate::connection::{self, Connection, Owner, Use, Whose};
use crate::credential::ResourceName;
use crate::env::Env;
use crate::error::Result;
use crate::flow::Surface;
use crate::output::OutputFormat;
use crate::run::Rows;

#[derive(Debug, Clone, Subcommand)]
pub enum ConnectionCommand {
    #[command(
        about = "List the connections that are yours or shared with you, and whether each works"
    )]
    List(Of),
}

#[derive(Debug, Clone, Args)]
pub struct Of {
    #[arg(
        help = "The environment, by id or exact display name; --env and the default stand in for it"
    )]
    environment: Option<String>,
}

impl ConnectionCommand {
    pub fn need(&self, target: Target) -> Result<Need> {
        let Self::List(place) = self;
        // `org:<host>` has none.
        target.choose(place.environment.as_deref())?;
        Ok(Need::All(&[&[ResourceName::PowerPlatformApi]]))
    }
}

pub async fn run(env: &mut Env, options: &Options, command: ConnectionCommand) -> Result<Outcome> {
    let ConnectionCommand::List(Of { environment }) = command;
    let place = In { environment };
    let mut table = Table::new(
        options,
        &[
            "TITLE",
            "CONNECTOR",
            "HEALTH",
            "CREATED",
            "CONNECTION",
            "WHY",
        ],
    )?;
    let session = Session::open(env, options)?;
    let default = default_environment(env, &session.credential)?;
    let target = options.target(default.as_deref());
    // What cannot be asked is refused before anything is sent.
    target.choose(place.environment.as_deref())?;
    let place = open(env, options, &session, &place, Surface::Ppapi).await?;
    let Rows { rows, outcome } = connection::list(&session, &place).await?;
    // A program gets the service's order.
    let human = options.output.format == OutputFormat::Human;
    let mut sorted: Vec<&Connection> = rows.iter().collect();
    if human {
        sorted.sort_by_key(|row| {
            let health = ["not-connected", "unknown"].iter();
            let health = health.take_while(|word| **word != row.health()).count();
            (row.is_a_flow(), health)
        });
    }
    for row in sorted {
        table.push(vec![
            row.title.clone().unwrap_or_default(),
            row.connector.clone().unwrap_or_default(),
            row.health().to_owned(),
            row.created.clone().unwrap_or_default(),
            row.id.clone(),
            row.why.clone().unwrap_or_default(),
        ]);
    }
    let results: Vec<Value> = rows.iter().map(Connection::document).collect();
    if human && rows.iter().any(Connection::is_a_flow) {
        writeln!(
            env.stderr,
            "note: those of the connector shared_logicflows come last. The service lists flows as \
             connections too, and one that is not connected there does not show that the flow fails"
        )?;
    }
    let title = format!("Connections in {}", place.title());
    finish_table(env, options, &title, &table, &json!(results), &outcome)
}

pub async fn of_flow(env: &mut Env, options: &Options, args: OnlyFlow) -> Result<Outcome> {
    let mut table = Table::new(
        options,
        &[
            "KEY",
            "CONNECTOR",
            "REFERENCE",
            "USED AS",
            "BOUND",
            "HEALTH",
            "CONNECTION",
            "WHY",
        ],
    )?;
    let session = Session::open(env, options)?;
    let (place, reference) = open_any(env, options, &session, &args).await?;
    let (flow, found) = connection::of_flow(&session, &place, &reference).await?;
    for row in &found.rows {
        table.push(vec![
            row.key.clone(),
            row.connector.clone().unwrap_or_default(),
            row.reference.clone().unwrap_or_default(),
            match row.whose() {
                Some(Whose::Flow) => "the flow's".to_owned(),
                Some(Whose::Starter) => "whoever starts it".to_owned(),
                None => String::new(),
            },
            yes(row.bound),
            row.health.to_owned(),
            row.title
                .clone()
                .or(row.connection.clone())
                .unwrap_or_default(),
            row.why.clone().unwrap_or_default(),
        ]);
    }
    let results: Vec<Value> = found.rows.iter().map(Use::document).collect();
    let name = flow.name.clone().unwrap_or_else(|| flow.reference());
    let title = format!("Connections of {name} in {}", place.title());
    finish_table(
        env,
        options,
        &title,
        &table,
        &json!(results),
        &found.outcome,
    )
}

pub async fn owners(
    env: &mut Env,
    options: &Options,
    args: OnlyFlow,
    as_administrator: bool,
) -> Result<Outcome> {
    let mut table = Table::new(
        options,
        &[
            "NAME", "TYPE", "ROLE", "RIGHTS", "DISABLED", "SEEN ON", "ID",
        ],
    )?;
    let session = Session::open(env, options)?;
    let (place, reference) = match as_administrator {
        true => open_admin(env, options, &session, &args).await?,
        false => open_any(env, options, &session, &args).await?,
    };
    let (flow, found) = connection::owners(&session, &place, &reference, as_administrator).await?;
    for row in &found.rows {
        let seen: Vec<&str> = row.seen_on.iter().map(|on| on.name().as_str()).collect();
        table.push(vec![
            row.name.clone().unwrap_or_default(),
            row.kind.clone().unwrap_or_default(),
            row.role.clone().unwrap_or_default(),
            row.access.join(", "),
            yes(row.disabled),
            seen.join(", "),
            row.entra
                .clone()
                .or(row.dataverse.clone())
                .unwrap_or_default(),
        ]);
    }
    let results: Vec<Value> = found.rows.iter().map(Owner::document).collect();
    let name = flow.name.clone().unwrap_or_else(|| flow.reference());
    let title = format!("Who has {name} in {}", place.title());
    finish_table(
        env,
        options,
        &title,
        &table,
        &json!(results),
        &found.outcome,
    )
}
