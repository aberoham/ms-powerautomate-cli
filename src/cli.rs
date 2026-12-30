//! The command line: global options, dispatch, and the printer that turns a
//! command's `Outcome` or error into output and an exit code.
//!
//! Adapted from `ms-spo-cli` (`src/cli.rs`).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::{error::ErrorKind, Args, CommandFactory, Parser, Subcommand};
use serde_json::{json, Value};

use crate::capability::Need;
use crate::commands::admin::AdminCommand;
use crate::commands::auth::AuthCommand;
use crate::commands::connection::ConnectionCommand;
use crate::commands::doctor::DoctorArgs;
use crate::commands::env::EnvCommand;
use crate::commands::flow::FlowCommand;
use crate::commands::run::RunCommand;
use crate::commands::solution::{ConnrefCommand, EnvvarCommand, SolutionCommand};
use crate::commands::trigger::TriggerCommand;
use crate::commands::{Options, Target};
use crate::env::{Env, TOKEN_STORE};
use crate::error::{PaflowError, Result};
use crate::files::{Existing, NewFile};
use crate::http::Exchange;
use crate::output::{
    error_value, escape_invisible, sanitize, sanitize_multiline, Completeness, Document,
    OutputFormat, OutputOptions,
};
use crate::untrusted::Marker;

/// The command line. Clap never reads the process environment here: flag
/// defaults come from `Env::vars` (see `FlagDefaults`).
#[derive(Debug, Clone, Parser)]
#[command(
    name = "paflow",
    // Fixed, so usage reads `paflow` and not `paflow.exe` on Windows.
    bin_name = "paflow",
    about = "Power Automate cloud flows from the terminal",
    // `--version` and `-V` print what `paflow version` prints (version_line).
    version = VERSION,
    propagate_version = true,
    after_help = "\
Exit codes: 0 success, 1 failure, 3 a change that nobody approved, 4 finished but incomplete or \
not certain, 130 interrupted.",
    next_help_heading = "Global Options"
)]
struct Cli {
    #[command(flatten)]
    globals: GlobalArgs,
    #[command(subcommand)]
    command: Command,
}

/// The options every command takes.
#[derive(Debug, Clone, Args)]
#[command(next_help_heading = "Global Options")]
struct GlobalArgs {
    #[arg(
        long,
        global = true,
        help = "Print JSON, as {\"results\": ..., \"count\": ..., \"outcome\": ...} \
[env: PAFLOW_JSON=true]"
    )]
    json: bool,
    #[arg(
        long,
        global = true,
        help = "With --json, print the results alone; an outcome that is not plainly complete \
goes to standard error [env: PAFLOW_RESULTS_ONLY=true]"
    )]
    results_only: bool,
    #[arg(
        long,
        global = true,
        help = "Print plain text without decoration, also when PAFLOW_JSON is set \
[env: PAFLOW_PLAIN=true]"
    )]
    plain: bool,
    #[arg(
        long,
        global = true,
        value_name = "NAME",
        help = "Act as this signed-in account [env: PAFLOW_ACCOUNT]"
    )]
    account: Option<String>,
    #[arg(
        long,
        global = true,
        value_name = "ENVIRONMENT",
        help = "The environment, by id or exact display name [env: PAFLOW_ENV]"
    )]
    env: Option<String>,
    #[arg(
        long,
        global = true,
        value_name = "COLUMNS",
        help = "The columns of a table to show, separated by commas; JSON is always whole \
[env: PAFLOW_SELECT]"
    )]
    select: Option<String>,
    #[arg(
        long,
        global = true,
        help = "Never ask anything: a command that would ask fails [env: PAFLOW_NO_INPUT=true]"
    )]
    no_input: bool,
    #[arg(
        long,
        global = true,
        help = "Refuse every change in the tenant; a --dry-run still works \
[env: PAFLOW_NO_WRITE=true]"
    )]
    no_write: bool,
    #[arg(
        long,
        global = true,
        value_name = "SECONDS",
        help = "How long one request may take, 1 to 600; 60 by default [env: PAFLOW_TIMEOUT]"
    )]
    timeout: Option<String>,
    #[arg(
        long,
        global = true,
        value_name = "FILE",
        help = "Trust the certificates of this PEM file too [env: PAFLOW_CA_BUNDLE]"
    )]
    ca_bundle: Option<PathBuf>,
    #[arg(
        long,
        global = true,
        help = "Say on standard error what was asked of which service, with no address, name or \
content [env: PAFLOW_VERBOSE=true]"
    )]
    verbose: bool,
    #[arg(
        long,
        global = true,
        value_name = "DIR",
        help = "Write the same to a new file in this folder, as JSON [env: PAFLOW_TRACE]"
    )]
    trace: Option<PathBuf>,
    #[arg(
        long,
        global = true,
        help = "In JSON, put text that somebody else may have written between [UNTRUSTED:<id>] \
markers [env: PAFLOW_WRAP_UNTRUSTED=true]"
    )]
    wrap_untrusted: bool,
}

#[derive(Debug, Clone, Subcommand)]
enum Command {
    #[command(subcommand, about = "Environments")]
    Env(EnvCommand),
    #[command(subcommand, about = "Cloud flows")]
    Flow(FlowCommand),
    #[command(subcommand, about = "Runs of a flow, and what each action did")]
    Run(RunCommand),
    #[command(subcommand, about = "What starts a flow, and whether it did")]
    Trigger(TriggerCommand),
    #[command(
        subcommand,
        about = "What an administrator sees and does, on routes that ask for that role"
    )]
    Admin(AdminCommand),
    #[command(subcommand, about = "Connections to other services")]
    Connection(ConnectionCommand),
    #[command(subcommand, about = "Solutions, and the flows in them")]
    Solution(SolutionCommand),
    #[command(subcommand, about = "Connection references of solutions")]
    Connref(ConnrefCommand),
    #[command(subcommand, about = "Environment variables of solutions")]
    Envvar(EnvvarCommand),
    #[command(
        about = "Show what this sign-in can do, and how that is known; --env looks at \
one environment"
    )]
    Doctor(DoctorArgs),
    #[command(subcommand, about = "Sign in and out, and see what a sign-in covers")]
    Auth(AuthCommand),
    #[command(about = "Print the version, commit and build target")]
    Version,
}

