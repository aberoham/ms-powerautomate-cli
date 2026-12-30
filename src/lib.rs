//! The library behind the `paflow` binary. It exists for the binary and its
//! tests and is not a stable API. `cli::execute_with` and `env::Env` are the
//! in-process test harness.

pub mod admin;
pub mod auth;
pub mod capability;
pub mod certificate;
pub mod cli;
pub mod cloud;
pub mod commands;
pub mod config;
pub mod connection;
pub mod credential;
pub mod definition;
pub mod env;
pub mod environment;
pub mod error;
pub mod files;
pub mod flow;
pub mod http;
pub mod ids;
pub mod inventory;
pub mod odata;
pub mod origin;
pub mod output;
pub mod overview;
pub mod paging;
pub mod probe;
pub mod redact;
pub mod routes;
pub mod run;
pub mod run_copy;
pub mod safety;
pub mod secrets;
pub mod solution;
pub mod subject;
pub mod token;
pub mod untrusted;
