//! Private keys stay in backend-owned tool entries. IPC returns public data only.
mod csr;
pub mod fetch;
mod keys;
pub mod view;

use self::{
    csr::{CsrInfo, CsrSan, CsrSubject},
    keys::{KeyInfo, StoredKey},
};
use crate::ui_error::{ui_code, ui_err};
use serde::Serialize;
use std::{
    collections::HashMap,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
};
use tauri::{State, async_runtime::spawn_blocking};
use zeroize::Zeroizing;

const FAILED: &str = ui_code("CERT_FAILED");
const INVALID_INPUT: &str = ui_code("CERT_INVALID_INPUT");
const KEY_MISSING: &str = ui_code("CERT_KEY_MISSING");
const CSR_MISSING: &str = ui_code("CERT_CSR_MISSING");

#[derive(Default)]
struct Entry {
    key: Option<StoredKey>,
    csr: Option<CsrInfo>,
    key_revision: u64,
}

#[derive(Default)]
pub struct CertState {
    entries: Mutex<HashMap<u64, Entry>>,
    next: AtomicU64,
}

impl CertState {
    fn entries(&self) -> Result<MutexGuard<'_, HashMap<u64, Entry>>, String> {
        self.entries.lock().map_err(|_| FAILED.into())
    }

    fn ensure_open(&self, id: u64) -> Result<(), String> {
        self.entries()?.get(&id).map(|_| ()).ok_or(FAILED.into())
    }

    fn key_snapshot(&self, id: u64) -> Result<(StoredKey, u64), String> {
        let entries = self.entries()?;
        let entry = entries.get(&id).ok_or(FAILED)?;
        let key = entry.key.as_ref().ok_or(KEY_MISSING)?;
        Ok((key.clone(), entry.key_revision))
    }

    fn store_key(&self, id: u64, key: StoredKey, info: KeyInfo) -> Result<KeyInfo, String> {
        let mut entries = self.entries()?;
        let entry = entries.get_mut(&id).ok_or(FAILED)?;
        *entry = Entry {
            key: Some(key),
            csr: None,
            key_revision: entry.key_revision + 1,
        };
        Ok(info)
    }
}

#[derive(Serialize)]
pub struct CertStart {
    id: u64,
    directory: String,
}

#[tauri::command]
pub fn cert_key_begin(state: State<'_, CertState>) -> Result<CertStart, String> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .ok_or(ui_code("HOME_NOT_FOUND"))?;
    let id = state.next.fetch_add(1, Ordering::Relaxed) + 1;
    let mut entries = state.entries()?;
    entries.clear();
    entries.insert(id, Entry::default());
    Ok(CertStart {
        id,
        directory: Path::new(&home).to_string_lossy().into_owned(),
    })
}

#[tauri::command]
pub async fn cert_key_generate(
    state: State<'_, CertState>,
    id: u64,
    kind: String,
    bits: Option<u32>,
) -> Result<KeyInfo, String> {
    state.ensure_open(id)?;
    let (key, info) = spawn_blocking(move || keys::generate(&kind, bits))
        .await
        .map_err(|_| FAILED)??;
    state.store_key(id, key, info)
}

fn passphrase(value: Option<String>) -> Result<Option<Zeroizing<String>>, String> {
    let value = value.map(Zeroizing::new);
    if value.as_ref().is_some_and(|text| text.len() > 4096) {
        return Err(INVALID_INPUT.into());
    }
    Ok(value)
}

fn absolute_path(path: String) -> Result<PathBuf, String> {
    let path = PathBuf::from(path);
    if !path.is_absolute() {
        return Err(INVALID_INPUT.into());
    }
    Ok(path)
}

#[tauri::command]
pub async fn cert_key_load(
    state: State<'_, CertState>,
    id: u64,
    path: String,
    passphrase: Option<String>,
) -> Result<KeyInfo, String> {
    let passphrase = self::passphrase(passphrase)?;
    let path = absolute_path(path)?;
    state.ensure_open(id)?;
    let (key, info) =
        spawn_blocking(move || keys::load(&path, passphrase.as_deref().map(String::as_str)))
            .await
            .map_err(|_| FAILED)??;
    state.store_key(id, key, info)
}

