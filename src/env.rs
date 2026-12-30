//! `Env`: everything a command reads from or writes to outside its
//! arguments, injected so that `cli::execute_with` can run a whole command
//! in-process under test.
//!
//! The production `Env` reads no environment variable that could change an
//! endpoint, and none ever will (`docs/SPEC.md` section 3.1).
//!
//! Adapted from `ms-spo-cli` (`src/env.rs`).

use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsString;
use std::fmt;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use jiff::Timestamp;
use url::Url;

use crate::credential::StateLock;
use crate::http::ExchangeLog;
use crate::redact::{RedactingWriter, Redactor};
use crate::secrets::{CredentialStore, FileStore, KeyringStore, MemoryStore};

/// A request to stop, injected so that tests can interrupt a command.
#[async_trait]
pub trait Interrupt: Send + Sync {
    /// Returns when the command should stop.
    async fn wait(&self);
}

/// The process's own signals: Ctrl-C and, on Unix, SIGTERM. The handlers are
/// installed when a command starts, so that an interrupted write can remove
/// its partial file.
#[derive(Debug, Default)]
pub struct Signals;

#[async_trait]
impl Interrupt for Signals {
    async fn wait(&self) {
        tokio::select! {
            () = ctrl_c() => {}
            () = terminated() => {}
        }
    }
}

async fn ctrl_c() {
    if tokio::signal::ctrl_c().await.is_err() {
        // No handler could be installed: nothing will interrupt.
        std::future::pending::<()>().await;
    }
}

#[cfg(unix)]
async fn terminated() {
    use tokio::signal::unix::{signal, SignalKind};
    match signal(SignalKind::terminate()) {
        Ok(mut signals) => {
            signals.recv().await;
        }
        Err(_) => std::future::pending().await,
    }
}

#[cfg(not(unix))]
async fn terminated() {
    std::future::pending().await
}

/// An interrupt for tests: it fires when `fire` is called, and stays fired.
#[doc(hidden)]
#[derive(Debug, Default)]
pub struct ManualInterrupt {
    fired: std::sync::atomic::AtomicBool,
    notify: tokio::sync::Notify,
}

#[doc(hidden)]
impl ManualInterrupt {
    pub fn fire(&self) {
        self.fired.store(true, std::sync::atomic::Ordering::SeqCst);
        self.notify.notify_waiters();
    }
}

#[async_trait]
impl Interrupt for ManualInterrupt {
    async fn wait(&self) {
        let notified = self.notify.notified();
        if self.fired.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        notified.await;
    }
}

/// Opens an address in a web browser, for `auth login --browser`.
pub trait BrowserOpener: Send + Sync {
    fn open(&self, url: &Url) -> io::Result<()>;
}

/// The system's default browser, through the platform's own opener:
/// `open` on macOS, the URL protocol handler on Windows, `xdg-open`
/// elsewhere.
#[derive(Debug, Default)]
pub struct SystemBrowser;

impl BrowserOpener for SystemBrowser {
    /// Opens only an `https` address. The program is a fixed one and the
    /// address goes to it as a single argument, never through a shell; the
    /// scheme check keeps a handler that also opens files (Windows'
    /// `FileProtocolHandler`) from being given a path.
    fn open(&self, url: &Url) -> io::Result<()> {
        if url.scheme() != "https" {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "only an https address is opened in the browser",
            ));
        }
        let (program, args) = browser_command(url.as_str());
        launch(program, &args)
    }
}

fn browser_command(url: &str) -> (&'static str, Vec<String>) {
    if cfg!(target_os = "macos") {
        ("/usr/bin/open", vec![url.to_owned()])
    } else if cfg!(windows) {
        // The address goes to the handler as one argument, with no shell to
        // read the `&` in its query.
        (
            "rundll32.exe",
            vec!["url.dll,FileProtocolHandler".to_owned(), url.to_owned()],
        )
    } else {
        ("xdg-open", vec![url.to_owned()])
    }
}