/// Defaults for flags, from the `PAFLOW_*` variables in `Env::vars`. Each
/// accepts `true` or `1`, and `false` or `0`; an empty or unset variable is
/// `false`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct FlagDefaults {
    json: bool,
    results_only: bool,
    plain: bool,
    no_input: bool,
    no_write: bool,
    verbose: bool,
    wrap_untrusted: bool,
    account: Option<String>,
    env: Option<String>,
    select: Option<String>,
    timeout: Option<String>,
    ca_bundle: Option<PathBuf>,
    trace: Option<PathBuf>,
}

impl FlagDefaults {
    fn from_vars(vars: &BTreeMap<String, OsString>) -> std::result::Result<Self, String> {
        let flag = |name: &str| {
            variable(vars, name).ok_or_else(|| format!("{name} must be true or false (or 1 or 0)"))
        };
        let set = |name: &str| vars.get(name).filter(|value| !value.is_empty());
        let text = |name: &str| {
            set(name)
                .map(|value| {
                    let text = value.to_str().map(str::to_owned);
                    text.ok_or_else(|| format!("{name} is not text"))
                })
                .transpose()
        };
        if set(TOKEN_STORE).is_some_and(|value| value != "file" && value != "system") {
            return Err(format!("{TOKEN_STORE} must be system or file"));
        }
        Ok(Self {
            no_input: flag("PAFLOW_NO_INPUT")?,
            no_write: flag("PAFLOW_NO_WRITE")?,
            verbose: flag("PAFLOW_VERBOSE")?,
            wrap_untrusted: flag("PAFLOW_WRAP_UNTRUSTED")?,
            account: text("PAFLOW_ACCOUNT")?,
            env: text("PAFLOW_ENV")?,
            select: text("PAFLOW_SELECT")?,
            timeout: text("PAFLOW_TIMEOUT")?,
            ca_bundle: set("PAFLOW_CA_BUNDLE").map(PathBuf::from),
            trace: set("PAFLOW_TRACE").map(PathBuf::from),
            json: flag("PAFLOW_JSON")?,
            results_only: flag("PAFLOW_RESULTS_ONLY")?,
            plain: flag("PAFLOW_PLAIN")?,
        })
    }
}

/// The value of a boolean variable, or `None` when it is neither.
fn variable(vars: &BTreeMap<String, OsString>, name: &str) -> Option<bool> {
    match vars.get(name).map(|value| value.to_str()) {
        None | Some(Some("" | "false" | "0")) => Some(false),
        Some(Some("true" | "1")) => Some(true),
        Some(_) => None,
    }
}

/// `word` when it is exactly `--` and the long name of a flag of some
/// command in the tree, compared with the tree's own names.
fn known_long_flag(word: &str) -> Option<String> {
    fn walk(command: &clap::Command, word: &str) -> Option<String> {
        command
            .get_arguments()
            .filter_map(clap::Arg::get_long)
            .map(|long| format!("--{long}"))
            .find(|flag| flag == word)
            .or_else(|| {
                command
                    .get_subcommands()
                    .find_map(|subcommand| walk(subcommand, word))
            })
    }
    // Building adds Clap's own `--help` and `--version`.
    let mut tree = Cli::command();
    tree.build();
    walk(&tree, word)
}

/// What a command produced. A fatal error is an `Err` from the command, which
/// the top-level printer turns into exit 1.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub exit_code: i32,
    /// What to print as JSON; once the run has ended, what was printed,
    /// after redaction.
    pub document: Option<Document>,
}

impl Outcome {
    pub fn finished(exit_code: i32, document: Option<Document>) -> Self {
        Self {
            exit_code,
            document,
        }
    }
}

/// The tree of commands, for tests that compare documents with it.
#[doc(hidden)]
pub fn command() -> clap::Command {
    Cli::command()
}

/// Runs the process's own command line and returns its exit code.
pub async fn execute() -> i32 {
    execute_with(Env::production(), std::env::args_os())
        .await
        .exit_code
}

/// Runs one command line in-process against `env`. Everything the command
/// prints goes to `env.stdout` and `env.stderr`, through the redactor; JSON
/// is redacted as a value before it is serialised. A failure to write or
/// flush stdout makes the exit code 1.
#[doc(hidden)]
pub async fn execute_with<I, T>(env: Env, args: I) -> Outcome
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let args: Vec<OsString> = args.into_iter().map(Into::into).collect();
    drive(
        env,
        &args,
        Cli::try_parse_from(&args).map(|cli| (cli.globals.clone(), (cli.globals, cli.command))),
        async |env: &mut Env, output: &OutputOptions, (globals, command)| {
            dispatch(env, output, &globals, command).await
        },
    )
    .await
}

