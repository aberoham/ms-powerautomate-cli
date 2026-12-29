//! The one way a file is written (`docs/SPEC.md` section 7.5, R-38).
//!
//! A file that a person named goes through `NewFile`: a private temporary
//! file beside the destination, then one operation that puts it in place and
//! fails if the name exists. The tool's own files go through
//! `replace_own_file`, which replaces the old one atomically.
//!
//! In both, a link at the destination is refused, and the temporary file is
//! removed when anything fails. A link in the folders above the destination
//! is followed: `/tmp` is one on macOS.
//!
//! Two limits. On Windows the file takes its access list from the folder it is
//! in: the tool sets none. And a folder where other people may rename files is
//! not a safe place to save to, because they could change the temporary file.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;

use crate::error::{PaflowError, Result};
use crate::output::sanitize;

const TEMPORARY_PREFIX: &str = ".paflow-";

/// Whether a file that already has the name may be replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Existing {
    Keep,
    /// `--force`.
    Replace,
}

/// A file being written for a person, which appears under its name only when
/// `place` succeeds. Dropping it, as an interrupted command does, removes
/// what was written.
#[derive(Debug)]
pub struct NewFile {
    file: NamedTempFile,
    destination: PathBuf,
    existing: Existing,
    limit: u64,
    written: u64,
    /// A write failed, so the content is not whole.
    broken: bool,
}

impl NewFile {
    /// Checks the destination and creates the temporary file beside it, with
    /// mode 0600 on Unix. At most `limit` bytes can be written.
    pub fn create(destination: &Path, existing: Existing, limit: u64) -> Result<Self> {
        let text = destination.to_string_lossy();
        // `Path` reads both `new/` and `new/.` as a file named `new`.
        let last = text.rsplit(std::path::is_separator).next();
        if destination.file_name().is_none() || matches!(last, Some("" | ".")) {
            return Err(PaflowError::message(format!(
                "{} names a folder; give the name of a file",
                shown(destination)
            )));
        }
        check_destination(destination, existing)?;
        let folder = folder_of(destination);
        let file = temporary_in(&folder).map_err(|error| {
            PaflowError::Io(error).context(format!("creating a file in {}", shown(&folder)))
        })?;
        Ok(Self {
            file,
            destination: destination.to_path_buf(),
            existing,
            limit,
            written: 0,
            broken: false,
        })
    }

    /// Appends one piece of the content. After a failure the file can no
    /// longer be placed.
    pub fn append(&mut self, piece: &[u8]) -> Result<()> {
        let written = self.written.saturating_add(piece.len() as u64);
        if written > self.limit {
            self.broken = true;
            return Err(PaflowError::TooLarge {
                what: shown(&self.destination),
                limit: self.limit,
            });
        }
        if let Err(error) = self.file.write_all(piece) {
            self.broken = true;
            return Err(self.failed(error));
        }
        self.written = written;
        Ok(())
    }

    /// How many bytes were written so far.
    pub fn written(&self) -> u64 {
        self.written
    }

    /// Puts the file in place under its name. The operation itself refuses a
    /// name that exists, so a file that appeared since `create` is kept. With
    /// `Existing::Replace` it takes the place of a plain file, and never
    /// writes through a link: one that appears at the last moment is itself
    /// replaced.
    pub fn place(self) -> Result<PathBuf> {
        if self.broken {
            return Err(PaflowError::message(format!(
                "{} was not saved, because writing it failed part way",
                shown(&self.destination)
            )));
        }
        self.file
            .as_file()
            .sync_all()
            .map_err(|error| self.failed(error))?;
        check_destination(&self.destination, self.existing)?;
        let Self {
            file,
            destination,
            existing,
            ..
        } = self;
        let placed = match existing {
            Existing::Keep => file.persist_noclobber(&destination),
            Existing::Replace => file.persist(&destination),
        };
        match placed {
            Ok(_) => Ok(destination),
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                Err(PaflowError::TargetExists(shown(&destination)))
            }
            Err(error) => Err(saving(&destination, error.error)),
        }
    }

    fn failed(&self, error: io::Error) -> PaflowError {
        saving(&self.destination, error)
    }
}

fn saving(destination: &Path, error: io::Error) -> PaflowError {
    PaflowError::Io(error).context(format!("saving {}", shown(destination)))
}

/// Refuses a destination that exists, unless it is a plain file that may be
/// replaced.
fn check_destination(path: &Path, existing: Existing) -> Result<()> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(PaflowError::Io(error).context(shown(path))),
        Ok(found) if is_link_like(&found) => {
            Err(refusal(path, "is a link, refusing to write to it"))
        }
        Ok(found) if !found.is_file() => Err(refusal(
            path,
            "exists and is not a plain file, so it is not replaced",
        )),
        Ok(_) if existing == Existing::Replace => Ok(()),
        Ok(_) => Err(PaflowError::TargetExists(shown(path))),
    }
}