#[tauri::command]
pub async fn cert_key_save(
    state: State<'_, CertState>,
    id: u64,
    path: String,
    passphrase: Option<String>,
    overwrite: bool,
) -> Result<(), String> {
    let passphrase = self::passphrase(passphrase)?;
    let path = absolute_path(path)?;
    let (key, _) = state.key_snapshot(id)?;
    let result = spawn_blocking(move || {
        keys::save(
            &key,
            &path,
            passphrase.as_deref().map(String::as_str),
            overwrite,
        )
    })
    .await
    .map_err(|_| FAILED)?;
    state.ensure_open(id)?;
    result
}

#[tauri::command]
pub async fn cert_csr_create(
    state: State<'_, CertState>,
    id: u64,
    subject: CsrSubject,
    sans: Vec<CsrSan>,
) -> Result<CsrInfo, String> {
    let (key, revision) = state.key_snapshot(id)?;
    let info = spawn_blocking(move || csr::create(&key, subject, sans))
        .await
        .map_err(|_| FAILED)?;
    let mut entries = state.entries()?;
    let entry = entries.get_mut(&id).ok_or(FAILED)?;
    if entry.key_revision != revision {
        return Err(FAILED.into());
    }
    let info = info?;
    entry.csr = Some(info.clone());
    Ok(info)
}

#[tauri::command]
pub async fn cert_csr_save(
    state: State<'_, CertState>,
    id: u64,
    path: String,
    overwrite: bool,
) -> Result<(), String> {
    let path = absolute_path(path)?;
    let pem = state
        .entries()?
        .get(&id)
        .ok_or(FAILED)?
        .csr
        .as_ref()
        .ok_or(CSR_MISSING)?
        .pem
        .clone();
    let result = spawn_blocking(move || write_atomic(&path, pem.as_bytes(), false, overwrite))
        .await
        .map_err(|_| FAILED)?;
    state.ensure_open(id)?;
    result
}

#[tauri::command]
pub fn cert_key_close(state: State<'_, CertState>, id: u64) -> Result<(), String> {
    state.entries()?.remove(&id);
    Ok(())
}

fn file_error(error: io::Error) -> String {
    ui_err("CERT_FAILED")
        .detail(format!("{:?}", error.kind()))
        .into()
}

fn file_too_large(limit: &str) -> String {
    ui_err("CERT_FILE_TOO_LARGE").arg("limit", limit).into()
}

/// Windows overwrites the existing file in place to preserve its ACL.
/// New files and Unix overwrites use an atomic persist; Unix private files use mode 0600.
fn write_atomic(path: &Path, bytes: &[u8], private: bool, overwrite: bool) -> Result<(), String> {
    #[cfg(windows)]
    if overwrite {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        };

        match std::fs::OpenOptions::new()
            .write(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
        {
            Ok(mut file) => {
                // Check the open handle before truncating so a symlink cannot redirect a write.
                if !file.metadata().map_err(file_error)?.is_file() {
                    return Err(file_error(io::ErrorKind::InvalidInput.into()));
                }
                return file
                    .set_len(0)
                    .and_then(|()| file.write_all(bytes))
                    .and_then(|()| file.sync_all())
                    .map_err(file_error);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(file_error(error)),
        }
    }

    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(if private {
            0o600
        } else {
            0o644
        }));
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut file = builder.tempfile_in(parent).map_err(file_error)?;
    file.write_all(bytes)
        .and_then(|()| file.as_file().sync_all())
        .map_err(file_error)?;
    let result = if overwrite && !cfg!(windows) {
        file.persist(path)
    } else {
        file.persist_noclobber(path)
    };
    result.map(|_| ()).map_err(|error| {
        if error.error.kind() == io::ErrorKind::AlreadyExists {
            ui_err("EXISTS")
                .arg(
                    "name",
                    path.file_name()
                        .unwrap_or(path.as_os_str())
                        .to_string_lossy(),
                )
                .detail(format!("{:?}", error.error.kind()))
                .into()
        } else {
            file_error(error.error)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_and_relative_paths() {
        for path in ["", "key.pem", "./request.pem"] {
            assert_eq!(absolute_path(path.into()).unwrap_err(), INVALID_INPUT);
        }
        let absolute = std::env::temp_dir().join("key.pem");
        assert_eq!(
            absolute_path(absolute.to_str().unwrap().into()).unwrap(),
            absolute
        );
    }
}