impl Command {
    /// What this invocation needs. A new command does not compile without an
    /// answer. What the command would refuse before it sent anything is refused
    /// here in the same words.
    fn need(&self, target: Target) -> Result<Need> {
        match self {
            Self::Env(command) => command.need(target),
            Self::Flow(command) => command.need(target),
            Self::Run(command) => command.need(target),
            Self::Trigger(command) => command.need(target),
            Self::Admin(command) => command.need(target),
            Self::Connection(command) => command.need(target),
            Self::Solution(command) => command.need(target),
            Self::Connref(command) => command.need(target),
            Self::Envvar(command) => command.need(target),
            Self::Auth(command) => command.need(target),
            Self::Doctor(args) => {
                let named = target.env.unwrap_or_default();
                let named = crate::ids::EnvironmentRef::parse(&crate::cloud::PUBLIC, named);
                let organisation = matches!(named, Ok(crate::ids::EnvironmentRef::Organisation(_)));
                Ok(args
                    .probe
                    .map_or(Need::Nothing, |probe| probe.need(organisation)))
            }
            Self::Version => Ok(Need::Nothing),
        }
    }
}

/// One line for each command that needs a service: its name, and arguments
/// that make it whole.
const SAMPLES: &[(&str, &str)] = &[
    ("env list", ""),
    ("env get", "contoso-dev"),
    ("env default", "contoso-dev"),
    ("flow list", "contoso-dev"),
    ("flow get", "contoso-dev contoso-flow"),
    (
        "flow definition",
        "contoso-dev contoso-flow --out flow.json",
    ),
    ("flow connections", "contoso-dev contoso-flow"),
    ("flow owners", "contoso-dev contoso-flow"),
    ("flow diff", "contoso-dev contoso-flow flow.json"),
    ("flow disable", "contoso-dev contoso-flow"),
    ("flow enable", "contoso-dev contoso-flow"),
    (
        "flow update",
        "contoso-dev contoso-flow --definition flow.json",
    ),
    ("flow delete", "contoso-dev contoso-flow"),
    ("run list", "contoso-dev contoso-flow"),
    ("run get", "contoso-dev contoso-flow run-1"),
    ("run actions", "contoso-dev contoso-flow run-1"),
    (
        "run content",
        "contoso-dev contoso-flow run-1 Compose --output --out output.json",
    ),
    ("run cancel", "contoso-dev contoso-flow run-1"),
    ("trigger list", "contoso-dev contoso-flow"),
    ("trigger history", "contoso-dev contoso-flow manual"),
    ("admin flow list", "contoso-dev"),
    (
        "admin flow overview",
        "contoso-dev --flow 00000000-0000-4000-8000-000000000001",
    ),
    ("admin flow get", "contoso-dev contoso-flow"),
    ("admin flow owners", "contoso-dev contoso-flow"),
    (
        "admin flow uses",
        "contoso-dev --connector shared_office365",
    ),
    ("admin flow disable", "contoso-dev contoso-flow"),
    ("admin flow enable", "contoso-dev contoso-flow"),
    ("admin flow delete", "contoso-dev contoso-flow"),
    ("admin flow restore", "contoso-dev contoso-flow"),
    (
        "admin flow add-co-owner",
        "contoso-dev contoso-flow --user 00000000-0000-4000-8000-000000000001",
    ),
    (
        "admin flow remove-co-owner",
        "contoso-dev contoso-flow --user 00000000-0000-4000-8000-000000000001",
    ),
    ("admin run list", "contoso-dev contoso-flow"),
    (
        "admin envvar set",
        "contoso-dev contoso_greeting --value-file value.txt",
    ),
    (
        "admin connref bind",
        "contoso-dev contoso_reference --connection 0123",
    ),
    ("connection list", "contoso-dev"),
    ("solution list", "contoso-dev"),
    ("solution flows", "contoso-dev contoso_core"),
    ("connref list", "contoso-dev"),
    (
        "connref bind",
        "contoso-dev contoso_reference --connection 0123",
    ),
    ("envvar list", "contoso-dev"),
    (
        "envvar set",
        "contoso-dev contoso_greeting --value-file value.txt",
    ),
];

/// The same as whole commands, for the tests that take a service away.
#[doc(hidden)]
pub fn samples() -> Vec<String> {
    let lines = SAMPLES.iter().map(|(name, rest)| format!("{name} {rest}"));
    lines.map(|line| line.trim_end().to_owned()).collect()
}

/// What a whole command needs, for the same tests.
#[doc(hidden)]
pub fn needed_by(line: &str) -> Result<Need> {
    let words = std::iter::once("paflow").chain(line.split(' '));
    let cli =
        Cli::try_parse_from(words).map_err(|error| PaflowError::message(error.to_string()))?;
    cli.command.need(Target::default())
}

/// `application` is for a sign-in that can name no environment. A command that
/// takes `org:<host>` is then judged with it, also where only `--source
/// dataverse` allows that.
fn needs(application: bool) -> Vec<(String, Need)> {
    let need = |name: &str, rest: &str| {
        let words = name.split(' ').chain(rest.split_whitespace());
        let cli = Cli::try_parse_from(std::iter::once("paflow").chain(words)).ok()?;
        Some((name.to_owned(), cli.command.need(Target::default()).ok()?))
    };
    let alone = |name: &str, rest: &str| {
        let host = crate::cloud::EXAMPLE_ORGANISATION.trim_start_matches("https://");
        let rest = rest.replacen("contoso-dev", &format!("org:{host}"), 1);
        need(name, &rest).or_else(|| need(&format!("{name} --source dataverse"), &rest))
    };
    SAMPLES
        .iter()
        .filter_map(|(name, rest)| {
            let found = application.then(|| alone(name, rest)).flatten();
            found.or_else(|| need(name, rest))
        })
        .collect()
}

