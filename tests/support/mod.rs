//! Shared harness for in-process runs: an injected `Env` with an in-memory
//! credential store and a configuration directory of its own.
//!
//! Cut down from `ms-spo-cli` (`tests/support/mod.rs`); the mock servers
//! arrive with the transport.

use std::path::{Path, PathBuf};

use ms_powerautomate_cli::cli::{execute_with, Outcome};
use ms_powerautomate_cli::env::{Captured, Env};

pub struct Harness {
    root: tempfile::TempDir,
}

impl Harness {
    pub fn new() -> Self {
        Self {
            root: tempfile::tempdir().unwrap(),
        }
    }

    /// The run's own directory.
    pub fn root(&self) -> &Path {
        self.root.path()
    }

    pub fn config_dir(&self) -> PathBuf {
        self.root.path().join("paflow")
    }

    pub async fn run_with(&self, args: &[&str], configure: impl FnOnce(&mut Env)) -> Run {
        let (mut env, captured) = Env::in_memory();
        env.config_dir = Some(self.config_dir());
        configure(&mut env);
        let argv = std::iter::once("paflow").chain(args.iter().copied());
        let outcome = execute_with(env, argv).await;
        Run { outcome, captured }
    }
}

pub struct Run {
    pub outcome: Outcome,
    pub captured: Captured,
}
