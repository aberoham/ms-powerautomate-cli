//! `paflow env …`.

use clap::{Args, Subcommand};
use serde_json::{json, Value};

use crate::capability::Need;
use crate::cli::Outcome;
use crate::commands::{
    account_of, change_config, default_environment, finish, finish_table, load_config, Options,
    Session, Table, Target,
};
use crate::env::Env;
use crate::environment::{self, Environment, Environments, Source};
use crate::error::{PaflowError, Result};

#[derive(Debug, Clone, Subcommand)]
pub enum EnvCommand {
    #[command(about = "List the environments this account can open")]
    List(ListArgs),
    #[command(about = "Show one environment, and its Dataverse organisation")]
    Get {
        #[arg(help = "Its id or exact display name; --env and the default stand in for it")]
        environment: Option<String>,
    },
    #[command(about = "Show or choose the environment that reads use when none is named")]
    Default {
        #[arg(help = "Its id or exact display name; without it, the present choice is shown")]
        environment: Option<String>,
    },
}

#[derive(Debug, Clone, Args)]
pub struct ListArgs {
    #[arg(long, value_name = "N", help = "Stop after this many",
          value_parser = clap::value_parser!(u32).range(1..))]
    limit: Option<u32>,
}

impl EnvCommand {
    pub fn need(&self, target: Target) -> Result<Need> {
        match self {
            Self::Default { .. } if target.env_is_flag => return Err(takes_no_flag()),
            Self::Default { environment: None } => return Ok(Need::Nothing),
            Self::Default {
                environment: Some(named),
            } => drop(environment::id_or_name(&crate::cloud::PUBLIC, named)?),
            Self::Get { environment } => drop(target.choose(environment.as_deref())?),
            Self::List(_) => {}
        }
        Ok(Source::NEED)
    }
}

pub async fn run(env: &mut Env, options: &Options, command: EnvCommand) -> Result<Outcome> {
    match command {
        EnvCommand::List(args) => list(env, options, args).await,
        EnvCommand::Get { environment } => get(env, options, environment).await,
        EnvCommand::Default { environment } => default(env, options, environment).await,
    }
}

fn takes_no_flag() -> PaflowError {
    PaflowError::message("'env default' takes the environment as its argument, and not --env")
}

async fn list(env: &mut Env, options: &Options, args: ListArgs) -> Result<Outcome> {
    let mut table = Table::new(
        options,
        &["NAME", "ID", "TYPE", "REGION", "STATE", "DATAVERSE"],
    )?;
    let session = Session::open(env, options)?;
    let source = Source::choose(&session.credential)?;
    let limit = args.limit.map(|limit| limit as usize);
    let Environments { rows, outcome } =
        environment::list(&session.transport, source, limit).await?;
    let shown = |text: &Option<String>| text.clone().unwrap_or_default();
    for row in &rows {
        table.push(vec![
            shown(&row.name),
            row.id.as_str().to_owned(),
            shown(&row.kind),
            shown(&row.region),
            shown(&row.state),
            row.dataverse().to_owned(),
        ]);
    }
    let results: Vec<Value> = rows.iter().map(Environment::document).collect();
    let title = format!("Environments, from {}", source.name().as_str());
    finish_table(env, options, &title, &table, &json!(results), &outcome)
}

async fn get(env: &mut Env, options: &Options, named: Option<String>) -> Result<Outcome> {
    let session = Session::open(env, options)?;
    let default = default_environment(env, &session.credential)?;
    let wanted = options
        .target(default.as_deref())
        .choose(named.as_deref())?;
    let source = Source::choose(&session.credential)?;
    let found = environment::find(&session.transport, source, &wanted).await?;
    let mut lines = vec![("id".to_owned(), found.id.as_str().to_owned())];
    for (name, value) in [
        ("name", &found.name),
        ("type", &found.kind),
        ("region", &found.region),
        ("state", &found.state),
    ] {
        if let Some(value) = value {
            lines.push((name.to_owned(), value.clone()));
        }
    }
    lines.push(("dataverse".to_owned(), found.dataverse().to_owned()));
    finish(env, options, &found.document(), &lines)
}

async fn default(env: &mut Env, options: &Options, wanted: Option<String>) -> Result<Outcome> {
    if options.env_is_flag {
        return Err(takes_no_flag());
    }
    let Some(wanted) = wanted else {
        let (_, config) = load_config(env)?;
        let (name, account) = config.account(options.account.as_deref())?;
        let id = account.default_environment.clone();
        let results = json!({ "account": name, "default_environment": id });
        let shown = id.unwrap_or_else(|| "none".to_owned());
        return finish(env, options, &results, &[("default".to_owned(), shown)]);
    };
    let wanted = environment::id_or_name(&crate::cloud::PUBLIC, &wanted)?;
    let session = Session::open(env, options)?;
    let source = Source::choose(&session.credential)?;
    // Read first, so that the id of something that is there is stored.
    let found = environment::find(&session.transport, source, &wanted).await?;
    let id = found.id.as_str().to_owned();
    let account = session.credential.account.clone();
    change_config(env, |config| {
        account_of(config, &session.credential)?.default_environment = Some(id.clone());
        Ok(())
    })
    .await?;
    let results = json!({ "account": account, "default_environment": id });
    let lines = [("default".to_owned(), format!("{} ({id})", found.title()))];
    finish(env, options, &results, &lines)
}