/// The need of a command given as one text, which is parsed and never run.
fn need_of(text: &str, options: &Options, default: Option<&str>) -> Result<Need> {
    let mut words = split_words(text)?;
    if words.first().is_none_or(|word| word != "paflow") {
        words.insert(0, "paflow".to_owned());
    }
    // Clap's message could repeat what was typed.
    let cli = Cli::try_parse_from(words).map_err(|_| {
        PaflowError::message(
            "--for was not given a whole command of this version; see paflow --help",
        )
    })?;
    if cli.globals.account.is_some() {
        return Err(PaflowError::message(
            "give --account to doctor itself, not inside --for",
        ));
    }
    // The text is shown again, and this could be the key and not its file.
    if let Command::Auth(crate::commands::auth::AuthCommand::Login(_)) = &cli.command {
        return Err(PaflowError::message(
            "auth login needs nothing that --for could look for",
        ));
    }
    let mut target = options.target(default);
    if let Some(named) = &cli.globals.env {
        (target.env, target.env_is_flag) = (Some(named.as_str()), true);
    }
    cli.command.need(target)
}

/// Words as a shell would split them, with quotes and nothing else.
fn split_words(text: &str) -> Result<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    for character in text.chars() {
        match (quote, character) {
            (Some(open), _) if character == open => quote = None,
            (None, '\'' | '"') => {
                quote = Some(character);
                word.get_or_insert_default();
            }
            (None, _) if character.is_whitespace() => words.extend(word.take()),
            _ => word.get_or_insert_default().push(character),
        }
    }
    if quote.is_some() {
        return Err(PaflowError::message("--for has a quote that is not closed"));
    }
    words.extend(word);
    Ok(words)
}

async fn dispatch(
    env: &mut Env,
    output: &OutputOptions,
    globals: &GlobalArgs,
    command: Command,
) -> Result<Outcome> {
    // Read once already, by `drive`, which refused what cannot be read.
    let defaults = FlagDefaults::from_vars(&env.vars).map_err(PaflowError::message)?;
    let timeout = match globals.timeout.as_ref().or(defaults.timeout.as_ref()) {
        None => crate::http::DEFAULT_TIMEOUT,
        Some(text) => text
            .trim()
            .parse()
            .ok()
            .filter(|seconds| (1..=600).contains(seconds))
            .map(Duration::from_secs)
            .ok_or_else(|| {
                PaflowError::message("--timeout must be a number of seconds from 1 to 600")
            })?,
    };
    let options = Options {
        output: *output,
        account: globals.account.clone().or(defaults.account),
        env: globals.env.clone().or(defaults.env),
        env_is_flag: globals.env.is_some(),
        select: globals
            .select
            .clone()
            .or(defaults.select)
            .unwrap_or_default(),
        timeout,
        no_input: globals.no_input || defaults.no_input,
        no_write: globals.no_write || defaults.no_write,
        ca_bundle: globals.ca_bundle.clone().or(defaults.ca_bundle),
    };
    let trace = globals.trace.clone().or(defaults.trace);
    if let Some(folder) = &trace {
        // Before anything is sent, so that a wrong folder costs nothing.
        crate::files::ensure_private_dir(folder)
            .map_err(|error| error.context("the folder for --trace cannot be used"))?;
    }
    let result = match command {
        Command::Version => version(env, output),
        Command::Env(command) => crate::commands::env::run(env, &options, command).await,
        Command::Flow(command) => crate::commands::flow::run(env, &options, command).await,
        Command::Run(command) => crate::commands::run::run(env, &options, command).await,
        Command::Trigger(command) => crate::commands::trigger::run(env, &options, command).await,
        Command::Admin(command) => crate::commands::admin::run(env, &options, command).await,
        Command::Connection(command) => {
            crate::commands::connection::run(env, &options, command).await
        }
        Command::Solution(command) => {
            crate::commands::solution::solution(env, &options, command).await
        }
        Command::Connref(command) => {
            crate::commands::solution::connref(env, &options, command).await
        }
        Command::Envvar(command) => crate::commands::solution::envvar(env, &options, command).await,
        Command::Doctor(args) => {
            let credential = crate::commands::stored(env, &options)?;
            let asked = match &args.command {
                None => None,
                Some(text) => {
                    let default = crate::commands::default_environment(env, &credential)?;
                    Some(need_of(text, &options, default.as_deref())?)
                }
            };
            let commands = needs(credential.is_application());
            crate::commands::doctor::run(env, &options, credential, args, &commands, asked).await
        }
        Command::Auth(command) => crate::commands::auth::run(env, &options, command).await,
    };
    let exchanges = env.exchanges.take();
    if globals.verbose || defaults.verbose {
        for exchange in &exchanges {
            writeln!(env.stderr, "{exchange}")?;
        }
    }
    if let Some(folder) = &trace {
        if let Err(error) = write_trace(env, folder, &exchanges) {
            writeln!(
                env.stderr,
                "warning: the trace was not written: {}",
                safe_message(env, &error)
            )?;
        }
    }
    result
}

/// One file for each command. A command that is interrupted writes none.
fn write_trace(env: &Env, folder: &Path, exchanges: &[Exchange]) -> Result<()> {
    let records: Vec<Value> = exchanges.iter().map(Exchange::record).collect();
    let Some((_, bytes)) = printable(env, &json!(records), true, None) else {
        return Err(PaflowError::message("it holds a secret"));
    };
    let name = format!(
        "paflow-trace-{}-{}.json",
        env.clock.now().as_millisecond(),
        std::process::id()
    );
    let limit = bytes.len() as u64;
    let mut file = NewFile::create(&folder.join(name), Existing::Keep, limit)?;
    file.append(&bytes)?;
    file.place().map(drop)
}

