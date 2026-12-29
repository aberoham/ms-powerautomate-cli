//! `config.json`: where it is, how it is read, and how it is replaced.
//!
//! Adapted from `ms-spo-cli` (`src/config.rs`). It holds a schema version so
//! far; sign-in adds the accounts. Keys this release does not read are kept
//! on load and written back on save, so what a later release stores survives
//! an older one.
//!
//! Platform guarantees:
//!
//! - Unix: directories are created with mode 0700 and files with 0600, and
//!   looser modes found on load are tightened, with a warning.
//! - Windows: the configuration lives under the user's profile and relies on
//!   that directory's default access control list (ACL). The tool does not
//!   set ACLs itself.
//! - Everywhere: a symlink, or on Windows any reparse point (a symlink or a
//!   junction), is refused as the configuration directory or `config.json`.
//! - `config.json` never holds a secret: `save` refuses a value the
//!   Redactor recognises.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{PaflowError, Result};
use crate::files::{
    check_dir_kind, ensure_private_dir, is_link_like, normalise, refusal, replace_own_file,
    same_file, shown,
};
use crate::ids::Guid;
use crate::redact::Redactor;

/// The directory name under the platform configuration and data roots.
pub const APP_DIR: &str = "paflow";

const CONFIG_FILE: &str = "config.json";

/// The schema version this release writes. A file with a higher one is
/// refused: a change that an older release can ignore keeps the number.
pub const SCHEMA_VERSION: u32 = 1;
/// Of a file with the sign-in of an application. An older version would look for
/// its credential under another key, and a logout would leave it behind.
const WITH_APPLICATION: u32 = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "schema_version")]
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_account: Option<String>,
    /// By sign-in name, in lower case. The credentials are elsewhere.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub accounts: BTreeMap<String, Account>,
    /// Keys this release does not read, kept as they were.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Whom a sign-in name stands for. It is bound to one person and one app
/// registration until `auth logout`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub cloud: String,
    pub tenant_id: Guid,
    /// Who signed in. For an application, its client id.
    pub oid: Guid,
    pub client_id: Guid,
    /// The application itself signs in, and no person.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub application: bool,
    pub signed_in_at: String,
    /// The id of the environment that reads use when none is named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_environment: Option<String>,
    /// Which credential store holds the sign-in: `system` or `file`. It has no
    /// default: a guess would let a logout miss a credential in a file.
    pub store: String,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Account {
    /// Refuses a store that does not hold this sign-in: a logout there would
    /// find nothing, and leave the credential behind.
    pub fn check_store(&self, in_use: &str) -> Result<()> {
        if self.store == in_use {
            return Ok(());
        }
        Err(PaflowError::message(match self.store.as_str() {
            "file" => {
                "this sign-in is kept in a file; set PAFLOW_TOKEN_STORE=file to use it or to sign \
                 out"
            }
            _ => {
                "this sign-in is kept in the system's credential store; unset PAFLOW_TOKEN_STORE to \
                 use it or to sign out"
            }
        }))
    }

    /// Its key in the credential store.
    pub fn store_key(&self) -> String {
        if self.application {
            return crate::credential::application_key(
                &self.cloud,
                &self.tenant_id,
                &self.client_id,
            );
        }
        crate::credential::store_key(&self.cloud, &self.tenant_id, &self.oid, &self.client_id)
    }
}

fn schema_version() -> u32 {
    SCHEMA_VERSION
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: SCHEMA_VERSION,
            default_account: None,
            accounts: BTreeMap::new(),
            extra: BTreeMap::new(),
        }
    }
}

impl Config {
    /// The account to act as: the one asked for, else the default one, else
    /// the only one.
    pub fn account(&self, asked: Option<&str>) -> Result<(&str, &Account)> {
        let known = || self.accounts.keys().cloned().collect::<Vec<_>>().join(", ");
        if self.accounts.is_empty() {
            return Err(PaflowError::NotSignedIn);
        }
        let name = match (asked, &self.default_account) {
            (Some(asked), _) => asked.trim().to_lowercase(),
            (None, Some(name)) => name.clone(),
            (None, None) if self.accounts.len() == 1 => {
                self.accounts.keys().next().cloned().unwrap_or_default()
            }
            (None, None) => {
                return Err(PaflowError::message(format!(
                    "there is no default account; pass --account, or set one with 'paflow auth \
                     default'. Signed in: {}",
                    known()
                )))
            }
        };
        self.accounts
            .get_key_value(&name)
            .map(|(name, account)| (name.as_str(), account))
            .ok_or_else(|| {
                PaflowError::message(format!(
                    "no account of that name is signed in. Signed in: {}",
                    known()
                ))
            })
    }

