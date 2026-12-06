//! Apache certificate inventory over saved SSH sessions.
mod discovery;
mod exec;
pub(super) mod parse;
mod remote;
mod renewal;
mod verify;
mod write;

pub use discovery::{ServerScan, StoreSuggestion};

use crate::{
    certs::view::now_unix,
    commands::{PendingPrompts, SshPrompt, TauriPrompter},
    npm::transport::{IdleDeadline, Route, SshTransport},
    secrets::{delete_password, get_zeroizing_password, set_zeroizing_password},
    sessions::sessions_list,
    ui_error::{code_of, ui_err},
};
pub(crate) use discovery::SudoStatus;
pub(crate) use exec::{
    ExecChannel, ExecOutput, PasswordSource, SUDO_READY, SessionChannel, negotiate_sudo,
    sudo_command,
};
use remote::{Sftp, SshRemote};
use rsa::sha2::{Digest, Sha256};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, hash_map::Entry},
    fmt::Write,
    future::pending,
    hash::RandomState,
    pin::Pin,
    sync::{Arc, Mutex as MapMutex},
    time::Duration,
};
use tauri::{Manager, State, WebviewWindow, ipc::Channel};
use tokio::{
    sync::{Mutex, watch},
    task::JoinHandle,
    time::Instant,
};
use zeroize::Zeroizing;

const PHASE: Duration = Duration::from_secs(30);
const SCAN_BUDGET: Duration = Duration::from_secs(120);
const INVALID_CONFIG: &str = "SERVER_CERTS_INVALID_CONFIG";

fn error(code: &'static str) -> String {
    ui_err(code).into()
}

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ServerConfig {
    id: String,
    name: String,
    session_id: String,
    sudo: bool,
    scheme_folder: Option<String>,
    #[serde(default)]
    layout: StoreLayout,
    key_folder: Option<String>,
    csr_folder: Option<String>,
    #[serde(default = "default_warn_days")]
    warn_days: u16,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum StoreLayout {
    #[default]
    Flat,
    Nested,
}

const fn default_warn_days() -> u16 {
    30
}

impl ServerConfig {
    pub fn validate(&self) -> Result<(), String> {
        validate_id(&self.id)?;
        if self.name.is_empty()
            || self.name.chars().count() > 200
            || self.name.chars().any(char::is_control)
            || self.session_id.is_empty()
            || self.session_id.chars().any(char::is_control)
            || (matches!(self.layout, StoreLayout::Nested) && self.scheme_folder.is_none())
            || !(1..=365).contains(&self.warn_days)
            || [&self.scheme_folder, &self.key_folder, &self.csr_folder]
                .into_iter()
                .flatten()
                .any(|path| parse::validate_remote_path(path).is_err())
        {
            return Err(error(INVALID_CONFIG));
        }
        Ok(())
    }
}

fn validate_id(id: &str) -> Result<(), String> {
    if (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        Ok(())
    } else {
        Err(error(INVALID_CONFIG))
    }
}

fn valid_password(password: &str) -> bool {
    !password.is_empty() && !password.contains(['\n', '\r', '\0'])
}

fn account(id: &str) -> Result<String, String> {
    validate_id(id)?;
    Ok(format!("servercerts:{id}"))
}

fn binding_account(id: &str) -> String {
    format!("servercerts-binding:{id}")
}

fn session_binding(session_id: &str) -> String {
    // Saved sessions also accept IDs supplied by callers.
    let mut binding = String::with_capacity(64);
    for byte in Sha256::digest(session_id.as_bytes()) {
        write!(binding, "{byte:02x}").expect("writing to a String");
    }
    binding
}

async fn bound_password<F>(
    id: &str,
    session_id: &str,
    read: impl Fn(String) -> F,
) -> Result<Option<Zeroizing<String>>, String>
where
    F: Future<Output = Result<Option<Zeroizing<String>>, String>>,
{
    let password_account = account(id)?;
    let expected = session_binding(session_id);
    match read(binding_account(id)).await? {
        Some(binding) if *binding == expected => read(password_account).await,
        _ => Ok(None),
    }
}

type Slots = MapMutex<HashMap<String, Arc<Slot>>>;
type DetectionRuns = MapMutex<HashMap<(String, u32), watch::Sender<bool>>>;

#[derive(Default)]
pub struct ServerCertsManager {
    slots: Arc<Slots>,
    detection_runs: DetectionRuns,
    credentials: Mutex<()>,
    // Keep rejected credentials suppressed even after the idle SSH slot is removed.
    rejected: MapMutex<HashMap<String, u64>>,
    session_hasher: RandomState,
}

struct SudoScan<'a> {
    rejected: &'a MapMutex<HashMap<String, u64>>,
    id: &'a str,
    fingerprint: u64,
    status: SudoStatus,
    already_rejected: bool,
}

