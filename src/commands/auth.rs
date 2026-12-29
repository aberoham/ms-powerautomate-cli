//! `paflow auth …` (`docs/SPEC.md` sections 5.2 and 5.5).

use std::collections::BTreeMap;
use std::io::Write;
use std::sync::Arc;

use clap::{Args, Subcommand};
use serde_json::{json, Value};

use crate::auth::{IdentityClient, Interaction, SignedIn};
use crate::cli::Outcome;
use crate::cloud::{OrgHost, EXAMPLE_ORGANISATION};
use crate::commands::{finish, load_config, stored, tokens, Options};
use crate::config::Account;
use crate::credential::{Access, Credential, NewTokens, ResourceName, ResourceRecord, State};
use crate::env::Env;
use crate::error::{PaflowError, Result};
use crate::ids::Guid;
use crate::routes::{Request, FLOW_ENVIRONMENTS, PLATFORM_ENVIRONMENTS, WHO_AM_I};
use crate::token::Resource;

#[derive(Debug, Clone, Subcommand)]
pub enum AuthCommand {
    #[command(about = "Sign in, through an app registration of your organisation")]
    Login(LoginArgs),
    #[command(about = "Add a service to a sign-in; this may ask you to sign in again")]
    AddResource(AddArgs),
    #[command(about = "Get new tokens for every service of the sign-in, without asking you")]
    Refresh,
    #[command(about = "Show the sign-in: account, services, and when tokens expire")]
    Status,
    #[command(about = "List the accounts that are signed in")]
    List,
    #[command(about = "Choose the account that commands use without --account")]
    Default {
        #[arg(help = "The account's sign-in name")]
        account: String,
    },
    #[command(about = "Remove the saved sign-in of an account from this computer")]
    Logout,
}

#[derive(Debug, Clone, Args)]
pub struct LoginArgs {
    #[arg(long, value_name = "ID", help = "The application (client) id")]
    client_id: String,
    #[arg(long, value_name = "ID", help = "The directory (tenant) id")]
    tenant_id: String,
    #[arg(
        long,
        value_enum,
        value_delimiter = ',',
        value_name = "LIST",
        help = "The services to sign in to; all of them by default"
    )]
    resources: Vec<ResourceName>,
    #[arg(
        long,
        value_enum,
        default_value = "read",
        help = "What the tool may do"
    )]
    access: Access,
    #[arg(long, value_parser = ["public"], default_value = "public", help = "The cloud")]
    cloud: String,
    #[command(flatten)]
    how: HowArgs,
}

#[derive(Debug, Clone, Args)]
pub struct AddArgs {
    #[arg(value_enum, help = "The service")]
    name: ResourceName,
    #[command(flatten)]
    how: HowArgs,
}

#[derive(Debug, Clone, Args)]
struct HowArgs {
    #[arg(
        long,
        help = "Sign in with the browser of this computer, not with a device code"
    )]
    browser: bool,
    #[arg(
        long,
        value_name = "URL",
        help = format!("The Dataverse organisation to sign in to, such as {EXAMPLE_ORGANISATION}")
    )]
    dataverse_org: Option<String>,
}

impl HowArgs {
    fn interaction(&self, env: &Env) -> Interaction {
        match self.browser {
            true => Interaction::Browser(env.browser.clone()),
            false => Interaction::DeviceCode,
        }
    }

    fn organisation(&self) -> Result<Option<Resource>> {
        self.dataverse_org
            .as_deref()
            .map(|text| OrgHost::parse(&crate::cloud::PUBLIC, text).map(Resource::Dataverse))
            .transpose()
    }
}

pub async fn run(env: &mut Env, options: &Options, command: AuthCommand) -> Result<Outcome> {
    match command {
        AuthCommand::Login(args) => login(env, options, args).await,
        AuthCommand::AddResource(args) => add_resource(env, options, args).await,
        AuthCommand::Refresh => refresh(env, options).await,
        AuthCommand::Status => status(env, options),
        AuthCommand::List => list(env, options),
        AuthCommand::Default { account } => default(env, options, &account).await,
        AuthCommand::Logout => logout(env, options).await,
    }
}

