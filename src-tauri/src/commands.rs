use crate::pty::{Platform, PtyManager, ShellKind, program_in_path, resolve_shell};
use crate::shells::{ShellProfile, detect_profiles, resolve_installed_profile};
use crate::ssh::{
    DirListing, PromptFuture, Prompter, SecretKind, SshConnection, SshManager, SshTarget, ssh_dir,
};
use crate::ssh::{HostKeyDecision, HostKeyRequest};
use crate::ui_error::ui_err;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::State;
use tauri::ipc::{Channel, InvokeResponseBody};
use tokio::sync::oneshot;

#[derive(Clone, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SshPrompt {
    HostKey {
        request_id: u32,
        host: String,
        port: u16,
        key_type: String,
        fingerprint: String,
        stored: Vec<crate::ssh::StoredKey>,
    },
    Secret {
        request_id: u32,
        kind: &'static str,
        label: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        notice: Option<crate::ssh::KeyFileNotice>,
    },
}

enum PendingAnswer {
    HostKey(oneshot::Sender<HostKeyDecision>),
    Secret(oneshot::Sender<Option<String>>),
}

struct PromptEntry {
    token: u32,
    owner: &'static str,
    answer: PendingAnswer,
    notification: Option<SshPrompt>,
}

pub struct PendingPrompts {
    next_id: AtomicU32,
    answers: Mutex<HashMap<u32, PromptEntry>>,
}

impl Default for PendingPrompts {
    fn default() -> Self {
        Self {
            next_id: AtomicU32::new(1),
            answers: Mutex::new(HashMap::new()),
        }
    }
}

impl PendingPrompts {
    pub(crate) fn cancel_owner(&self, owner: &str) {
        self.cancel_matching(|entry| entry.owner == owner);
    }

    fn cancel(&self, token: u32) {
        self.cancel_matching(|entry| entry.token == token);
    }

    fn cancel_matching(&self, matches: impl Fn(&PromptEntry) -> bool) {
        if let Ok(mut answers) = self.answers.lock() {
            let ids: Vec<_> = answers
                .iter()
                .filter_map(|(id, entry)| matches(entry).then_some(*id))
                .collect();
            for id in ids {
                match answers.remove(&id).map(|entry| entry.answer) {
                    Some(PendingAnswer::HostKey(sender)) => {
                        let _ = sender.send(HostKeyDecision::Reject);
                    }
                    Some(PendingAnswer::Secret(sender)) => {
                        let _ = sender.send(None);
                    }
                    None => (),
                }
            }
        }
    }

    fn register(
        self: &Arc<Self>,
        token: u32,
        owner: &'static str,
        answer: PendingAnswer,
    ) -> Option<PendingPrompt> {
        let id = self
            .next_id
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .ok()?;
        self.answers.lock().ok()?.insert(
            id,
            PromptEntry {
                token,
                owner,
                answer,
                notification: None,
            },
        );
        Some(PendingPrompt {
            id,
            owner,
            pending: Arc::clone(self),
            closed: None,
        })
    }
    pub(crate) fn retain_tunnel_prompt(&self, prompt: SshPrompt) -> bool {
        let id = match &prompt {
            SshPrompt::HostKey { request_id, .. } | SshPrompt::Secret { request_id, .. } => {
                *request_id
            }
        };
        let Ok(mut answers) = self.answers.lock() else {
            return false;
        };
        let Some(entry) = answers.get_mut(&id).filter(|entry| entry.owner == "main") else {
            return false;
        };
        entry.notification = Some(prompt);
        true
    }

    fn for_owner(&self, owner: &str) -> Result<OwnedPrompts, String> {
        let answers = self
            .answers
            .lock()
            .map_err(|_| String::from(ui_err("SSH_PROMPT_FAILED")))?;
        let mut ids = Vec::new();
        let mut tunnel_prompts = Vec::new();
        for (&id, entry) in answers.iter().filter(|(_, entry)| entry.owner == owner) {
            ids.push(id);
            if let Some(prompt) = &entry.notification {
                tunnel_prompts.push((id, prompt.clone()));
            }
        }
        tunnel_prompts.sort_by_key(|(id, _)| *id);
        Ok(OwnedPrompts {
            ids,
            tunnel_prompts: tunnel_prompts
                .into_iter()
                .map(|(_, prompt)| prompt)
                .collect(),
        })
    }