impl Drop for SudoScan<'_> {
    fn drop(&mut self) {
        if self.status == SudoStatus::WrongPassword && !self.already_rejected {
            self.rejected
                .lock()
                .unwrap()
                .insert(self.id.into(), self.fingerprint);
        }
    }
}

fn remove_idle_slot(slots: &Slots, id: &str, slot: Arc<Slot>) {
    let mut slots = slots.lock().unwrap();
    if Arc::strong_count(&slot) == 2
        && slots.get(id).is_some_and(|entry| Arc::ptr_eq(entry, &slot))
        && slot.state.try_lock().is_ok_and(|state| state.is_none())
    {
        slots.remove(id);
    }
    drop(slot);
}

struct Slot {
    state: Mutex<Option<CachedSsh>>,
    cancel: watch::Sender<bool>,
}

struct CachedSsh {
    // Drop the SFTP sessions before their underlying SSH transport.
    sftp: Sftp,
    transport: SshTransport,
    fingerprint: u64,
    sudo: bool,
    deadline: IdleDeadline,
    timer: JoinHandle<()>,
}

impl Drop for CachedSsh {
    fn drop(&mut self) {
        self.timer.abort();
    }
}

impl CachedSsh {
    fn new(
        transport: SshTransport,
        fingerprint: u64,
        server: &ServerConfig,
        slots: &Arc<Slots>,
        slot: &Arc<Slot>,
    ) -> Self {
        let slots = Arc::downgrade(slots);
        let id = server.id.clone();
        let deadline = IdleDeadline::after_use(Instant::now());
        let weak = Arc::downgrade(slot);
        let timer = tokio::spawn(async move {
            let mut remaining = deadline.remaining(Instant::now());
            loop {
                tokio::time::sleep(remaining).await;
                let Some(slot) = weak.upgrade() else { break };
                let mut state = slot.state.lock().await;
                let Some(ssh) = state.as_ref() else { break };
                remaining = ssh.deadline.remaining(Instant::now());
                if remaining.is_zero() {
                    *state = None;
                    drop(state);
                    if let Some(slots) = slots.upgrade() {
                        remove_idle_slot(&slots, &id, slot);
                    }
                    break;
                }
            }
        });
        Self {
            sftp: Sftp::default(),
            transport,
            fingerprint,
            sudo: server.sudo,
            deadline: IdleDeadline::after_use(Instant::now()),
            timer,
        }
    }
}

impl ServerCertsManager {
    fn sudo_scan<'a>(&'a self, server: &'a ServerConfig, fingerprint: u64) -> SudoScan<'a> {
        let mut rejected = self.rejected.lock().unwrap();
        if rejected
            .get(&server.id)
            .is_some_and(|saved| *saved != fingerprint)
        {
            rejected.remove(&server.id);
        }
        let already_rejected = rejected.contains_key(&server.id);
        SudoScan {
            rejected: &self.rejected,
            id: &server.id,
            fingerprint,
            already_rejected,
            status: if !server.sudo {
                SudoStatus::Off
            } else if already_rejected {
                SudoStatus::WrongPassword
            } else {
                SudoStatus::NotNeeded
            },
        }
    }