/// The only two commands that ask a person anything (R-39).
fn may_ask(options: &Options) -> Result<()> {
    if options.no_input {
        return Err(PaflowError::message(
            "a sign-in needs a person, and --no-input was given; nothing was sent",
        ));
    }
    Ok(())
}

fn purpose(resource: &Resource) -> String {
    match resource {
        Resource::FlowService => "Power Automate".to_owned(),
        Resource::PowerPlatformApi => "the Power Platform API".to_owned(),
        Resource::Dataverse(host) => format!("Dataverse at {host}"),
    }
}

/// Whether the refusal names the service, so that the next one may still
/// work. A sign-in that was cancelled does not.
fn about_the_service(error: &PaflowError) -> Option<State> {
    State::from_refusal(error).filter(|state| *state != State::Challenged)
}

async fn login(env: &mut Env, options: &Options, args: LoginArgs) -> Result<Outcome> {
    may_ask(options)?;
    let id = |text: &str, what: &str| {
        Guid::parse(text.trim())
            .ok_or_else(|| PaflowError::message(format!("the {what} must be an id, a GUID")))
    };
    let client_id = id(&args.client_id, "client id")?;
    let tenant_id = id(&args.tenant_id, "tenant id")?;
    let organisation = args.how.organisation()?;
    let mut chosen = match args.resources.is_empty() {
        true => ResourceName::ALL.to_vec(),
        false => args.resources.clone(),
    };
    chosen.sort_unstable();
    chosen.dedup();
    let known: Vec<Resource> = chosen
        .iter()
        .filter_map(|name| match name {
            ResourceName::FlowService => Some(Resource::FlowService),
            ResourceName::PowerPlatformApi => Some(Resource::PowerPlatformApi),
            ResourceName::Dataverse => organisation.clone(),
        })
        .collect();
    if known.is_empty() {
        return Err(PaflowError::message(format!(
            "to sign in to Dataverse alone, say where: --dataverse-org {EXAMPLE_ORGANISATION}"
        )));
    }
    // Before a person does anything, so that they do not do it for nothing.
    load_config(env)?;

    let settings = options.settings(env);
    let cloud = settings.cloud;
    let http = options.client()?;
    let identity = IdentityClient::new(
        http.clone(),
        settings,
        client_id.clone(),
        tenant_id,
        env.redactor.clone(),
        env.clock.clone(),
    );
    let how = args.how.interaction(env);
    let mut refused: BTreeMap<ResourceName, ResourceRecord> = BTreeMap::new();
    let mut credential = None;
    let mut rest = known.iter();
    for resource in rest.by_ref() {
        let scopes = cloud.scopes(resource);
        match identity
            .sign_in(&how, &scopes, &purpose(resource), &mut env.stderr)
            .await
        {
            Ok(signed_in) => {
                let mut new = Credential::new(
                    cloud,
                    &signed_in.person,
                    client_id.clone(),
                    args.access,
                    signed_in.refresh_token.clone(),
                )?;
                new.accept(resource, &signed_in.answer, env.clock.now());
                credential = Some(new);
                break;
            }
            Err(error) => {
                let Some(state) = about_the_service(&error) else {
                    return Err(error);
                };
                writeln!(env.stderr, "{}: {error}", purpose(resource))?;
                let record = ResourceRecord::refused(state, &error);
                refused.insert(ResourceName::of(resource), record);
            }
        }
    }
    let Some(mut credential) = credential else {
        return Err(PaflowError::message(
            "no service could be signed in to; the reasons are above. Nothing was saved",
        ));
    };
    for resource in rest {
        let name = ResourceName::of(resource);
        if let Err(error) = join(env, &identity, &how, &mut credential, resource).await {
            // Cancelled, or failed for a reason that is not about the
            // service: saying "refused" would be wrong, so the command ends.
            let Some(state) = State::from_refusal(&error) else {
                return Err(error);
            };
            writeln!(env.stderr, "{}: {error}", purpose(resource))?;
            refused.insert(name, ResourceRecord::refused(state, &error));
        }
    }
    credential.resources.extend(refused);
    if chosen.contains(&ResourceName::Dataverse) && organisation.is_none() {
        let deferred = ResourceRecord::new(State::Deferred);
        credential
            .resources
            .insert(ResourceName::Dataverse, deferred);
    }
    for resource in &known {
        if credential.state(ResourceName::of(resource)) == State::Have {
            check(env, options, &mut credential, resource).await?;
        }
    }
    store(env, &credential).await?;
    describe(env, options, &credential)
}