    fn take_answer(
        &self,
        id: u32,
        owner: &str,
        matches_kind: impl FnOnce(&PendingAnswer) -> bool,
    ) -> Result<PendingAnswer, String> {
        let mut answers = self
            .answers
            .lock()
            .map_err(|_| String::from(ui_err("SSH_PROMPT_FAILED")))?;
        if answers
            .get(&id)
            .is_some_and(|entry| entry.owner == owner && matches_kind(&entry.answer))
        {
            return Ok(answers
                .remove(&id)
                .expect("entry checked under lock")
                .answer);
        }
        Err(ui_err("SSH_PROMPT_EXPIRED").into())
    }
}

struct PendingPrompt {
    owner: &'static str,
    closed: Option<tauri::AppHandle>,
    id: u32,
    pending: Arc<PendingPrompts>,
}

impl Drop for PendingPrompt {
    fn drop(&mut self) {
        if let Ok(mut answers) = self.pending.answers.lock() {
            answers.remove(&self.id);
        }
        if let Some(app) = &self.closed {
            use tauri::Emitter;
            // Event subscriptions are selectable by the frontend. Prompt data stays in owner-scoped IPC.
            let _ = app.emit_to(self.owner, "tunnel-prompt-closed", ());
        }
    }
}

pub(crate) struct TauriPrompter {
    pub(crate) owner: &'static str,
    pub(crate) closed: Option<tauri::AppHandle>,
    pub(crate) connect_token: u32,
    pub(crate) pending: Arc<PendingPrompts>,
    pub(crate) send: Arc<dyn Fn(SshPrompt) -> bool + Send + Sync>,
}

impl Prompter for TauriPrompter {
    fn confirm_host_key(&self, request_data: HostKeyRequest) -> PromptFuture<HostKeyDecision> {
        let token = self.connect_token;
        let owner = self.owner;
        let pending = Arc::clone(&self.pending);
        let send = self.send.clone();
        let closed = self.closed.clone();
        Box::pin(async move {
            let (sender, receiver) = oneshot::channel();
            let Some(mut request) = pending.register(token, owner, PendingAnswer::HostKey(sender))
            else {
                return HostKeyDecision::Reject;
            };
            request.closed = closed;
            let HostKeyRequest {
                host,
                port,
                key_type,
                fingerprint,
                stored,
            } = request_data;
            if !send(SshPrompt::HostKey {
                request_id: request.id,
                host,
                port,
                key_type,
                fingerprint,
                stored,
            }) {
                return HostKeyDecision::Reject;
            }
            let accepted = tokio::time::timeout(Duration::from_secs(120), receiver)
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or(HostKeyDecision::Reject);
            drop(request);
            accepted
        })
    }

