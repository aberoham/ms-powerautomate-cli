//! The library behind the `paflow` binary. It exists for the binary and its
//! tests and is not a stable API. `cli::execute_with` and `env::Env` are the
//! in-process test harness.

pub mod cli;
pub mod config;
pub mod env;
pub mod error;
pub mod files;
pub mod origin;
pub mod output;
pub mod redact;
pub mod secrets;