    async fn reset_password_state(&self, id: &str) {
        self.disconnect(id).await;
        self.rejected.lock().unwrap().remove(id);
    }

    fn slot(&self, id: &str) -> Arc<Slot> {
        self.slots
            .lock()
            .unwrap()
            .entry(id.to_owned())
            .or_insert_with(|| {
                Arc::new(Slot {
                    state: Mutex::default(),
                    cancel: watch::channel(false).0,
                })
            })
            .clone()
    }

    fn start_detection(&self, id: &str, run: u32) -> Result<watch::Receiver<bool>, String> {
        let mut runs = self.detection_runs.lock().unwrap();
        match runs.entry((id.to_owned(), run)) {
            Entry::Vacant(entry) => {
                let (cancel, receiver) = watch::channel(false);
                entry.insert(cancel);
                Ok(receiver)
            }
            // The cancel arrived before the run started: never connect.
            Entry::Occupied(entry) if *entry.get().borrow() => {
                entry.remove();
                Err(error("SERVER_CERTS_CANCELLED"))
            }
            Entry::Occupied(_) => Err(error(INVALID_CONFIG)),
        }
    }

    fn cancel_detection(&self, id: &str, run: u32) {
        // Leave a cancelled marker when the run has not registered yet.
        self.detection_runs
            .lock()
            .unwrap()
            .entry((id.to_owned(), run))
            .or_insert_with(|| watch::channel(false).0)
            .send_replace(true);
    }

    async fn disconnect(&self, id: &str) {
        let slot = self.slots.lock().unwrap().remove(id);
        if let Some(slot) = slot {
            slot.cancel.send_replace(true);
            *slot.state.lock().await = None;
        }
    }

    fn cancel_all(&self) -> impl Future<Output = ()> + use<> {
        let slots = std::mem::take(&mut *self.slots.lock().unwrap());
        for slot in slots.values() {
            slot.cancel.send_replace(true);
        }
        async move {
            for slot in slots.into_values() {
                *slot.state.lock().await = None;
            }
        }
    }

    pub(crate) fn close_tool_window(&self) {
        tauri::async_runtime::spawn(self.cancel_all());
    }
}

#[tauri::command]
pub async fn server_certs_scan(
    state: State<'_, ServerCertsManager>,
    window: WebviewWindow,
    on_prompt: Channel<SshPrompt>,
    server: ServerConfig,
) -> Result<ServerScan, String> {
    with_server_connection(
        state,
        window,
        on_prompt,
        server,
        ConnectionOperation::Scan,
        |remote, config, password, status| {
            Box::pin(discovery::discover(
                remote,
                config,
                now_unix(),
                password,
                status,
            ))
        },
    )
    .await
}

