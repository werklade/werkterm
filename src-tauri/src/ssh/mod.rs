mod actions;
mod known_hosts;
use known_hosts::Status;
pub use known_hosts::StoredKey;

pub mod lsparse;
pub mod monitor;
pub mod options;
pub mod permissions;
pub(crate) mod sudo;
pub use actions::TransferProgress;

use crate::ui_error::{UiError, code_of, ui_code, ui_err};
use russh::{ChannelMsg, ChannelWriteHalf, Disconnect, client, keys};
use russh_sftp::client::SftpSession;
use russh_sftp::{client::error::Error as SftpError, protocol::StatusCode};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    path::PathBuf,
    pin::Pin,
    str::FromStr,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Duration,
};
use tauri::State;
use tokio::sync::{Mutex, mpsc, oneshot, watch};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirEntry {
    pub name: String,
    pub kind: String,
    pub size: u64,
    pub permissions: u32,
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    pub user: Option<String>,
    pub group: Option<String>,
    pub modified: Option<u64>,
    pub target_is_dir: bool,
}

#[derive(Debug, Serialize)]
pub struct DirListing {
    pub sudo: bool,
    pub path: String,
    pub mode: String,
    pub entries: Vec<DirEntry>,
}

pub fn sort_entries(entries: &mut [DirEntry]) {
    entries.sort_by(|a, b| {
        (a.kind != "dir", a.name.to_lowercase(), &a.name).cmp(&(
            b.kind != "dir",
            b.name.to_lowercase(),
            &b.name,
        ))
    });
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshTarget {
    pub user: String,
    pub host: String,
    pub port: u16,
}

impl FromStr for SshTarget {
    type Err = String;
    fn from_str(value: &str) -> Result<Self, String> {
        let invalid = || String::from(ui_err("SSH_INVALID_TARGET"));
        if value.chars().any(char::is_whitespace) {
            return Err(invalid());
        }
        let (user, address) = value.split_once('@').ok_or_else(invalid)?;
        if user.is_empty() || address.is_empty() || address.contains('@') {
            return Err(invalid());
        }
        let (host, port) = if let Some(address) = address.strip_prefix('[') {
            let (host, suffix) = address.split_once(']').ok_or_else(invalid)?;
            host.parse::<std::net::Ipv6Addr>().map_err(|_| invalid())?;
            (
                host,
                if suffix.is_empty() {
                    22
                } else {
                    suffix
                        .strip_prefix(':')
                        .ok_or_else(invalid)?
                        .parse::<u16>()
                        .map_err(|_| invalid())?
                },
            )
        } else if let Some((host, port)) = address.split_once(':') {
            (host, port.parse::<u16>().map_err(|_| invalid())?)
        } else {
            (address, 22)
        };
        if host.is_empty()
            || port == 0
            || host.contains(['[', ']', '\0', '/', '\\'])
            || user.contains('\0')
        {
            return Err(invalid());
        }
        Ok(Self {
            user: user.into(),
            host: host.into(),
            port,
        })
    }
}

pub fn ssh_dir() -> Result<PathBuf, String> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .filter(|p| !p.is_empty())
        .map(|p| PathBuf::from(p).join(".ssh"))
        .ok_or_else(|| ui_err("HOME_NOT_FOUND").into())
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SecretKind {
    Username,
    Password,
    Passphrase,
}
/// Why the key file chosen in the session did not log the user in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyFileProblem {
    Empty,
    Missing,
    Unreadable,
    Format,
    Locked,
    Excluded,
    Rejected,
}
/// Shown in the password prompt that follows an unused key file. Never holds file contents.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct KeyFileNotice {
    pub path: String,
    pub reason: KeyFileProblem,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HostKeyDecision {
    Reject,
    Accept,
    Replace,
    Add,
}

pub struct HostKeyRequest {
    pub host: String,
    pub port: u16,
    pub key_type: String,
    pub fingerprint: String,
    pub stored: Vec<StoredKey>,
}

pub type PromptFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;
pub trait Prompter: Send + Sync {
    fn confirm_host_key(&self, request: HostKeyRequest) -> PromptFuture<HostKeyDecision>;
    fn ask_secret(
        &self,
        kind: SecretKind,
        label: String,
        notice: Option<KeyFileNotice>,
    ) -> PromptFuture<Option<String>>;
}

#[derive(Debug)]
pub(crate) struct SshError(String);
impl std::fmt::Display for SshError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for SshError {}
impl From<russh::Error> for SshError {
    fn from(error: russh::Error) -> Self {
        Self(UiError::new("SSH_CONNECT_FAILED").detail(error).into())
    }
}

pub(crate) struct Handler {
    target: SshTarget,
    path: PathBuf,
    prompter: Arc<dyn Prompter>,
    prompt_active: tokio::sync::watch::Sender<bool>,
}

impl From<known_hosts::Error> for SshError {
    fn from(error: known_hosts::Error) -> Self {
        Self(match error {
            known_hosts::Error::Read(e) => UiError::new("SSH_KNOWN_HOSTS_READ").detail(e).into(),
            known_hosts::Error::Save(e) => UiError::new("SSH_HOST_KEY_SAVE").detail(e).into(),
            known_hosts::Error::Changed => ui_err("SSH_KNOWN_HOSTS_CHANGED").into(),
        })
    }
}

impl client::Handler for Handler {
    type Error = SshError;
    async fn check_server_key(
        &mut self,
        offered: &keys::PublicKeyOrCertificate,
    ) -> Result<bool, SshError> {
        if offered.certificate().is_some() {
            return Err(SshError(ui_err("SSH_HOST_CERTIFICATE").into()));
        }
        let key = offered.public_key();
        let (host, port, path) = (
            self.target.host.clone(),
            self.target.port,
            self.path.clone(),
        );
        let check_key = key.clone();
        let check =
            tokio::task::spawn_blocking(move || known_hosts::check(&host, port, &check_key, &path))
                .await
                .map_err(|_| SshError(ui_err("SSH_HOST_KEY_CHECK_FAILED").into()))?;
        let stored = match check? {
            Status::Known => return Ok(true),
            Status::Unknown => Vec::new(),
            Status::Changed { stored } => stored,
            Status::Revoked { line } => {
                return Err(SshError(
                    UiError::new("SSH_HOST_KEY_REVOKED")
                        .arg("host", self.target.host.clone())
                        .arg("port", port.to_string())
                        .arg("line", line.to_string())
                        .into(),
                ));
            }
        };
        self.prompt_active.send_replace(true);
        let decision = tokio::time::timeout(
            Duration::from_secs(120),
            self.prompter.confirm_host_key(HostKeyRequest {
                host: format!("{}@{}", self.target.user, self.target.host),
                port,
                key_type: key.algorithm().to_string(),
                fingerprint: key.fingerprint(keys::HashAlg::Sha256).to_string(),
                stored: stored.clone(),
            }),
        )
        .await
        .unwrap_or(HostKeyDecision::Reject);
        self.prompt_active.send_replace(false);
        use HostKeyDecision::*;
        let save = match (stored.first(), decision) {
            (None, Accept) | (Some(_), Add) => known_hosts::add,
            (Some(_), Replace) => known_hosts::replace,
            (None, _) => return Ok(false),
            (Some(old), _) => {
                return Err(SshError(
                    UiError::new("SSH_HOST_KEY_CHANGED")
                        .arg("host", self.target.host.clone())
                        .arg("port", port.to_string())
                        .arg("line", old.line.to_string())
                        .into(),
                ));
            }
        };
        let host = self.target.host.clone();
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || save(&host, port, &key, &stored, &path))
            .await
            .map_err(|_| SshError(ui_err("SSH_HOST_KEY_SAVE").into()))??;
        Ok(true)
    }
}

pub(crate) struct TunnelHandler {
    inner: Handler,
    forwards: Option<crate::tunnels::ForwardSender>,
}
impl client::Handler for TunnelHandler {
    type Error = SshError;
    async fn check_server_key(
        &mut self,
        offered: &keys::PublicKeyOrCertificate,
    ) -> Result<bool, SshError> {
        self.inner.check_server_key(offered).await
    }
    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: russh::Channel<client::Msg>,
        address: &str,
        port: u32,
        _origin: &str,
        _origin_port: u32,
        reply: russh::client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), SshError> {
        if let Some(sender) = &self.forwards {
            let _ = sender.try_send(crate::tunnels::Forward {
                channel,
                address: address.into(),
                port,
                reply,
            });
        }
        // Dropping an unknown request rejects it automatically.
        Ok(())
    }
}
pub(crate) type TunnelHandle = client::Handle<TunnelHandler>;
pub(crate) type Handle = client::Handle<Handler>;
struct Session {
    monitor: Mutex<Option<monitor::MonitorTask>>,
    monitor_closed: std::sync::atomic::AtomicBool,
    socket: SetupSocket,
    handle: Arc<Handle>,
    jumps: Vec<Handle>,
    writer: Arc<ChannelWriteHalf<client::Msg>>,
    sftp: std::sync::OnceLock<Arc<SftpSession>>,
    sudo_sftp: Mutex<Option<Arc<SftpSession>>>,
    /// A listing has succeeded (normal or sudo); from then on a failure is not retried.
    sftp_listed: AtomicBool,
    stop: Mutex<Option<oneshot::Sender<()>>>,
    done: tokio::sync::Notify,
    finished: std::sync::atomic::AtomicBool,
}
#[derive(Default)]
struct Connections {
    running: HashMap<u32, watch::Sender<bool>>,
    completed: HashSet<u32>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshConnection {
    pub id: u32,
    pub mode: String,
    /// Weak algorithms explicitly enabled by the SSH options of the target or a jump host.
    pub weak_algorithms: Vec<String>,
}
pub struct SshManager {
    sessions: Mutex<HashMap<u32, Arc<Session>>>,
    next_id: AtomicU32,
    connections: Mutex<Connections>,
    transfers: Mutex<actions::Transfers>,
}
impl Default for SshManager {
    fn default() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
            next_id: AtomicU32::new(1),
            connections: Mutex::new(Connections::default()),
            transfers: Mutex::new(actions::Transfers::default()),
        }
    }
}

enum AgentLogin {
    Done,
    /// The server accepted an agent key and wants a further factor.
    FirstFactor,
    No,
}

async fn agent_auth<H: client::Handler>(
    handle: &mut client::Handle<H>,
    user: &str,
    options: &options::SshOptions,
) -> AgentLogin {
    use keys::agent::client::AgentClient;
    #[cfg(unix)]
    let agent = tokio::time::timeout(Duration::from_secs(2), AgentClient::connect_env())
        .await
        .ok()
        .and_then(Result::ok);
    #[cfg(windows)]
    let agent = tokio::net::windows::named_pipe::ClientOptions::new()
        .open(r"\\.\pipe\openssh-ssh-agent")
        .ok()
        .map(AgentClient::connect);
    #[cfg(not(any(unix, windows)))]
    return AgentLogin::No;
    #[cfg(any(unix, windows))]
    {
        let Some(mut agent) = agent else {
            return AgentLogin::No;
        };
        let Ok(Ok(identities)) =
            tokio::time::timeout(Duration::from_secs(2), agent.request_identities()).await
        else {
            return AgentLogin::No;
        };
        let server_hash = handle
            .best_supported_rsa_hash()
            .await
            .ok()
            .flatten()
            .flatten();
        let mut login = AgentLogin::No;
        for key in identities {
            let public = key.public_key().into_owned();
            let hash = if public.algorithm().is_rsa() {
                match options.rsa_hash(server_hash) {
                    Some(hash) => hash,
                    None => continue,
                }
            } else if options.accepts_key(&public.algorithm()) {
                server_hash
            } else {
                continue;
            };
            match handle
                .authenticate_publickey_with(user, public, hash, &mut agent)
                .await
            {
                Ok(client::AuthResult::Success) => return AgentLogin::Done,
                Ok(client::AuthResult::Failure {
                    partial_success: true,
                    ..
                }) => login = AgentLogin::FirstFactor,
                _ => {}
            }
        }
        login
    }
}

