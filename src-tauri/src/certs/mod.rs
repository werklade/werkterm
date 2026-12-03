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
    path::Path,
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
};
use tauri::State;
use zeroize::Zeroizing;

const FAILED: &str = ui_code("CERT_FAILED");
const INVALID_INPUT: &str = ui_code("CERT_INVALID_INPUT");
const KEY_MISSING: &str = ui_code("CERT_KEY_MISSING");
const CSR_MISSING: &str = ui_code("CERT_CSR_MISSING");

#[derive(Default)]
struct Entry {
    key: Option<StoredKey>,
    csr: Option<CsrInfo>,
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

    fn store_key(&self, id: u64, key: StoredKey, info: KeyInfo) -> Result<KeyInfo, String> {
        let mut entries = self.entries()?;
        let entry = entries.get_mut(&id).ok_or(KEY_MISSING)?;
        *entry = Entry {
            key: Some(key),
            csr: None,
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
    state.entries()?.insert(id, Entry::default());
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
    if !state.entries()?.contains_key(&id) {
        return Err(KEY_MISSING.into());
    }
    let (key, info) = tokio::task::spawn_blocking(move || keys::generate(&kind, bits))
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

#[tauri::command]
pub fn cert_key_load(
    state: State<'_, CertState>,
    id: u64,
    path: String,
    passphrase: Option<String>,
) -> Result<KeyInfo, String> {
    let passphrase = self::passphrase(passphrase)?;
    if !state.entries()?.contains_key(&id) {
        return Err(KEY_MISSING.into());
    }
    let (key, info) = keys::load(Path::new(&path), passphrase.as_ref().map(|p| p.as_str()))?;
    state.store_key(id, key, info)
}

#[tauri::command]
pub fn cert_key_save(
    state: State<'_, CertState>,
    id: u64,
    path: String,
    passphrase: Option<String>,
    overwrite: bool,
) -> Result<(), String> {
    let passphrase = self::passphrase(passphrase)?;
    let entries = state.entries()?;
    let key = entries
        .get(&id)
        .and_then(|entry| entry.key.as_ref())
        .ok_or(KEY_MISSING)?;
    keys::save(
        key,
        Path::new(&path),
        passphrase.as_ref().map(|p| p.as_str()),
        overwrite,
    )
}

#[tauri::command]
pub fn cert_csr_create(
    state: State<'_, CertState>,
    id: u64,
    subject: CsrSubject,
    sans: Vec<CsrSan>,
) -> Result<CsrInfo, String> {
    let mut entries = state.entries()?;
    let entry = entries.get_mut(&id).ok_or(KEY_MISSING)?;
    let key = entry.key.as_ref().ok_or(KEY_MISSING)?;
    let info = csr::create(key, subject, sans)?;
    entry.csr = Some(info.clone());
    Ok(info)
}

#[tauri::command]
pub fn cert_csr_save(
    state: State<'_, CertState>,
    id: u64,
    path: String,
    overwrite: bool,
) -> Result<(), String> {
    let entries = state.entries()?;
    let csr = entries
        .get(&id)
        .and_then(|entry| entry.csr.as_ref())
        .ok_or(CSR_MISSING)?;
    write_atomic(Path::new(&path), csr.pem.as_bytes(), false, overwrite)
}

#[tauri::command]
pub fn cert_key_close(state: State<'_, CertState>, id: u64) -> Result<(), String> {
    state.entries()?.remove(&id);
    Ok(())
}

fn write_atomic(path: &Path, bytes: &[u8], private: bool, overwrite: bool) -> Result<(), String> {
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
    let mut file = builder.tempfile_in(parent).map_err(|_| FAILED)?;
    file.write_all(bytes)
        .and_then(|()| file.as_file().sync_all())
        .map_err(|_| FAILED)?;
    let result = if overwrite {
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
                .into()
        } else {
            FAILED.into()
        }
    })
}
