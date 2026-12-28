//! `Env`: everything a command reads from or writes to outside its
//! arguments, injected so that `cli::execute_with` can run a whole command
//! in-process under test.
//!
//! The production `Env` reads no environment variable that could change an
//! endpoint, and none ever will (`docs/SPEC.md` section 3.1).
//!
//! Adapted from `ms-spo-cli` (`src/env.rs`).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;

use crate::redact::{RedactingWriter, Redactor};
use crate::secrets::{CredentialStore, KeyringStore, MemoryStore};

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
    /// What stops a command: the process's signals in production, a
    /// `ManualInterrupt` that never fires in `in_memory()`.
    pub interrupt: Arc<dyn Interrupt>,
}

/// The environment variables that give flags their defaults.
pub const FLAG_VARIABLES: &[&str] = &["PAFLOW_JSON", "PAFLOW_RESULTS_ONLY", "PAFLOW_PLAIN"];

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
        Self {
            stdout: RedactingWriter::new(Box::new(io::stdout()), redactor.clone()),
            stderr: RedactingWriter::new(Box::new(io::stderr()), redactor.clone()),
            redactor,
            config_dir: std::env::var_os("PAFLOW_CONFIG_DIR")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from),
            vars: FLAG_VARIABLES
                .iter()
                .filter_map(|name| std::env::var_os(name).map(|value| ((*name).to_owned(), value)))
                .collect(),
            credentials: Arc::new(KeyringStore),
            interrupt: Arc::new(Signals),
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
            interrupt: Arc::new(ManualInterrupt::default()),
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