    /// Loads `config.json` from `dir`. A missing directory or file is the
    /// default configuration. A linked directory or file is refused. Modes
    /// readable by others are tightened, with a warning written to
    /// `warnings` (the command's redacted stderr).
    ///
    /// This is the only way to load. The checks, in order:
    ///
    /// 1. The directory is inspected without following links; a link (any
    ///    reparse point on Windows) or a non-directory is refused.
    /// 2. `config.json` is looked up by name in it, inspected the same way,
    ///    opened, and read through that handle. The opened file's metadata
    ///    must match the inspection: device and inode on Unix, size and
    ///    modification time on Windows.
    /// 3. The directory is inspected again. On Unix its device and inode
    ///    must match step 1; on Windows only its kind is checked again.
    ///
    /// A directory replaced and put back between steps 1 and 3 is not
    /// detected: standard Rust cannot open a file relative to a directory
    /// handle, so this race is accepted.
    pub fn load(dir: &Path, warnings: &mut dyn Write) -> Result<Self> {
        let dir = normalise(dir);
        let Some(checked) = check_existing_dir(&dir, warnings)? else {
            return Ok(Self::default());
        };
        let config = Self::load_file(&dir.join(CONFIG_FILE), warnings)?;
        #[cfg(test)]
        tests::run_between_reads_hook();
        checked.still_the_same()?;
        Ok(config)
    }

    /// Loads one file. It is inspected without following links, then opened,
    /// and the opened file must be the one inspected; its mode is tightened
    /// and its contents read through that same handle.
    fn load_file(path: &Path, warnings: &mut dyn Write) -> Result<Self> {
        let metadata = match fs::symlink_metadata(path) {
            Ok(value) => value,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => return Err(error.into()),
        };
        if is_link_like(&metadata) {
            return Err(refusal(path, "is a link, refusing to load it"));
        }
        if !metadata.is_file() {
            return Err(refusal(path, "is not a regular file"));
        }
        let contents = read_verified(path, &metadata, warnings)?;
        let config: Self =
            serde_json::from_slice(&contents).map_err(|error| unreadable_json(path, &error))?;
        if config.version > WITH_APPLICATION {
            return Err(refusal(
                path,
                "was written by a newer paflow; install that version or a later one",
            ));
        }
        Ok(config)
    }

    /// Writes `config.json` into `dir` atomically, creating the directory
    /// tree privately first. A value the Redactor recognises (a registered
    /// secret or a JSON Web Token) is refused before anything is written.
    pub fn save(&self, dir: &Path, redactor: &Redactor) -> Result<()> {
        let mut value = serde_json::to_value(self)?;
        let application = self.accounts.values().any(|account| account.application);
        value["version"] = match application {
            true => WITH_APPLICATION.into(),
            false => SCHEMA_VERSION.into(),
        };
        let data = serde_json::to_vec_pretty(&value)?;
        // The value checks cover strings whose JSON escaping or percent
        // encoding hides a match;
        // the byte check covers numbers and everything else as written.
        if redactor.recognises_value(&value)
            || redactor.redact_value(&value) != value
            || redactor.recognises_bytes(&data)
        {
            return Err(PaflowError::message(
                "refusing to save config.json: a value in it looks like a secret (a token the \
                 tool holds, or a JSON Web Token); configuration never holds secrets",
            ));
        }
        let dir = normalise(dir);
        ensure_private_dir(&dir)?;
        replace_own_file(&dir.join(CONFIG_FILE), &data)
    }
}

/// A file that is not the JSON it should be. Serde's message quotes the
/// value it refused, which could be anything pasted into the file (a
/// signed URL, a token), so only its category and position are kept.
fn unreadable_json(path: &Path, error: &serde_json::Error) -> PaflowError {
    let problem = match error.classify() {
        serde_json::error::Category::Data => "holds a value of the wrong type or shape",
        serde_json::error::Category::Eof => "ends before its JSON is complete",
        serde_json::error::Category::Syntax | serde_json::error::Category::Io => {
            "is not valid JSON"
        }
    };
    PaflowError::message(format!(
        "{} {problem} (line {}, column {})",
        shown(path),
        error.line(),
        error.column()
    ))
}