    fn ask_secret(
        &self,
        kind: SecretKind,
        label: String,
        notice: Option<crate::ssh::KeyFileNotice>,
    ) -> PromptFuture<Option<String>> {
        let token = self.connect_token;
        let owner = self.owner;
        let pending = Arc::clone(&self.pending);
        let send = self.send.clone();
        let closed = self.closed.clone();
        Box::pin(async move {
            let (sender, receiver) = oneshot::channel();
            let mut request = pending.register(token, owner, PendingAnswer::Secret(sender))?;
            request.closed = closed;
            let kind = match kind {
                SecretKind::Username => "username",
                SecretKind::Password => "password",
                SecretKind::Passphrase => "passphrase",
            };
            if !send(SshPrompt::Secret {
                request_id: request.id,
                kind,
                label,
                notice,
            }) {
                return None;
            }
            let secret = tokio::time::timeout(Duration::from_secs(120), receiver)
                .await
                .ok()
                .and_then(Result::ok)
                .flatten();
            drop(request);
            secret
        })
    }
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn pty_spawn(
    app: tauri::AppHandle,
    window: tauri::Window,
    tab_id: u32,
    state: State<'_, Arc<PtyManager>>,
    kind: ShellKind,
    profile: Option<String>,
    cols: u16,
    rows: u16,
    shell_integration: bool,
    start_command: Option<crate::pty::StartCommand>,
    serial_permission_shell: Option<bool>,
    on_data: Channel<InvokeResponseBody>,
    on_exit: Channel<Option<u32>>,
) -> Result<u32, String> {
    let manager = Arc::clone(state.inner());
    let elevated = profile
        .as_deref()
        .is_some_and(|id| crate::shells::admin_base(id).is_some());
    // Owner window of the UAC prompt; only administrator profiles need it.
    #[cfg(windows)]
    let owner = if elevated {
        window.hwnd().map_or(0, |hwnd| hwnd.0 as isize)
    } else {
        0
    };
    #[cfg(not(windows))]
    let _ = window;
    tauri::async_runtime::spawn_blocking(move || {
        // Tool start commands never run elevated; the profile alone decides the shell, and
        // the helper gets only its id (it resolves and checks the program itself).
        #[cfg(windows)]
        if let Some(id) = profile.as_deref().filter(|_| elevated) {
            let shell = crate::shells::resolve_admin_profile(id, kind)
                .map_err(|error| error.to_string())?;
            return spawn_elevated_tab(
                &app,
                &manager,
                tab_id,
                &shell,
                shell_integration,
                cols,
                rows,
                owner,
                on_data,
                on_exit,
            );
        }
        // Other platforms never start an administrator profile (it does not resolve).
        #[cfg(not(windows))]
        let _ = elevated;
        let mut spec = match &profile {
            Some(id) => resolve_installed_profile(id, kind, shell_integration),
            None => resolve_shell(
                kind,
                Platform::current(),
                std::env::var("SHELL").ok(),
                shell_integration,
                program_in_path,
            ),
        }
        .map_err(|error| error.to_string())?;
        crate::pty::apply_start_command(&mut spec, start_command)?;
        #[cfg(target_os = "linux")]
        if serial_permission_shell == Some(true) && matches!(kind, ShellKind::Local) {
            // A dedicated POSIX shell announces readiness at its first interactive prompt.
            // ENV is cleared so startup scripts cannot consume the queued admin command.
            spec.program = "/bin/sh".into();
            spec.args = vec!["-i".into()];
            spec.env.extend([
                ("ENV".into(), String::new()),
                (
                    "PS1".into(),
                    "\u{1b}]777;werkterm-serial-ready\u{7}$ ".into(),
                ),
            ]);
        }
        #[cfg(not(target_os = "linux"))]
        let _ = serial_permission_shell;
        let exit_app = app.clone();
        manager
            .spawn(
                &spec,
                cols,
                rows,
                Box::new(move |bytes| {
                    crate::session_log::output(&app, tab_id, &bytes);
                    let _ = on_data.send(InvokeResponseBody::Raw(bytes));
                }),
                Box::new(move |code| {
                    crate::session_log::finish(&exit_app, tab_id);
                    let _ = on_exit.send(code);
                }),
            )
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| String::from(ui_err("PTY_START_FAILED")))?
}

/// Administrator tab (Windows): same channels as a local tab; a vanished helper is reported
/// as a translated notice on the data channel, like telnet/serial errors.
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn spawn_elevated_tab(
    app: &tauri::AppHandle,
    manager: &PtyManager,
    tab_id: u32,
    shell: &werkterm_elevate::shell::ShellId,
    osc7: bool,
    cols: u16,
    rows: u16,
    owner: isize,
    on_data: Channel<InvokeResponseBody>,
    on_exit: Channel<Option<u32>>,
) -> Result<u32, String> {
    let (data_app, lost_app, exit_app) = (app.clone(), app.clone(), app.clone());
    let lost_data = on_data.clone();
    manager
        .spawn_elevated(
            shell,
            osc7,
            cols,
            rows,
            owner,
            Box::new(move |bytes| {
                crate::session_log::output(&data_app, tab_id, &bytes);
                let _ = on_data.send(InvokeResponseBody::Raw(bytes));
            }),
            Box::new(move |notice| {
                crate::session_log::output(
                    &lost_app,
                    tab_id,
                    format!(
                        "
[{}]
",
                        crate::ui_error::log_line(&notice)
                    )
                    .as_bytes(),
                );
                let _ = lost_data.send(InvokeResponseBody::Json(
                    serde_json::json!({ "notice": notice }).to_string(),
                ));
            }),
            Box::new(move |code| {
                crate::session_log::finish(&exit_app, tab_id);
                let _ = on_exit.send(code);
            }),
        )
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn pty_write(
    state: State<'_, Arc<PtyManager>>,
    id: u32,
    data: String,
) -> Result<(), String> {
    let manager = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || {
        manager
            .write(id, data.as_bytes())
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| String::from(ui_err("PTY_WRITE_FAILED")))?
}

#[tauri::command]
pub async fn pty_resize(
    state: State<'_, Arc<PtyManager>>,
    id: u32,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    let manager = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || {
        manager
            .resize(id, cols, rows)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| String::from(ui_err("PTY_RESIZE_FAILED")))?
}

#[tauri::command]
pub async fn pty_kill(state: State<'_, Arc<PtyManager>>, id: u32) -> Result<(), String> {
    let manager = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || {
        manager.kill(id).map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| String::from(ui_err("PTY_KILL_FAILED")))?
}

#[tauri::command]
pub async fn available_shells() -> Result<Vec<ShellKind>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let mut shells = vec![ShellKind::Local];
        if cfg!(windows) && program_in_path("wsl.exe") {
            shells.push(ShellKind::Wsl);
        }
        shells
    })
    .await
    .map_err(|_| String::from(ui_err("SHELLS_UNAVAILABLE")))
}