/// Gets a token for one more service: silently, and if that wants consent, by
/// asking once.
async fn join(
    env: &mut Env,
    identity: &IdentityClient,
    how: &Interaction,
    credential: &mut Credential,
    resource: &Resource,
) -> Result<()> {
    let scopes = crate::cloud::PUBLIC.scopes(resource);
    let error = match identity.redeem(credential.refresh_token(), &scopes).await {
        Ok(answer) => {
            credential.accept(resource, &answer, env.clock.now());
            return Ok(());
        }
        Err(error) => error,
    };
    if !matches!(
        State::from_refusal(&error),
        Some(State::Declined | State::Challenged)
    ) {
        return Err(error);
    }
    let SignedIn { answer, person, .. } = identity
        .sign_in(how, &scopes, &purpose(resource), &mut env.stderr)
        .await?;
    if person.tenant_id != credential.tenant_id || person.oid != credential.oid {
        return Err(PaflowError::message(
            "somebody else signed in the second time. Nothing was saved; run the command again \
             and choose the same account each time",
        ));
    }
    credential.accept(resource, &answer, env.clock.now());
    Ok(())
}

/// Asks the service one harmless question with the new token. A token that is
/// refused is still a token, so this decides nothing: it is recorded.
async fn check(
    env: &Env,
    options: &Options,
    credential: &mut Credential,
    resource: &Resource,
) -> Result<()> {
    let route = match resource {
        Resource::FlowService => &FLOW_ENVIRONMENTS,
        Resource::PowerPlatformApi => &PLATFORM_ENVIRONMENTS,
        Resource::Dataverse(_) => &WHO_AM_I,
    };
    let request = Request::new(&crate::cloud::PUBLIC, route, resource.clone(), &[], &[])?;
    let tokens = Arc::new(NewTokens(credential.clone()));
    let transport = options.transport(env, options.client()?, tokens);
    let read = match transport.get(&request).await {
        Ok(_) => "permitted".to_owned(),
        Err(error) => error.metadata().0.to_owned(),
    };
    if let Some(record) = credential.resources.get_mut(&ResourceName::of(resource)) {
        record.read = Some(read);
    }
    Ok(())
}

async fn locked(env: &Env) -> Result<Option<crate::secrets::CredentialLock>> {
    match &env.state_lock {
        Some(lock) => lock.take().await.map(Some),
        None => Ok(None),
    }
}