#[tauri::command]
pub async fn server_certs_renewal_plan(
    state: State<'_, ServerCertsManager>,
    window: WebviewWindow,
    on_prompt: Channel<SshPrompt>,
    server: ServerConfig,
    target: renewal::RenewalTarget,
    period: Option<renewal::RenewalMonths>,
) -> Result<renewal::RenewalPlan, String> {
    with_server_connection(
        state,
        window,
        on_prompt,
        server,
        ConnectionOperation::Scan,
        move |remote, config, password, status| {
            Box::pin(renewal::plan(
                remote,
                config,
                target,
                period,
                time::OffsetDateTime::now_utc(),
                password,
                status,
            ))
        },
    )
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn server_certs_renewal_prepare(
    state: State<'_, ServerCertsManager>,
    window: WebviewWindow,
    on_prompt: Channel<SshPrompt>,
    server: ServerConfig,
    target: renewal::RenewalTarget,
    period: Option<renewal::RenewalMonths>,
    expect: renewal::prepare::Expect,
    key: Option<renewal::prepare::Key>,
    subject_org: Option<String>,
    store: renewal::prepare::Store,
) -> Result<renewal::prepare::Prepared, String> {
    let options = renewal::prepare::Options {
        target,
        period,
        expect,
        key,
        subject_org,
        store,
    };
    with_server_connection(
        state,
        window,
        on_prompt,
        server,
        ConnectionOperation::Write,
        move |remote, config, password, status| {
            Box::pin(renewal::prepare::prepare(
                remote,
                config,
                password,
                status,
                options,
                time::OffsetDateTime::now_utc(),
            ))
        },
    )
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn server_certs_install_plan(
    state: State<'_, ServerCertsManager>,
    window: WebviewWindow,
    on_prompt: Channel<SshPrompt>,
    server: ServerConfig,
    target: renewal::RenewalTarget,
    period: renewal::RenewalMonths,
    key_path: String,
    csr_path: String,
    certificate_pem: String,
    chain_pem: Option<String>,
    bundle: bool,
) -> Result<renewal::install::InstallPlan, String> {
    let options = renewal::install::Options {
        target,
        period,
        key_path,
        csr_path,
        certificate_pem,
        chain_pem,
        bundle,
    };
    with_server_connection(
        state,
        window,
        on_prompt,
        server,
        ConnectionOperation::Scan,
        move |remote, config, password, status| {
            Box::pin(renewal::install::plan(
                remote,
                config,
                password,
                status,
                options,
                time::OffsetDateTime::now_utc(),
            ))
        },
    )
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn server_certs_install(
    state: State<'_, ServerCertsManager>,
    window: WebviewWindow,
    on_prompt: Channel<SshPrompt>,
    server: ServerConfig,
    target: renewal::RenewalTarget,
    period: renewal::RenewalMonths,
    key_path: String,
    csr_path: String,
    certificate_pem: String,
    chain_pem: Option<String>,
    bundle: bool,
    expect: renewal::install::InstallPlan,
) -> Result<renewal::install::InstallResult, String> {
    let options = renewal::install::Options {
        target,
        period,
        key_path,
        csr_path,
        certificate_pem,
        chain_pem,
        bundle,
    };
    with_server_connection(
        state,
        window,
        on_prompt,
        server,
        ConnectionOperation::Write,
        move |remote, config, password, status| {
            Box::pin(renewal::install::install(
                remote,
                config,
                password,
                status,
                options,
                expect,
                time::OffsetDateTime::now_utc(),
            ))
        },
    )
    .await
}

#[tauri::command]
pub async fn server_certs_reload(
    state: State<'_, ServerCertsManager>,
    window: WebviewWindow,
    on_prompt: Channel<SshPrompt>,
    server: ServerConfig,
    backup_dir: String,
) -> Result<renewal::install::reload::ReloadResult, String> {
    let backup_dir = renewal::install::reload::validate_backup_dir(&backup_dir)?;
    if !server.sudo {
        return Err(error("SERVER_CERTS_RELOAD_SUDO_REQUIRED"));
    }
    with_server_connection(
        state,
        window,
        on_prompt,
        server,
        ConnectionOperation::Write,
        move |remote, _, password, status| {
            Box::pin(async move {
                renewal::install::reload::reload(remote, password, status, &backup_dir).await
            })
        },
    )
    .await
}

#[tauri::command]
pub async fn server_certs_verify_served(
    window: WebviewWindow,
    session_id: String,
    port: Option<u16>,
    server_name: String,
    certificate_pem: String,
) -> Result<verify::VerifyServed, String> {
    if !matches!(window.label(), "main" | "tool-certificates") {
        return Err(error("SERVER_CERTS_UNAVAILABLE"));
    }
    let sessions = sessions_list(window.app_handle().clone()).await?;
    verify::verify_served(
        &sessions,
        &session_id,
        port.unwrap_or(443),
        &server_name,
        &certificate_pem,
    )
    .await
}

#[tauri::command]
pub async fn server_certs_detect_store(
    state: State<'_, ServerCertsManager>,
    window: WebviewWindow,
    on_prompt: Channel<SshPrompt>,
    mut server: ServerConfig,
    run: u32,
) -> Result<StoreSuggestion, String> {
    server.layout = StoreLayout::default();
    server.scheme_folder = None;
    server.key_folder = None;
    server.csr_folder = None;
    server.warn_days = default_warn_days();
    validate_id(&server.id)?;
    let id = server.id.clone();
    let cancel = state.start_detection(&id, run)?;
    let result = with_server_connection(
        state.clone(),
        window,
        on_prompt,
        server,
        ConnectionOperation::Detection(cancel),
        |remote, config, password, status| {
            Box::pin(discovery::detect_store(remote, config, password, status))
        },
    )
    .await;
    state.detection_runs.lock().unwrap().remove(&(id, run));
    result
}

#[tauri::command]
pub async fn server_certs_cancel_detect(
    state: State<'_, ServerCertsManager>,
    id: String,
    run: u32,
) -> Result<(), String> {
    validate_id(&id)?;
    state.cancel_detection(&id, run);
    Ok(())
}

enum ConnectionOperation {
    Scan,
    Detection(watch::Receiver<bool>),
    Write,
}

async fn with_server_connection<T>(
    state: State<'_, ServerCertsManager>,
    window: WebviewWindow,
    on_prompt: Channel<SshPrompt>,
    server: ServerConfig,
    mut kind: ConnectionOperation,
    operation: impl for<'a> FnOnce(
        &'a mut SshRemote<'_>,
        &'a ServerConfig,
        &'a PasswordSource<'a>,
        &'a mut SudoStatus,
    ) -> Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>,
) -> Result<T, String> {
    server.validate()?;
    let owner = match window.label() {
        "main" => "main",
        "tool-certificates" => "tool-certificates",
        _ => return Err(error("SERVER_CERTS_UNAVAILABLE")),
    };
    let slot = state.slot(&server.id);
    let mut cancel = slot.cancel.subscribe();
    let writes = matches!(kind, ConnectionOperation::Write);
    // Retain the lock on cancellation so a queued scan cannot reuse an interrupted session.
    let mut locked = None;
    let run = async {
        let cached = locked.insert(slot.state.lock().await);
        let app = window.app_handle();
        let sessions = sessions_list(app.clone()).await;
        let route = sessions
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|sessions| Route::lookup(Some(&server.session_id), sessions));
        let route = match route {
            Ok(route) => route,
            Err(error_value) => {
                **cached = None;
                return Err(if code_of(&error_value) == Some("NPM_SESSION_MISSING") {
                    error("SERVER_CERTS_SESSION_MISSING")
                } else {
                    error_value
                });
            }
        };
        let fingerprint = route.fingerprint(&state.session_hasher);
        if cached.as_ref().is_some_and(|ssh| {
            ssh.fingerprint != fingerprint
                || ssh.sudo != server.sudo
                || ssh.transport.is_closed()
                || ssh.deadline.remaining(Instant::now()).is_zero()
        }) {
            **cached = None;
        }
        if cached.is_none() {
            let prompter = Arc::new(TauriPrompter {
                closed: Some(app.clone()),
                owner,
                connect_token: u32::MAX,
                pending: app.state::<Arc<PendingPrompts>>().inner().clone(),
                send: Arc::new(move |prompt| on_prompt.send(prompt).is_ok()),
            });
            let transport = route.connect(prompter, slot.cancel.subscribe()).await?;
            **cached = Some(CachedSsh::new(
                transport,
                fingerprint,
                &server,
                &state.slots,
                &slot,
            ));
        }
        let ssh = cached.as_mut().expect("connected SSH transport");
        let mut remote = SshRemote {
            transport: &ssh.transport,
            sftp: &mut ssh.sftp,
        };
        let mut sudo = state.sudo_scan(&server, fingerprint);
        let manager = state.inner();
        let config = &server;
        let password: &exec::PasswordSource<'_> = &|| {
            let mut cancelled = slot.cancel.subscribe();
            Box::pin(async move {
                // A credential update signals disconnect while holding this lock.
                let _guard = tokio::select! {
                    biased;
                    _ = cancelled.wait_for(|cancelled| *cancelled) => {
                        return Err(error("SERVER_CERTS_DISCONNECTED"));
                    }
                    guard = manager.credentials.lock() => guard,
                };
                bound_password(&config.id, &config.session_id, get_zeroizing_password).await
            })
        };
        let operation = operation(&mut remote, &server, password, &mut sudo.status);
        let result = if writes {
            // The writer bounds its phases and must reach rollback after an error.
            operation.await
        } else {
            tokio::time::timeout(SCAN_BUDGET, operation)
                .await
                .unwrap_or_else(|_| Err(error("SERVER_CERTS_TIMEOUT")))
        };
        ssh.deadline = IdleDeadline::after_use(Instant::now());
        result
    };
    let result = tokio::select! {
        biased;
        _ = cancel.wait_for(|cancelled| *cancelled), if !writes => Err(error("SERVER_CERTS_DISCONNECTED")),
        _ = async {
            match &mut kind {
                ConnectionOperation::Detection(cancel) => {
                    let _ = cancel.wait_for(|cancelled| *cancelled).await;
                }
                _ => pending().await,
            }
        } => {
            if let Some(mut cached) = locked.take() {
                *cached = None;
            }
            Err(error("SERVER_CERTS_CANCELLED"))
        }
        result = run => result,
    };
    drop(locked);
    remove_idle_slot(&state.slots, &server.id, slot);
    result
}