/// The configuration directory: `override_dir` when given (from
/// `PAFLOW_CONFIG_DIR`, carried in `Env`), else `paflow` under the
/// platform configuration directory.
pub fn config_dir(override_dir: Option<&Path>) -> Result<PathBuf> {
    if let Some(dir) = override_dir {
        return Ok(normalise(dir));
    }
    dirs::config_dir()
        .map(|root| root.join(APP_DIR))
        .ok_or_else(|| PaflowError::message("could not determine the user configuration directory"))
}

/// An existing configuration directory, inspected without following links.
/// Its identity is checked again after the read (see `Config::load`).
/// When its mode must be tightened on Unix, it is opened, checked to be the
/// directory inspected, and changed through that handle, which is held
/// until the final check. If it cannot be opened (`PermissionDenied`, as
/// with mode 0310), no handle is kept: the mode is set by path after a
/// fresh inspection. A directory that needs no change is not opened, so
/// one the owner may search but not list (mode 0100) still works.
struct CheckedDir {
    path: PathBuf,
    metadata: fs::Metadata,
    #[cfg(unix)]
    _handle: Option<File>,
}

impl CheckedDir {
    /// Refuses if the directory was replaced, or became a link, since it
    /// was checked. On Windows only the kind is checked again, because a
    /// directory's size and modification time change with its entries.
    fn still_the_same(&self) -> Result<()> {
        let now = check_dir_kind(&self.path)?
            .ok_or_else(|| refusal(&self.path, "disappeared while it was being read"))?;
        if cfg!(unix) && !same_file(&self.metadata, &now) {
            return Err(refusal(&self.path, "changed while it was being read"));
        }
        Ok(())
    }
}

/// Checks an existing configuration directory before reading from it, and
/// tightens a mode open to others. `None` when it does not exist.
fn check_existing_dir(dir: &Path, warnings: &mut dyn Write) -> Result<Option<CheckedDir>> {
    let Some(metadata) = check_dir_kind(dir)? else {
        return Ok(None);
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = metadata.permissions().mode() & 0o777;
        let mut handle = None;
        if mode & 0o077 != 0 {
            writeln!(
                warnings,
                "warning: config directory {} has permissions {:o}, expected 700; fixing",
                shown(dir),
                mode
            )?;
            handle = tighten_dir(dir, &metadata)?;
        }
        Ok(Some(CheckedDir {
            path: dir.to_path_buf(),
            metadata,
            _handle: handle,
        }))
    }
    #[cfg(not(unix))]
    {
        let _ = warnings;
        Ok(Some(CheckedDir {
            path: dir.to_path_buf(),
            metadata,
        }))
    }
}

/// Sets mode 0700 on the inspected directory. Through a verified handle
/// when the directory can be opened; when it cannot (the owner may not list
/// it, as with mode 0310), by path after inspecting it again, which leaves
/// a short race between that inspection and the change.
#[cfg(unix)]
fn tighten_dir(dir: &Path, expected: &fs::Metadata) -> Result<Option<File>> {
    use std::os::unix::fs::PermissionsExt;
    match File::open(dir) {
        Ok(handle) => {
            let opened = handle.metadata()?;
            if !opened.is_dir() || !same_file(expected, &opened) {
                return Err(refusal(dir, "changed while it was being opened"));
            }
            handle.set_permissions(fs::Permissions::from_mode(0o700))?;
            Ok(Some(handle))
        }
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            let now = check_dir_kind(dir)?
                .ok_or_else(|| refusal(dir, "disappeared while it was being opened"))?;
            if !same_file(expected, &now) {
                return Err(refusal(dir, "changed while it was being opened"));
            }
            crate::files::set_mode(dir, 0o700)?;
            Ok(None)
        }
        Err(error) => Err(error.into()),
    }
}

