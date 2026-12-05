//! On-demand NPM certificate inventory. Credentials and cached transports are memory-only.
mod client;
#[cfg(test)]
mod tests;
pub(crate) mod transport;
mod write;
pub use write::{AssignInput, CertificateInput, LetsEncryptInput, UploadInput};

use crate::{
    commands::{PendingPrompts, SshPrompt, TauriPrompter},
    sessions::sessions_list,
    ui_error::ui_err,
};
use client::{Client, Token};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    hash::RandomState,
    sync::{
        Arc, Mutex as MapMutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tauri::{Manager, State, ipc::Channel};
use tokio::{
    sync::{Mutex, watch},
    task::JoinHandle,
    time::Instant,
};
use transport::{IdleDeadline, Route, SshTransport};
use zeroize::Zeroizing;

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum Transport {
    Ssh,
    Https,
    Http,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", try_from = "ConnectionInput")]
pub struct NpmConnection {
    id: String,
    name: String,
    transport: Transport,
    session_id: Option<String>,
    host: String,
    port: u16,
    email: String,
    pinned_sha256: Option<String>,
    allow_http: bool,
    #[cfg(test)]
    #[serde(skip)]
    test_streams: Option<tokio::sync::mpsc::Sender<tokio::io::DuplexStream>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConnectionInput {
    id: String,
    name: String,
    transport: Transport,
    session_id: Option<String>,
    host: Option<String>,
    port: Option<u16>,
    email: String,
    pinned_sha256: Option<String>,
    #[serde(default)]
    allow_http: bool,
}

impl TryFrom<ConnectionInput> for NpmConnection {
    type Error = String;

    fn try_from(input: ConnectionInput) -> Result<Self, Self::Error> {
        let ssh = input.transport == Transport::Ssh;
        Ok(Self {
            id: input.id,
            name: input.name,
            transport: input.transport,
            session_id: input.session_id,
            host: input
                .host
                .or_else(|| ssh.then(|| "localhost".to_owned()))
                .ok_or_else(|| ui_err("NPM_INVALID_CONNECTION"))?,
            port: input
                .port
                .or_else(|| ssh.then_some(81))
                .ok_or_else(|| ui_err("NPM_INVALID_CONNECTION"))?,
            email: input.email,
            pinned_sha256: input.pinned_sha256,
            allow_http: input.allow_http,
            #[cfg(test)]
            test_streams: None,
        })
    }
}

fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

impl NpmConnection {
    fn validate(&self) -> Result<(), String> {
        let address = self.address();
        let bracketed = address != self.host;
        if !valid_id(&self.id)
            || !(1..=100).contains(&self.name.chars().count())
            || !(1..=254).contains(&self.email.chars().count())
            || self.port == 0
            || self
                .host
                .chars()
                .any(|ch| ch.is_whitespace() || ch.is_control())
            || (bracketed && address.parse::<std::net::Ipv6Addr>().is_err())
            || rustls::pki_types::ServerName::try_from(address).is_err()
            || (self.transport != Transport::Ssh && self.session_id.is_some())
            || self.pinned_sha256.as_ref().is_some_and(|pin| {
                self.transport != Transport::Https
                    || pin.len() != 64
                    || !pin
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
            })
        {
            return Err(ui_err("NPM_INVALID_CONNECTION").into());
        }
        if self.transport == Transport::Http && !self.allow_http {
            return Err(ui_err("NPM_HTTP_NOT_ALLOWED").into());
        }
        Ok(())
    }

    fn address(&self) -> &str {
        self.host
            .strip_prefix('[')
            .and_then(|host| host.strip_suffix(']'))
            .unwrap_or(&self.host)
    }

    fn authority(&self) -> String {
        let host = self.address();
        if host.contains(':') {
            format!("[{host}]:{}", self.port)
        } else {
            format!("{host}:{}", self.port)
        }
    }

    fn same_endpoint(&self, other: &Self) -> bool {
        self.transport == other.transport
            && self.session_id == other.session_id
            && self.address() == other.address()
            && self.port == other.port
            && self.email == other.email
            && self.pinned_sha256 == other.pinned_sha256
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Level {
    View,
    Manage,
    #[default]
    #[serde(other)]
    Hidden,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Visibility {
    All,
    #[default]
    #[serde(other)]
    User,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct NpmPermissions {
    admin: bool,
    certificates: Level,
    proxy_hosts: Level,
    visibility: Visibility,
    proxy_host_ids: Vec<i64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct NpmHostSummary {
    id: i64,
    domain_names: Vec<String>,
    enabled: bool,
    certificate_id: i64,
    ssl_forced: bool,
    http2: bool,
    hsts: bool,
    editable: bool,
}

#[derive(Debug, Deserialize, Serialize)]
struct NpmVersion {
    major: u32,
    minor: u32,
    revision: u32,
}

impl NpmVersion {
    fn at_least(&self, major: u32, minor: u32) -> bool {
        (self.major, self.minor) >= (major, minor)
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NpmSnapshot {
    version: NpmVersion,
    fetched_at: i64,
    certificates: Vec<NpmCertificate>,
    truncated: bool,
    permissions: NpmPermissions,
    proxy_hosts: Vec<NpmHostSummary>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NpmWriteResult {
    snapshot: Option<NpmSnapshot>,
    refresh_error: Option<String>,
}

impl NpmWriteResult {
    fn into_snapshot(self) -> Result<NpmSnapshot, String> {
        self.snapshot.ok_or_else(|| {
            self.refresh_error
                .expect("a refresh without a snapshot has an error")
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct NpmCertificate {
    id: i64,
    nice_name: String,
    provider: String,
    domain_names: Vec<String>,
    expires_on: Option<i64>,
    key_type: Option<String>,
    dns_provider: Option<String>,
    proxy_hosts: Vec<ProxyHost>,
    pem: Option<Pem>,
    pem_error: Option<String>,
    local_match: Option<LocalMatch>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProxyHost {
    id: i64,
    domain_names: Vec<String>,
    enabled: bool,
    ssl_forced: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Pem {
    subject: String,
    issuer: String,
    not_before: i64,
    not_after: i64,
    sha256: String,
    self_signed: &'static str,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LocalMatch {
    folder: String,
    project: Option<String>,
}

#[derive(Default)]
pub struct NpmManager {
    slots: MapMutex<HashMap<String, Arc<Slot>>>,
    session_hasher: RandomState,
}

struct Slot {
    state: Mutex<Cached>,
    cancel: watch::Sender<bool>,
}

#[derive(Default)]
struct Cached {
    endpoint: Option<NpmConnection>,
    session_fingerprint: Option<u64>,
    token: Option<Token>,
    ssh: Option<CachedSsh>,
}

struct CachedSsh {
    transport: SshTransport,
    deadline: IdleDeadline,
    timer: JoinHandle<()>,
}

impl Drop for CachedSsh {
    fn drop(&mut self) {
        self.timer.abort();
    }
}

impl CachedSsh {
    fn new(transport: SshTransport, slot: &Arc<Slot>) -> Self {
        let deadline = IdleDeadline::after_use(Instant::now());
        let weak = Arc::downgrade(slot);
        let timer = tokio::spawn(async move {
            let mut remaining = deadline.remaining(Instant::now());
            loop {
                tokio::time::sleep(remaining).await;
                let Some(slot) = weak.upgrade() else { break };
                let mut state = slot.state.lock().await;
                let Some(ssh) = &state.ssh else { break };
                remaining = ssh.deadline.remaining(Instant::now());
                if remaining.is_zero() {
                    state.ssh = None;
                    break;
                }
            }
        });
        Self {
            transport,
            deadline: IdleDeadline::after_use(Instant::now()),
            timer,
        }
    }
}

impl NpmManager {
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

    async fn disconnect(&self, id: &str) {
        let slot = self.slots.lock().unwrap().remove(id);
        if let Some(slot) = slot {
            slot.cancel.send_replace(true);
            *slot.state.lock().await = Cached::default();
        }
    }

    fn cancel_all(&self) -> impl Future<Output = ()> + use<> {
        let slots = std::mem::take(&mut *self.slots.lock().unwrap());
        for slot in slots.values() {
            slot.cancel.send_replace(true);
        }
        async move {
            for slot in slots.into_values() {
                *slot.state.lock().await = Cached::default();
            }
        }
    }

    async fn disconnect_all(&self) {
        self.cancel_all().await;
    }

    pub(crate) fn close_tool_window(&self) {
        tauri::async_runtime::spawn(self.cancel_all());
    }
}

struct OperationCancellation {
    signal: watch::Receiver<bool>,
    finishing_write: AtomicBool,
}

impl Slot {
    async fn run<T>(
        self: &Arc<Self>,
        manager: &NpmManager,
        ssh_context: Option<(tauri::WebviewWindow, Channel<SshPrompt>)>,
        connection: NpmConnection,
        operation: impl AsyncFnOnce(
            &Client<'_>,
            &mut Option<Token>,
            &OperationCancellation,
        ) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut cancel = self.cancel.subscribe();
        let cancellation = OperationCancellation {
            signal: cancel.clone(),
            finishing_write: AtomicBool::new(false),
        };
        let run = async {
            let mut state = self.state.lock().await;
            if state
                .endpoint
                .as_ref()
                .is_none_or(|old| !connection.same_endpoint(old))
            {
                *state = Cached::default();
                state.endpoint = Some(connection.clone());
            }
            if connection.transport == Transport::Ssh {
                let (window, on_prompt) =
                    ssh_context.ok_or_else(|| ui_err("NPM_SESSION_MISSING"))?;
                let owner = match window.label() {
                    "main" => "main",
                    "tool-certificates" => "tool-certificates",
                    _ => return Err("Unavailable NPM prompt owner".into()),
                };
                let app = window.app_handle();
                let sessions = sessions_list(app.clone()).await;
                let route = sessions
                    .as_ref()
                    .map_err(Clone::clone)
                    .and_then(|sessions| Route::lookup(connection.session_id.as_deref(), sessions));
                let route = match route {
                    Ok(route) => route,
                    Err(error) => {
                        *state = Cached::default();
                        return Err(error);
                    }
                };
                let fingerprint = route.fingerprint(&manager.session_hasher);
                if state.session_fingerprint != Some(fingerprint) {
                    state.ssh = None;
                    state.token = None;
                    state.session_fingerprint = Some(fingerprint);
                }
                if state.ssh.as_ref().is_some_and(|ssh| {
                    ssh.transport.is_closed() || ssh.deadline.remaining(Instant::now()).is_zero()
                }) {
                    state.ssh = None;
                }
                if state.ssh.is_none() {
                    let pending = app.state::<Arc<PendingPrompts>>().inner().clone();
                    let prompter = Arc::new(TauriPrompter {
                        closed: Some(app.clone()),
                        owner,
                        connect_token: u32::MAX,
                        pending,
                        send: Arc::new(move |prompt| on_prompt.send(prompt).is_ok()),
                    });
                    let transport = route.connect(prompter, self.cancel.subscribe()).await?;
                    state.ssh = Some(CachedSsh::new(transport, self));
                }
            }
            let Cached { ssh, token, .. } = &mut *state;
            let client = Client {
                connection: &connection,
                ssh: ssh.as_ref().map(|ssh| &ssh.transport),
            };
            let result = operation(&client, token, &cancellation).await;
            if let Some(ssh) = ssh {
                ssh.deadline = IdleDeadline::after_use(Instant::now());
            }
            result
        };
        tokio::pin!(run);
        tokio::select! {
            biased;
            () = async { drop(cancel.wait_for(|cancelled| *cancelled).await) } => {
                if cancellation.finishing_write.load(Ordering::Relaxed) {
                    return run.await;
                }
                Err(ui_err("NPM_DISCONNECTED").into())
            }
            result = &mut run => result,
        }
    }
}

#[tauri::command]
pub async fn npm_fetch(
    state: State<'_, NpmManager>,
    window: tauri::WebviewWindow,
    on_prompt: Channel<SshPrompt>,
    connection: NpmConnection,
    two_factor_code: Option<String>,
    store_base_dir: Option<String>,
) -> Result<NpmSnapshot, String> {
    run_command(
        &state,
        window,
        on_prompt,
        connection,
        two_factor_code,
        store_base_dir,
        write::Operation::Fetch,
    )
    .await?
    .into_snapshot()
}

async fn run_command(
    state: &NpmManager,
    window: tauri::WebviewWindow,
    on_prompt: Channel<SshPrompt>,
    connection: NpmConnection,
    two_factor_code: Option<String>,
    store_base_dir: Option<String>,
    operation: write::Operation,
) -> Result<NpmWriteResult, String> {
    let code = two_factor_code.map(Zeroizing::new);
    connection.validate()?;
    operation.validate()?;
    let account = format!("npm:{}", connection.id);
    state
        .slot(&connection.id)
        .run(
            state,
            Some((window, on_prompt)),
            connection,
            async move |client, token, cancellation| {
                let mut auth = client.authenticated(token, code, || async {
                    crate::secrets::get_zeroizing_password(account.clone())
                        .await?
                        .ok_or_else(|| ui_err("NPM_PASSWORD_MISSING").into())
                });
                operation.run(&mut auth, store_base_dir, cancellation).await
            },
        )
        .await
}

#[tauri::command]
pub async fn npm_disconnect(state: State<'_, NpmManager>, id: String) -> Result<(), String> {
    state.disconnect(&id).await;
    Ok(())
}

#[tauri::command]
pub async fn npm_disconnect_all(state: State<'_, NpmManager>) -> Result<(), String> {
    state.disconnect_all().await;
    Ok(())
}

fn password_account(id: &str) -> Result<String, String> {
    if !valid_id(id) {
        return Err(ui_err("NPM_INVALID_CONNECTION").into());
    }
    Ok(format!("npm:{id}"))
}

impl NpmManager {
    async fn set_password(
        &self,
        id: &str,
        password: Zeroizing<String>,
        write: impl AsyncFnOnce(String, Zeroizing<String>) -> Result<(), String>,
    ) -> Result<(), String> {
        let account = password_account(id)?;
        if password.is_empty() {
            return Err(ui_err("NPM_INVALID_CONNECTION").detail("password").into());
        }
        write(account, password).await?;
        // Invalidate the current slot, which may have changed during the keyring write.
        let slot = self.slots.lock().unwrap().get(id).cloned();
        if let Some(slot) = slot {
            slot.state.lock().await.token = None;
        }
        Ok(())
    }
}

#[tauri::command]
pub async fn npm_set_password(
    state: State<'_, NpmManager>,
    id: String,
    password: String,
) -> Result<(), String> {
    state
        .set_password(
            &id,
            Zeroizing::new(password),
            crate::secrets::set_zeroizing_password,
        )
        .await
}

#[tauri::command]
pub async fn npm_has_password(id: String) -> Result<bool, String> {
    let account = password_account(&id)?;
    Ok(crate::secrets::get_zeroizing_password(account)
        .await?
        .is_some())
}

#[tauri::command]
pub async fn npm_delete_password(state: State<'_, NpmManager>, id: String) -> Result<(), String> {
    let account = password_account(&id)?;
    crate::secrets::delete_password(account).await?;
    state.disconnect(&id).await;
    Ok(())
}

#[tauri::command]
pub async fn npm_upload_certificate(
    state: State<'_, NpmManager>,
    window: tauri::WebviewWindow,
    on_prompt: Channel<SshPrompt>,
    connection: NpmConnection,
    two_factor_code: Option<String>,
    store_base_dir: Option<String>,
    input: UploadInput,
) -> Result<NpmWriteResult, String> {
    run_command(
        &state,
        window,
        on_prompt,
        connection,
        two_factor_code,
        store_base_dir,
        write::Operation::Upload(input),
    )
    .await
}

#[tauri::command]
pub async fn npm_create_letsencrypt(
    state: State<'_, NpmManager>,
    window: tauri::WebviewWindow,
    on_prompt: Channel<SshPrompt>,
    connection: NpmConnection,
    two_factor_code: Option<String>,
    store_base_dir: Option<String>,
    input: LetsEncryptInput,
) -> Result<NpmWriteResult, String> {
    run_command(
        &state,
        window,
        on_prompt,
        connection,
        two_factor_code,
        store_base_dir,
        write::Operation::CreateLetsEncrypt(input),
    )
    .await
}

#[tauri::command]
pub async fn npm_renew_certificate(
    state: State<'_, NpmManager>,
    window: tauri::WebviewWindow,
    on_prompt: Channel<SshPrompt>,
    connection: NpmConnection,
    two_factor_code: Option<String>,
    store_base_dir: Option<String>,
    input: CertificateInput,
) -> Result<NpmWriteResult, String> {
    run_command(
        &state,
        window,
        on_prompt,
        connection,
        two_factor_code,
        store_base_dir,
        write::Operation::Renew(input),
    )
    .await
}

#[tauri::command]
pub async fn npm_delete_certificate(
    state: State<'_, NpmManager>,
    window: tauri::WebviewWindow,
    on_prompt: Channel<SshPrompt>,
    connection: NpmConnection,
    two_factor_code: Option<String>,
    store_base_dir: Option<String>,
    input: CertificateInput,
) -> Result<NpmWriteResult, String> {
    run_command(
        &state,
        window,
        on_prompt,
        connection,
        two_factor_code,
        store_base_dir,
        write::Operation::Delete(input),
    )
    .await
}

#[tauri::command]
pub async fn npm_assign_certificate(
    state: State<'_, NpmManager>,
    window: tauri::WebviewWindow,
    on_prompt: Channel<SshPrompt>,
    connection: NpmConnection,
    two_factor_code: Option<String>,
    store_base_dir: Option<String>,
    input: AssignInput,
) -> Result<NpmWriteResult, String> {
    run_command(
        &state,
        window,
        on_prompt,
        connection,
        two_factor_code,
        store_base_dir,
        write::Operation::Assign(input),
    )
    .await
}