/// Saves a sign-in. The configuration goes first and the credential last, so
/// that a credential is never left without a name. If the credential cannot be
/// saved, the configuration goes back to what it was.
async fn store(env: &mut Env, credential: &Credential) -> Result<()> {
    let _lock = locked(env).await?;
    let (dir, before) = load_config(env)?;
    let mut config = before.clone();
    let new = Account {
        cloud: credential.cloud.clone(),
        tenant_id: credential.tenant_id.clone(),
        oid: credential.oid.clone(),
        client_id: credential.client_id.clone(),
        signed_in_at: env.clock.now().to_string(),
        extra: BTreeMap::new(),
    };
    let old = config.accounts.get(&credential.account).cloned();
    if let Some(old) = &old {
        if old.tenant_id != new.tenant_id || old.oid != new.oid || old.cloud != new.cloud {
            return Err(PaflowError::message(format!(
                "{} is saved as another user or of another tenant. Nothing was saved; run 'paflow \
                 auth logout --account {}' first if that one is no longer wanted",
                credential.account, credential.account
            )));
        }
    }
    config.accounts.insert(
        credential.account.clone(),
        Account {
            extra: old.clone().map(|old| old.extra).unwrap_or_default(),
            ..new.clone()
        },
    );
    if config.default_account.is_none() {
        config.default_account = Some(credential.account.clone());
    }
    config.save(&dir, &env.redactor)?;
    if let Err(error) = credential.save(env.credentials.as_ref()) {
        return Err(match before.save(&dir, &env.redactor) {
            Ok(()) => error,
            Err(second) => error.context(format!("config.json could not be put back ({second})")),
        });
    }
    // The same person through another registration: one name, one credential.
    if let Some(old) = old.filter(|old| old.client_id != new.client_id) {
        if let Err(error) = Credential::delete(env.credentials.as_ref(), &old.store_key()) {
            writeln!(
                env.stderr,
                "warning: the sign-in through the former app registration is still saved: {error}"
            )?;
        }
    }
    Ok(())
}

async fn add_resource(env: &mut Env, options: &Options, args: AddArgs) -> Result<Outcome> {
    may_ask(options)?;
    let resource = match (args.name, args.how.organisation()?) {
        (ResourceName::FlowService, None) => Resource::FlowService,
        (ResourceName::PowerPlatformApi, None) => Resource::PowerPlatformApi,
        (ResourceName::Dataverse, Some(organisation)) => organisation,
        (ResourceName::Dataverse, None) => {
            return Err(PaflowError::message(format!(
                "say which organisation: --dataverse-org {EXAMPLE_ORGANISATION}"
            )))
        }
        (_, Some(_)) => {
            return Err(PaflowError::message(
                "--dataverse-org belongs to dataverse alone",
            ))
        }
    };
    let mut credential = stored(env, options)?;
    let identity = IdentityClient::new(
        options.client()?,
        options.settings(env),
        credential.client_id.clone(),
        credential.tenant_id.clone(),
        env.redactor.clone(),
        env.clock.clone(),
    );
    let how = args.how.interaction(env);
    join(env, &identity, &how, &mut credential, &resource).await?;
    check(env, options, &mut credential, &resource).await?;
    let lock = locked(env).await?;
    let mut newest = Credential::load(env.credentials.as_ref(), &credential.key(), &env.redactor)?
        .filter(|newest| newest.is_same_sign_in(&credential))
        .ok_or_else(|| {
            PaflowError::message("the sign-in was replaced or removed while this command ran")
        })?;
    newest.adopt(&credential, &resource);
    newest.save(env.credentials.as_ref())?;
    drop(lock);
    describe(env, options, &newest)
}

async fn refresh(env: &mut Env, options: &Options) -> Result<Outcome> {
    let credential = stored(env, options)?;
    let resources = credential.held()?;
    if resources.is_empty() {
        return Err(PaflowError::message("this sign-in has no token to renew"));
    }
    let provider = tokens(env, options, credential)?;
    // One service that refuses does not keep the others from being renewed.
    let mut failed = None;
    for resource in &resources {
        if let Err(error) = provider.refresh(resource).await {
            let error = error.context(purpose(resource));
            if let Some(earlier) = failed.replace(error) {
                writeln!(env.stderr, "{earlier}")?;
            }
        }
    }
    if let Some(error) = failed {
        return Err(error);
    }
    let credential = provider.credential().await;
    describe(env, options, &credential)
}

fn status(env: &mut Env, options: &Options) -> Result<Outcome> {
    let credential = stored(env, options)?;
    describe(env, options, &credential)
}