/// True when the new-tab menus should explain why there are no administrator entries:
/// Windows, but the helper is missing or lies where the user could replace it (per-user
/// install). Administrator tabs need an all-users install (MSI).
#[tauri::command]
pub async fn elevation_hint() -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(|| cfg!(windows) && !crate::pty::elevation_available())
        .await
        .map_err(|_| String::from(ui_err("SHELLS_UNAVAILABLE")))
}

#[tauri::command]
pub async fn available_shell_profiles() -> Result<Vec<ShellProfile>, String> {
    tauri::async_runtime::spawn_blocking(detect_profiles)
        .await
        .map_err(|_| String::from(ui_err("SHELLS_UNAVAILABLE")))
}

#[tauri::command]
pub async fn ssh_cancel_connect(
    state: State<'_, Arc<SshManager>>,
    pending: State<'_, Arc<PendingPrompts>>,
    connect_token: u32,
) -> Result<(), String> {
    state.cancel_connect(connect_token).await;
    pending.cancel(connect_token);
    Ok(())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn ssh_connect(
    app: tauri::AppHandle,
    state: State<'_, Arc<SshManager>>,
    pending: State<'_, Arc<PendingPrompts>>,
    tab_id: u32,
    target: String,
    session_id: Option<String>,
    ssh_options: Option<String>,
    connect_token: u32,
    cols: u16,
    rows: u16,
    on_data: Channel<InvokeResponseBody>,
    on_exit: Channel<Option<u32>>,
    on_prompt: Channel<SshPrompt>,
) -> Result<SshConnection, String> {
    let target: SshTarget = target.parse()?;
    let session = match session_id {
        Some(id) => Some(crate::sessions::find(&app, &id).await?),
        None => None,
    };
    let jump_sessions = match &session {
        Some(session) => crate::sessions::jump_chain(&app, session).await?,
        None => Vec::new(),
    };
    if let Some(session) = &session {
        crate::sessions::validate_target(session, &target)?;
    }
    // Saved sessions carry their own options; the argument is for quick connect only.
    let options = crate::ssh::options::parse(match &session {
        Some(session) => &session.ssh_options,
        None => ssh_options.as_deref().unwrap_or_default(),
    })?;
    let prompter = Arc::new(TauriPrompter {
        owner: "main",
        closed: None,
        connect_token,
        pending: Arc::clone(pending.inner()),
        send: Arc::new(move |prompt| on_prompt.send(prompt).is_ok()),
    });
    let exit_app = app.clone();
    state
        .inner()
        .connect_with_session(
            connect_token,
            target,
            session,
            options,
            jump_sessions,
            cols,
            rows,
            ssh_dir()?.join("known_hosts"),
            prompter,
            Box::new(move |bytes| {
                crate::session_log::output(&app, tab_id, &bytes);
                let _ = on_data.send(InvokeResponseBody::Raw(bytes));
            }),
            Box::new(move |code| {
                crate::session_log::finish(&exit_app, tab_id);
                let _ = on_exit.send(code);
            }),
        )
        .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnedPrompts {
    ids: Vec<u32>,
    tunnel_prompts: Vec<SshPrompt>,
}

#[tauri::command]
pub fn ssh_owned_prompts(
    window: tauri::WebviewWindow,
    state: State<'_, Arc<PendingPrompts>>,
) -> Result<OwnedPrompts, String> {
    state.for_owner(window.label())
}

#[tauri::command]
pub async fn ssh_answer_host_key(
    window: tauri::WebviewWindow,
    state: State<'_, Arc<PendingPrompts>>,
    request_id: u32,
    decision: HostKeyDecision,
) -> Result<(), String> {
    let answer = state.take_answer(request_id, window.label(), |answer| {
        matches!(answer, PendingAnswer::HostKey(_))
    })?;
    if let PendingAnswer::HostKey(sender) = answer {
        let _ = sender.send(decision);
    }
    Ok(())
}

#[tauri::command]
pub async fn ssh_answer_secret(
    window: tauri::WebviewWindow,
    state: State<'_, Arc<PendingPrompts>>,
    request_id: u32,
    mut secret: Option<String>,
) -> Result<(), String> {
    match state.take_answer(request_id, window.label(), |answer| {
        matches!(answer, PendingAnswer::Secret(_))
    }) {
        Ok(PendingAnswer::Secret(sender)) => {
            if let Err(mut secret) = sender.send(secret)
                && let Some(secret) = secret.as_mut()
            {
                secret.clear();
            }
            Ok(())
        }
        Ok(PendingAnswer::HostKey(_)) => unreachable!("answer kind checked under lock"),
        Err(error) => {
            if let Some(secret) = secret.as_mut() {
                secret.clear();
            }
            Err(error)
        }
    }
}

#[tauri::command]
pub async fn ssh_write(
    state: State<'_, Arc<SshManager>>,
    id: u32,
    data: String,
) -> Result<(), String> {
    state.write(id, data.as_bytes()).await
}

#[tauri::command]
pub async fn ssh_resize(
    state: State<'_, Arc<SshManager>>,
    id: u32,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    state.resize(id, cols, rows).await
}

#[tauri::command]
pub async fn ssh_login_shell_is_bash(
    state: State<'_, Arc<SshManager>>,
    id: u32,
) -> Result<bool, String> {
    state.login_shell_is_bash(id).await
}

#[tauri::command]
pub async fn ssh_close(state: State<'_, Arc<SshManager>>, id: u32) -> Result<(), String> {
    state.close(id).await
}

#[tauri::command]
pub async fn ssh_list_dir(
    state: State<'_, Arc<SshManager>>,
    id: u32,
    path: String,
) -> Result<DirListing, String> {
    state.list_dir(id, path).await
}

#[tauri::command]
pub async fn local_list_dir(
    path: String,
    wsl_distro: Option<String>,
) -> Result<DirListing, String> {
    tauri::async_runtime::spawn_blocking(move || crate::local_fs::list_local_dir(path, wsl_distro))
        .await
        .map_err(|_| String::from(ui_err("LOCAL_FS_READ_DIR")))?
}

#[tauri::command]
pub async fn ssh_download(
    state: State<'_, Arc<SshManager>>,
    id: u32,
    remote_path: String,
    local_path: String,
    // Single downloads come from a save dialog that already confirmed replacing the file.
    overwrite: Option<bool>,
    transfer_id: u32,
    on_progress: Channel<crate::ssh::TransferProgress>,
) -> Result<(), String> {
    state
        .download(
            id,
            remote_path,
            local_path,
            overwrite.unwrap_or(true),
            transfer_id,
            &move |progress| {
                let _ = on_progress.send(progress);
            },
        )
        .await
}
#[tauri::command]
pub async fn ssh_list_tree(
    state: State<'_, Arc<SshManager>>,
    id: u32,
    path: String,
    transfer_id: u32,
) -> Result<crate::transfer_tree::TreeListing, String> {
    state.list_tree(id, path, transfer_id).await
}
#[tauri::command]
pub async fn ssh_ensure_dir(
    state: State<'_, Arc<SshManager>>,
    id: u32,
    path: String,
) -> Result<(), String> {
    state.ensure_dir(id, path).await
}
#[tauri::command]
pub async fn local_list_tree(
    state: State<'_, Arc<SshManager>>,
    path: String,
    transfer_id: u32,
) -> Result<crate::transfer_tree::TreeListing, String> {
    state.list_local_tree(path, transfer_id).await
}
#[tauri::command]
pub async fn local_ensure_dir(path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::transfer_tree::ensure_local_dir(std::path::Path::new(&path))
    })
    .await
    .map_err(|_| String::from(ui_err("LOCAL_FS_CREATE_DIR")))?
}
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn ssh_upload(
    state: State<'_, Arc<SshManager>>,
    id: u32,
    local_path: String,
    remote_dir: String,
    overwrite: bool,
    transfer_id: u32,
    on_progress: Channel<crate::ssh::TransferProgress>,
) -> Result<(), String> {
    state
        .upload(
            id,
            local_path,
            remote_dir,
            overwrite,
            transfer_id,
            &move |progress| {
                let _ = on_progress.send(progress);
            },
        )
        .await
}
#[tauri::command]
pub async fn ssh_cancel_transfer(
    state: State<'_, Arc<SshManager>>,
    transfer_id: u32,
) -> Result<(), String> {
    state.cancel_transfer(transfer_id).await;
    Ok(())
}
#[tauri::command]
pub async fn ssh_mkdir(
    state: State<'_, Arc<SshManager>>,
    id: u32,
    parent: String,
    name: String,
) -> Result<(), String> {
    state.mkdir(id, parent, name).await
}
#[tauri::command]
pub async fn ssh_create_file(
    state: State<'_, Arc<SshManager>>,
    id: u32,
    parent: String,
    name: String,
) -> Result<(), String> {
    state.create_file(id, parent, name).await
}
#[tauri::command]
pub async fn ssh_rename(
    state: State<'_, Arc<SshManager>>,
    id: u32,
    parent: String,
    name: String,
    new_name: String,
) -> Result<(), String> {
    state.rename(id, parent, name, new_name).await
}
#[tauri::command]
pub async fn ssh_move(
    state: State<'_, Arc<SshManager>>,
    id: u32,
    parent: String,
    names: Vec<String>,
    target: String,
) -> Result<(), String> {
    state.move_entries(id, parent, names, target).await
}
#[tauri::command]
pub async fn ssh_count_entries(
    state: State<'_, Arc<SshManager>>,
    id: u32,
    path: String,
) -> Result<u64, String> {
    state.count_entries(id, path).await
}
#[tauri::command]
pub async fn ssh_delete(
    state: State<'_, Arc<SshManager>>,
    id: u32,
    path: String,
    recursive: bool,
) -> Result<(), String> {
    state.delete(id, path, recursive).await
}

