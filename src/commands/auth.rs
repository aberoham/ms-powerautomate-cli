//! `paflow auth …` (`docs/SPEC.md` sections 5.2 and 5.5).

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::{Args, Subcommand};
use serde_json::{json, Value};

use crate::auth::{IdentityClient, Interaction, SignedIn, TokenAnswer};
use crate::capability::Need;
use crate::certificate::Certificate;
use crate::cli::Outcome;
use crate::cloud::{OrgHost, EXAMPLE_ORGANISATION};
use crate::commands::{
    change_config, finish, load_config, locked, stored, tokens, Options, Session, Target,
};
use crate::config::Account;
use crate::credential::{Access, Credential, NewTokens, ResourceName, ResourceRecord, State};
use crate::env::Env;
use crate::environment::{self, Database, OrgBinding, Source};
use crate::error::{PaflowError, Result};
use crate::ids::Guid;
use crate::routes::{Request, FLOW_ENVIRONMENTS, PLATFORM_ENVIRONMENTS, WHO_AM_I};
use crate::token::{Resource, SecretString};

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

fn cloud(name: &str) -> std::result::Result<String, String> {
    match name {
        "public" => Ok(name.to_owned()),
        _ => Err("only 'public' is known. Nobody has checked the addresses of other clouds".into()),
    }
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
    #[arg(
        long,
        value_name = "FILE",
        conflicts_with_all = ["browser", "resources"],
        requires = "dataverse_org",
        help = "Sign in as the application itself, to read one Dataverse organisation. The PEM file \
                holds its certificate and its private key"
    )]
    certificate: Option<PathBuf>,
    #[arg(long, value_parser = cloud, default_value = "public", help = "The cloud")]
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

impl LoginArgs {
    fn ids(&self) -> Result<(Guid, Guid)> {
        let id = |text: &str, what: &str| {
            Guid::parse(text.trim())
                .ok_or_else(|| PaflowError::message(format!("the {what} must be an id, a GUID")))
        };
        Ok((
            id(&self.client_id, "client id")?,
            id(&self.tenant_id, "tenant id")?,
        ))
    }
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

impl AuthCommand {
    pub fn need(&self, target: Target) -> Result<Need> {
        let Self::AddResource(args) = self else {
            return Ok(Need::Nothing);
        };
        args.one_organisation(target.env_is_flag)?;
        match args.named()? {
            Some(Resource::Dataverse(_)) => Ok(Need::Nothing),
            Some(_) => Ok(Need::Person),
            None => environment_named(target.env).map(|_| Source::NEED),
        }
    }
}

impl AddArgs {
    fn one_organisation(&self, env_is_flag: bool) -> Result<()> {
        if env_is_flag && self.how.dataverse_org.is_some() {
            return Err(PaflowError::message(
                "--env and --dataverse-org both name an organisation; give one of them",
            ));
        }
        Ok(())
    }