/// Writes one of the tool's own files whole, or not at all: a private
/// temporary file in the same folder, synced, then renamed over the old one,
/// so readers never see a part. A missing folder is created with mode 0700.
pub fn replace_own_file(path: &Path, data: &[u8]) -> Result<()> {
    let folder = normalise(&folder_of(path));
    if check_dir_kind(&folder)?.is_none() {
        ensure_private_dir(&folder)?;
    }
    check_destination(path, Existing::Replace)?;
    let mut file = temporary_in(&folder)?;
    file.write_all(data)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

/// A new file with a random name, created exclusively and, on Unix, with
/// mode 0600. It is removed when dropped.
fn temporary_in(folder: &Path) -> io::Result<NamedTempFile> {
    tempfile::Builder::new()
        .prefix(TEMPORARY_PREFIX)
        .tempfile_in(folder)
}

/// Creates `path` and any missing parents, created with mode 0700 on Unix,
/// and sets 0700 on `path` itself. A link at `path`, before or after
/// creation, or a non-directory, is refused.
pub fn ensure_private_dir(path: &Path) -> Result<()> {
    let path = normalise(path);
    check_dir_kind(&path)?;
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&path)?;
    check_dir_kind(&path)?;
    set_mode(&path, 0o700)
}

/// The folder that holds `path`; `.` for a bare file name.
fn folder_of(path: &Path) -> PathBuf {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// Removes trailing separators and `.` components, so that checking
/// `dir/` without following links checks `dir` itself and not its target.
pub(crate) fn normalise(path: &Path) -> PathBuf {
    let normalised: PathBuf = path.components().collect();
    if normalised.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        normalised
    }
}

/// Whether metadata read without following links shows a link: a symlink,
/// or on Windows any reparse point, junctions included.
pub(crate) fn is_link_like(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink() || is_reparse_point(metadata)
}

#[cfg(windows)]
fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_metadata: &fs::Metadata) -> bool {
    false
}

/// Refuses a link or a non-directory at `path`; a missing path passes.
pub(crate) fn check_dir_kind(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if is_link_like(&metadata) => {
            Err(refusal(path, "is a link, refusing to use it"))
        }
        Ok(metadata) if !metadata.is_dir() => Err(refusal(path, "is not a directory")),
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn set_mode(path: &Path, mode: u32) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
    Ok(())
}

/// A path as shown to a person: sanitised, since it may come from the
/// environment.
pub(crate) fn shown(path: &Path) -> String {
    sanitize(&path.display().to_string())
}

pub(crate) fn refusal(path: &Path, reason: &str) -> PaflowError {
    PaflowError::message(format!("{} {reason}", shown(path)))
}

/// Whether two metadata records describe the same file. On Unix this is
/// the device and inode; elsewhere the size and modification time, a
/// weaker check, since Windows reports file ids only through unstable APIs.
pub(crate) fn same_file(first: &fs::Metadata, second: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        first.dev() == second.dev() && first.ino() == second.ino()
    }
    #[cfg(not(unix))]
    {
        first.len() == second.len() && first.modified().ok() == second.modified().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_destination_that_names_no_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        for text in ["", "/", "..", "new/", "new/."] {
            let path = PathBuf::from(format!("{}/{text}", dir.path().display()));
            assert!(
                NewFile::create(&path, Existing::Replace, 10).is_err(),
                "{text:?}"
            );
        }
        assert!(NewFile::create(Path::new(""), Existing::Keep, 10).is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_bare_file_name_is_in_the_current_folder() {
        assert_eq!(folder_of(Path::new("a.json")), PathBuf::from("."));
        assert_eq!(folder_of(Path::new("x/a.json")), PathBuf::from("x"));
    }

    #[cfg(unix)]
    #[test]
    fn an_own_file_is_not_written_through_a_linked_folder() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("real")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("real"), dir.path().join("link")).unwrap();
        for text in ["link/a.json", "link/./a.json", "link//a.json"] {
            assert!(
                replace_own_file(&dir.path().join(text), b"x").is_err(),
                "{text}"
            );
        }
        assert_eq!(fs::read_dir(dir.path().join("real")).unwrap().count(), 0);
    }

    #[test]
    fn an_own_file_is_replaced_whole_and_leaves_nothing_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("made/config.json");
        for data in ["first, and longer", "second"] {
            replace_own_file(&path, data.as_bytes()).unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), data);
        }
        assert_eq!(
            fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1,
            "a temporary file was left"
        );
    }
}