/// Key type of an encrypted key file without decrypting it: from `<file>.pub`, or from the
/// unencrypted public part of an OpenSSH private key. `None` when unknown.
async fn key_file_algorithm(path: PathBuf) -> Option<keys::Algorithm> {
    tokio::task::spawn_blocking(move || {
        let mut public = path.clone().into_os_string();
        public.push(".pub");
        if let Some(key) = std::fs::read_to_string(&public)
            .ok()
            .and_then(|text| keys::PublicKey::from_openssh(text.trim()).ok())
        {
            return Some(key.algorithm());
        }
        let text = std::fs::read_to_string(&path).ok()?;
        keys::PrivateKey::from_openssh(text.trim())
            .ok()
            .map(|key| key.algorithm())
    })
    .await
    .ok()
    .flatten()
}

enum KeyFileError {
    Encrypted,
    Unusable(KeyFileProblem),
}

/// Loads a key file without a passphrase; blocking.
fn load_key_file(path: &std::path::Path) -> Result<keys::PrivateKey, KeyFileError> {
    use std::io::ErrorKind;
    let text = std::fs::read_to_string(path).map_err(|error| {
        KeyFileError::Unusable(match error.kind() {
            ErrorKind::NotFound => KeyFileProblem::Missing,
            // Binary data, for example a DER file.
            ErrorKind::InvalidData => KeyFileProblem::Format,
            _ => KeyFileProblem::Unreadable,
        })
    })?;
    if text.trim().is_empty() {
        return Err(KeyFileError::Unusable(KeyFileProblem::Empty));
    }
    if text.contains("-----BEGIN ENCRYPTED PRIVATE KEY-----")
        || text.contains("Proc-Type: 4,ENCRYPTED")
        || (text.starts_with("PuTTY-User-Key-File-")
            && !text
                .lines()
                .any(|line| line.trim_end() == "Encryption: none"))
    {
        return Err(KeyFileError::Encrypted);
    }
    keys::decode_secret_key(&text, None).map_err(|error| match error {
        keys::Error::KeyIsEncrypted => KeyFileError::Encrypted,
        _ => KeyFileError::Unusable(KeyFileProblem::Format),
    })
}

async fn authenticate<H: client::Handler>(
    handle: &mut client::Handle<H>,
    target: &SshTarget,
    prompter: &dyn Prompter,
    session: Option<&crate::sessions::SavedSession>,
    stored_password: Option<String>,
    options: &options::SshOptions,
) -> Result<(), String> {
    let key_accepted = match agent_auth(handle, &target.user, options).await {
        AgentLogin::Done => return Ok(()),
        AgentLogin::FirstFactor => true,
        AgentLogin::No => false,
    };
    authenticate_without_agent(
        handle,
        target,
        prompter,
        session,
        stored_password,
        options,
        key_accepted,
    )
    .await
}

async fn authenticate_without_agent<H: client::Handler>(
    handle: &mut client::Handle<H>,
    target: &SshTarget,
    prompter: &dyn Prompter,
    session: Option<&crate::sessions::SavedSession>,
    stored_password: Option<String>,
    options: &options::SshOptions,
    key_accepted: bool,
) -> Result<(), String> {
    let auth = session
        .map(|session| &session.auth)
        .cloned()
        .unwrap_or_default();
    let paths = auth_key_paths(&auth)?;
    // The default key files are only candidates; a file the user chose is expected to work.
    // Once the agent has passed the key factor, the server refuses every further key.
    let chosen = !key_accepted && matches!(auth, crate::sessions::SessionAuth::KeyFile { .. });
    let mut notice = None;
    for path in paths {
        let unused = |reason| {
            chosen.then(|| KeyFileNotice {
                path: path.display().to_string(),
                reason,
            })
        };
        let key_path = path.clone();
        let initial = tokio::task::spawn_blocking(move || load_key_file(&key_path))
            .await
            .map_err(|_| ui_code("SSH_KEY_LOAD"))?;
        let key = match initial {
            Ok(key) => Some(key),
            Err(KeyFileError::Encrypted)
                if options.restricts_user_keys()
                    && key_file_algorithm(path.clone())
                        .await
                        .is_some_and(|algorithm| !options.accepts_key(&algorithm)) =>
            {
                // PubkeyAcceptedAlgorithms excludes this key type: no passphrase prompt.
                notice = unused(KeyFileProblem::Excluded);
                None
            }
            Err(KeyFileError::Encrypted) => {
                let mut key = None;
                for _ in 0..3 {
                    let Some(secret) = prompter
                        .ask_secret(
                            SecretKind::Passphrase,
                            format!(
                                "{}@{}:{} – {}",
                                target.user,
                                target.host,
                                target.port,
                                path.display()
                            ),
                            None,
                        )
                        .await
                    else {
                        break;
                    };
                    let key_path = path.clone();
                    let loaded = tokio::task::spawn_blocking(move || {
                        let result = keys::load_secret_key(key_path, Some(&secret));
                        drop(secret);
                        result
                    })
                    .await
                    .map_err(|_| ui_code("SSH_KEY_LOAD"))?;
                    if let Ok(loaded) = loaded {
                        key = Some(loaded);
                        break;
                    }
                }
                if key.is_none() {
                    notice = unused(KeyFileProblem::Locked);
                }
                key
            }
            Err(KeyFileError::Unusable(reason)) => {
                notice = unused(reason);
                None
            }
        };
        if let Some(key) = key {
            let server_hash = handle
                .best_supported_rsa_hash()
                .await
                .map_err(|error| UiError::new("SSH_AUTH_FAILED").detail(error))?
                .flatten();
            let hash = if key.algorithm().is_rsa() {
                match options.rsa_hash(server_hash) {
                    Some(hash) => hash,
                    None => {
                        notice = unused(KeyFileProblem::Excluded);
                        continue;
                    }
                }
            } else if options.accepts_key(&key.algorithm()) {
                server_hash
            } else {
                notice = unused(KeyFileProblem::Excluded);
                continue;
            };
            match handle
                .authenticate_publickey(
                    &target.user,
                    keys::PrivateKeyWithHashAlg::new(Arc::new(key), hash),
                )
                .await
                .map_err(|error| UiError::new("SSH_AUTH_FAILED").detail(error))?
            {
                client::AuthResult::Success => return Ok(()),
                // The key was accepted, the server only wants a second factor.
                client::AuthResult::Failure {
                    partial_success: true,
                    ..
                } => notice = None,
                client::AuthResult::Failure { .. } => notice = unused(KeyFileProblem::Rejected),
            }
        }
    }
    if let Some(secret) = stored_password {
        let result = handle.authenticate_password(&target.user, &secret).await;
        drop(secret);
        if result.is_ok_and(|result| result.success()) {
            return Ok(());
        }
    }
    for _ in 0..3 {
        let Some(secret) = prompter
            .ask_secret(
                SecretKind::Password,
                format!("{}@{}:{}", target.user, target.host, target.port),
                notice.clone(),
            )
            .await
        else {
            return Err(ui_err("SSH_LOGIN_CANCELED").into());
        };
        let result = handle.authenticate_password(&target.user, &secret).await;
        drop(secret);
        if result
            .map_err(|error| UiError::new("SSH_AUTH_FAILED").detail(error))?
            .success()
        {
            return Ok(());
        }
    }
    Err(ui_err("SSH_LOGIN_FAILED").into())
}

fn auth_key_paths(auth: &crate::sessions::SessionAuth) -> Result<Vec<PathBuf>, String> {
    use crate::sessions::SessionAuth;
    match auth {
        SessionAuth::Default => {
            let directory = ssh_dir()?;
            Ok(["id_ed25519", "id_ecdsa", "id_rsa"]
                .into_iter()
                .map(|name| directory.join(name))
                .collect())
        }
        SessionAuth::KeyFile { path } => {
            if path == "~" || path.starts_with("~/") || path.starts_with("~\\") {
                let home = ssh_dir()?
                    .parent()
                    .map(std::path::Path::to_path_buf)
                    .ok_or_else(|| String::from(ui_err("HOME_NOT_FOUND")))?;
                Ok(vec![crate::sessions::expand_home(path, &home)])
            } else {
                Ok(vec![PathBuf::from(path)])
            }
        }
        SessionAuth::Password | SessionAuth::Ask => Ok(Vec::new()),
    }
}

pub(crate) async fn reply(channel: &mut russh::Channel<client::Msg>) -> Result<(), String> {
    loop {
        match channel.wait().await {
            Some(ChannelMsg::Success) => return Ok(()),
            Some(ChannelMsg::Failure | ChannelMsg::Close | ChannelMsg::Eof) | None => {
                return Err(ui_err("SSH_CHANNEL_REJECTED").into());
            }
            _ => (),
        }
    }
}
pub(crate) fn ssh_error(error: impl std::fmt::Display) -> String {
    UiError::new("SSH_FAILED").detail(error).into()
}
fn sftp_listing_detail(error: &SftpError) -> String {
    if let SftpError::Status(status) = error {
        let code = status.status_code.to_string();
        let message = &status.error_message;
        if message.is_empty() || message.eq_ignore_ascii_case(&code) {
            return code;
        }
    }
    error.to_string()
}

fn retry_sftp_listing(error: &SftpError, listed: bool, retried: bool) -> bool {
    !listed
        && !retried
        && matches!(error, SftpError::Status(status) if status.status_code == StatusCode::Failure)
}

/// Prefixes an error of a jump host hop; the frontend translates the nested error.
fn jump_error(name: &str, error: String) -> String {
    UiError::new("SSH_JUMP_HOST")
        .arg("name", name)
        .arg("error", error)
        .into()
}
/// Connection errors that a retry cannot fix (cancellation, rejected or changed host key),
/// also when they occurred on a jump host.
pub(crate) fn is_final_connect_error(error: &str) -> bool {
    let mut error = error.to_owned();
    while code_of(&error) == Some("SSH_JUMP_HOST") {
        let inner = error
            .split_once(':')
            .and_then(|(_, json)| serde_json::from_str::<serde_json::Value>(json.trim()).ok())
            .and_then(|value| value["args"]["error"].as_str().map(str::to_owned));
        match inner {
            Some(inner) => error = inner,
            None => break,
        }
    }
    matches!(
        code_of(&error),
        Some(
            "SSH_CONNECT_CANCELED"
                | "SSH_LOGIN_CANCELED"
                | "SSH_USER_CANCELED"
                | "SSH_HOST_KEY_CHANGED"
                | "SSH_HOST_KEY_REVOKED"
                | "SSH_KNOWN_HOSTS_CHANGED"
                | "SSH_KNOWN_HOSTS_READ"
                | "SSH_HOST_KEY_CHECK_FAILED"
                | "SSH_HOST_KEY_SAVE"
        )
    )
}
pub(crate) fn quote(path: &str) -> String {
    format!("'{}'", path.replace('\'', "'\\''"))
}