/// Parses, runs and prints one command line: the flag defaults from
/// `Env::vars`, the output options, the command, then the document or error,
/// and the checks that both streams were written.
async fn drive<P>(
    mut env: Env,
    args: &[OsString],
    parsed: std::result::Result<(GlobalArgs, P), clap::Error>,
    command: impl AsyncFnOnce(&mut Env, &OutputOptions, P) -> Result<Outcome>,
) -> Outcome {
    // Read on its own, so that another invalid variable still gets its error
    // in JSON when asked.
    let json_default = variable(&env.vars, "PAFLOW_JSON").unwrap_or(false);
    // Of what was typed and not of what was parsed, for an error in either.
    // A variable that is neither true nor false marks too.
    let wrap = args
        .iter()
        .take_while(|arg| *arg != "--")
        .any(|arg| arg == "--wrap-untrusted")
        || variable(&env.vars, "PAFLOW_WRAP_UNTRUSTED").unwrap_or(true);
    let mut printer = Printer {
        wrap,
        ..Printer::default()
    };
    let mut outcome = match (parsed, FlagDefaults::from_vars(&env.vars)) {
        (Ok((globals, payload)), Ok(defaults)) => {
            let options = OutputOptions {
                format: output_format(&globals, &defaults),
                results_only: globals.results_only || defaults.results_only,
            };
            let interrupt = env.interrupt.clone();
            // The interrupt is polled first, so that its signal handlers are
            // in place before the command does anything, and so that a
            // pending interrupt wins. Dropping the command drops what it
            // holds, such as a file it was writing.
            let result = tokio::select! {
                biased;
                () = interrupt.wait() => Err(PaflowError::Interrupted),
                result = command(&mut env, &options, payload) => result,
            };
            match result {
                Ok(outcome) => printer.deliver(&mut env, outcome),
                // A command that failed because stdout refused its output
                // gets the output diagnostic, not a second error.
                Err(error) if env.stdout.has_failed() => printer.output_failed(&mut env, &error),
                Err(error) => {
                    let json_mode = options.format == OutputFormat::Json;
                    let interrupted = matches!(error, PaflowError::Interrupted);
                    let error = match interrupted && env.sent_write {
                        true => PaflowError::InterruptedWrite,
                        false => error,
                    };
                    let mut outcome = printer.fail(&mut env, json_mode, &error);
                    if interrupted {
                        outcome.exit_code = 130;
                    }
                    outcome
                }
            }
        }
        (Ok((globals, _)), Err(message)) => {
            let usage = Cli::command().render_usage().to_string();
            let message = format!(
                "{message}\n\n{}\n\nFor more information, try '--help'.",
                usage.trim_end()
            );
            printer.fail(
                &mut env,
                globals.json || (json_default && !globals.plain),
                &PaflowError::message(message),
            )
        }
        (Err(error), _) => printer.parse_failure(&mut env, args, json_default, error),
    };
    if let Err(error) = env.stdout.finish() {
        outcome = printer.output_failed(&mut env, &error);
    }
    // Exit 1 would say that nothing changed.
    if env.sent_write && outcome.exit_code == 1 {
        let _ = writeln!(
            env.stderr,
            "warning: the change was sent and may have been made, but its outcome could not be \
             reported. Look before you repeat the command"
        );
    }
    if env.stderr.finish().is_err() {
        outcome.exit_code = 1;
    }
    if env.sent_write && outcome.exit_code == 1 {
        outcome.exit_code = 4;
    }
    outcome
}

/// The output format: a flag given on the command line wins over the
/// `PAFLOW_*` variable behind the other one, so `--plain` overrides
/// `PAFLOW_JSON=true` and `--json` overrides `PAFLOW_PLAIN=true`. With
/// both flags, or both variables and no flag, JSON wins.
fn output_format(cli: &GlobalArgs, defaults: &FlagDefaults) -> OutputFormat {
    if cli.json {
        OutputFormat::Json
    } else if cli.plain {
        OutputFormat::Plain
    } else if defaults.json {
        OutputFormat::Json
    } else if defaults.plain {
        OutputFormat::Plain
    } else {
        OutputFormat::Human
    }
}

/// Writes results and errors, and remembers whether stdout has already
/// failed, so the failure is reported once and no second document follows
/// a partial one.
#[derive(Debug, Default)]
struct Printer {
    stdout_failed: bool,
    /// `--wrap-untrusted`.
    wrap: bool,
}

impl Printer {
    /// For one run, with `--wrap-untrusted`.
    fn marker(&self) -> Result<Option<Marker>> {
        self.wrap.then(Marker::new).transpose()
    }

    /// The scope that `--results-only` leaves out of the results is written
    /// first, and results whose scope could not be told are not printed.
    fn deliver(&mut self, env: &mut Env, outcome: Outcome) -> Outcome {
        let Some(document) = outcome.document else {
            return outcome;
        };
        let marker = match self.marker() {
            Ok(marker) => marker,
            Err(error) => return self.fail(env, true, &error),
        };
        let marker = marker.as_ref();
        let unprintable = || {
            PaflowError::message(
                "refusing to print the result: a part of it that cannot be left out, such as a \
                 number, or a marker of --wrap-untrusted, matches a secret the tool holds",
            )
        };
        let Some((stdout, bytes)) = printable(env, &document.stdout, true, marker) else {
            return self.fail(env, true, &unprintable());
        };
        let scope = match document
            .scope
            .map(|scope| printable(env, &scope, false, marker))
        {
            None => None,
            Some(None) => return self.fail(env, true, &unprintable()),
            Some(Some((safe, line))) => {
                // Flushed as well: a buffer could accept it and lose it.
                let told = env
                    .stderr
                    .write_all(&line)
                    .and_then(|()| env.stderr.flush());
                if told.is_err() {
                    let error = PaflowError::message(
                        "the results are not printed, because what they leave out could not be \
                         written to standard error",
                    );
                    return self.fail(env, true, &error);
                }
                Some(safe)
            }
        };
        match env.stdout.write_all(&bytes) {
            Ok(()) => Outcome::finished(outcome.exit_code, Some(Document { stdout, scope })),
            Err(error) => self.output_failed(env, &error),
        }
    }