/// Runs an opener and waits for it to exit. The program is a literal from
/// `browser_command` (or a test), never a value read at run time. It gets none of this process's
/// standard streams, so nothing it or a browser it starts prints can reach
/// the command's output: under `--json`, stdout must hold one document.
fn launch(program: &'static str, args: &[String]) -> io::Result<()> {
    let status = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("{program} exited with {status}")))
    }
}

/// The opener of an in-memory `Env`: it opens nothing and fails, until a
/// test replaces it with one that plays the browser's part.
#[doc(hidden)]
#[derive(Debug, Default)]
pub struct NoBrowser;

impl BrowserOpener for NoBrowser {
    fn open(&self, _url: &Url) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "no browser in this environment",
        ))
    }
}

/// Where the answer to a change's `Apply? [y/N]` is read from.
#[async_trait]
pub trait Input: Send + Sync {
    /// One line, or `None` at the end of input.
    async fn read_line(&self) -> io::Result<Option<String>>;
}

/// The process's standard input, read on a thread that may block.
#[derive(Debug, Default)]
pub struct Stdin;

#[async_trait]
impl Input for Stdin {
    async fn read_line(&self) -> io::Result<Option<String>> {
        tokio::task::spawn_blocking(|| {
            let mut line = String::new();
            Ok((io::stdin().read_line(&mut line)? > 0).then_some(line))
        })
        .await
        .map_err(io::Error::other)?
    }
}

/// Answers for tests, in order, then the end of input.
#[doc(hidden)]
#[derive(Debug, Default)]
pub struct ScriptedInput {
    answers: Mutex<VecDeque<String>>,
    reads: std::sync::atomic::AtomicUsize,
}

#[doc(hidden)]
impl ScriptedInput {
    pub fn new(answers: &[&str]) -> Self {
        Self {
            answers: Mutex::new(answers.iter().map(|answer| (*answer).to_owned()).collect()),
            ..Self::default()
        }
    }

    /// How many lines were asked for.
    pub fn reads(&self) -> usize {
        self.reads.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[async_trait]
impl Input for ScriptedInput {
    async fn read_line(&self) -> io::Result<Option<String>> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(self
            .answers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .pop_front())
    }
}

/// Wall-clock time and waiting, injected so that tests control expiry and
/// polling without sleeping.
#[async_trait]
pub trait Clock: Send + Sync {
    /// Wall-clock time, for token expiry stamps.
    fn now(&self) -> Timestamp;
    /// Monotonic time since the clock was made, for deadlines that a change
    /// to the wall clock must not move.
    fn elapsed(&self) -> Duration;
    async fn sleep(&self, duration: Duration);
}

/// The system clock and tokio's timer.
#[derive(Debug)]
pub struct SystemClock {
    started: tokio::time::Instant,
}

impl Default for SystemClock {
    fn default() -> Self {
        Self {
            started: tokio::time::Instant::now(),
        }
    }
}

#[async_trait]
impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }

    fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    async fn sleep(&self, duration: Duration) {
        tokio::time::sleep(duration).await;
    }
}

/// A clock for tests: time moves only when a test advances it or a
/// command sleeps, and sleeping returns at once.
#[doc(hidden)]
#[derive(Debug)]
pub struct ManualClock {
    now: Mutex<Timestamp>,
    elapsed: Mutex<Duration>,
    slept: Mutex<Vec<Duration>>,
}

#[doc(hidden)]
impl ManualClock {
    pub fn new(now: Timestamp) -> Self {
        Self {
            now: Mutex::new(now),
            elapsed: Mutex::default(),
            slept: Mutex::default(),
        }
    }

