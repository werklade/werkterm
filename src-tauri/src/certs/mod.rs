//! Certificate request creation and directory overview. IPC returns public data only.
pub mod archive;
pub mod bundle;
mod csr;
pub mod export;
pub mod fetch;
mod keys;
pub mod project;
pub mod renewal_record;
pub mod request;
mod secure;
// used by the server certificate commands (#67)
#[allow(dead_code)]
pub(crate) mod server;
pub mod store;
pub mod view;
pub mod watch;

pub(crate) use csr::dns_valid;
pub(crate) use request::deserialize_passphrase;

use crate::ui_error::{UiError, ui_code, ui_err};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

const FAILED: &str = ui_code("CERT_FAILED");
const INVALID_INPUT: &str = ui_code("CERT_INVALID_INPUT");

fn invalid(detail: &str) -> UiError {
    UiError::new(INVALID_INPUT).detail(detail)
}

fn absolute_path(path: String) -> Result<PathBuf, String> {
    let path = PathBuf::from(path);
    if path.is_absolute() {
        Ok(path)
    } else {
        Err(INVALID_INPUT.into())
    }
}

fn base_directory(path: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(path);
    if path.is_absolute() && fs::metadata(&path).is_ok_and(|metadata| metadata.is_dir()) {
        Ok(path)
    } else {
        Err(invalid("base_dir").into())
    }
}

fn file_error(error: io::Error) -> String {
    ui_err("CERT_FAILED")
        .detail(format!("{:?}", error.kind()))
        .into()
}

fn file_too_large(limit: &str) -> String {
    ui_err("CERT_FILE_TOO_LARGE").arg("limit", limit).into()
}

fn exists_error(path: &Path, error: io::Error) -> String {
    ui_err("EXISTS")
        .arg(
            "name",
            path.file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy(),
        )
        .detail(format!("{:?}", error.kind()))
        .into()
}

/// Writes through a temporary file in the target folder, so a failed write never touches an
/// existing file. Unix renames over the target; private files get mode 0600, others 0644.
/// Windows: private files get an owner-only DACL on the temporary file and are renamed into
/// place, keeping that DACL; other files replace an existing one with ReplaceFileW, which
/// keeps the existing file's ACL.
fn write_atomic(path: &Path, bytes: &[u8], private: bool, overwrite: bool) -> Result<(), String> {
    write_atomic_inner(path, bytes, private, overwrite, None)
}

fn write_atomic_inner(
    path: &Path,
    bytes: &[u8],
    private: bool,
    overwrite: bool,
    expected_folder: Option<&Path>,
) -> Result<(), String> {
    #[cfg(windows)]
    let replace_existing = overwrite && windows_file::existing_regular_file(path)?;
    #[cfg(not(windows))]
    let replace_existing = overwrite;
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let canonical_parent = parent.canonicalize().map_err(file_error)?;
    if expected_folder.is_some_and(|folder| folder != canonical_parent) {
        return Err(invalid("folder").into());
    }
    let mut file = tempfile::Builder::new()
        .tempfile_in(&canonical_parent)
        .map_err(file_error)?;
    if file.path().parent() != Some(canonical_parent.as_path()) {
        return Err(invalid("folder").into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.as_file()
            .set_permissions(std::fs::Permissions::from_mode(if private {
                0o600
            } else {
                0o644
            }))
            .map_err(file_error)?;
    }
    #[cfg(windows)]
    if private {
        secure::restrict_to_user(file.path(), false).map_err(secure::restrict_error)?;
    }
    file.write_all(bytes)
        .and_then(|()| file.as_file().sync_all())
        .map_err(file_error)?;
    if parent.canonicalize().map_err(file_error)? != canonical_parent {
        return Err(invalid("folder").into());
    }
    persist(path, file, private, replace_existing)
}

#[cfg(not(windows))]
fn persist(
    path: &Path,
    file: tempfile::NamedTempFile,
    _private: bool,
    replace_existing: bool,
) -> Result<(), String> {
    let result = if replace_existing {
        file.persist(path)
    } else {
        file.persist_noclobber(path)
    };
    result.map(|_| ()).map_err(|error| {
        if error.error.kind() == io::ErrorKind::AlreadyExists {
            exists_error(path, error.error)
        } else {
            file_error(error.error)
        }
    })
}

#[cfg(windows)]
fn persist(
    path: &Path,
    file: tempfile::NamedTempFile,
    private: bool,
    replace_existing: bool,
) -> Result<(), String> {
    let temp = file.into_temp_path();
    if replace_existing && !private {
        windows_file::replace(path, temp)
    } else {
        // A rename keeps the temporary file's own DACL; ReplaceFileW would copy the old one.
        windows_file::move_into_place(path, temp, replace_existing).map_err(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                exists_error(path, error)
            } else {
                file_error(error)
            }
        })
    }
}