const PHASE_TIMEOUT: Duration = Duration::from_secs(15);
const TCP_ADDRESS_TIMEOUT: Duration = Duration::from_secs(5);

/// TCP connect limits: per address and in total across all resolved addresses.
/// Like OpenSSH, ConnectTimeout limits each attempt; the total never cuts off addresses a
/// larger timeout would otherwise reach and is never shorter than the default.
fn tcp_budget(connect_timeout: Option<Duration>, addresses: usize) -> (Duration, Duration) {
    match connect_timeout {
        None => (TCP_ADDRESS_TIMEOUT, PHASE_TIMEOUT),
        Some(timeout) => {
            let count = u32::try_from(addresses.max(1)).unwrap_or(u32::MAX);
            (timeout, PHASE_TIMEOUT.max(timeout.saturating_mul(count)))
        }
    }
}

/// SSH handshake budget: ConnectTimeout may extend it, never shorten today's limit.
fn handshake_budget(connect_timeout: Option<Duration>) -> Duration {
    connect_timeout.map_or(PHASE_TIMEOUT, |timeout| timeout.max(PHASE_TIMEOUT))
}
const CANCELED: &str = ui_code("SSH_CONNECT_CANCELED");

trait SshTransport: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send> SshTransport for T {}

async fn hop_target(
    session: &crate::sessions::SavedSession,
    prompter: &dyn Prompter,
) -> Result<SshTarget, String> {
    let user = match session.user.as_deref().filter(|u| !u.is_empty()) {
        Some(user) => user.to_owned(),
        None => prompter
            .ask_secret(
                SecretKind::Username,
                format!("{} ({}:{})", session.name, session.host, session.port),
                None,
            )
            .await
            .filter(|user| !user.trim().is_empty())
            .ok_or_else(|| String::from(ui_err("SSH_USER_CANCELED")))?,
    };
    let host = if session.host.contains(':') {
        format!("[{}]", session.host)
    } else {
        session.host.clone()
    };
    format!("{user}@{host}:{}", session.port).parse()
}

// A duplicated socket terminates russh handshake tasks even when their future is dropped.
pub(crate) struct SetupSocket(Option<std::net::TcpStream>);
impl Drop for SetupSocket {
    fn drop(&mut self) {
        if let Some(socket) = &self.0 {
            let _ = socket.shutdown(std::net::Shutdown::Both);
        }
    }
}

// Prompt time is excluded, while cancellation remains active throughout.
async fn phase<T>(
    future: impl Future<Output = Result<T, String>>,
    canceled: &mut watch::Receiver<bool>,
    prompts: &mut watch::Receiver<bool>,
) -> Result<T, String> {
    phase_with_budget(future, canceled, prompts, PHASE_TIMEOUT).await
}
async fn phase_with_budget<T>(
    future: impl Future<Output = Result<T, String>>,
    canceled: &mut watch::Receiver<bool>,
    prompts: &mut watch::Receiver<bool>,
    mut remaining: Duration,
) -> Result<T, String> {
    tokio::pin!(future);
    loop {
        if *canceled.borrow() {
            return Err(CANCELED.into());
        }
        let paused = *prompts.borrow_and_update();
        let started = tokio::time::Instant::now();
        tokio::select! {
            biased;
            _ = canceled.changed() => return Err(CANCELED.into()),
            result = &mut future => return result,
            changed = prompts.changed() => {
                if changed.is_err() { return future.await; }
            }
            _ = tokio::time::sleep(remaining), if !paused => return Err(ui_err("SSH_CONNECT_TIMEOUT").into()),
        }
        if !paused {
            remaining = remaining.saturating_sub(started.elapsed());
        }
    }
}

struct TrackedPrompter {
    inner: Arc<dyn Prompter>,
    active: watch::Sender<bool>,
    canceled: watch::Receiver<bool>,
}
impl Prompter for TrackedPrompter {
    fn confirm_host_key(&self, request: HostKeyRequest) -> PromptFuture<HostKeyDecision> {
        let future = self.inner.confirm_host_key(request);
        let active = self.active.clone();
        let mut canceled = self.canceled.clone();
        Box::pin(async move {
            if *canceled.borrow() {
                return HostKeyDecision::Reject;
            }
            active.send_replace(true);
            let result = tokio::select! { biased; _ = canceled.changed() => HostKeyDecision::Reject, result = future => result };
            active.send_replace(false);
            result
        })
    }
    fn ask_secret(
        &self,
        kind: SecretKind,
        label: String,
        notice: Option<KeyFileNotice>,
    ) -> PromptFuture<Option<String>> {
        let future = self.inner.ask_secret(kind, label, notice);
        let active = self.active.clone();
        let mut canceled = self.canceled.clone();
        Box::pin(async move {
            if *canceled.borrow() {
                return None;
            }
            active.send_replace(true);
            let result = tokio::select! { biased; _ = canceled.changed() => None, result = future => result };
            active.send_replace(false);
            result
        })
    }
}

fn terminal_message(
    message: Option<ChannelMsg>,
    on_data: &mut dyn FnMut(Vec<u8>),
    replies: &mpsc::UnboundedSender<bool>,
    code: &mut Option<u32>,
) -> bool {
    match message {
        Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
            on_data(data.to_vec())
        }
        Some(ChannelMsg::Success) => {
            let _ = replies.send(true);
        }
        Some(ChannelMsg::Failure) => {
            let _ = replies.send(false);
        }
        Some(ChannelMsg::ExitStatus { exit_status }) => *code = Some(exit_status),
        Some(ChannelMsg::Eof | ChannelMsg::Close) | None => return false,
        _ => (),
    }
    true
}

trait TerminalReader {
    async fn receive(&mut self) -> Option<ChannelMsg>;
}
impl TerminalReader for russh::ChannelReadHalf {
    async fn receive(&mut self) -> Option<ChannelMsg> {
        self.wait().await
    }
}
async fn pump_terminal(
    reader: &mut impl TerminalReader,
    stopped: &mut oneshot::Receiver<()>,
    on_data: &mut (dyn FnMut(Vec<u8>) + Send),
    replies: &mpsc::UnboundedSender<bool>,
) -> Option<u32> {
    let mut code = None;
    loop {
        tokio::select! {
            _ = &mut *stopped => break,
            message = reader.receive() => {
                if !terminal_message(message, on_data, replies, &mut code) { break; }
            }
        }
    }
    code
}

#[allow(clippy::too_many_arguments)]
async fn connect_transport<H: client::Handler<Error = SshError> + 'static>(
    target: SshTarget,
    session: Option<crate::sessions::SavedSession>,
    target_options: options::SshOptions,
    jump_sessions: Vec<crate::sessions::SavedSession>,
    known_hosts_path: PathBuf,
    prompter: Arc<dyn Prompter>,
    canceled: &mut watch::Receiver<bool>,
    prompts: &mut watch::Receiver<bool>,
    handler_factory: impl Fn(SshTarget, PathBuf, Arc<dyn Prompter>, watch::Sender<bool>, bool) -> H,
) -> Result<(client::Handle<H>, Vec<client::Handle<H>>, SetupSocket), String> {
    // Every hop uses the SSH options of its own saved session; the target uses its own.
    let mut per_hop_options = Vec::new();
    for hop in &jump_sessions {
        per_hop_options
            .push(options::parse(&hop.ssh_options).map_err(|error| jump_error(&hop.name, error))?);
    }
    let options_at = |index: usize| per_hop_options.get(index).unwrap_or(&target_options);
    // ConnectTimeout of the first hop covers the TCP connect; each hop's covers its handshake.
    let first_timeout = options_at(0).connect_timeout;
    let mut hop_targets = Vec::new();
    for hop in &jump_sessions {
        hop_targets.push(
            phase(hop_target(hop, prompter.as_ref()), canceled, prompts)
                .await
                .map_err(|error| jump_error(&hop.name, error))?,
        );
    }
    let first_target = hop_targets.first().unwrap_or(&target);
    let first_error = |error: String| match jump_sessions.first() {
        Some(hop) => jump_error(&hop.name, error),
        None => error,
    };
    // Try every resolved address like OpenSSH does: "localhost" may resolve to an
    // unreachable ::1 first (e.g. WSL mirrored networking), which only times out.
    let addresses: Vec<_> = phase(
        async {
            tokio::time::timeout(
                Duration::from_secs(5),
                tokio::net::lookup_host((first_target.host.as_str(), first_target.port)),
            )
            .await
            .map_err(|_| String::from(ui_err("SSH_RESOLVE_TIMEOUT")))?
            .map(|addresses| addresses.collect())
            .map_err(ssh_error)
        },
        canceled,
        prompts,
    )
    .await
    .map_err(first_error)?;
    let mut last_error =
        String::from(ui_err("SSH_RESOLVE_FAILED").arg("host", first_target.host.clone()));
    let mut connected = None;
    // The clock starts after name resolution, as in OpenSSH.
    let (per_address, total) = tcp_budget(first_timeout, addresses.len());
    let started = tokio::time::Instant::now();
    for address in addresses {
        if started.elapsed() >= total {
            break;
        }
        match phase_with_budget(
            async {
                tokio::time::timeout(per_address, tokio::net::TcpStream::connect(address))
                    .await
                    .map_err(|_| {
                        String::from(
                            ui_err("SSH_ADDRESS_TIMEOUT").arg("address", address.to_string()),
                        )
                    })?
                    .map_err(ssh_error)
            },
            canceled,
            prompts,
            first_timeout.map_or(PHASE_TIMEOUT, |_| per_address + Duration::from_secs(1)),
        )
        .await
        {
            Ok(stream) => {
                connected = Some(stream);
                break;
            }
            Err(error) if error == CANCELED => return Err(error),
            Err(error) => last_error = error,
        }
    }
    let stream = connected
        .ok_or(last_error)
        .map_err(first_error)?
        .into_std()
        .map_err(ssh_error)?;
    let setup_socket = SetupSocket(Some(stream.try_clone().map_err(ssh_error)?));
    let stream = tokio::net::TcpStream::from_std(stream).map_err(ssh_error)?;
    // All russh tasks are rooted in setup_socket. Dropping it tears down every
    // transport, including a handshake future canceled before it returned a handle.
    let mut transport: Box<dyn SshTransport> = Box::new(stream);
    let mut jumps: Vec<client::Handle<H>> = Vec::new();
    let mut handle;
    let mut index = 0;
    loop {
        let hop = jump_sessions.get(index);
        let hop_session = hop.or(session.as_ref());
        let hop_target = hop_targets.get(index).unwrap_or(&target);
        let label_error = |error: String| match hop {
            Some(hop) => jump_error(&hop.name, error),
            None => error,
        };
        let hop_options = options_at(index);
        let config = Arc::new(client::Config {
            keepalive_interval: {
                let seconds = hop_options
                    .server_alive_interval
                    .unwrap_or_else(|| hop_session.map_or(30, |s| s.keepalive_interval));
                (seconds != 0).then(|| Duration::from_secs(u64::from(seconds)))
            },
            keepalive_max: hop_options
                .server_alive_count_max
                .unwrap_or_else(|| hop_session.map_or(3, |s| s.keepalive_max))
                as usize,
            inactivity_timeout: None,
            preferred: hop_options.preferred(),
            gex: hop_options.gex_params(),
            ..Default::default()
        });
        let (prompt_active, _prompt_state) = watch::channel(false);
        handle = phase_with_budget(
            async {
                client::connect_stream(
                    config,
                    transport,
                    handler_factory(
                        hop_target.clone(),
                        known_hosts_path.clone(),
                        prompter.clone(),
                        prompt_active,
                        hop.is_none(),
                    ),
                )
                .await
                .map_err(|e| e.to_string())
            },
            canceled,
            prompts,
            handshake_budget(hop_options.connect_timeout),
        )
        .await
        .map_err(label_error)?;
        let password = if let Some(saved) = hop_session {
            if saved.auth == crate::sessions::SessionAuth::Password {
                phase(
                    async {
                        Ok(
                            crate::secrets::get_password(format!("session:{}", saved.id))
                                .await
                                .ok()
                                .flatten(),
                        )
                    },
                    canceled,
                    prompts,
                )
                .await
                .map_err(label_error)?
            } else {
                None
            }
        } else {
            None
        };
        phase(
            authenticate(
                &mut handle,
                hop_target,
                prompter.as_ref(),
                hop_session,
                password,
                hop_options,
            ),
            canceled,
            prompts,
        )
        .await
        .map_err(label_error)?;
        if hop.is_none() {
            break;
        }
        let next = match jump_sessions.get(index + 1) {
            Some(hop) => (hop.host.clone(), hop.port),
            None => (target.host.clone(), target.port),
        };
        let channel = phase(
            async {
                handle
                    .channel_open_direct_tcpip(next.0, u32::from(next.1), "127.0.0.1", 0)
                    .await
                    .map_err(ssh_error)
            },
            canceled,
            prompts,
        )
        .await
        .map_err(label_error)?;
        transport = Box::new(channel.into_stream());
        jumps.push(handle);
        index += 1;
    }
    Ok((handle, jumps, setup_socket))
}