    /// Exit 1: the error document on stdout under `--json`, otherwise
    /// `Error: …` on stderr. An error document that cannot be printed
    /// safely falls back to stderr. Every address in the message loses its
    /// query, which can carry a signature that nobody registered.
    fn fail(&mut self, env: &mut Env, json_mode: bool, error: &PaflowError) -> Outcome {
        let message = safe_message(env, error);
        if json_mode && !self.stdout_failed {
            // Without a marker the message is not shown.
            let (document, marker) = match self.marker() {
                Ok(marker) => (error_value(error, &message), marker),
                Err(failed) => (error_value(&failed, &failed.to_string()), None),
            };
            if let Some((stdout, bytes)) = printable(env, &document, true, marker.as_ref()) {
                return match env.stdout.write_all(&bytes) {
                    Ok(()) => Outcome::finished(
                        1,
                        Some(Document {
                            stdout,
                            scope: None,
                        }),
                    ),
                    Err(write_error) => self.output_failed(env, &write_error),
                };
            }
        }
        let _ = writeln!(env.stderr, "Error: {}", sanitize_multiline(&message));
        Outcome::finished(1, None)
    }

    /// Stdout could not be written or flushed: say so on stderr, once.
    fn output_failed(&mut self, env: &mut Env, error: &dyn std::fmt::Display) -> Outcome {
        if !self.stdout_failed {
            self.stdout_failed = true;
            let _ = writeln!(
                env.stderr,
                "Error: could not write to standard output: {}",
                sanitize(&safe_message(env, error))
            );
        }
        Outcome::finished(1, None)
    }

    /// Clap's help is success on stdout. Any other parse failure is an
    /// argument error, exit 1, in the JSON error shape when JSON was asked
    /// for, and otherwise as `Error: …` followed by Clap's usage.
    fn parse_failure(
        &mut self,
        env: &mut Env,
        args: &[OsString],
        json_default: bool,
        error: clap::Error,
    ) -> Outcome {
        let rendered = if error.kind() == ErrorKind::DisplayVersion {
            format!("{}\n", version_line())
        } else {
            error.render().to_string()
        };
        if matches!(
            error.kind(),
            ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
        ) {
            return match env.stdout.write_all(rendered.as_bytes()) {
                Ok(()) => Outcome::finished(0, None),
                Err(write_error) => self.output_failed(env, &write_error),
            };
        }
        let message = if error.kind() == ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand {
            format!("a command is required\n\n{}", rendered.trim_end())
        } else if matches!(
            error.kind(),
            ErrorKind::UnknownArgument | ErrorKind::InvalidSubcommand
        ) {
            // Clap names the word it did not expect, and repeats it in its
            // tip; the word could be part of a pasted value, such as the
            // second word of an unquoted query. Only Clap's usage context
            // is kept, which is built from the command, never the input.
            let usage = match error.get(clap::error::ContextKind::Usage) {
                Some(clap::error::ContextValue::StyledStr(usage)) => {
                    format!("\n\n{}", usage.to_string().trim_end())
                }
                _ => String::new(),
            };
            // A word equal to a long flag of some command in the tree is
            // the tool's own text, not the input's, so it may be named: an
            // agent that passed a flag to the wrong command learns which.
            // Clap gives `--flag` for `--flag=value`, and anything else is
            // withheld as before.
            let known = match error.get(clap::error::ContextKind::InvalidArg) {
                Some(clap::error::ContextValue::String(word)) => known_long_flag(word),
                _ => None,
            };
            if let Some(flag) = known {
                format!(
                    "{flag} is not accepted here; it is a flag of this tool, so check which \
                     command takes it, and that it comes before any --{usage}\n\nFor more \
                     information, try '--help'."
                )
            } else {
                format!(
                    "an argument that this command does not take (not repeated here); quote a \
                     value that holds spaces{usage}\n\nFor more information, try '--help'."
                )
            }
        } else {
            let text = rendered.trim();
            text.strip_prefix("error: ").unwrap_or(text).to_owned()
        };
        // Clap quotes the value it refused, which could be a secret pasted
        // into the wrong place. That value is left out. Clap drops terminal
        // codes from what it prints, so a value that holds any is not found
        // there as it was typed: then the whole message goes.
        let message = match error.get(clap::error::ContextKind::InvalidValue) {
            Some(clap::error::ContextValue::String(value)) if !value.is_empty() => {
                let quoted = format!(" '{value}'");
                if message.contains(&quoted) {
                    message.replace(&quoted, "")
                } else {
                    "a value that an option does not take (not repeated here)\n\n\
                     For more information, try '--help'."
                        .to_owned()
                }
            }
            _ => message,
        };
        let json_mode = json_requested(args, json_default);
        self.fail(env, json_mode, &PaflowError::message(message))
    }
}

/// An error's text with no query of an address and no registered secret,
/// percent-encoded ones included.
fn safe_message(env: &Env, error: &dyn std::fmt::Display) -> String {
    crate::redact::message_for_people(&error.to_string(), &env.redactor)
}

/// A JSON document as it will be printed: strings redacted as values, then
/// serialised with a final newline, on one line unless `pretty`. `None` when
/// the serialised bytes still match a secret, which can only happen outside
/// string contents (a number, say); byte redaction there would break the
/// JSON, so the caller fails closed instead.
///
/// The markers come last, so that secrets are looked for in the text as it came.
/// The same check then covers them and the escapes: standard output removes
/// secrets once more, and a flow whose password is a part of a marker would
/// otherwise take the markers away.
pub(crate) fn printable(
    env: &Env,
    value: &Value,
    pretty: bool,
    marker: Option<&Marker>,
) -> Option<(Value, Vec<u8>)> {
    let mut safe = env.redactor.redact_value(value);
    if let Some(marker) = marker {
        marker.document(&mut safe);
        // Escaped, a secret that the marker completed would not be seen below.
        if env.redactor.recognises_value(&safe) {
            return None;
        }
    }
    let mut text = match pretty {
        true => serde_json::to_string_pretty(&safe).ok()?,
        false => serde_json::to_string(&safe).ok()?,
    };
    text.push('\n');
    let text = escape_invisible(&text);
    (!env.redactor.recognises(&text)).then(|| (safe, text.into_bytes()))
}