#[tauri::command]
pub async fn ssh_sudo_enable(
    state: State<'_, Arc<SshManager>>,
    id: u32,
    password: Option<String>,
) -> Result<(), String> {
    state.sudo_enable(id, password).await
}
#[tauri::command]
pub async fn ssh_sudo_disable(state: State<'_, Arc<SshManager>>, id: u32) -> Result<(), String> {
    state.sudo_disable(id).await
}
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn ssh_chmod(
    state: State<'_, Arc<SshManager>>,
    id: u32,
    path: String,
    mode: u32,
    recursive: bool,
    scope: crate::ssh::permissions::Scope,
    dir_mode: Option<u32>,
    file_mode: Option<u32>,
) -> Result<crate::ssh::permissions::ChmodResult, String> {
    state
        .chmod(
            id,
            path,
            crate::ssh::permissions::Options {
                mode,
                recursive,
                scope,
                dir_mode,
                file_mode,
            },
        )
        .await
}

#[tauri::command]
pub fn local_shell_name() -> String {
    if cfg!(windows) {
        return "PowerShell".into();
    }
    std::env::var("SHELL")
        .ok()
        .and_then(|s| {
            std::path::Path::new(&s)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "sh".into())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalIdentity {
    user: Option<String>,
    host: Option<String>,
}

fn trimmed_identity_part(value: &str) -> Option<&str> {
    let value = value.trim();
    (!value.is_empty()).then_some(value)
}

/// Trimmed, at most 64 characters and only printable ones (no control or bidi characters), else None.
fn printable_identity_part(value: &str) -> Option<&str> {
    let name = trimmed_identity_part(value)?;
    // Debug escaping identifies non-printable characters and also escapes literal quotes and backslashes.
    (name.chars().count() <= 64
        && name
            .chars()
            .all(|c| matches!(c, '\'' | '"' | '\\') || c.escape_debug().count() == 1))
    .then_some(name)
}

pub(crate) fn short_hostname(value: &str) -> Option<&str> {
    printable_identity_part(value.split('.').next()?)
}

#[cfg(unix)]
fn local_hostname() -> Option<String> {
    let mut buffer = [0u8; 256];
    // SAFETY: the buffer is writable for the supplied length.
    if unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) } != 0 {
        return None;
    }
    let end = buffer.iter().position(|&byte| byte == 0)?;
    Some(std::str::from_utf8(&buffer[..end]).ok()?.to_owned())
}