pub(crate) async fn tunnel_transport(
    session: crate::sessions::SavedSession,
    jumps: Vec<crate::sessions::SavedSession>,
    prompter: Arc<dyn Prompter>,
    mut canceled: watch::Receiver<bool>,
    forwards: Option<crate::tunnels::ForwardSender>,
) -> Result<(TunnelHandle, Vec<TunnelHandle>, SetupSocket), String> {
    let (active, mut prompts) = watch::channel(false);
    let prompter: Arc<dyn Prompter> = Arc::new(TrackedPrompter {
        inner: prompter,
        active,
        canceled: canceled.clone(),
    });
    let target = phase(
        hop_target(&session, prompter.as_ref()),
        &mut canceled,
        &mut prompts,
    )
    .await?;
    let target_options = options::parse(&session.ssh_options)?;
    connect_transport(
        target,
        Some(session),
        target_options,
        jumps,
        ssh_dir()?.join("known_hosts"),
        prompter,
        &mut canceled,
        &mut prompts,
        move |target, path, prompter, prompt_active, final_hop| TunnelHandler {
            inner: Handler {
                target,
                path,
                prompter,
                prompt_active,
            },
            forwards: forwards.clone().filter(|_| final_hop),
        },
    )
    .await
}
impl SshManager {
    #[allow(clippy::too_many_arguments)]
    pub async fn connect(
        self: &Arc<Self>,
        connect_token: u32,
        target: SshTarget,
        cols: u16,
        rows: u16,
        known_hosts_path: PathBuf,
        prompter: Arc<dyn Prompter>,
        on_data: Box<dyn FnMut(Vec<u8>) + Send>,
        on_exit: Box<dyn FnOnce(Option<u32>) + Send>,
    ) -> Result<SshConnection, String> {
        self.connect_with_session(
            connect_token,
            target,
            None,
            options::SshOptions::default(),
            Vec::new(),
            cols,
            rows,
            known_hosts_path,
            prompter,
            on_data,
            on_exit,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn connect_with_session(
        self: &Arc<Self>,
        connect_token: u32,
        target: SshTarget,
        session: Option<crate::sessions::SavedSession>,
        options: options::SshOptions,
        jump_sessions: Vec<crate::sessions::SavedSession>,
        cols: u16,
        rows: u16,
        known_hosts_path: PathBuf,
        prompter: Arc<dyn Prompter>,
        on_data: Box<dyn FnMut(Vec<u8>) + Send>,
        on_exit: Box<dyn FnOnce(Option<u32>) + Send>,
    ) -> Result<SshConnection, String> {
        let (cancel, mut canceled) = watch::channel(false);
        {
            let mut connections = self.connections.lock().await;
            connections.completed.remove(&connect_token);
            if let Some(early_cancel) = connections.running.get(&connect_token) {
                if *early_cancel.borrow() && early_cancel.receiver_count() == 0 {
                    canceled = early_cancel.subscribe();
                } else {
                    return Err(ui_err("SSH_CONNECT_TOKEN_IN_USE").into());
                }
            } else {
                connections.running.insert(connect_token, cancel);
            }
        }
        let (active, mut prompts) = watch::channel(false);
        let prompter: Arc<dyn Prompter> = Arc::new(TrackedPrompter {
            inner: prompter,
            active,
            canceled: canceled.clone(),
        });
        let result = self
            .connect_inner(
                target,
                session,
                options,
                jump_sessions,
                cols,
                rows,
                known_hosts_path,
                prompter,
                on_data,
                on_exit,
                &mut canceled,
                &mut prompts,
            )
            .await;
        let was_canceled = {
            let mut connections = self.connections.lock().await;
            let canceled = connections
                .running
                .remove(&connect_token)
                .is_some_and(|cancel| *cancel.borrow());
            connections.completed.insert(connect_token);
            canceled
        };
        if was_canceled {
            if let Ok(connection) = result {
                let _ = self.close(connection.id).await;
            }
            Err(CANCELED.into())
        } else {
            result
        }
    }
    pub async fn cancel_connect(&self, connect_token: u32) {
        let mut connections = self.connections.lock().await;
        if let Some(cancel) = connections.running.get(&connect_token) {
            cancel.send_replace(true);
        } else if !connections.completed.contains(&connect_token) {
            // A cancel IPC may be scheduled before its connect IPC.
            let (cancel, _) = watch::channel(true);
            connections.running.insert(connect_token, cancel);
        }
    }
    #[allow(clippy::too_many_arguments)]
    async fn connect_inner(
        self: &Arc<Self>,
        target: SshTarget,
        session: Option<crate::sessions::SavedSession>,
        options: options::SshOptions,
        jump_sessions: Vec<crate::sessions::SavedSession>,
        cols: u16,
        rows: u16,
        known_hosts_path: PathBuf,
        prompter: Arc<dyn Prompter>,
        mut on_data: Box<dyn FnMut(Vec<u8>) + Send>,
        on_exit: Box<dyn FnOnce(Option<u32>) + Send>,
        canceled: &mut watch::Receiver<bool>,
        prompts: &mut watch::Receiver<bool>,
    ) -> Result<SshConnection, String> {
        if cols == 0 || rows == 0 {
            return Err(ui_err("TERMINAL_SIZE_ZERO").into());
        }
        let mut weak_algorithms = options.legacy.clone();
        for hop in &jump_sessions {
            if let Ok(hop_options) = options::parse(&hop.ssh_options) {
                weak_algorithms.extend(hop_options.legacy);
            }
        }
        let mut seen = HashSet::new();
        weak_algorithms.retain(|name| seen.insert(name.clone()));
        let (handle, jumps, mut setup_socket) = connect_transport(
            target,
            session,
            options,
            jump_sessions,
            known_hosts_path,
            prompter,
            canceled,
            prompts,
            |target, path, prompter, prompt_active, _| Handler {
                target,
                path,
                prompter,
                prompt_active,
            },
        )
        .await?;
        let setup = phase(
            async { handle.channel_open_session().await.map_err(ssh_error) },
            canceled,
            prompts,
        )
        .await;
        let terminal = match setup {
            Ok(value) => value,
            Err(error) => {
                if let Some(socket) = &setup_socket.0 {
                    let _ = socket.shutdown(std::net::Shutdown::Both);
                }
                let _ = tokio::time::timeout(
                    PHASE_TIMEOUT,
                    handle.disconnect(Disconnect::ByApplication, "", ""),
                )
                .await;
                return Err(error);
            }
        };
        let id = self
            .next_id
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .map_err(|_| ui_code("SSH_IDS_EXHAUSTED"))?;
        let (mut reader, writer) = terminal.split();
        let (stop, mut stopped) = oneshot::channel();
        let (replies, mut responses) = mpsc::unbounded_channel();
        let session = Arc::new(Session {
            monitor: Mutex::new(None),
            monitor_closed: std::sync::atomic::AtomicBool::new(false),
            socket: SetupSocket(setup_socket.0.take()),
            handle: Arc::new(handle),
            jumps,
            writer: Arc::new(writer),
            sftp: std::sync::OnceLock::new(),
            sudo_sftp: Mutex::new(None),
            sftp_listed: AtomicBool::new(false),
            stop: Mutex::new(Some(stop)),
            done: tokio::sync::Notify::new(),
            finished: std::sync::atomic::AtomicBool::new(false),
        });
        let (registered, registration) = oneshot::channel();
        let reader_session = session.clone();
        let manager = Arc::downgrade(self);
        tokio::spawn(async move {
            let session = reader_session;
            let code = tokio::select! {
                code = pump_terminal(&mut reader, &mut stopped, on_data.as_mut(), &replies) => code,
                _ = async {
                    loop {
                        if session.jumps.iter().any(Handle::is_closed) { break; }
                        tokio::time::sleep(Duration::from_millis(250)).await;
                    }
                }, if !session.jumps.is_empty() => None,
            };
            session.monitor_closed.store(true, Ordering::Release);
            monitor::stop_session(&session).await;
            // Wake setup immediately if the shell ends while SFTP is negotiated.
            drop(replies);
            let _ = tokio::time::timeout(PHASE_TIMEOUT, session.writer.close()).await;
            let _ = tokio::time::timeout(
                PHASE_TIMEOUT,
                session.handle.disconnect(Disconnect::ByApplication, "", ""),
            )
            .await;
            for hop in session.jumps.iter().rev() {
                let _ = tokio::time::timeout(
                    PHASE_TIMEOUT,
                    hop.disconnect(Disconnect::ByApplication, "", ""),
                )
                .await;
            }
            if let Some(socket) = &session.socket.0 {
                let _ = socket.shutdown(std::net::Shutdown::Both);
            }
            if let Some(sftp) = session.sudo_sftp.lock().await.take() {
                let _ = sftp.close().await;
            }
            if let Some(sftp) = session.sftp.get() {
                let _ = sftp.close().await;
            }
            // Read immediately, but do not remove a session before publication.
            if registration.await == Ok(true)
                && let Some(manager) = manager.upgrade()
            {
                manager.sessions.lock().await.remove(&id);
            }
            on_exit(code);
            session.finished.store(true, Ordering::Release);
            session.done.notify_waiters();
        });
        // The reader is already consuming data before any PTY/shell request.
        let requests = async {
            phase(
                async {
                    session
                        .writer
                        .request_pty(
                            true,
                            "xterm-256color",
                            u32::from(cols),
                            u32::from(rows),
                            0,
                            0,
                            &[],
                        )
                        .await
                        .map_err(ssh_error)?;
                    if responses.recv().await == Some(true) {
                        Ok(())
                    } else {
                        Err(ui_err("SSH_CHANNEL_REJECTED").into())
                    }
                },
                canceled,
                prompts,
            )
            .await?;
            phase(
                async {
                    session
                        .writer
                        .request_shell(true)
                        .await
                        .map_err(ssh_error)?;
                    if responses.recv().await == Some(true) {
                        Ok(())
                    } else {
                        Err(ui_err("SSH_CHANNEL_REJECTED").into())
                    }
                },
                canceled,
                prompts,
            )
            .await?;
            // The shell is active and its independent pump is already draining login
            // output. SFTP must be the second session channel for PAM login messages.
            let sftp = match phase(
                async {
                    session
                        .handle
                        .channel_open_session()
                        .await
                        .map_err(ssh_error)
                },
                canceled,
                prompts,
            )
            .await
            {
                Ok(mut channel) => {
                    let requested = phase(
                        async {
                            channel
                                .request_subsystem(true, "sftp")
                                .await
                                .map_err(ssh_error)?;
                            reply(&mut channel).await
                        },
                        canceled,
                        prompts,
                    )
                    .await;
                    if requested.is_ok() {
                        match phase(
                            async {
                                SftpSession::new(channel.into_stream())
                                    .await
                                    .map_err(ssh_error)
                            },
                            canceled,
                            prompts,
                        )
                        .await
                        {
                            Ok(sftp) => Some(Arc::new(sftp)),
                            Err(error) => {
                                if error == CANCELED {
                                    return Err(error);
                                }
                                None
                            }
                        }
                    } else {
                        let _ = tokio::time::timeout(PHASE_TIMEOUT, channel.close()).await;
                        if *canceled.borrow() {
                            return Err(CANCELED.into());
                        }
                        None
                    }
                }
                Err(error) => {
                    if error == CANCELED {
                        return Err(error);
                    }
                    None
                }
            };
            if let Some(sftp) = sftp {
                let _ = session.sftp.set(sftp);
            }
            if responses.is_closed() {
                return Err(ui_err("SSH_TERMINAL_CLOSED").into());
            }
            Ok::<_, String>(())
        }
        .await;
        if let Err(error) = requests {
            if let Some(socket) = &session.socket.0 {
                let _ = socket.shutdown(std::net::Shutdown::Both);
            }
            let _ = registered.send(false);
            let done = session.done.notified();
            tokio::pin!(done);
            done.as_mut().enable();
            if let Some(stop) = session.stop.lock().await.take() {
                let _ = stop.send(());
            }
            if !session.finished.load(Ordering::Acquire) {
                done.await;
            }
            return Err(error);
        }
        let mode = if session.sftp.get().is_some() {
            "SFTP"
        } else {
            "exec"
        }
        .to_owned();
        self.sessions.lock().await.insert(id, session);
        let _ = registered.send(true);
        Ok(SshConnection {
            id,
            mode,
            weak_algorithms,
        })
    }
    /// A bounded readdir cursor on the existing authenticated SSH connection.
    /// The high-level read_dir helper collects entire directories before returning.
    pub(crate) async fn folder_diff_sftp(
        &self,
        id: u32,
    ) -> Result<russh_sftp::client::RawSftpSession, String> {
        self.editor_sftp(id, false).await.map_err(|e| {
            if code_of(&e) == Some("SFTP_ONLY") {
                ui_err("FOLDER_DIFF_SFTP").into()
            } else {
                e
            }
        })?;
        let session = self.session(id).await?;
        tokio::time::timeout(PHASE_TIMEOUT, async {
            let mut channel = session
                .handle
                .channel_open_session()
                .await
                .map_err(ssh_error)?;
            channel
                .request_subsystem(true, "sftp")
                .await
                .map_err(ssh_error)?;
            reply(&mut channel).await?;
            let raw = russh_sftp::client::RawSftpSession::new(channel.into_stream());
            raw.init().await.map_err(ssh_error)?;
            Ok(raw)
        })
        .await
        .map_err(|_| String::from(ui_err("SFTP_OPEN_TIMEOUT")))?
    }
    pub(crate) async fn editor_sftp(
        &self,
        id: u32,
        sudo: bool,
    ) -> Result<Arc<SftpSession>, String> {
        let unavailable = ui_err(if sudo {
            "SUDO_INACTIVE"
        } else {
            "SESSION_CLOSED"
        });
        let session = self
            .session(id)
            .await
            .map_err(|_| String::from(unavailable.clone()))?;
        if session.finished.load(Ordering::Acquire) {
            return Err(unavailable.into());
        }
        if sudo {
            return session
                .sudo_sftp
                .lock()
                .await
                .clone()
                .ok_or_else(|| ui_err("SUDO_INACTIVE").into());
        }
        session
            .sftp
            .get()
            .cloned()
            .ok_or_else(|| ui_err("SFTP_ONLY").into())
    }
    async fn session(&self, id: u32) -> Result<Arc<Session>, String> {
        self.sessions.lock().await.get(&id).cloned().ok_or_else(|| {
            ui_err("SSH_UNKNOWN_SESSION")
                .arg("id", id.to_string())
                .into()
        })
    }
    pub async fn write(&self, id: u32, bytes: &[u8]) -> Result<(), String> {
        self.session(id)
            .await?
            .writer
            .data(bytes)
            .await
            .map_err(ssh_error)
    }
    pub async fn resize(&self, id: u32, cols: u16, rows: u16) -> Result<(), String> {
        if cols == 0 || rows == 0 {
            return Err(ui_err("TERMINAL_SIZE_ZERO").into());
        }
        self.session(id)
            .await?
            .writer
            .window_change(u32::from(cols), u32::from(rows), 0, 0)
            .await
            .map_err(ssh_error)
    }
    /// Whether the login shell of the target is Bash, checked on a separate exec channel.
    /// Every failure means "no": the check must never disturb the session or show an error.
    pub async fn login_shell_is_bash(&self, id: u32) -> Result<bool, String> {
        let Ok(session) = self.session(id).await else {
            return Ok(false);
        };
        let handle = session.handle.clone();
        drop(session);
        let (report, answer) = oneshot::channel();
        // The task owns the channel and always closes it, even after the caller gave up.
        tokio::spawn(async move {
            let Ok(Ok(mut channel)) =
                tokio::time::timeout(PHASE_TIMEOUT, handle.channel_open_session()).await
            else {
                return;
            };
            check_bash(
                &mut channel,
                BASH_CHECK_TIMEOUT,
                BASH_CHECK_CLOSE_TIMEOUT,
                report,
            )
            .await;
        });
        Ok(tokio::time::timeout(BASH_CHECK_TIMEOUT, answer)
            .await
            .is_ok_and(|answer| answer.unwrap_or(false)))
    }
    pub async fn close(&self, id: u32) -> Result<(), String> {
        let session = self.session(id).await?;
        let done = session.done.notified();
        tokio::pin!(done);
        done.as_mut().enable();
        if let Some(stop) = session.stop.lock().await.take() {
            let _ = stop.send(());
        }
        if !session.finished.load(Ordering::Acquire) {
            done.await;
        }
        Ok(())
    }
    pub async fn list_dir(&self, id: u32, path: String) -> Result<DirListing, String> {
        let session = self.session(id).await?;
        if path.contains('\0') {
            return Err(ui_err("INVALID_PATH").into());
        }
        let home = path.is_empty() || path == "~";
        let elevated = session.sudo_sftp.lock().await.clone();
        let sudo = elevated.is_some();
        let active_sftp = elevated.or_else(|| session.sftp.get().cloned());
        let (path, mode, mut entries) = if let Some(sftp) = active_sftp {
            let list = || async {
                let resolved = sftp
                    .canonicalize(if home { "." } else { &path })
                    .await
                    .map_err(|error| {
                        (
                            ui_err("SFTP_RESOLVE_FAILED")
                                .arg("path", if home { "~" } else { &path }),
                            error,
                        )
                    })?;
                let entries = sftp
                    .read_dir(resolved.clone())
                    .await
                    .map_err(|error| (ui_err("SFTP_LIST_FAILED").arg("path", &resolved), error))?;
                Ok::<_, (UiError, SftpError)>((resolved, entries))
            };
            // Snapshot: a parallel listing that succeeds meanwhile must not cancel this retry.
            let listed = session.sftp_listed.load(Ordering::Acquire);
            let mut retried = false;
            let (path, directory) = loop {
                match list().await {
                    Ok(listing) => break listing,
                    Err((ui_error, error)) => {
                        if retry_sftp_listing(&error, listed, retried) {
                            tokio::time::sleep(Duration::from_millis(300)).await;
                            if !session.monitor_closed.load(Ordering::Acquire)
                                && !session.handle.is_closed()
                            {
                                retried = true;
                                continue;
                            }
                        }
                        return Err(ui_error.detail(sftp_listing_detail(&error)).into());
                    }
                }
            };
            let mut entries = Vec::new();
            for entry in directory {
                let name = entry.file_name();
                if name == "." || name == ".." {
                    continue;
                }
                let meta = entry.metadata();
                let kind = if meta.is_dir() {
                    "dir"
                } else if meta.is_symlink() {
                    "symlink"
                } else if meta.is_regular() {
                    "file"
                } else {
                    "other"
                };
                let target_is_dir = kind == "symlink"
                    && sftp
                        .metadata(format!("{}/{name}", path.trim_end_matches('/')))
                        .await
                        .is_ok_and(|m| m.is_dir());
                entries.push(DirEntry {
                    name,
                    kind: kind.into(),
                    size: meta.size.unwrap_or(0),
                    permissions: meta.permissions.unwrap_or(0) & 0o7777,
                    uid: meta.uid,
                    gid: meta.gid,
                    user: meta.user,
                    group: meta.group,
                    modified: meta.mtime.map(u64::from),
                    target_is_dir,
                });
            }
            session.sftp_listed.store(true, Ordering::Release);
            (path, "sftp", entries)
        } else {
            let canonical = exec(
                &session.handle,
                if home {
                    "pwd".into()
                } else {
                    format!("cd -- {} && pwd -P", quote(&path))
                },
            )
            .await?;
            let path = canonical.trim_end_matches(['\r', '\n']).to_owned();
            if !path.starts_with('/') || path.contains('\n') {
                return Err(lsparse::UNSUPPORTED.into());
            }
            let output = exec(
                &session.handle,
                format!(
                    "LC_ALL=C ls -la --time-style=+%s --quoting-style=c -- {}",
                    quote(&path)
                ),
            )
            .await?;
            (path, "exec", lsparse::parse(&output)?)
        };
        sort_entries(&mut entries);
        Ok(DirListing {
            sudo,
            path,
            mode: mode.into(),
            entries,
        })
    }
}

/// How long the caller waits for the Bash check, including opening the channel.
const BASH_CHECK_TIMEOUT: Duration = Duration::from_secs(5);
/// Closing the check channel must not linger.
const BASH_CHECK_CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
/// The marker line keeps output from shell startup files (for example .bashrc) apart.
const BASH_CHECK_COMMAND: &str = "printf '\\nWERKTERM_BASH=%s\\n' \"$BASH_VERSION\"";
const BASH_CHECK_PREFIX: &str = "WERKTERM_BASH=";

/// Evaluates the last marker line of the Bash check output.
fn bash_check_result(output: &str) -> bool {
    output
        .lines()
        .rev()
        .find_map(|line| line.trim().strip_prefix(BASH_CHECK_PREFIX))
        .is_some_and(is_bash_version)
}

/// `$BASH_VERSION` output such as `5.2.15(1)-release`: starts with `<digits>.<digits>`.
fn is_bash_version(output: &str) -> bool {
    let output = output.trim();
    let Some((major, rest)) = output.split_once('.') else {
        return false;
    };
    !major.is_empty()
        && major.bytes().all(|b| b.is_ascii_digit())
        && rest.bytes().next().is_some_and(|b| b.is_ascii_digit())
}

fn remote_hostname(output: &str) -> Option<&str> {
    crate::commands::short_hostname(output.lines().next()?)
}

#[tauri::command]
pub(crate) async fn ssh_remote_hostname(
    state: State<'_, Arc<SshManager>>,
    id: u32,
) -> Result<Option<String>, String> {
    let session = state.session(id).await?;
    Ok(exec(&session.handle, "uname -n".into())
        .await
        .ok()
        .as_deref()
        .and_then(remote_hostname)
        .map(str::to_owned))
}

async fn exec(handle: &Handle, command: String) -> Result<String, String> {
    let mut channel = tokio::time::timeout(PHASE_TIMEOUT, handle.channel_open_session())
        .await
        .map_err(|_| ui_code("SSH_EXEC_OPEN_TIMEOUT"))?
        .map_err(|_| lsparse::UNSUPPORTED)?;
    run_exec(&mut channel, command, PHASE_TIMEOUT).await
}

trait ExecChannel {
    async fn execute(&mut self, command: String) -> Result<(), String>;
    async fn receive(&mut self) -> Option<ChannelMsg>;
    async fn close_channel(&mut self);
}
impl ExecChannel for russh::Channel<client::Msg> {
    async fn execute(&mut self, command: String) -> Result<(), String> {
        self.exec(true, command)
            .await
            .map_err(|_| lsparse::UNSUPPORTED.into())
    }
    async fn receive(&mut self) -> Option<ChannelMsg> {
        self.wait().await
    }
    async fn close_channel(&mut self) {
        let _ = self.close().await;
    }
}
async fn run_exec(
    channel: &mut impl ExecChannel,
    command: String,
    budget: Duration,
) -> Result<String, String> {
    let result = exec_output(channel, command, budget).await;
    // Every operation result, including rejection and timeout, reaches close.
    let _ = tokio::time::timeout(budget, channel.close_channel()).await;
    result
}
/// Runs `command` and collects its output; the caller closes the channel.
async fn exec_output(
    channel: &mut impl ExecChannel,
    command: String,
    budget: Duration,
) -> Result<String, String> {
    tokio::time::timeout(budget, async {
        channel.execute(command).await?;
        let mut output = Vec::new();
        let mut code = None;
        while let Some(message) = channel.receive().await {
            match message {
                ChannelMsg::Data { data } => output.extend_from_slice(&data),
                ChannelMsg::ExitStatus { exit_status } => code = Some(exit_status),
                ChannelMsg::Failure => return Err(lsparse::UNSUPPORTED.into()),
                ChannelMsg::Close => break,
                _ => (),
            }
        }
        if code != Some(0) {
            return Err(lsparse::UNSUPPORTED.into());
        }
        String::from_utf8(output).map_err(|_| lsparse::UNSUPPORTED.into())
    })
    .await
    .map_err(|_| String::from(ui_err("SSH_EXEC_TIMEOUT")))
    .and_then(|result| result)
}

/// Runs the Bash check on an open channel, reports the answer as soon as it is known
/// and then always closes the channel itself, even when nobody waits for the answer.
async fn check_bash(
    channel: &mut impl ExecChannel,
    budget: Duration,
    close_budget: Duration,
    report: oneshot::Sender<bool>,
) {
    let output = exec_output(channel, BASH_CHECK_COMMAND.into(), budget).await;
    let _ = report.send(output.is_ok_and(|output| bash_check_result(&output)));
    let _ = tokio::time::timeout(close_budget, channel.close_channel()).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_hostname_uses_only_the_first_line_and_short_name() {
        assert_eq!(
            remote_hostname("  ct108.example.test  \r\nignored"),
            Some("ct108")
        );
        assert_eq!(remote_hostname("münchen\n"), Some("münchen"));
        assert!(remote_hostname(&"é".repeat(64)).is_some());
        for invalid in [
            "",
            " \nct108",
            ".example.test",
            "ct\t108\n",
            "ct\u{202e}108",
            &"é".repeat(65),
        ] {
            assert_eq!(remote_hostname(invalid), None, "{invalid:?}");
        }
    }

    fn sftp_status(status_code: StatusCode, message: &str) -> SftpError {
        SftpError::Status(russh_sftp::protocol::Status {
            id: 0,
            status_code,
            error_message: message.into(),
            language_tag: String::new(),
        })
    }

    #[test]
    fn sftp_listing_detail_preserves_distinct_messages() {
        for (message, expected) in [
            ("", "Failure"),
            ("Failure", "Failure"),
            ("fAiLuRe", "Failure"),
            ("server busy", "Failure: server busy"),
        ] {
            assert_eq!(
                sftp_listing_detail(&sftp_status(StatusCode::Failure, message)),
                expected
            );
        }
        assert_eq!(sftp_listing_detail(&SftpError::Timeout), "Timeout");
        assert_eq!(
            sftp_listing_detail(&SftpError::IO("closed".into())),
            "I/O: closed"
        );
    }

    #[test]
    fn sftp_listing_retries_only_initial_failure() {
        let failure = sftp_status(StatusCode::Failure, "");
        assert!(retry_sftp_listing(&failure, false, false));
        assert!(!retry_sftp_listing(&failure, true, false));
        assert!(!retry_sftp_listing(&failure, false, true));
        for error in [
            sftp_status(StatusCode::PermissionDenied, "Failure"),
            sftp_status(StatusCode::NoSuchFile, ""),
            SftpError::IO("Failure".into()),
            SftpError::Timeout,
        ] {
            assert!(!retry_sftp_listing(&error, false, false));
        }
    }

    #[test]
    fn bash_version_detection() {
        for output in [
            "5.2.15(1)-release\n",
            "4.4.20(1)-release",
            "  3.2.57(1)-release\r\n",
        ] {
            assert!(is_bash_version(output), "{output:?}");
        }
        for output in [
            "",
            "\n",
            "$BASH_VERSION",
            "% Invalid input",
            "CLINFR0329 Invalid command",
            ".5",
            "5.",
            "5",
            "a5.2",
        ] {
            assert!(!is_bash_version(output), "{output:?}");
        }
    }
    impl TerminalReader for mpsc::Receiver<ChannelMsg> {
        async fn receive(&mut self) -> Option<ChannelMsg> {
            self.recv().await
        }
    }
    #[tokio::test]
    async fn terminal_pump_drains_large_login_output_while_sftp_setup_waits() {
        let (messages, mut reader) = mpsc::channel(2);
        let (sftp_ready, setup) = oneshot::channel();
        let (stop, mut stopped) = oneshot::channel();
        let (replies, _) = mpsc::unbounded_channel();
        let output = Arc::new(std::sync::Mutex::new(Vec::new()));
        let captured = output.clone();
        let pump = tokio::spawn(async move {
            pump_terminal(
                &mut reader,
                &mut stopped,
                &mut |data| {
                    captured.lock().unwrap().extend(data);
                },
                &replies,
            )
            .await
        });
        // Model one SSH event loop: it cannot finish opening SFTP until all login
        // messages fit through the bounded terminal channel.
        let server = tokio::spawn(async move {
            for _ in 0..512 {
                messages
                    .send(ChannelMsg::Data {
                        data: vec![b'x'; 8192].into(),
                    })
                    .await
                    .unwrap();
            }
            messages.send(ChannelMsg::Eof).await.unwrap();
            sftp_ready.send(()).unwrap();
        });
        tokio::time::timeout(Duration::from_secs(5), setup)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(pump.await.unwrap(), None);
        server.await.unwrap();
        drop(stop);
        assert_eq!(output.lock().unwrap().as_slice(), vec![b'x'; 512 * 8192]);
    }
    #[tokio::test]
    async fn phase_times_out_and_can_be_canceled_during_prompt() {
        let (cancel, mut canceled) = watch::channel(false);
        let (active, mut prompts) = watch::channel(false);
        let never = std::future::pending::<Result<(), String>>();
        assert!(
            phase_with_budget(
                never,
                &mut canceled,
                &mut prompts,
                Duration::from_millis(10)
            )
            .await
            .unwrap_err()
                == "SSH_CONNECT_TIMEOUT"
        );
        active.send_replace(true);
        cancel.send_replace(true);
        assert_eq!(
            phase(
                std::future::pending::<Result<(), String>>(),
                &mut canceled,
                &mut prompts
            )
            .await
            .unwrap_err(),
            CANCELED
        );
    }
    #[tokio::test]
    async fn phase_excludes_prompt_wait_from_budget() {
        let (_cancel, mut canceled) = watch::channel(false);
        let (active, mut prompts) = watch::channel(true);
        let future = async {
            tokio::time::sleep(Duration::from_millis(80)).await;
            active.send_replace(false);
            tokio::time::sleep(Duration::from_millis(5)).await;
            Ok::<_, String>(42)
        };
        assert_eq!(
            phase_with_budget(
                future,
                &mut canceled,
                &mut prompts,
                Duration::from_millis(40)
            )
            .await
            .unwrap(),
            42
        );
    }
    #[tokio::test]
    async fn cancel_watch_interrupts_pending_phase_and_releases_token() {
        let manager = SshManager::default();
        let (cancel, mut canceled) = watch::channel(false);
        manager.connections.lock().await.running.insert(7, cancel);
        let (_active, mut prompts) = watch::channel(false);
        let operation = phase(
            std::future::pending::<Result<(), String>>(),
            &mut canceled,
            &mut prompts,
        );
        let cancel = async {
            tokio::task::yield_now().await;
            manager.cancel_connect(7).await;
        };
        let (result, ()) = tokio::join!(operation, cancel);
        assert_eq!(result.unwrap_err(), CANCELED);
    }
    #[test]
    fn terminal_reader_preserves_data_before_shell_success() {
        let (replies, mut answers) = mpsc::unbounded_channel();
        let mut output = Vec::new();
        let mut code = None;
        let mut on_data = |bytes| output.extend(bytes);
        assert!(terminal_message(
            Some(ChannelMsg::Data {
                data: b"banner".to_vec().into()
            }),
            &mut on_data,
            &replies,
            &mut code
        ));
        assert!(terminal_message(
            Some(ChannelMsg::Success),
            &mut on_data,
            &replies,
            &mut code
        ));
        assert!(terminal_message(
            Some(ChannelMsg::Failure),
            &mut on_data,
            &replies,
            &mut code
        ));
        assert!(!terminal_message(
            Some(ChannelMsg::Close),
            &mut on_data,
            &replies,
            &mut code
        ));
        assert_eq!(output, b"banner");
        assert!(answers.try_recv().unwrap());
        assert!(!answers.try_recv().unwrap());
    }
    #[tokio::test]
    async fn jump_username_uses_saved_user_or_a_host_specific_prompt() {
        struct UserPrompt {
            answer: Option<&'static str>,
            labels: std::sync::Mutex<Vec<String>>,
        }
        impl Prompter for UserPrompt {
            fn confirm_host_key(&self, _: HostKeyRequest) -> PromptFuture<HostKeyDecision> {
                panic!("target resolution must not contact a server")
            }
            fn ask_secret(
                &self,
                kind: SecretKind,
                label: String,
                _: Option<KeyFileNotice>,
            ) -> PromptFuture<Option<String>> {
                assert!(matches!(kind, SecretKind::Username));
                self.labels.lock().unwrap().push(label);
                let answer = self.answer.map(str::to_owned);
                Box::pin(async move { answer })
            }
        }
        let mut saved: crate::sessions::SavedSession = serde_json::from_value(serde_json::json!({
            "id": "gw", "name": "Gateway", "folder": "", "host": "::1", "port": 2222,
            "user": "saved-user", "auth": { "type": "ask" }, "source": null
        }))
        .unwrap();
        let prompt = UserPrompt {
            answer: Some("prompt-user"),
            labels: Default::default(),
        };
        assert_eq!(
            hop_target(&saved, &prompt).await.unwrap().user,
            "saved-user"
        );
        assert!(prompt.labels.lock().unwrap().is_empty());
        saved.user = None;
        let target = hop_target(&saved, &prompt).await.unwrap();
        assert_eq!(
            (target.user.as_str(), target.host.as_str(), target.port),
            ("prompt-user", "::1", 2222)
        );
        assert_eq!(*prompt.labels.lock().unwrap(), ["Gateway (::1:2222)"]);
        for answer in [None, Some(""), Some("bad user")] {
            let prompt = UserPrompt {
                answer,
                labels: Default::default(),
            };
            assert!(hop_target(&saved, &prompt).await.is_err());
        }
    }

    struct NoPrompts;
    impl Prompter for NoPrompts {
        fn confirm_host_key(&self, _: HostKeyRequest) -> PromptFuture<HostKeyDecision> {
            Box::pin(async { HostKeyDecision::Reject })
        }
        fn ask_secret(
            &self,
            _: SecretKind,
            _: String,
            _: Option<KeyFileNotice>,
        ) -> PromptFuture<Option<String>> {
            Box::pin(async { None })
        }
    }
    #[tokio::test]
    async fn early_cancel_is_consumed_and_completed_token_can_be_reused() {
        let manager = Arc::new(SshManager::default());
        manager.cancel_connect(19).await;
        // Invalid dimensions avoid network access while exercising real token registration/cleanup.
        let connect = || {
            manager.connect(
                19,
                "u@example.invalid".parse().unwrap(),
                0,
                24,
                PathBuf::new(),
                Arc::new(NoPrompts),
                Box::new(|_| {}),
                Box::new(|_| {}),
            )
        };
        assert_eq!(connect().await.err().unwrap(), CANCELED);
        assert!(manager.connections.lock().await.running.is_empty());
        manager.cancel_connect(19).await;
        assert!(manager.connections.lock().await.running.is_empty());
        assert_eq!(connect().await.err().unwrap(), "TERMINAL_SIZE_ZERO");
        assert!(manager.connections.lock().await.running.is_empty());
    }
    struct FakeExec {
        messages: std::collections::VecDeque<ChannelMsg>,
        execute_error: bool,
        hang: bool,
        closed: bool,
    }
    impl ExecChannel for FakeExec {
        async fn execute(&mut self, _: String) -> Result<(), String> {
            if self.execute_error {
                Err("exec rejected".into())
            } else {
                Ok(())
            }
        }
        async fn receive(&mut self) -> Option<ChannelMsg> {
            if self.hang {
                std::future::pending::<()>().await;
            }
            self.messages.pop_front()
        }
        async fn close_channel(&mut self) {
            self.closed = true;
        }
    }
    #[test]
    fn bash_check_reads_the_last_marker_line() {
        for (output, bash) in [
            ("\nWERKTERM_BASH=5.2.15(1)-release\n", true),
            (
                "Welcome to host\r\nLast login: today\r\n\nWERKTERM_BASH=5.1.16(1)-release\r\n",
                true,
            ),
            ("WERKTERM_BASH=1.0\n\nWERKTERM_BASH=\n", false),
            ("\nWERKTERM_BASH=\n", false),
            ("5.2.15(1)-release\n", false),
            ("Greeting 5.2 from .bashrc\n\nWERKTERM_BASH=\n", false),
            ("", false),
        ] {
            assert_eq!(bash_check_result(output), bash, "{output:?}");
        }
    }
    #[tokio::test]
    async fn bash_check_closes_its_channel_after_the_caller_gave_up() {
        let mut channel = FakeExec {
            messages: Default::default(),
            execute_error: false,
            hang: true,
            closed: false,
        };
        let (report, answer) = oneshot::channel();
        // The waiting side is gone before the check even starts.
        drop(answer);
        check_bash(
            &mut channel,
            Duration::from_millis(10),
            Duration::from_millis(10),
            report,
        )
        .await;
        assert!(channel.closed);
    }
    #[tokio::test]
    async fn bash_check_reports_before_closing() {
        for (messages, execute_error, hang, bash) in [
            (
                vec![
                    ChannelMsg::Data {
                        data: b"motd\n\nWERKTERM_BASH=5.2.15(1)-release\n".to_vec().into(),
                    },
                    ChannelMsg::ExitStatus { exit_status: 0 },
                    ChannelMsg::Close,
                ],
                false,
                false,
                true,
            ),
            (
                vec![
                    ChannelMsg::Data {
                        data: b"\nWERKTERM_BASH=\n".to_vec().into(),
                    },
                    ChannelMsg::ExitStatus { exit_status: 0 },
                ],
                false,
                false,
                false,
            ),
            (vec![], true, false, false),
            (vec![], false, true, false),
        ] {
            let mut channel = FakeExec {
                messages: messages.into(),
                execute_error,
                hang,
                closed: false,
            };
            let (report, answer) = oneshot::channel();
            check_bash(
                &mut channel,
                Duration::from_millis(10),
                Duration::from_millis(10),
                report,
            )
            .await;
            assert_eq!(answer.await, Ok(bash));
            assert!(channel.closed);
        }
    }
    #[tokio::test]
    async fn exec_closes_on_success_failure_error_and_timeout() {
        for (messages, execute_error, hang, success) in [
            (
                vec![ChannelMsg::ExitStatus { exit_status: 0 }, ChannelMsg::Close],
                false,
                false,
                true,
            ),
            (vec![ChannelMsg::Failure], false, false, false),
            (
                vec![ChannelMsg::ExitStatus { exit_status: 1 }],
                false,
                false,
                false,
            ),
            (vec![], true, false, false),
            (vec![], false, true, false),
        ] {
            let mut channel = FakeExec {
                messages: messages.into(),
                execute_error,
                hang,
                closed: false,
            };
            let result = run_exec(&mut channel, "ls".into(), Duration::from_millis(10)).await;
            assert_eq!(result.is_ok(), success);
            assert!(channel.closed);
        }
    }
    fn temporary_path() -> PathBuf {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        std::env::temp_dir().join(format!(
            "werkterm-known-hosts-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ))
    }
    #[test]
    fn connect_timeout_never_reduces_addresses_or_handshake_time() {
        // Worst case: every address times out; how many are tried before the total runs out.
        fn attempts(timeout: Option<Duration>, addresses: usize) -> usize {
            let (per_address, total) = tcp_budget(timeout, addresses);
            let mut elapsed = Duration::ZERO;
            let mut tried = 0;
            while tried < addresses && elapsed < total {
                elapsed += per_address;
                tried += 1;
            }
            tried
        }
        assert_eq!(tcp_budget(None, 4), (TCP_ADDRESS_TIMEOUT, PHASE_TIMEOUT));
        for addresses in 1..=8 {
            let default = attempts(None, addresses);
            for seconds in [1, 2, 5, 6, 10, 30, 60, 3600] {
                let timeout = Some(Duration::from_secs(seconds));
                let tried = attempts(timeout, addresses);
                assert!(tried >= default, "{seconds}s, {addresses} addresses");
                assert_eq!(tried, addresses, "{seconds}s, {addresses} addresses");
                assert!(tcp_budget(timeout, addresses).1 >= PHASE_TIMEOUT);
            }
        }
        assert_eq!(handshake_budget(None), PHASE_TIMEOUT);
        assert_eq!(
            handshake_budget(Some(Duration::from_secs(1))),
            PHASE_TIMEOUT
        );
        assert_eq!(
            handshake_budget(Some(Duration::from_secs(60))),
            Duration::from_secs(60)
        );
    }

    #[tokio::test]
    async fn encrypted_key_type_is_read_without_passphrase() {
        let dir = std::env::temp_dir().join(format!("werkterm-keytype-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("id_test");
        std::fs::write(&path, "not a key").unwrap();
        assert_eq!(key_file_algorithm(path.clone()).await, None);
        std::fs::write(
            dir.join("id_test.pub"),
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f test\n",
        )
        .unwrap();
        assert_eq!(
            key_file_algorithm(path).await,
            Some(keys::Algorithm::Ed25519)
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn final_connect_errors_are_found_through_jump_hosts() {
        let canceled = jump_error("outer", jump_error("inner", CANCELED.into()));
        assert_eq!(code_of(&canceled), Some("SSH_JUMP_HOST"));
        assert!(canceled.contains(r#""name":"outer""#));
        assert!(is_final_connect_error(&canceled));
        assert!(is_final_connect_error(
            &ui_err("SSH_KNOWN_HOSTS_READ").to_string()
        ));
        assert!(is_final_connect_error(
            &ui_err("SSH_HOST_KEY_CHANGED")
                .arg("host", "h")
                .arg("port", "22")
                .arg("line", "3")
                .to_string()
        ));
        assert!(!is_final_connect_error(&jump_error(
            "hop",
            ssh_error("connection reset")
        )));
        assert!(!is_final_connect_error("SSH_JUMP_HOST: {broken"));
    }
    #[test]
    fn parses_targets() {
        for (input, host, port) in [
            ("me@example.org", "example.org", 22),
            ("me@host:2222", "host", 2222),
            ("me@[::1]:2022", "::1", 2022),
            ("me@[2001:db8::1]", "2001:db8::1", 22),
        ] {
            let target: SshTarget = input.parse().unwrap();
            assert_eq!(
                target,
                SshTarget {
                    user: "me".into(),
                    host: host.into(),
                    port
                }
            );
        }
        for input in [
            "host",
            "@host",
            "me@",
            "me@host:0",
            "me@host:65536",
            "me@::1",
            "me@[host]",
            "me@[::1]:",
            "me@host@other",
            "me@ho st",
        ] {
            assert_eq!(
                input.parse::<SshTarget>().unwrap_err(),
                "SSH_INVALID_TARGET",
                "{input}"
            );
        }
        assert_eq!(quote("a'b"), "'a'\\''b'");
    }
    #[test]
    fn known_hosts_unknown_known_changed_and_ports() {
        let path = temporary_path();
        let first = keys::PublicKey::from_openssh(
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIJdD7y3aLq454yWBdwLWbieU1ebz9/cu7/QEXn9OIeZJ",
        )
        .unwrap();
        let second = keys::PublicKey::from_openssh(
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIA6rWI3G2sz07DnfFlrouTcysQlj2P+jpNSOEWD9OJ3X",
        )
        .unwrap();
        assert!(!keys::check_known_hosts_path("example.invalid", 22, &first, &path).unwrap());
        keys::known_hosts::learn_known_hosts_path("example.invalid", 22, &first, &path).unwrap();
        assert!(keys::check_known_hosts_path("example.invalid", 22, &first, &path).unwrap());
        let different_algorithm = keys::PublicKey::from_openssh("ecdsa-sha2-nistp256 AAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBHwf2HMM5TRXvo2SQJjsNkiDD5KqiiNjrGVv3UUh+mMT5RHxiRtOnlqvjhQtBq0VpmpCV/PwUdhOig4vkbqAcEc=").unwrap();
        assert!(matches!(
            known_hosts::check("example.invalid", 22, &different_algorithm, &path),
            Ok(Status::Changed { .. })
        ));
        assert!(matches!(
            keys::check_known_hosts_path("example.invalid", 22, &second, &path),
            Err(keys::Error::KeyChanged { line: 2 })
        ));
        assert!(!keys::check_known_hosts_path("example.invalid", 2222, &first, &path).unwrap());
        keys::known_hosts::learn_known_hosts_path("example.invalid", 2222, &second, &path).unwrap();
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("[example.invalid]:2222")
        );
        assert!(keys::check_known_hosts_path("example.invalid", 2222, &second, &path).unwrap());
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn manager_is_send_and_sync() {
        fn check<T: Send + Sync>() {}
        check::<SshManager>();
    }

    struct TestPrompter;
    impl Prompter for TestPrompter {
        fn confirm_host_key(&self, _: HostKeyRequest) -> PromptFuture<HostKeyDecision> {
            Box::pin(async { HostKeyDecision::Accept })
        }
        fn ask_secret(
            &self,
            kind: SecretKind,
            _label: String,
            _: Option<KeyFileNotice>,
        ) -> PromptFuture<Option<String>> {
            Box::pin(async move {
                match kind {
                    SecretKind::Password => std::env::var("WERKTERM_TEST_SSH_PASSWORD").ok(),
                    SecretKind::Username | SecretKind::Passphrase => None,
                }
            })
        }
    }
    #[tokio::test]
    #[ignore = "Requires WERKTERM_TEST_SSH and WERKTERM_TEST_SSH_PASSWORD"]
    async fn ssh_shell_listing_and_close() {
        let target = std::env::var("WERKTERM_TEST_SSH")
            .expect("WERKTERM_TEST_SSH")
            .parse()
            .unwrap();
        let manager = Arc::new(SshManager::default());
        let path = temporary_path();
        let (data_tx, mut data_rx) = tokio::sync::mpsc::unbounded_channel();
        let (exit_tx, exit_rx) = oneshot::channel();
        let id = manager
            .connect(
                1,
                target,
                80,
                24,
                path.clone(),
                Arc::new(TestPrompter),
                Box::new(move |data| {
                    let _ = data_tx.send(data);
                }),
                Box::new(move |code| {
                    let _ = exit_tx.send(code);
                }),
            )
            .await
            .unwrap()
            .id;
        manager.write(id, b"echo werkterm-ssh-ok\n").await.unwrap();
        let output = tokio::time::timeout(Duration::from_secs(15), async {
            let mut output = Vec::new();
            while let Some(bytes) = data_rx.recv().await {
                output.extend(bytes);
                if String::from_utf8_lossy(&output)
                    .replace('\r', "")
                    .contains("\nwerkterm-ssh-ok\n")
                {
                    return;
                }
            }
            panic!("SSH shell closed before output");
        })
        .await;
        let listing = manager.list_dir(id, String::new()).await;
        manager.close(id).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), exit_rx)
            .await
            .unwrap()
            .unwrap();
        output.unwrap();
        let listing = listing.unwrap();
        assert!(listing.path.starts_with('/'));
        assert!(!manager.sessions.lock().await.contains_key(&id));
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod saved_auth_tests {
    use super::*;
    use crate::sessions::SessionAuth;
    #[test]
    fn saved_auth_selects_only_the_requested_key_files() {
        assert!(auth_key_paths(&SessionAuth::Password).unwrap().is_empty());
        assert!(auth_key_paths(&SessionAuth::Ask).unwrap().is_empty());
        assert_eq!(
            auth_key_paths(&SessionAuth::KeyFile {
                path: "test-key.ppk".into()
            })
            .unwrap(),
            vec![PathBuf::from("test-key.ppk")]
        );
        let directory = ssh_dir().unwrap();
        assert_eq!(
            auth_key_paths(&SessionAuth::Default).unwrap(),
            ["id_ed25519", "id_ecdsa", "id_rsa"].map(|name| directory.join(name))
        );
        assert_eq!(
            auth_key_paths(&SessionAuth::KeyFile {
                path: "~/.ssh/test.ppk".into()
            })
            .unwrap(),
            vec![directory.join("test.ppk")]
        );
    }
}

#[cfg(test)]
mod key_file_notice_tests {
    use super::*;
    use crate::sessions::SessionAuth;
    use russh::server;

    struct Server {
        partial: bool,
    }
    impl server::Handler for Server {
        type Error = russh::Error;
        async fn auth_password(&mut self, _: &str, _: &str) -> Result<server::Auth, russh::Error> {
            Ok(server::Auth::Accept)
        }
        async fn auth_publickey(
            &mut self,
            _: &str,
            _: server::VerifiedPublicKey<'_>,
        ) -> Result<server::Auth, russh::Error> {
            Ok(server::Auth::Reject {
                proceed_with_methods: None,
                partial_success: self.partial,
            })
        }
    }
    struct Trusting;
    impl client::Handler for Trusting {
        type Error = russh::Error;
        async fn check_server_key(
            &mut self,
            _: &keys::PublicKeyOrCertificate,
        ) -> Result<bool, russh::Error> {
            Ok(true)
        }
    }
    /// Declines passphrases, answers passwords and records the notice.
    #[derive(Default)]
    struct Recorder(std::sync::Mutex<Vec<Option<KeyFileNotice>>>);
    impl Prompter for Recorder {
        fn confirm_host_key(&self, _: HostKeyRequest) -> PromptFuture<HostKeyDecision> {
            panic!()
        }
        fn ask_secret(
            &self,
            kind: SecretKind,
            _: String,
            notice: Option<KeyFileNotice>,
        ) -> PromptFuture<Option<String>> {
            if !matches!(kind, SecretKind::Password) {
                assert!(notice.is_none());
                return Box::pin(async { None });
            }
            self.0.lock().unwrap().push(notice);
            Box::pin(async { Some("test".into()) })
        }
    }

    fn new_key() -> keys::PrivateKey {
        keys::PrivateKey::random(&mut keys::key::safe_rng(), keys::Algorithm::Ed25519).unwrap()
    }
    fn write_key(path: &std::path::Path, key: &keys::PrivateKey) {
        let text = key.to_openssh(keys::ssh_key::LineEnding::LF).unwrap();
        std::fs::write(path, text.as_bytes()).unwrap();
    }

    /// Notice of the only password prompt during a login with this key file.
    async fn login(
        path: &std::path::Path,
        options: &str,
        partial: bool,
        agent_key_accepted: bool,
    ) -> Option<KeyFileNotice> {
        let (near, far) = tokio::io::duplex(64 * 1024);
        let config = Arc::new(server::Config {
            keys: vec![new_key()],
            auth_rejection_time: Duration::ZERO,
            ..Default::default()
        });
        let server = tokio::spawn(server::run_stream(config, far, Server { partial }));
        let mut handle = client::connect_stream(Arc::default(), near, Trusting)
            .await
            .unwrap();
        let session: crate::sessions::SavedSession = serde_json::from_value(serde_json::json!({
            "id": "s", "name": "S", "folder": "", "host": "example.invalid", "port": 22,
            "user": "u", "auth": { "type": "ask" }, "source": null
        }))
        .unwrap();
        let session = crate::sessions::SavedSession {
            auth: SessionAuth::KeyFile {
                path: path.display().to_string(),
            },
            ..session
        };
        let recorder = Recorder::default();
        // The agent is left out: a test must not use the keys of the person running it.
        authenticate_without_agent(
            &mut handle,
            &"u@example.invalid".parse().unwrap(),
            &recorder,
            Some(&session),
            None,
            &options::parse(options).unwrap(),
            agent_key_accepted,
        )
        .await
        .unwrap();
        server.abort();
        let mut notices = recorder.0.into_inner().unwrap();
        assert_eq!(notices.len(), 1);
        notices.remove(0)
    }

    #[tokio::test]
    async fn password_prompt_names_the_unused_key_file() {
        let directory = tempfile::tempdir().unwrap();
        let file = |name: &str| directory.path().join(name);
        std::fs::write(file("empty"), "").unwrap();
        std::fs::write(file("blank"), " \r\n").unwrap();
        std::fs::write(file("text"), "no key").unwrap();
        std::fs::write(file("binary"), [0xff, 0xfe, 0x00]).unwrap();
        std::fs::create_dir(file("folder")).unwrap();
        let key = new_key();
        write_key(&file("valid"), &key);
        let locked = key.encrypt(&mut keys::key::safe_rng(), "secret").unwrap();
        write_key(&file("locked"), &locked);
        let rsa_only = "PubkeyAcceptedAlgorithms=rsa-sha2-512";
        for (name, options, reason) in [
            ("empty", "", KeyFileProblem::Empty),
            ("blank", "", KeyFileProblem::Empty),
            ("absent", "", KeyFileProblem::Missing),
            ("folder", "", KeyFileProblem::Unreadable),
            ("text", "", KeyFileProblem::Format),
            ("binary", "", KeyFileProblem::Format),
            ("locked", "", KeyFileProblem::Locked),
            ("valid", rsa_only, KeyFileProblem::Excluded),
            ("locked", rsa_only, KeyFileProblem::Excluded),
            ("valid", "", KeyFileProblem::Rejected),
        ] {
            let path = file(name);
            assert_eq!(
                login(&path, options, false, false).await,
                Some(KeyFileNotice {
                    path: path.display().to_string(),
                    reason,
                }),
                "{name}"
            );
        }
        // Accepted as the first of two factors.
        assert_eq!(login(&file("valid"), "", true, false).await, None);
        // The agent already passed the key factor, the server refuses the file.
        assert_eq!(login(&file("valid"), "", false, true).await, None);
    }
}
