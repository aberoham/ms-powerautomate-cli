//! The commands, one file for each noun, and what they share.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use crate::cli::Outcome;
use crate::config::Config;
use crate::credential::{Credential, StoredTokens};
use crate::env::Env;
use crate::error::{PaflowError, Result};
use crate::http::{HttpClient, Settings, Transport};
use crate::output::{sanitize, Completeness, OutputFormat, OutputOptions};
use crate::token::TokenProvider;

pub mod auth;

/// The global options a command reads, once flags and variables are joined.
#[derive(Debug, Clone)]
pub struct Options {
    pub output: OutputOptions,
    pub account: Option<String>,
    pub timeout: Duration,
    pub no_input: bool,
    pub ca_bundle: Option<PathBuf>,
}

impl Options {
    pub fn settings(&self, env: &Env) -> Settings {
        Settings {
            cloud: &crate::cloud::PUBLIC,
            timeout: self.timeout,
            host_map: env.host_map.clone(),
        }
    }

    pub fn client(&self) -> Result<HttpClient> {
        HttpClient::new(self.ca_bundle.as_deref())
    }

    pub fn transport(
        &self,
        env: &Env,
        http: HttpClient,
        tokens: Arc<dyn TokenProvider>,
    ) -> Transport {
        Transport::new(
            http,
            self.settings(env),
            tokens,
            env.redactor.clone(),
            env.clock.clone(),
            env.exchanges.clone(),
        )
    }
}

pub fn load_config(env: &mut Env) -> Result<(PathBuf, Config)> {
    let dir = crate::config::config_dir(env.config_dir.as_deref())?;
    let config = Config::load(&dir, &mut env.stderr)?;
    Ok((dir, config))
}

/// The stored sign-in of the chosen account.
pub fn stored(env: &mut Env, options: &Options) -> Result<Credential> {
    let (_, config) = load_config(env)?;
    let (name, account) = config.account(options.account.as_deref())?;
    account.check_store(env.credentials.name())?;
    let credential = Credential::load(
        env.credentials.as_ref(),
        &account.store_key(),
        &env.redactor,
    )?;
    let credential = credential.ok_or_else(|| {
        PaflowError::message(format!(
            "no sign-in is saved for {name} in {}; run 'paflow auth login' again",
            env.credentials.kind()
        ))
    })?;
    // Before its refresh token could be sent to another cloud's authority.
    if credential.cloud != crate::cloud::PUBLIC.name {
        return Err(PaflowError::message(
            "this sign-in is for a cloud that this version does not know",
        ));
    }
    Ok(credential)
}

pub async fn locked(env: &Env) -> Result<Option<crate::secrets::CredentialLock>> {
    match &env.state_lock {
        Some(lock) => lock.take().await.map(Some),
        None => Ok(None),
    }
}

/// The tokens of a stored sign-in.
pub fn tokens(env: &Env, options: &Options, credential: Credential) -> Result<StoredTokens> {
    let settings = options.settings(env);
    let cloud = settings.cloud;
    let identity = crate::auth::IdentityClient::new(
        options.client()?,
        settings,
        credential.client_id.clone(),
        credential.tenant_id.clone(),
        env.redactor.clone(),
        env.clock.clone(),
    );
    Ok(StoredTokens::new(identity, cloud, env, credential))
}

/// Ends a command that read no list: `results` as JSON, or `lines` as text.
/// A line is a name and a value, which `--plain` separates by a tab.
pub fn finish(
    env: &mut Env,
    options: &Options,
    results: &Value,
    lines: &[(String, String)],
) -> Result<Outcome> {
    if options.output.format == OutputFormat::Json {
        let count = results.as_array().map_or(1, Vec::len);
        let document = options
            .output
            .document(results, count, &Completeness::local())?;
        return Ok(Outcome::finished(0, Some(document)));
    }
    let plain = options.output.format == OutputFormat::Plain;
    let width = lines
        .iter()
        .map(|(name, _)| name.chars().count())
        .max()
        .unwrap_or(0);
    for (name, value) in lines {
        let (name, value) = (sanitize(name), sanitize(value));
        match plain {
            true => writeln!(env.stdout, "{name}\t{value}")?,
            false => writeln!(env.stdout, "{name:width$}  {value}")?,
        }
    }
    Ok(Outcome::finished(0, None))
}