    /// The service, unless it is the Dataverse of the environment in `--env`.
    fn named(&self) -> Result<Option<Resource>> {
        match (self.name, self.how.organisation()?) {
            (ResourceName::FlowService, None) => Ok(Some(Resource::FlowService)),
            (ResourceName::PowerPlatformApi, None) => Ok(Some(Resource::PowerPlatformApi)),
            (ResourceName::Dataverse, organisation) => Ok(organisation),
            (_, Some(_)) => Err(PaflowError::message(
                "--dataverse-org belongs to dataverse alone",
            )),
        }
    }
}

/// The environment whose Dataverse is to be added.
fn environment_named(named: Option<&str>) -> Result<String> {
    let named = named.ok_or_else(|| {
        PaflowError::message(format!(
            "say which organisation: --env <environment>, or --dataverse-org {EXAMPLE_ORGANISATION}"
        ))
    })?;
    environment::id_or_name(&crate::cloud::PUBLIC, named)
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

/// Says on stderr why a service was left out.
fn tell(env: &mut Env, resource: &Resource, error: &PaflowError) -> Result<()> {
    let told = crate::redact::message_for_people(&error.to_string(), &env.redactor);
    writeln!(env.stderr, "{}: {told}", purpose(resource))?;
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
    if let Some(file) = &args.certificate {
        return login_application(env, options, &args, file).await;
    }
    if options.no_input {
        return Err(PaflowError::message(
            "a sign-in needs a person, and --no-input was given; nothing was sent",
        ));
    }
    let (client_id, tenant_id) = args.ids()?;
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
    writeln!(
        env.stderr,
        "Each service is optional: what is refused is left out and named at the end.\n\
         The access level limits what paflow does. It does not limit another program that reads \
         the saved sign-in."
    )?;
    if chosen.contains(&ResourceName::Dataverse) {
        writeln!(
            env.stderr,
            "Dataverse has no read-only permission: its token allows whatever your security roles \
             do."
        )?;
    }
    if chosen.contains(&ResourceName::FlowService) {
        warn_of_breadth(env, args.access)?;
    }
    let mut refused: BTreeMap<ResourceName, ResourceRecord> = BTreeMap::new();
    let mut credential = None;
    let mut rest = known.iter();
    for resource in rest.by_ref() {
        let scopes = cloud.scopes(resource, args.access);
        match identity
            .sign_in(&how, &scopes, &purpose(resource), &mut env.stderr)
            .await
        {
            Ok(signed_in) => {
                let asked = options
                    .account
                    .as_deref()
                    .map(|name| name.trim().to_lowercase());
                if asked.is_some_and(|name| name != signed_in.person.account) {
                    return Err(PaflowError::message(format!(
                        "{} signed in, which is not the account that --account or PAFLOW_ACCOUNT \
                         names. Nothing was saved",
                        signed_in.person.account
                    )));
                }
                let mut new = Credential::new(
                    cloud,
                    &signed_in.person,
                    client_id.clone(),
                    args.access,
                    signed_in.refresh_token.clone(),
                )?;
                new.accept(resource, &signed_in.answer, None, env.clock.now());
                credential = Some(new);
                break;
            }
            Err(error) => {
                let Some(state) = about_the_service(&error) else {
                    return Err(error);
                };
                tell(env, resource, &error)?;
                let record = ResourceRecord::refused(state, &error);
                refused.insert(ResourceName::of(resource), record);
            }
        }
    }
    let Some(mut credential) = credential else {
        let codes: Vec<String> = refused
            .iter()
            .map(|(name, record)| {
                let code = record.code.as_deref().unwrap_or("no code");
                format!("{}: {}, {code}", name.as_str(), record.state.explanation())
            })
            .collect();
        return Err(PaflowError::message(format!(
            "no service could be signed in to. {}. Nothing was saved",
            codes.join("; ")
        )));
    };
    for resource in rest {
        let name = ResourceName::of(resource);
        let joined = join(env, &identity, &how, &credential, resource, false).await;
        if let Ok(joined) = &joined {
            let now = env.clock.now();
            credential.accept(resource, &joined.answer, joined.redeemed.as_ref(), now);
        }
        if let Err(error) = joined {
            // Cancelled, or failed for a reason that is not about the
            // service: saying "refused" would be wrong, so the command ends.
            let Some(state) = State::from_refusal(&error) else {
                return Err(error);
            };
            tell(env, resource, &error)?;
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
            let read = check(env, options, &credential, resource, None).await?;
            credential.set_read(resource, read);
        }
    }
    store(env, &credential).await?;
    describe(env, options, &credential)
}

/// Signs in as the application itself. No person takes part, so a check that
/// fails saves nothing: the command can be run again at no cost.
async fn login_application(
    env: &mut Env,
    options: &Options,
    args: &LoginArgs,
    file: &Path,
) -> Result<Outcome> {
    if args.access != Access::Read {
        return Err(PaflowError::message(
            "an application only reads: --certificate goes with --access read alone",
        ));
    }
    let (client_id, tenant_id) = args.ids()?;
    let Some(Resource::Dataverse(host)) = args.how.organisation()? else {
        return Err(PaflowError::message(format!(
            "say which organisation: --dataverse-org {EXAMPLE_ORGANISATION}"
        )));
    };
    let asked = options.account.as_deref().map(str::trim);
    if asked.is_some_and(|name| !name.eq_ignore_ascii_case(client_id.as_str())) {
        return Err(PaflowError::message(
            "the account of an application is named by its client id, and --account or \
             PAFLOW_ACCOUNT names another",
        ));
    }
    // What was given could be the key itself, so it is named only once it is
    // known to be a file.
    if let Err(error) = std::fs::metadata(file) {
        return Err(PaflowError::message(format!(
            "the path of a file is needed for --certificate, and what was given could not be \
             opened: {error}"
        )));
    }
    // It is read again later, perhaps from another folder.
    let file = std::path::absolute(file)?;
    let file = file
        .to_str()
        .ok_or_else(|| PaflowError::message("the path of the certificate file is not UTF-8"))?;
    load_config(env)?;
    let settings = options.settings(env);
    let mut credential = Credential::of_application(
        settings.cloud,
        tenant_id.clone(),
        client_id.clone(),
        file.to_owned(),
    )?;
    let identity = IdentityClient::new(
        options.client()?,
        settings,
        client_id,
        tenant_id,
        env.redactor.clone(),
        env.clock.clone(),
    );
    ask_as_application(env, options, &identity, &mut credential, &host).await?;
    store(env, &credential).await?;
    describe(env, options, &credential)
}

/// Gets a token for one organisation, and asks there who is asking.
async fn ask_as_application(
    env: &Env,
    options: &Options,
    identity: &IdentityClient,
    credential: &mut Credential,
    host: &OrgHost,
) -> Result<()> {
    let resource = Resource::Dataverse(host.clone());
    let scope = crate::cloud::PUBLIC.application_scope(host);
    let file = credential
        .certificate()
        .ok_or_else(|| PaflowError::message("internal error: this sign-in has no certificate"))?;
    let answer = identity.redeem_certificate(file, &scope).await?;
    credential.accept(&resource, &answer, None, env.clock.now());
    let tokens = Arc::new(NewTokens(credential.clone()));
    let transport = options.transport(env, options.client()?, tokens);
    OrgBinding::direct(&transport, host)
        .await
        .map_err(|error| match error.api().map(|refusal| refusal.status) {
            Some(401 | 403) => error.context(format!(
                "the application signed in, and Dataverse at {host} does not let it in. Its \
                 environment needs an application user for this client id, with a security role; an \
                 administrator makes one. Nothing was saved"
            )),
            _ => error.context(format!(
                "the application signed in, and Dataverse at {host} did not say who it is. Nothing \
                 was saved"
            )),
        })?;
    credential.set_read(&resource, "permitted".to_owned());
    Ok(())
}

fn warn_of_breadth(env: &mut Env, access: Access) -> Result<()> {
    if access.reads_as_administrator() {
        writeln!(
            env.stderr,
            "The administrative routes ask for a permission that allows everything you can do on \
             the flow service, changes too, whatever the access level."
        )?;
    }
    Ok(())
}

/// A token for one more service.
struct Joined {
    answer: TokenAnswer,
    /// The refresh token given for it. `None` when a person signed in.
    redeemed: Option<SecretString>,
}

/// Gets a token for one more service: silently, and if that wants consent, by
/// asking once.
async fn join(
    env: &mut Env,
    identity: &IdentityClient,
    how: &Interaction,
    credential: &Credential,
    resource: &Resource,
    no_input: bool,
) -> Result<Joined> {
    let scopes = crate::cloud::PUBLIC.scopes(resource, credential.asks_as());
    let redeemed = credential.refresh_token().clone();
    let error = match identity.redeem(&redeemed, &scopes).await {
        Ok(answer) => {
            return Ok(Joined {
                answer,
                redeemed: Some(redeemed),
            })
        }
        Err(error) => error,
    };
    if !matches!(
        State::from_refusal(&error),
        Some(State::Declined | State::Challenged)
    ) {
        return Err(error);
    }
    // Only here is a person needed (R-39).
    if no_input {
        return Err(error.context(
            "this needs a person to sign in, and --no-input was given. What could be done without \
             one was tried",
        ));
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
    Ok(Joined {
        answer,
        redeemed: None,
    })
}

/// Asks the service one harmless question with the new token, and returns what
/// it said. A token that is refused is still a token, so this decides nothing:
/// it is recorded.
async fn check(
    env: &mut Env,
    options: &Options,
    credential: &Credential,
    resource: &Resource,
    expected: Option<&Guid>,
) -> Result<String> {
    let route = match resource {
        Resource::FlowService => &FLOW_ENVIRONMENTS,
        Resource::PowerPlatformApi => &PLATFORM_ENVIRONMENTS,
        Resource::Dataverse(_) => &WHO_AM_I,
    };
    let request = Request::new(&crate::cloud::PUBLIC, route, resource.clone(), &[], &[])?;
    let tokens = Arc::new(NewTokens(credential.clone()));
    let transport = options.transport(env, options.client()?, tokens);
    // Either way the answer has to be one that the route gives.
    let read = match resource {
        Resource::Dataverse(_) => transport.get(&request).await.and_then(|answer| {
            let organisation = answer["OrganizationId"].as_str().and_then(Guid::parse);
            let answered = organisation
                .ok_or_else(|| PaflowError::message("the answer names no organisation"))?;
            match expected.is_none_or(|expected| *expected == answered) {
                true => Ok(()),
                false => Err(PaflowError::OtherOrganisation),
            }
        }),
        _ => transport.list(&request, None, Some(1)).await.map(drop),
    };
    let Err(error) = read else {
        return Ok("permitted".to_owned());
    };
    let told = crate::redact::message_for_people(&error.to_string(), &env.redactor);
    writeln!(env.stderr, "{}: signed in, but {told}", purpose(resource))?;
    if matches!(resource, Resource::FlowService) {
        writeln!(
            env.stderr,
            "If your tenant is in a government cloud (GCC): it signs in like any other, and this \
             version does not know its services."
        )?;
    }
    Ok(error.metadata().0.to_owned())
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
        application: credential.is_application(),
        signed_in_at: env.clock.now().to_string(),
        default_environment: None,
        store: env.credentials.name().to_owned(),
        extra: BTreeMap::new(),
    };
    // The same person under a former sign-in name is renamed.
    let former = config
        .accounts
        .iter()
        .find(|(name, account)| {
            **name != credential.account && account.store_key() == new.store_key()
        })
        .map(|(name, _)| name.clone());
    if let Some(former) = former {
        if let Some(account) = config.accounts.remove(&former) {
            account.check_store(env.credentials.name())?;
            config
                .accounts
                .entry(credential.account.clone())
                .or_insert(account);
        }
        if config.default_account.as_ref() == Some(&former) {
            config.default_account = Some(credential.account.clone());
        }
    }
    let old = config.accounts.get(&credential.account).cloned();
    if let Some(old) = &old {
        old.check_store(env.credentials.name())?;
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
        match old.clone() {
            // What the person chose stays.
            Some(old) => Account {
                client_id: new.client_id.clone(),
                signed_in_at: new.signed_in_at.clone(),
                ..old
            },
            None => new.clone(),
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
                "warning: the sign-in through the former app registration is still saved, as {} in {}: \
                 {error}. Remove that entry yourself",
                old.store_key(),
                env.credentials.kind()
            )?;
        }
    }
    Ok(())
}

/// Changes the stored credential under the lock, as it is by then.
async fn change(
    env: &Env,
    known: &Credential,
    change: impl FnOnce(&mut Credential),
) -> Result<Credential> {
    let _lock = locked(env).await?;
    let store = env.credentials.as_ref();
    let mut newest = Credential::load(store, &known.key(), &env.redactor)?
        .filter(|newest| newest.is_same_sign_in(known))
        .ok_or_else(|| {
            PaflowError::message("the sign-in was replaced or removed while this command ran")
        })?;
    change(&mut newest);
    newest.save(store)?;
    Ok(newest)
}

async fn add_resource(env: &mut Env, options: &Options, args: AddArgs) -> Result<Outcome> {
    args.one_organisation(options.env_is_flag)?;
    let mut credential = stored(env, options)?;
    let (resource, expected) = match args.named()? {
        Some(resource) => (resource, None),
        None => {
            let found = of_environment(env, options, &credential).await?;
            // Finding it may have renewed the sign-in.
            credential = change(env, &credential, |_| {}).await?;
            found
        }
    };
    let identity = IdentityClient::new(
        options.client()?,
        options.settings(env),
        credential.client_id.clone(),
        credential.tenant_id.clone(),
        env.redactor.clone(),
        env.clock.clone(),
    );
    if credential.is_application() {
        let Resource::Dataverse(host) = &resource else {
            let (name, state) = (ResourceName::of(&resource), State::PersonOnly);
            return Err(PaflowError::SignInNeeded { name, state });
        };
        let mut checked = credential.clone();
        ask_as_application(env, options, &identity, &mut checked, host).await?;
        let newest = change(env, &credential, |newest| {
            newest.take_from(checked, &resource)
        })
        .await?;
        return describe(env, options, &newest);
    }
    let how = args.how.interaction(env);
    if resource == Resource::FlowService {
        warn_of_breadth(env, credential.asks_as())?;
    }
    let joined = join(
        env,
        &identity,
        &how,
        &credential,
        &resource,
        options.no_input,
    )
    .await?;
    // Saved before anything else is asked: the old refresh token may no
    // longer be good.
    let now = env.clock.now();
    let newest = change(env, &credential, |newest| {
        newest.accept(&resource, &joined.answer, joined.redeemed.as_ref(), now);
    })
    .await?;
    let read = check(env, options, &newest, &resource, expected.as_ref()).await?;
    let is_other = read == PaflowError::OtherOrganisation.metadata().0;
    let newest = change(env, &credential, |newest| newest.set_read(&resource, read)).await?;
    if is_other {
        return Err(PaflowError::OtherOrganisation);
    }
    describe(env, options, &newest)
}

/// The organisation of the environment that `--env` names, by its record.
async fn of_environment(
    env: &Env,
    options: &Options,
    credential: &Credential,
) -> Result<(Resource, Option<Guid>)> {
    let wanted = environment_named(options.env.as_deref())?;
    let session = Session::of(env, options, credential.clone())?;
    let source = Source::choose(&session.credential)?;
    let found = environment::find(&session.transport, source, &wanted).await?;
    match found.database {
        Database::Organisation { host, id } => Ok((Resource::Dataverse(host), id)),
        Database::None => Err(PaflowError::NoDataverse),
        Database::Unreadable => Err(PaflowError::message(
            "this environment's record speaks of Dataverse in a form that this version does not know",
        )),
    }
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
                let told = crate::redact::message_for_people(&earlier.to_string(), &env.redactor);
                writeln!(env.stderr, "{told}")?;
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
    let certificate = credential.certificate().map(|file| {
        // As it is now: a new one can be put in the same file.
        let found = Certificate::read(file, &env.redactor);
        json!({
            "file": file.display().to_string(),
            "thumbprint": found.as_ref().ok().map(Certificate::thumbprint),
            "expires_at": found.as_ref().ok().map(|found| found.ends().to_string()),
            "error": found.err().map(|error| error.to_string()),
        })
    });
    let results = json!({
        "account": credential.account,
        "default": default,
        "cloud": credential.cloud,
        "tenant_id": credential.tenant_id,
        "user_id": (!credential.is_application()).then_some(&credential.oid),
        "client_id": credential.client_id,
        "certificate": certificate,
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
    for (name, title) in [
        ("file", "certificate"),
        ("thumbprint", "thumbprint"),
        ("expires_at", "certificate ends"),
        ("error", "certificate error"),
    ] {
        let value = certificate.as_ref().and_then(|found| found[name].as_str());
        if let Some(value) = value {
            lines.push((title.to_owned(), value.to_owned()));
        }
    }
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
                "user_id": (!account.application).then_some(&account.oid),
                "client_id": account.client_id,
                "application": account.application,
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
    let name = change_config(env, |config| {
        let name = config.account(Some(account))?.0.to_owned();
        config.default_account = Some(name.clone());
        Ok(name)
    })
    .await?;
    let lines = [("default".to_owned(), name.clone())];
    finish(env, options, &json!({ "default_account": name }), &lines)
}

/// The credential goes first: if it cannot be removed, the account keeps its
/// name and the command can be run again.
async fn logout(env: &mut Env, options: &Options) -> Result<Outcome> {
    let _lock = locked(env).await?;
    let (dir, mut config) = load_config(env)?;
    let (name, account) = config.account(options.account.as_deref())?;
    account.check_store(env.credentials.name())?;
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