/// What is known about a sign-in, with no secret in it.
fn describe(env: &mut Env, options: &Options, credential: &Credential) -> Result<Outcome> {
    let (_, config) = load_config(env)?;
    let default = config.default_account.as_ref() == Some(&credential.account);
    let time = |seconds: i64| {
        jiff::Timestamp::from_second(seconds)
            .map(|time| time.to_string())
            .unwrap_or_default()
    };
    let tokens: Vec<Value> = credential
        .tokens
        .iter()
        .map(|(key, token)| {
            json!({
                "for": key,
                "expires_at": time(token.expires_at),
                "scope": token.scope,
            })
        })
        .collect();
    let results = json!({
        "account": credential.account,
        "default": default,
        "cloud": credential.cloud,
        "tenant_id": credential.tenant_id,
        "user_id": credential.oid,
        "client_id": credential.client_id,
        "access": credential.access,
        "resources": credential.resources,
        "tokens": tokens,
        "store": env.credentials.kind(),
    });
    let mut lines = vec![
        ("account".to_owned(), credential.account.clone()),
        ("default".to_owned(), default.to_string()),
        (
            "tenant".to_owned(),
            credential.tenant_id.as_str().to_owned(),
        ),
        (
            "client".to_owned(),
            credential.client_id.as_str().to_owned(),
        ),
        ("access".to_owned(), credential.access.as_str().to_owned()),
    ];
    for (name, record) in &credential.resources {
        let mut text = record.state.explanation().to_owned();
        if let Some(code) = &record.code {
            text.push_str(&format!(" ({code})"));
        }
        match record.read.as_deref() {
            None | Some("permitted") => {}
            Some(kind) => text.push_str(&format!(", but a first read failed: {kind}")),
        }
        lines.push((name.as_str().to_owned(), text));
    }
    for (key, token) in &credential.tokens {
        lines.push((
            format!("token {key}"),
            format!("until {}", time(token.expires_at)),
        ));
    }
    lines.push(("kept in".to_owned(), env.credentials.kind().to_owned()));
    finish(env, options, &results, &lines)
}

fn list(env: &mut Env, options: &Options) -> Result<Outcome> {
    let (_, config) = load_config(env)?;
    let is_default = |name: &String| config.default_account.as_ref() == Some(name);
    let rows: Vec<Value> = config
        .accounts
        .iter()
        .map(|(name, account)| {
            json!({
                "account": name,
                "default": is_default(name),
                "cloud": account.cloud,
                "tenant_id": account.tenant_id,
                "user_id": account.oid,
                "client_id": account.client_id,
                "signed_in_at": account.signed_in_at,
            })
        })
        .collect();
    let lines: Vec<(String, String)> = config
        .accounts
        .iter()
        .map(|(name, account)| {
            let mark = if is_default(name) { ", default" } else { "" };
            (
                name.clone(),
                format!("tenant {}{mark}", account.tenant_id.as_str()),
            )
        })
        .collect();
    finish(env, options, &json!(rows), &lines)
}

async fn default(env: &mut Env, options: &Options, account: &str) -> Result<Outcome> {
    let _lock = locked(env).await?;
    let (dir, mut config) = load_config(env)?;
    let name = config.account(Some(account))?.0.to_owned();
    config.default_account = Some(name.clone());
    config.save(&dir, &env.redactor)?;
    let lines = [("default".to_owned(), name.clone())];
    finish(env, options, &json!({ "default_account": name }), &lines)
}

/// The credential goes first: if it cannot be removed, the account keeps its
/// name and the command can be run again.
async fn logout(env: &mut Env, options: &Options) -> Result<Outcome> {
    let _lock = locked(env).await?;
    let (dir, mut config) = load_config(env)?;
    let (name, account) = config.account(options.account.as_deref())?;
    let (name, key) = (name.to_owned(), account.store_key());
    Credential::delete(env.credentials.as_ref(), &key)?;
    config.accounts.remove(&name);
    if config.default_account.as_ref() == Some(&name) {
        config.default_account = None;
    }
    config.save(&dir, &env.redactor)?;
    let lines = [("signed out".to_owned(), name.clone())];
    finish(env, options, &json!({ "signed_out": name }), &lines)
}