    /// Moves the wall clock and the monotonic clock forward together.
    pub fn advance(&self, duration: Duration) {
        let mut now = self
            .now
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *now = now.saturating_add(duration).unwrap_or(Timestamp::MAX);
        *self
            .elapsed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) += duration;
    }

    /// Every sleep a command asked for, in order.
    pub fn sleeps(&self) -> Vec<Duration> {
        self.slept
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

#[async_trait]
impl Clock for ManualClock {
    fn now(&self) -> Timestamp {
        *self
            .now
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn elapsed(&self) -> Duration {
        *self
            .elapsed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    async fn sleep(&self, duration: Duration) {
        self.slept
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(duration);
        self.advance(duration);
        tokio::task::yield_now().await;
    }
}

/// The instant an in-memory `Env`'s clock starts at.
#[doc(hidden)]
pub fn test_epoch() -> Timestamp {
    "2026-01-05T09:00:00Z"
        .parse()
        .unwrap_or(Timestamp::UNIX_EPOCH)
}

#[doc(hidden)]
pub struct Env {
    /// Holds every secret seen, for the life of the process.
    pub redactor: Arc<Redactor>,
    /// Standard output, through the redactor.
    pub stdout: RedactingWriter,
    /// Standard error, through the redactor.
    pub stderr: RedactingWriter,
    /// `PAFLOW_CONFIG_DIR`; `None` means the platform default.
    pub config_dir: Option<PathBuf>,
    /// The `PAFLOW_*` variables that set flag defaults, as captured by
    /// `production()`. Commands read flag defaults only from here, never
    /// from the process environment, so an in-process run does not depend
    /// on the shell that started the tests.
    pub vars: BTreeMap<String, OsString>,
    /// Where tokens persist: the operating-system store in production, a
    /// `MemoryStore` in tests.
    pub credentials: Arc<dyn CredentialStore>,
    pub clock: Arc<dyn Clock>,
    /// Taken around each change of `config.json` or of a credential. `None`
    /// only in tests.
    pub state_lock: Option<StateLock>,
    /// Opens the page of a browser sign-in: `NoBrowser` in tests.
    pub browser: Arc<dyn BrowserOpener>,
    /// What was sent, for `--verbose` and `--trace`.
    pub exchanges: Arc<ExchangeLog>,
    /// See `http::Settings`. `None` in production.
    pub host_map: Option<BTreeMap<String, Url>>,
    /// What stops a command: the process's signals in production, a
    /// `ManualInterrupt` that never fires in `in_memory()`.
    pub interrupt: Arc<dyn Interrupt>,
    /// Where a person answers. Nobody is asked unless this and standard error
    /// are both a terminal.
    pub input: Arc<dyn Input>,
    pub stdin_is_terminal: bool,
    pub stderr_is_terminal: bool,
    /// A change was sent, and what became of it is not reported yet.
    pub sent_write: bool,
}

/// The environment variables that give flags their defaults.
pub const FLAG_VARIABLES: &[&str] = &[
    "PAFLOW_JSON",
    "PAFLOW_RESULTS_ONLY",
    "PAFLOW_PLAIN",
    "PAFLOW_ACCOUNT",
    "PAFLOW_ENV",
    "PAFLOW_SELECT",
    "PAFLOW_VERBOSE",
    "PAFLOW_TIMEOUT",
    "PAFLOW_NO_INPUT",
    "PAFLOW_NO_WRITE",
    "PAFLOW_WRAP_UNTRUSTED",
    "PAFLOW_TRACE",
    "PAFLOW_CA_BUNDLE",
    TOKEN_STORE,
];

/// `file` keeps credentials in files under the configuration directory, which
/// are not encrypted (D8). Nothing falls back to that by itself.
pub const TOKEN_STORE: &str = "PAFLOW_TOKEN_STORE";

impl fmt::Debug for Env {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Env")
            .field("redactor", &self.redactor)
            .field("config_dir", &self.config_dir)
            // Names only: a value could be anything a user pasted.
            .field("vars", &self.vars.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl Env {
    /// The process's own streams, variables and credential store.
    pub fn production() -> Self {
        let redactor = Arc::new(Redactor::new());
        let config_dir = std::env::var_os("PAFLOW_CONFIG_DIR")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        // Any other value is refused before a command runs (`cli`).
        let in_files = std::env::var_os(TOKEN_STORE).is_some_and(|value| value == "file");
        let folder = crate::config::config_dir(config_dir.as_deref());
        let credentials: Arc<dyn CredentialStore> = match folder {
            Ok(folder) if in_files => Arc::new(FileStore::new(folder.join("credentials"))),
            _ => Arc::new(KeyringStore),
        };
        Self {
            stdout: RedactingWriter::new(Box::new(io::stdout()), redactor.clone()),
            stderr: RedactingWriter::new(Box::new(io::stderr()), redactor.clone()),
            redactor,
            config_dir,
            vars: FLAG_VARIABLES
                .iter()
                .filter_map(|name| std::env::var_os(name).map(|value| ((*name).to_owned(), value)))
                .collect(),
            credentials,
            clock: Arc::new(SystemClock::default()),
            state_lock: Some(StateLock::production()),
            browser: Arc::new(SystemBrowser),
            exchanges: Arc::default(),
            host_map: None,
            interrupt: Arc::new(Signals),
            input: Arc::new(Stdin),
            stdin_is_terminal: io::stdin().is_terminal(),
            stderr_is_terminal: io::stderr().is_terminal(),
            sent_write: false,
        }
    }

    /// An `Env` whose stdout and stderr are kept in memory, with no
    /// `PAFLOW_*` variables set and an empty in-memory credential store, for
    /// in-process tests.
    #[doc(hidden)]
    pub fn in_memory() -> (Self, Captured) {
        let captured = Captured::default();
        let env = Self::with_writers(
            Box::new(captured.stdout.clone()),
            Box::new(captured.stderr.clone()),
        );
        (env, captured)
    }

    /// As `in_memory`, over the given streams.
    #[doc(hidden)]
    pub fn with_writers(stdout: Box<dyn Write + Send>, stderr: Box<dyn Write + Send>) -> Self {
        let redactor = Arc::new(Redactor::new());
        Self {
            stdout: RedactingWriter::new(stdout, redactor.clone()),
            stderr: RedactingWriter::new(stderr, redactor.clone()),
            redactor,
            config_dir: None,
            vars: BTreeMap::new(),
            credentials: Arc::new(MemoryStore::default()),
            clock: Arc::new(ManualClock::new(test_epoch())),
            state_lock: None,
            browser: Arc::new(NoBrowser),
            exchanges: Arc::default(),
            // Empty and not `None`: a test reaches no host by accident.
            host_map: Some(BTreeMap::new()),
            interrupt: Arc::new(ManualInterrupt::default()),
            input: Arc::new(ScriptedInput::default()),
            stdin_is_terminal: false,
            stderr_is_terminal: false,
            sent_write: false,
        }
    }
}

/// The streams of an in-memory `Env`, readable after the command ends.
#[doc(hidden)]
#[derive(Debug, Clone, Default)]
pub struct Captured {
    pub stdout: SharedBuffer,
    pub stderr: SharedBuffer,
}

#[doc(hidden)]
#[derive(Debug, Clone, Default)]
pub struct SharedBuffer(Arc<Mutex<Vec<u8>>>);

impl SharedBuffer {
    pub fn bytes(&self) -> Vec<u8> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes()).into_owned()
    }
}

impl Write for SharedBuffer {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .extend_from_slice(buffer);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_debug_form_names_flag_variables_without_their_values() {
        let (mut env, _) = Env::in_memory();
        env.vars
            .insert("PAFLOW_PLAIN".into(), "canary-plain-0001".into());
        let shown = format!("{env:?}");
        assert!(shown.contains("PAFLOW_PLAIN"), "{shown}");
        assert!(!shown.contains("canary"), "{shown}");
    }
}