#[cfg(windows)]
fn local_hostname() -> Option<String> {
    std::env::var("COMPUTERNAME").ok()
}

#[tauri::command]
pub fn local_identity() -> LocalIdentity {
    #[cfg(windows)]
    let user_vars = ["USERNAME"];
    #[cfg(unix)]
    let user_vars = ["USER", "LOGNAME"];

    let user = user_vars.iter().find_map(|name| {
        let value = std::env::var(name).ok()?;
        printable_identity_part(&value).map(str::to_owned)
    });
    let host = local_hostname()
        .as_deref()
        .and_then(short_hostname)
        .map(str::to_owned);
    LocalIdentity { user, host }
}

#[tauri::command]
pub fn platform() -> &'static str {
    std::env::consts::OS
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trims_user_and_rejects_empty_values() {
        assert_eq!(trimmed_identity_part("  marc \t"), Some("marc"));
        assert_eq!(trimmed_identity_part(" \t"), None);
        assert_eq!(printable_identity_part(" marc "), Some("marc"));
        for invalid in ["ma\nrc", "marc\u{202e}", "\u{7}", &"x".repeat(65)] {
            assert_eq!(printable_identity_part(invalid), None, "{invalid:?}");
        }
    }

    #[test]
    fn shortens_and_validates_hostnames() {
        assert_eq!(short_hostname("  WS-01.example.org  "), Some("WS-01"));
        assert_eq!(short_hostname("münchen"), Some("münchen"));
        assert!(short_hostname(&"é".repeat(64)).is_some());
        for invalid in [
            "",
            "  ",
            ".example.org",
            "ws\x7f01",
            "ws\u{202e}01",
            &"é".repeat(65),
        ] {
            assert_eq!(short_hostname(invalid), None);
        }
    }

    #[test]
    fn prompts_use_frontend_field_names() {
        let host = serde_json::to_value(SshPrompt::HostKey {
            request_id: 7,
            host: "host".into(),
            port: 22,
            key_type: "ssh-ed25519".into(),
            stored: vec![],
            fingerprint: "SHA256:test".into(),
        })
        .unwrap();
        assert_eq!(host["type"], "hostKey");
        assert_eq!(host["requestId"], 7);
        assert_eq!(host["keyType"], "ssh-ed25519");
        let secret = serde_json::to_value(SshPrompt::Secret {
            request_id: 8,
            kind: "password",
            label: "user@host".into(),
            notice: Some(crate::ssh::KeyFileNotice {
                path: "/keys/id_test".into(),
                reason: crate::ssh::KeyFileProblem::Empty,
            }),
        })
        .unwrap();
        assert_eq!(secret["type"], "secret");
        assert_eq!(secret["requestId"], 8);
        assert_eq!(
            secret["notice"],
            serde_json::json!({ "path": "/keys/id_test", "reason": "empty" })
        );
    }
    #[test]
    fn only_prompt_owner_can_take_the_answer() {
        let pending = Arc::new(PendingPrompts::default());
        let (host, host_answer) = oneshot::channel();
        let (secret, secret_answer) = oneshot::channel();
        let host = pending
            .register(1, "main", PendingAnswer::HostKey(host))
            .unwrap();
        let secret = pending
            .register(2, "tool-certificates", PendingAnswer::Secret(secret))
            .unwrap();
        assert!(pending.retain_tunnel_prompt(SshPrompt::HostKey {
            request_id: host.id,
            host: "example.test".into(),
            port: 22,
            key_type: "ssh-ed25519".into(),
            stored: vec![],
            fingerprint: "test".into(),
        }));
        assert!(!pending.retain_tunnel_prompt(SshPrompt::Secret {
            request_id: secret.id,
            kind: "password",
            label: "user@host".into(),
            notice: None,
        }));
        let main = pending.for_owner("main").unwrap();
        assert_eq!(main.ids, [host.id]);
        assert_eq!(main.tunnel_prompts.len(), 1);
        let certificates = pending.for_owner("tool-certificates").unwrap();
        assert_eq!(certificates.ids, [secret.id]);
        assert!(certificates.tunnel_prompts.is_empty());
        let host_kind = |answer: &PendingAnswer| matches!(answer, PendingAnswer::HostKey(_));
        let secret_kind = |answer: &PendingAnswer| matches!(answer, PendingAnswer::Secret(_));
        assert!(
            pending
                .take_answer(host.id, "tool-certificates", host_kind)
                .is_err()
        );
        assert!(pending.take_answer(secret.id, "main", secret_kind).is_err());
        assert!(
            pending
                .take_answer(secret.id, "tool-certificates", host_kind)
                .is_err()
        );
        let PendingAnswer::HostKey(sender) =
            pending.take_answer(host.id, "main", host_kind).unwrap()
        else {
            panic!("expected host key")
        };
        sender.send(HostKeyDecision::Accept).unwrap();
        assert_eq!(
            host_answer.blocking_recv().unwrap(),
            HostKeyDecision::Accept
        );
        let PendingAnswer::Secret(sender) = pending
            .take_answer(secret.id, "tool-certificates", secret_kind)
            .unwrap()
        else {
            panic!("expected secret")
        };
        sender.send(Some("test".into())).unwrap();
        assert_eq!(
            secret_answer.blocking_recv().unwrap().as_deref(),
            Some("test")
        );
    }
    #[test]
    fn closing_window_rejects_pending_host_key() {
        let pending = Arc::new(PendingPrompts::default());
        let (sender, receiver) = oneshot::channel();
        let _request = pending
            .register(1, "main", PendingAnswer::HostKey(sender))
            .unwrap();
        pending.cancel_owner("main");
        assert_eq!(receiver.blocking_recv().unwrap(), HostKeyDecision::Reject);
    }
    #[test]
    fn canceled_prompt_removes_pending_answer() {
        let pending = Arc::new(PendingPrompts::default());
        let (sender, receiver) = oneshot::channel();
        let request = pending
            .register(1, "main", PendingAnswer::HostKey(sender))
            .unwrap();
        assert_eq!(pending.answers.lock().unwrap().len(), 1);
        drop(request);
        assert!(pending.answers.lock().unwrap().is_empty());
        assert!(receiver.blocking_recv().is_err());
    }
    #[test]
    fn cancellation_rejects_only_prompts_for_its_connection() {
        let pending = Arc::new(PendingPrompts::default());
        let (host, host_answer) = oneshot::channel();
        let (secret, secret_answer) = oneshot::channel();
        let (other, mut other_answer) = oneshot::channel();
        let _host = pending
            .register(7, "main", PendingAnswer::HostKey(host))
            .unwrap();
        let _secret = pending
            .register(7, "main", PendingAnswer::Secret(secret))
            .unwrap();
        let _other = pending
            .register(8, "main", PendingAnswer::HostKey(other))
            .unwrap();
        pending.cancel(7);
        assert_eq!(
            host_answer.blocking_recv().unwrap(),
            HostKeyDecision::Reject
        );
        assert_eq!(secret_answer.blocking_recv().unwrap(), None);
        assert!(matches!(
            other_answer.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
        assert_eq!(pending.answers.lock().unwrap().len(), 1);
    }
}