/// Whether a command line Clap refused asked for JSON: `--json` before any
/// `--`, or `PAFLOW_JSON=true` in `Env` unless `--plain` was given, as in
/// `output_format`.
fn json_requested(args: &[OsString], json_default: bool) -> bool {
    let flags: Vec<&OsString> = args.iter().skip(1).take_while(|arg| *arg != "--").collect();
    flags.iter().any(|arg| *arg == "--json")
        || (json_default && !flags.iter().any(|arg| *arg == "--plain"))
}

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// `PAFLOW_BUILD_COMMIT` as it was when the crate was compiled. A build with
/// the variable unset or empty has no commit.
const BUILD_COMMIT: Option<&str> = option_env!("PAFLOW_BUILD_COMMIT");
/// Set by `build.rs` from Cargo's `TARGET`.
const BUILD_TARGET: &str = env!("PAFLOW_BUILD_TARGET");

/// `paflow <version> <commit> <target>`, or the same three fields in the
/// JSON envelope. A build without a recorded commit prints `unknown` and
/// JSON `null`.
fn version(env: &mut Env, output: &OutputOptions) -> Result<Outcome> {
    let commit = BUILD_COMMIT.filter(|value| !value.is_empty());
    if output.format == OutputFormat::Json {
        let result = json!({
            "version": VERSION,
            "commit": commit,
            "target": BUILD_TARGET,
        });
        let document = output.document(&result, 1, &Completeness::local())?;
        return Ok(Outcome::finished(0, Some(document)));
    }
    writeln!(env.stdout, "{}", version_line())?;
    Ok(Outcome::finished(0, None))
}