#[tauri::command]
pub async fn server_certs_disconnect(
    state: State<'_, ServerCertsManager>,
    id: String,
) -> Result<(), String> {
    validate_id(&id)?;
    state.disconnect(&id).await;
    Ok(())
}

#[tauri::command]
pub async fn server_certs_disconnect_all(
    state: State<'_, ServerCertsManager>,
) -> Result<(), String> {
    state.cancel_all().await;
    Ok(())
}

#[tauri::command]
pub async fn server_certs_set_password(
    state: State<'_, ServerCertsManager>,
    id: String,
    session_id: String,
    password: String,
) -> Result<(), String> {
    let password = Zeroizing::new(password);
    let account = account(&id)?;
    if !valid_password(&password)
        || session_id.is_empty()
        || session_id.chars().any(char::is_control)
    {
        return Err(error(INVALID_CONFIG));
    }
    let _guard = state.credentials.lock().await;
    // Drop the connection and any remembered rejection before the keyring changes, so no scan
    // started in between can report the old rejection.
    state.reset_password_state(&id).await;
    let binding = binding_account(&id);
    // Invalidate the previous binding before replacing its password.
    set_zeroizing_password(binding.clone(), Zeroizing::new("-".into())).await?;
    set_zeroizing_password(account, password).await?;
    set_zeroizing_password(binding, Zeroizing::new(session_binding(&session_id))).await?;
    Ok(())
}

#[tauri::command]
pub async fn server_certs_has_password(
    state: State<'_, ServerCertsManager>,
    id: String,
    session_id: String,
) -> Result<bool, String> {
    let _guard = state.credentials.lock().await;
    Ok(bound_password(&id, &session_id, get_zeroizing_password)
        .await?
        .is_some())
}

#[tauri::command]
pub async fn server_certs_delete_password(
    state: State<'_, ServerCertsManager>,
    id: String,
) -> Result<(), String> {
    let account = account(&id)?;
    let _guard = state.credentials.lock().await;
    // Drop the connection and any remembered rejection before the keyring changes, so no scan
    // started in between can report the old rejection.
    state.reset_password_state(&id).await;
    let binding = delete_password(binding_account(&id)).await;
    let password = delete_password(account).await;
    binding.and(password)?;
    Ok(())
}

#[cfg(test)]
mod tests;