#[cfg(windows)]
mod windows_file {
    use super::{file_error, secure::win::wide};
    use crate::ui_error::ui_err;
    use std::{io, os::windows::fs::OpenOptionsExt, path::Path};
    use windows_sys::Win32::{
        Foundation::ERROR_UNABLE_TO_MOVE_REPLACEMENT,
        Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
            FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, MOVEFILE_REPLACE_EXISTING,
            MOVEFILE_WRITE_THROUGH, MoveFileExW, REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW,
        },
    };

    /// False if the target is missing; an error if it is a folder, symlink or junction.
    pub(super) fn existing_regular_file(path: &Path) -> Result<bool, String> {
        // Inspect the entry itself, not the target of a symlink or junction.
        match std::fs::OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
        {
            Ok(file) => {
                if file.metadata().map_err(file_error)?.is_file() {
                    Ok(true)
                } else {
                    Err(file_error(io::ErrorKind::InvalidInput.into()))
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(file_error(error)),
        }
    }

    /// Renames the temporary file to `target` (replacing it only if asked); on failure the
    /// temporary file is removed and the target is untouched.
    pub(super) fn move_into_place(
        target: &Path,
        mut temp: tempfile::TempPath,
        replace_existing: bool,
    ) -> io::Result<()> {
        let flags = if replace_existing {
            MOVEFILE_WRITE_THROUGH | MOVEFILE_REPLACE_EXISTING
        } else {
            MOVEFILE_WRITE_THROUGH
        };
        let (from, to) = (wide(&temp), wide(target));
        // SAFETY: both paths are NUL-terminated.
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), flags) } == 0 {
            return Err(io::Error::last_os_error());
        }
        temp.disable_cleanup(true);
        Ok(())
    }

    /// Swaps the temporary file in for the existing `target`, keeping the target's ACL;
    /// a failure leaves the old file intact.
    pub(super) fn replace(target: &Path, mut temp: tempfile::TempPath) -> Result<(), String> {
        let (target_wide, temp_wide) = (wide(target), wide(&temp));
        // SAFETY: both paths are NUL-terminated; no backup file, reserved pointers are null.
        let ok = unsafe {
            ReplaceFileW(
                target_wide.as_ptr(),
                temp_wide.as_ptr(),
                std::ptr::null(),
                REPLACEFILE_IGNORE_MERGE_ERRORS,
                std::ptr::null(),
                std::ptr::null(),
            )
        };
        if ok != 0 {
            temp.disable_cleanup(true);
            return Ok(());
        }
        let error = io::Error::last_os_error();
        // Without a backup name this code means the old file is already gone and the new
        // content still sits under the temporary name: move it into place.
        if error.raw_os_error() != Some(ERROR_UNABLE_TO_MOVE_REPLACEMENT as i32) {
            return Err(file_error(error));
        }
        let (from, to) = (wide(&temp), wide(target));
        // SAFETY: both paths are NUL-terminated.
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) } != 0 {
            temp.disable_cleanup(true);
            return Ok(());
        }
        let error = io::Error::last_os_error();
        // Never delete the only remaining copy of the new content.
        temp.disable_cleanup(true);
        Err(ui_err("CERT_FAILED")
            .detail(format!(
                "{:?}; content kept in {}",
                error.kind(),
                temp.display()
            ))
            .into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overwrites_regular_files_and_refuses_folders() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("export.pem");
        write_atomic(&path, b"old content", false, false).unwrap();
        assert!(
            write_atomic(&path, b"new", false, false)
                .unwrap_err()
                .contains("EXISTS")
        );
        assert_eq!(fs::read(&path).unwrap(), b"old content");
        write_atomic(&path, b"new", false, true).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        write_atomic(&path, b"private content", true, true).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"private content");
        #[cfg(windows)]
        secure::tests::assert_owner_only(&path, 0);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }

        let folder = temp.path().join("folder");
        fs::create_dir(&folder).unwrap();
        assert!(write_atomic(&folder, b"data", false, true).is_err());
        assert!(folder.is_dir());
        // No temporary files are left behind.
        let mut names: Vec<_> = fs::read_dir(temp.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        assert_eq!(names, ["export.pem", "folder"]);
    }

    #[cfg(windows)]
    #[test]
    fn private_new_files_are_owner_only() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("example.key");
        write_atomic(&path, b"secret", true, false).unwrap();
        secure::tests::assert_owner_only(&path, 0);
    }

    #[cfg(windows)]
    #[test]
    fn private_overwrite_drops_a_broad_existing_dacl_and_public_overwrite_keeps_it() {
        let temp = tempfile::tempdir().unwrap();
        let user = secure::win::current_user_sid().unwrap();
        let broad = format!("D:P(A;;FA;;;{user})(A;;FR;;;WD)");
        let everyone_reads = |path: &Path| {
            secure::tests::read_dacl(path)
                .1
                .iter()
                .any(|(_, _, _, sid)| sid == "S-1-1-0")
        };

        let key = temp.path().join("example.pfx");
        fs::write(&key, b"old").unwrap();
        secure::win::set_dacl(&key, &broad).unwrap();
        assert!(everyone_reads(&key));
        write_atomic(&key, b"secret", true, true).unwrap();
        assert_eq!(fs::read(&key).unwrap(), b"secret");
        secure::tests::assert_owner_only(&key, 0);

        let public = temp.path().join("example.pem");
        fs::write(&public, b"old").unwrap();
        secure::win::set_dacl(&public, &broad).unwrap();
        write_atomic(&public, b"certificate", false, true).unwrap();
        assert_eq!(fs::read(&public).unwrap(), b"certificate");
        assert!(everyone_reads(&public));
    }

    #[cfg(windows)]
    #[test]
    fn writes_and_overwrites_beyond_max_path() {
        let temp = tempfile::tempdir().unwrap();
        let mut folder = temp.path().to_path_buf();
        while folder.as_os_str().len() < 300 {
            folder.push("b".repeat(40));
        }
        fs::create_dir_all(&folder).unwrap();
        for private in [false, true] {
            let path = folder.join(format!("export-{private}.pem"));
            write_atomic(&path, b"first", private, false).unwrap();
            write_atomic(&path, b"second", private, true).unwrap();
            assert_eq!(fs::read(&path).unwrap(), b"second");
            if private {
                secure::tests::assert_owner_only(&path, 0);
            }
        }
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
    }
}