/// `paflow <version> <commit> <target>`, as `paflow version` and
/// `paflow --version` print it.
fn version_line() -> String {
    let commit = BUILD_COMMIT.filter(|value| !value.is_empty());
    format!(
        "paflow {VERSION} {} {}",
        sanitize(commit.unwrap_or("unknown")),
        sanitize(BUILD_TARGET)
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::env::{Captured, ManualInterrupt};
    use crate::output::Reason;

    /// Drives a command that no command line can name yet.
    async fn driven(
        env: Env,
        flags: &[&str],
        command: impl AsyncFnOnce(&mut Env, &OutputOptions, Command) -> Result<Outcome>,
    ) -> Outcome {
        let mut args: Vec<OsString> = vec!["paflow".into(), "version".into()];
        args.extend(flags.iter().map(Into::into));
        let parsed = Cli::try_parse_from(&args).map(|cli| (cli.globals, cli.command));
        drive(env, &args, parsed, command).await
    }

    fn cut_short(options: &OutputOptions) -> Result<Outcome> {
        let outcome = Completeness {
            complete: false,
            reasons: vec![Reason::StoppedEarly],
            ..Completeness::local()
        };
        let document = options.document(&["a"], 1, &outcome)?;
        Ok(Outcome::finished(4, Some(document)))
    }

    #[tokio::test]
    async fn the_exit_code_a_command_gives_is_kept_and_its_result_printed_whole() {
        let (env, captured) = Env::in_memory();
        let outcome = driven(env, &["--json"], async |_, options, _| cut_short(options)).await;
        assert_eq!(outcome.exit_code, 4);
        let printed: Value = serde_json::from_str(&captured.stdout.text()).unwrap();
        assert_eq!(printed["results"], json!(["a"]));
        assert_eq!(printed["outcome"]["reasons"], json!(["stopped-early"]));
        assert_eq!(captured.stderr.text(), "");
    }

    #[tokio::test]
    async fn results_only_puts_an_incomplete_outcome_on_stderr_as_one_line() {
        let (env, captured) = Env::in_memory();
        let flags = ["--json", "--results-only"];
        let outcome = driven(env, &flags, async |_, options, _| cut_short(options)).await;
        assert_eq!(outcome.exit_code, 4);
        let printed: Value = serde_json::from_str(&captured.stdout.text()).unwrap();
        assert_eq!(printed, json!(["a"]));
        let stderr = captured.stderr.text();
        assert_eq!(stderr.lines().count(), 1, "{stderr}");
        let scope: Value = serde_json::from_str(&stderr).unwrap();
        assert_eq!(scope["outcome"]["complete"], false);
        assert_eq!(outcome.document.unwrap().scope, Some(scope));
    }

    /// Refuses to write, or accepts the bytes and loses them on a flush.
    struct Refusing {
        accepts: bool,
    }

    impl Write for Refusing {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if self.accepts {
                return Ok(bytes.len());
            }
            Err(std::io::Error::other("closed"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::other("closed"))
        }
    }

    #[tokio::test]
    async fn results_whose_scope_cannot_be_told_are_not_printed() {
        for accepts in [false, true] {
            let captured = Captured::default();
            let env = Env::with_writers(
                Box::new(captured.stdout.clone()),
                Box::new(Refusing { accepts }),
            );
            let flags = ["--json", "--results-only"];
            let outcome = driven(env, &flags, async |_, options, _| cut_short(options)).await;
            assert_eq!(outcome.exit_code, 1);
            let printed: Value = serde_json::from_str(&captured.stdout.text()).unwrap();
            assert_eq!(printed["error"]["code"], "CommandFailed", "{accepts}");
        }
    }

    #[tokio::test]
    async fn an_error_shows_no_query_and_no_encoded_secret() {
        for flags in [&["--json"][..], &[]] {
            let (env, captured) = Env::in_memory();
            env.redactor.register("canary+slash/0001");
            let outcome = driven(env, flags, async |_, _, _| {
                Err(PaflowError::message(
                    "no answer from https://contoso.example/run?sig=canary-sig-0001 for \
                     canary%2Bslash%2F0001",
                ))
            })
            .await;
            assert_eq!(outcome.exit_code, 1);
            let printed = captured.stdout.text() + &captured.stderr.text();
            assert!(printed.contains("contoso.example/run"), "{printed}");
            assert!(!printed.contains("canary"), "{printed}");
        }
    }

    /// The same when standard output is what failed.
    #[tokio::test]
    async fn an_error_after_a_failed_stdout_shows_no_query() {
        let captured = Captured::default();
        let env = Env::with_writers(
            Box::new(Refusing { accepts: false }),
            Box::new(captured.stderr.clone()),
        );
        let outcome = driven(env, &[], async |env, _, _| {
            // A whole line: anything less is held back and fails later.
            let _ = env.stdout.write_all(b"x\n");
            assert!(env.stdout.has_failed());
            Err(PaflowError::message(
                "https://contoso.example/run?sig=canary-sig-0001",
            ))
        })
        .await;
        assert_eq!(outcome.exit_code, 1);
        let printed = captured.stderr.text();
        assert!(
            printed.contains("could not write to standard output"),
            "{printed}"
        );
        assert!(!printed.contains("canary"), "{printed}");
    }

    /// A pending interrupt wins, so nothing starts after it.
    #[tokio::test]
    async fn a_command_does_not_start_after_an_interrupt() {
        let (mut env, _) = Env::in_memory();
        let interrupt = Arc::new(ManualInterrupt::default());
        interrupt.fire();
        env.interrupt = interrupt;
        let outcome = driven(env, &[], async |_, _, _| unreachable!()).await;
        assert_eq!(outcome.exit_code, 130);
    }

    #[tokio::test]
    async fn a_secret_in_a_result_is_redacted_and_one_in_a_number_stops_it() {
        for (results, code) in [(json!(["canary-0001"]), 0), (json!([4815162]), 1)] {
            let (env, captured) = Env::in_memory();
            env.redactor.register("canary-0001");
            env.redactor.register("4815162");
            let outcome = driven(env, &["--json"], async |_, options, _| {
                let document = options.document(&results, 1, &Completeness::local())?;
                Ok(Outcome::finished(0, Some(document)))
            })
            .await;
            assert_eq!(outcome.exit_code, code);
            let printed = captured.stdout.text();
            assert!(!printed.contains("canary") && !printed.contains("4815162"));
            assert!(serde_json::from_str::<Value>(&printed).is_ok(), "{printed}");
        }
    }

    #[test]
    fn doctor_knows_every_command_that_needs_a_service() {
        fn leaves(command: &clap::Command, before: &str, found: &mut Vec<String>) {
            for inner in command.get_subcommands() {
                let name = format!("{before}{}", inner.get_name());
                match inner.has_subcommands() {
                    true => leaves(inner, &format!("{name} "), found),
                    false => found.push(name),
                }
            }
        }
        let mut found = Vec::new();
        leaves(&Cli::command(), "", &mut found);
        // These work on the sign-in itself, or on nothing.
        found.retain(|name| !name.starts_with("auth ") && name != "version" && name != "doctor");
        let listed: Vec<String> = needs(false).into_iter().map(|(name, _)| name).collect();
        assert_eq!(found, listed);
        for application in [false, true] {
            let needs = needs(application);
            assert_eq!(needs.len(), found.len());
            assert!(needs.iter().all(|(_, need)| *need != Need::Nothing));
        }
    }

    /// Standard output removes secrets once more, and must not find one in what
    /// was added after they were looked for.
    #[tokio::test]
    async fn a_secret_that_overlaps_a_marker_or_an_escape_prints_nothing() {
        for (secret, name) in [
            ("[UNTRUSTED:", "Alpha"),
            ("Alpha[/", "Alpha"),
            ("Alpha\"X[/UNTRUSTED:", "Alpha\"X"),
            ("u200bX", "a\u{200b}X"),
        ] {
            let (env, captured) = Env::in_memory();
            env.redactor.register(secret);
            let outcome = driven(
                env,
                &["--json", "--wrap-untrusted"],
                async |_, output, _| {
                    let results = json!({ "name": name });
                    let document = output.document(&results, 1, &Completeness::local())?;
                    Ok(Outcome::finished(0, Some(document)))
                },
            )
            .await;
            assert_eq!(outcome.exit_code, 1, "{secret}");
            let (out, err) = (captured.stdout.text(), captured.stderr.text());
            assert!((out + &err).contains("refusing to print"), "{secret}");
        }
    }

    #[tokio::test]
    async fn an_interrupted_command_is_dropped_and_exits_130() {
        for flags in [&["--json"][..], &[]] {
            let (mut env, captured) = Env::in_memory();
            let interrupt = Arc::new(ManualInterrupt::default());
            env.interrupt = interrupt.clone();
            let held = Arc::new(());
            let watched = Arc::downgrade(&held);
            let outcome = driven(env, flags, async |_, _, _| {
                let _held = held;
                interrupt.fire();
                std::future::pending().await
            })
            .await;
            assert_eq!(outcome.exit_code, 130);
            assert!(watched.upgrade().is_none(), "the command was not dropped");
            if flags.is_empty() {
                assert_eq!(captured.stderr.text(), "Error: interrupted\n");
            } else {
                let printed: Value = serde_json::from_str(&captured.stdout.text()).unwrap();
                assert_eq!(printed["error"]["code"], "Interrupted");
            }
        }
    }
}