/// Opens `path`, checks that the opened file is the one `expected`
/// describes (so a swap after inspection is refused), tightens its mode
/// through the handle, and reads it through the same handle.
fn read_verified(
    path: &Path,
    expected: &fs::Metadata,
    warnings: &mut dyn Write,
) -> Result<Vec<u8>> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        #[cfg(unix)]
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            repair_unreadable(path, expected, warnings)?;
            File::open(path)?
        }
        Err(error) => return Err(error.into()),
    };
    let opened = file.metadata()?;
    if !opened.is_file() || !same_file(expected, &opened) {
        return Err(refusal(path, "changed while it was being opened"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = opened.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            writeln!(
                warnings,
                "warning: config file {} has permissions {:o}, expected 600; fixing",
                shown(path),
                mode
            )?;
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
    }
    #[cfg(not(unix))]
    let _ = warnings;
    let mut contents = Vec::new();
    file.read_to_end(&mut contents)?;
    Ok(contents)
}

/// A config file its owner cannot read, such as mode 0240: open it for
/// writing only, check it is the file inspected, and set 0600 through that
/// handle. The caller then reopens it for reading and checks it again.
#[cfg(unix)]
fn repair_unreadable(path: &Path, expected: &fs::Metadata, warnings: &mut dyn Write) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let handle = fs::OpenOptions::new().write(true).open(path)?;
    let opened = handle.metadata()?;
    if !opened.is_file() || !same_file(expected, &opened) {
        return Err(refusal(path, "changed while it was being opened"));
    }
    writeln!(
        warnings,
        "warning: config file {} has permissions {:o}, expected 600; fixing",
        shown(path),
        opened.permissions().mode() & 0o777
    )?;
    handle.set_permissions(fs::Permissions::from_mode(0o600))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    fn no_warnings() -> Vec<u8> {
        Vec::new()
    }

    #[test]
    fn saving_keeps_keys_this_release_does_not_read() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("paflow");
        let stored = serde_json::json!({"version": 1, "later": {"x": [1, null]}});
        ensure_private_dir(&root).unwrap();
        fs::write(root.join("config.json"), stored.to_string()).unwrap();
        let config = Config::load(&root, &mut no_warnings()).unwrap();
        config.save(&root, &Redactor::new()).unwrap();
        let saved: Value =
            serde_json::from_slice(&fs::read(root.join("config.json")).unwrap()).unwrap();
        assert_eq!(saved, stored);
        assert_eq!(Config::load(&root, &mut no_warnings()).unwrap(), config);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
    }

    #[test]
    fn save_refuses_an_encoded_secret() {
        let dir = tempdir().unwrap();
        let redactor = Redactor::new();
        redactor.register("canary+slash/0001");
        let mut config = Config::default();
        config
            .extra
            .insert("later".into(), "x=canary%2Bslash%2F0001".into());
        assert!(config.save(dir.path(), &redactor).is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_file_from_a_newer_release_is_refused_and_one_without_a_version_is_read() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.json");
        fs::write(&path, br#"{"version": 3}"#).unwrap();
        let error = Config::load(dir.path(), &mut no_warnings())
            .unwrap_err()
            .to_string();
        assert!(error.contains("newer paflow"), "{error}");
        fs::write(&path, b"{}").unwrap();
        assert_eq!(
            Config::load(dir.path(), &mut no_warnings()).unwrap(),
            Config::default()
        );
    }

    #[test]
    fn a_wrong_value_in_config_is_not_repeated() {
        let dir = tempdir().unwrap();
        let marker = ["sample", "private"].concat();
        for (text, problem) in [
            (format!(r#"{{"version": "{marker}"}}"#), "wrong type"),
            (format!("{{{marker}"), "not valid JSON"),
        ] {
            fs::write(dir.path().join("config.json"), text).unwrap();
            let message = Config::load(dir.path(), &mut no_warnings())
                .unwrap_err()
                .to_string();
            assert!(!message.contains(&marker), "{message}");
            assert!(
                message.contains("config.json") && message.contains(problem),
                "{message}"
            );
        }
    }

    #[test]
    fn a_missing_directory_or_config_is_the_default() {
        let dir = tempdir().unwrap();
        assert_eq!(
            Config::load(dir.path(), &mut no_warnings()).unwrap(),
            Config::default()
        );
        assert_eq!(
            Config::load(&dir.path().join("absent"), &mut no_warnings()).unwrap(),
            Config::default()
        );
    }

    #[test]
    fn save_refuses_a_secret_or_a_jwt_before_writing() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("config.json"), b"{}").unwrap();
        let redactor = Redactor::new();
        redactor.register("canary-refresh-0001");
        let jwt = [
            "eyJ",
            "hbGciOiJub25lIn0",
            ".",
            "eyJzdWIiOiJ4In0",
            ".",
            "c2ln",
        ]
        .concat();
        for value in ["canary-refresh-0001", jwt.as_str()] {
            let mut config = Config::default();
            config
                .extra
                .insert("note".into(), Value::String(format!("x {value}")));
            let message = config.save(dir.path(), &redactor).unwrap_err().to_string();
            assert!(message.contains("looks like a secret"), "{message}");
            assert!(!message.contains(value), "{message}");
            assert_eq!(fs::read(dir.path().join("config.json")).unwrap(), b"{}");
        }
        let mut keyed = Config::default();
        keyed
            .extra
            .insert("canary-refresh-0001".into(), Value::Null);
        assert!(keyed.save(dir.path(), &redactor).is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn an_override_wins_over_the_platform_directory_and_is_normalised() {
        let dir = tempdir().unwrap();
        assert_eq!(config_dir(Some(dir.path())).unwrap(), dir.path());
        let trailing = PathBuf::from(format!("{}/", dir.path().display()));
        assert_eq!(config_dir(Some(&trailing)).unwrap(), dir.path());
    }

    #[test]
    fn save_refuses_a_registered_number() {
        let dir = tempdir().unwrap();
        let redactor = Redactor::new();
        redactor.register("4815162");
        let mut config = Config::default();
        config
            .extra
            .insert("later_count".into(), serde_json::json!(4815162));
        let message = config.save(dir.path(), &redactor).unwrap_err().to_string();
        assert!(message.contains("looks like a secret"), "{message}");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn an_owner_unreadable_config_is_repaired_and_read() {
        use std::os::unix::fs::PermissionsExt;
        for mode in [0o240, 0o644] {
            let dir = tempdir().unwrap();
            let path = dir.path().join("config.json");
            fs::write(&path, br#"{"marker":"kept"}"#).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            let mut warnings = Vec::new();
            let config = Config::load(dir.path(), &mut warnings).unwrap();
            assert_eq!(config.extra["marker"], "kept", "{mode:o}");
            let warnings = String::from_utf8(warnings).unwrap();
            assert!(warnings.contains("expected 600"), "{mode:o}: {warnings}");
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600,
                "{mode:o}"
            );
        }
    }

    thread_local! {
        static BETWEEN_READS: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
            std::cell::RefCell::new(None);
    }

    /// Called by `Config::load` between reading the file and checking the
    /// directory again; runs the hook a test installed on this thread.
    pub(super) fn run_between_reads_hook() {
        if let Some(hook) = BETWEEN_READS.with(|slot| slot.borrow_mut().take()) {
            hook();
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_directory_replaced_during_a_load_is_refused() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("paflow");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("config.json"), b"{}").unwrap();
        assert!(Config::load(&root, &mut no_warnings()).is_ok());
        let (moved, again) = (dir.path().join("moved"), root.clone());
        BETWEEN_READS.with(|slot| {
            *slot.borrow_mut() = Some(Box::new(move || {
                fs::rename(&again, &moved).unwrap();
                fs::create_dir(&again).unwrap();
            }));
        });
        let error = Config::load(&root, &mut no_warnings())
            .unwrap_err()
            .to_string();
        assert!(error.contains("changed while it was being read"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn a_directory_the_owner_cannot_list_still_loads() {
        use std::os::unix::fs::PermissionsExt;
        for mode in [0o100, 0o310] {
            let dir = tempdir().unwrap();
            let root = dir.path().join("paflow");
            fs::create_dir(&root).unwrap();
            fs::write(root.join("config.json"), br#"{"marker":"kept"}"#).unwrap();
            fs::set_permissions(root.join("config.json"), fs::Permissions::from_mode(0o600))
                .unwrap();
            fs::set_permissions(&root, fs::Permissions::from_mode(mode)).unwrap();
            let result = Config::load(&root, &mut no_warnings());
            let after = fs::metadata(&root).unwrap().permissions().mode() & 0o777;
            fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(result.unwrap().extra["marker"], "kept", "{mode:o}");
            let expected = if mode & 0o077 == 0 { mode } else { 0o700 };
            assert_eq!(after, expected, "{mode:o}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn files_are_0600_and_directories_0700() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempdir().unwrap();
        let root = dir.path().join("new-parent").join("paflow");
        Config::default().save(&root, &Redactor::new()).unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&root), 0o700);
        assert_eq!(mode(root.parent().unwrap()), 0o700, "created parents too");
        assert_eq!(mode(&root.join("config.json")), 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn readable_files_and_directories_are_tightened_on_load() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempdir().unwrap();
        let root = dir.path().join("paflow");
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
        let path = root.join("config.json");
        fs::write(&path, b"{}").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        let mut warnings = Vec::new();
        Config::load(&root, &mut warnings).unwrap();
        let warnings = String::from_utf8(warnings).unwrap();
        assert!(warnings.contains("expected 700"), "{warnings}");
        assert!(warnings.contains("expected 600"), "{warnings}");
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&root), 0o700);
        assert_eq!(mode(&path), 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn the_warning_path_is_sanitised() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempdir().unwrap();
        let root = dir.path().join("paf\u{1b}[31mlow");
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
        let mut warnings = Vec::new();
        Config::load(&root, &mut warnings).unwrap();
        let warnings = String::from_utf8(warnings).unwrap();
        assert!(!warnings.contains('\u{1b}'), "{warnings:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_file_swapped_after_inspection_is_refused() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.json");
        fs::write(&path, b"{}").unwrap();
        let inspected = fs::symlink_metadata(&path).unwrap();
        let other = dir.path().join("other.json");
        fs::write(&other, br#"{}"#).unwrap();
        fs::rename(&other, &path).unwrap();
        let error = read_verified(&path, &inspected, &mut no_warnings())
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("changed while it was being opened"),
            "{error}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_refused_at_every_level() {
        use std::os::unix::fs::symlink;
        let dir = tempdir().unwrap();
        let target = dir.path().join("target");
        fs::write(&target, b"{}").unwrap();
        let link = dir.path().join("config.json");
        symlink(&target, &link).unwrap();
        assert!(Config::load_file(&link, &mut no_warnings())
            .unwrap_err()
            .to_string()
            .contains("is a link"));
        assert!(replace_own_file(&link, b"{}")
            .unwrap_err()
            .to_string()
            .contains("is a link"));

        // A linked configuration root, with and without a trailing slash.
        let real_root = dir.path().join("real");
        fs::create_dir(&real_root).unwrap();
        fs::write(real_root.join("config.json"), b"{}").unwrap();
        let linked_root = dir.path().join("linked");
        symlink(&real_root, &linked_root).unwrap();
        let trailing = PathBuf::from(format!("{}/", linked_root.display()));
        for root in [&linked_root, &trailing] {
            for error in [
                Config::load(root, &mut no_warnings()).unwrap_err(),
                Config::default().save(root, &Redactor::new()).unwrap_err(),
                ensure_private_dir(root).unwrap_err(),
            ] {
                assert!(error.to_string().contains("is a link"), "{error}");
            }
        }
    }

    /// Junctions need no special privilege to create, unlike symlinks.
    #[cfg(windows)]
    fn junction(link: &Path, target: &Path) {
        let status = std::process::Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(link)
            .arg(target)
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J failed");
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_is_refused_as_the_configuration_directory() {
        let dir = tempdir().unwrap();
        let real_root = dir.path().join("real");
        fs::create_dir(&real_root).unwrap();
        fs::write(real_root.join("config.json"), b"{}").unwrap();
        let linked_root = dir.path().join("linked");
        junction(&linked_root, &real_root);
        assert!(is_link_like(&fs::symlink_metadata(&linked_root).unwrap()));
        for error in [
            Config::load(&linked_root, &mut no_warnings()).unwrap_err(),
            Config::default()
                .save(&linked_root, &Redactor::new())
                .unwrap_err(),
            ensure_private_dir(&linked_root).unwrap_err(),
        ] {
            assert!(error.to_string().contains("is a link"), "{error}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_plain_directory_is_not_mistaken_for_a_link() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("paflow");
        Config::default().save(&root, &Redactor::new()).unwrap();
        assert!(!is_link_like(&fs::symlink_metadata(&root).unwrap()));
        assert_eq!(
            Config::load(&root, &mut no_warnings()).unwrap(),
            Config::default()
        );
    }
}
