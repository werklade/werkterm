use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, VecDeque},
    fs,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, Window, WindowEvent, ipc::Channel,
};

const TOOL_MESSAGE_EVENT: &str = "werkterm-tool-message";
const TOOLS: [&str; 5] = ["ascii", "keygen", "certificates", "ports", "tunnels"];

#[cfg(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
))]
mod profiles {
    use std::{
        fs::{self, File, TryLockError},
        io,
        path::{Path, PathBuf},
        time::{SystemTime, UNIX_EPOCH},
    };

    const LOCK_FILE: &str = "instance.lock";

    pub(super) struct Instance {
        pub(super) directory: PathBuf,
        _lock: File,
    }

    pub(super) fn initialize(cache: &Path) -> io::Result<Instance> {
        let root = profile_root(cache)?;
        fs::create_dir_all(&root)?;
        // Serialize startup so cleanup cannot see a new directory before its lock is held.
        let startup_lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("startup.lock"))?;
        startup_lock.lock()?;

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let directory = root.join(format!("{}-{nanos}", std::process::id()));
        fs::create_dir(&directory)?;
        let lock = File::create_new(directory.join(LOCK_FILE))?;
        lock.try_lock()?;
        if let Err(error) = cleanup(cache, &directory) {
            eprintln!("Could not clean tool window web profiles: {error}");
        }
        Ok(Instance {
            directory,
            _lock: lock,
        })
    }

    fn profile_root(cache: &Path) -> io::Result<PathBuf> {
        if !cache.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Tool window cache path must be absolute",
            ));
        }
        Ok(cache.join("tool-webviews"))
    }

    fn cleanup(cache: &Path, own_directory: &Path) -> io::Result<()> {
        for entry in fs::read_dir(profile_root(cache)?)? {
            // One unreadable or busy entry must not keep the other stale profiles on disk.
            if let Err(error) = entry.and_then(|entry| remove_stale(&entry.path(), own_directory)) {
                eprintln!("Could not clean a tool window web profile: {error}");
            }
        }
        Ok(())
    }

    fn remove_stale(directory: &Path, own_directory: &Path) -> io::Result<()> {
        if directory == own_directory || !fs::symlink_metadata(directory)?.is_dir() {
            return Ok(());
        }
        let lock = match File::options()
            .read(true)
            .write(true)
            .open(directory.join(LOCK_FILE))
        {
            Ok(lock) => {
                match lock.try_lock() {
                    Ok(()) => {}
                    Err(TryLockError::WouldBlock) => return Ok(()),
                    Err(TryLockError::Error(error)) => return Err(error),
                }
                Some(lock)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        fs::remove_dir_all(directory)?;
        drop(lock);
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn cleanup_preserves_active_and_own_profiles() {
            let cache = tempfile::Builder::new()
                .prefix("werkterm-tool-cache-")
                .tempdir()
                .unwrap();
            let root = profile_root(cache.path()).unwrap();
            let own = root.join("own");
            let active = root.join("active");
            let stale = root.join("stale");
            let legacy = root.join("tool-ascii");
            for path in [&own, &active, &stale, &legacy] {
                fs::create_dir_all(path).unwrap();
            }
            let lock = File::create_new(active.join(LOCK_FILE)).unwrap();
            lock.try_lock().unwrap();
            File::create_new(stale.join(LOCK_FILE)).unwrap();

            cleanup(cache.path(), &own).unwrap();
            assert!(active.is_dir());
            assert!(own.is_dir());
            assert!(!stale.exists());
            assert!(!legacy.exists());

            drop(lock);
            cleanup(cache.path(), &own).unwrap();
            assert!(!active.exists());
        }

        #[test]
        fn cleanup_refuses_relative_cache() {
            let error = cleanup(Path::new("relative"), Path::new("own")).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        }
    }
}

fn tool_location(tool: &str) -> Result<(String, WebviewUrl), String> {
    if !TOOLS.contains(&tool) {
        return Err("Unknown tool".into());
    }
    Ok((
        format!("tool-{tool}"),
        WebviewUrl::App(format!("index.html?tool={tool}").into()),
    ))
}

/// Generation of the window that owns a label, and its IPC channel once it subscribed.
struct ToolSubscription {
    generation: String,
    channel: Option<Channel<Value>>,
    aborting_transfer: bool,
}

impl ToolSubscription {
    fn new(generation: String) -> Self {
        Self {
            generation,
            channel: None,
            aborting_transfer: false,
        }
    }
}

#[derive(Default)]
pub struct ToolWindows {
    pub(crate) closing: AtomicBool,
    channels: Mutex<HashMap<String, ToolSubscription>>,
    #[cfg(any(
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    ))]
    profile: std::sync::OnceLock<profiles::Instance>,
    next_generation: AtomicU64,
    messages: Mutex<VecDeque<ToolNotification>>,
    certificate_source: Mutex<Option<CertificateRequest>>,
    certificate_revision: AtomicU64,
    last_bounds: Mutex<HashMap<String, Bounds>>,
}

#[derive(Clone, Serialize)]
pub struct CertificateRequest {
    key: u64,
    source: Value,
}

// Application commands are unrestricted by Tauri by default. Keep the existing main-window
// command surface and explicitly allow only the commands used by each tool.
#[derive(Serialize)]
pub struct ToolNotification {
    source: String,
    generation: String,
    message: Value,
}

fn allows_command(label: &str, command: &str) -> bool {
    if label == "main" {
        return !matches!(command, "tool_window_message" | "tool_window_subscribe");
    }
    let Some(tool) = label
        .strip_prefix("tool-")
        .filter(|tool| TOOLS.contains(tool))
    else {
        return false;
    };
    if matches!(
        command,
        "icon_sets_load" | "tool_window_message" | "tool_window_subscribe"
    ) {
        return true;
    }
    match tool {
        "ports" => command == "local_ports",
        "keygen" => matches!(
            command,
            "platform" | "keygen_begin" | "keygen_generate" | "keygen_close" | "keygen_save"
        ),
        "certificates" => matches!(
            command,
            "ssh_owned_prompts"
                | "ssh_answer_host_key"
                | "ssh_answer_secret"
                | "cert_view_file"
                | "cert_view_remote"
                | "cert_view_wsl"
                | "cert_fetch_chain"
                | "cert_request_create"
                | "cert_renewal_create_local"
                | "cert_store_list"
                | "cert_store_export"
                | "cert_renewal_import"
                | "cert_renewal_install_material"
                | "cert_renewal_mark_installed"
                | "cert_store_archive"
                | "cert_store_archive_list"
                | "cert_store_restore"
                | "cert_store_delete_archived"
                | "cert_store_remove_info"
                | "cert_store_projects"
                | "cert_store_create_project"
                | "cert_store_move"
                | "cert_store_watch"
                | "cert_store_unwatch"
                | "npm_fetch"
                | "npm_upload_certificate"
                | "npm_create_letsencrypt"
                | "npm_renew_certificate"
                | "npm_delete_certificate"
                | "npm_assign_certificate"
                | "npm_disconnect_all"
                | "server_certs_scan"
                | "server_certs_renewal_plan"
                | "server_certs_renewal_prepare"
                | "server_certs_install_plan"
                | "server_certs_install"
                | "server_certs_reload"
                | "server_certs_verify_served"
                | "server_certs_detect_store"
                | "server_certs_cancel_detect"
                | "server_certs_disconnect"
                | "server_certs_disconnect_all"
                | "server_certs_set_password"
                | "server_certs_has_password"
                | "server_certs_delete_password"
                | "npm_disconnect"
                | "npm_set_password"
                | "npm_has_password"
                | "npm_delete_password"
        ),
        "tunnels" => matches!(
            command,
            "tool_tunnel_start" | "tunnel_stop" | "tunnel_save" | "tunnel_delete"
        ),
        _ => false,
    }
}

fn writes_tool_data(command: &str) -> bool {
    matches!(
        command,
        "tunnel_save"
            | "tunnel_delete"
            | "keygen_save"
            | "cert_request_create"
            | "cert_renewal_create_local"
            | "cert_store_export"
            | "cert_renewal_import"
            | "cert_store_archive"
            | "cert_store_restore"
            | "cert_store_delete_archived"
            | "cert_store_remove_info"
            | "cert_store_create_project"
            | "cert_store_move"
            | "npm_upload_certificate"
            | "npm_create_letsencrypt"
            | "npm_renew_certificate"
            | "npm_delete_certificate"
            | "npm_assign_certificate"
            | "npm_set_password"
            | "npm_delete_password"
    )
}

pub fn restrict(
    handle: impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool,
) -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool {
    move |invoke| {
        let webview = invoke.message.webview_ref();
        let label = webview.label();
        let command = invoke.message.command();
        if !allows_command(label, command) {
            invoke.resolver.reject("Command unavailable in this window");
        } else if label.starts_with("tool-")
            && writes_tool_data(command)
            && webview
                .state::<ToolWindows>()
                .closing
                .load(Ordering::Acquire)
        {
            invoke.resolver.reject("Windows are closing");
        } else {
            return handle(invoke);
        }
        true
    }
}

fn tool_subscription<'a>(
    channels: &'a HashMap<String, ToolSubscription>,
    label: &str,
    generation: Option<&str>,
) -> Result<&'a ToolSubscription, String> {
    let subscription = channels.get(label).ok_or("Tool window is closed")?;
    if generation.is_some_and(|generation| generation != subscription.generation) {
        return Err("Tool window has changed".into());
    }
    Ok(subscription)
}

impl ToolWindows {
    #[cfg(any(
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    ))]
    pub(crate) fn initialize_profile(&self, app: &AppHandle) -> Result<&std::path::Path, String> {
        // A failed start (full cache, missing rights) is retried on the next open instead of
        // disabling tool windows for the whole session.
        if let Some(instance) = self.profile.get() {
            return Ok(instance.directory.as_path());
        }
        let instance = app
            .path()
            .app_cache_dir()
            .map_err(std::io::Error::other)
            .and_then(|cache| profiles::initialize(&cache))
            .map_err(|error| format!("Could not initialize tool window web profile: {error}"))?;
        Ok(self.profile.get_or_init(|| instance).directory.as_path())
    }

    fn dock_target<T>(
        &self,
        label: &str,
        generation: &str,
        find_window: impl FnOnce() -> Option<T>,
    ) -> Result<T, String> {
        self.check_generation(label, generation)?;
        let window = find_window().ok_or("Tool window is closed")?;
        self.check_generation(label, generation)?;
        Ok(window)
    }

    fn check_generation(&self, label: &str, generation: &str) -> Result<(), String> {
        let channels = self.channels.lock().map_err(|error| error.to_string())?;
        tool_subscription(&channels, label, Some(generation)).map(|_| ())
    }

    fn set_aborting_transfer(
        &self,
        label: &str,
        generation: &str,
        aborting: bool,
    ) -> Result<(), String> {
        let mut channels = self.channels.lock().map_err(|error| error.to_string())?;
        let subscription = channels.get_mut(label).ok_or("Tool window is closed")?;
        if subscription.generation != generation {
            return Err("Tool window has changed".into());
        }
        subscription.aborting_transfer = aborting;
        Ok(())
    }

    fn send(&self, target: &str, generation: Option<&str>, message: Value) -> Result<(), String> {
        let channels = self.channels.lock().map_err(|error| error.to_string())?;
        tool_subscription(&channels, target, generation)?
            .channel
            .as_ref()
            .ok_or("Tool window is not subscribed")?
            .send(message)
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

#[tauri::command]
pub fn tool_window_subscribe(
    window: WebviewWindow,
    state: tauri::State<'_, ToolWindows>,
    channel: Channel<Value>,
) -> Result<(), String> {
    let label = window.label();
    if !allows_command(label, "tool_window_subscribe") {
        return Err("Expected tool window".into());
    }
    // Serialize subscription and replay with certificate source changes.
    let source = state
        .certificate_source
        .lock()
        .map_err(|error| error.to_string())?;
    if label == "tool-certificates"
        && let Some(request) = source.as_ref()
    {
        channel
            .send(serde_json::json!({ "kind": "certificate-source", "request": request }))
            .map_err(|error| error.to_string())?;
    }
    let mut channels = state.channels.lock().map_err(|error| error.to_string())?;
    let subscription = channels.get_mut(label).ok_or("Tool window is closed")?;
    subscription.channel = Some(channel);
    Ok(())
}

#[tauri::command]
pub fn tool_window_send(
    window: WebviewWindow,
    state: tauri::State<'_, ToolWindows>,
    target: String,
    generation: String,
    message: Value,
) -> Result<(), String> {
    if !allows_command(window.label(), "tool_window_send") {
        return Err("Expected main window".into());
    }
    if !allows_command(&target, "tool_window_subscribe") {
        return Err("Expected tool window".into());
    }
    state.send(&target, Some(&generation), message)
}

#[tauri::command]
pub fn tool_window_pull(
    window: WebviewWindow,
    state: tauri::State<'_, ToolWindows>,
) -> Result<VecDeque<ToolNotification>, String> {
    if !allows_command(window.label(), "tool_window_pull") {
        return Err("Expected main window".into());
    }
    Ok(std::mem::take(
        &mut *state.messages.lock().map_err(|error| error.to_string())?,
    ))
}

#[tauri::command]
pub fn tool_window_message(
    app: AppHandle,
    window: WebviewWindow,
    message: Value,
) -> Result<(), String> {
    let source = window.label();
    if !allows_command(source, "tool_window_message") {
        return Err("Expected tool window".into());
    }
    let state = app.state::<ToolWindows>();
    validate_tool_message(source, &message, state.closing.load(Ordering::Acquire))?;
    let channels = state.channels.lock().map_err(|error| error.to_string())?;
    let generation = &tool_subscription(&channels, source, None)?.generation;
    let mut messages = state.messages.lock().map_err(|error| error.to_string())?;
    if messages.len() >= 256 {
        return Err("Tool message queue is full".into());
    }
    // A pull triggered by this event waits for the queue lock before reading.
    app.emit_to("main", TOOL_MESSAGE_EVENT, ())
        .map_err(|error| error.to_string())?;
    messages.push_back(ToolNotification {
        source: source.to_owned(),
        generation: generation.clone(),
        message,
    });
    Ok(())
}

fn validate_tool_message(source: &str, message: &Value, closing: bool) -> Result<(), String> {
    match (source, message.get("kind").and_then(Value::as_str)) {
        (_, Some("ready" | "draft-applied" | "draft-ignored"))
        | ("tool-tunnels", Some("reload-tunnels")) => {}
        (_, Some("dock")) | ("tool-certificates", Some("settings")) => {
            if closing {
                return Err("Windows are closing".into());
            }
        }
        _ => return Err("Unavailable tool message".into()),
    }
    if serde_json::to_vec(message)
        .map_err(|error| error.to_string())?
        .len()
        > 256 * 1024
    {
        return Err("Tool message is too large".into());
    }
    Ok(())
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Bounds {
    x: Option<i32>,
    y: Option<i32>,
    width: u32,
    height: u32,
}

fn bounds_path(app: &AppHandle, tool: &str) -> Option<PathBuf> {
    Some(
        app.path()
            .app_config_dir()
            .ok()?
            .join(format!("tool-{tool}.json")),
    )
}

fn read_bounds(window: &Window) -> Option<Bounds> {
    let size = window.inner_size().ok()?;
    if window.is_minimized().unwrap_or(false) || size.width == 0 || size.height == 0 {
        return None;
    }
    let position = window.outer_position().ok();
    Some(Bounds {
        x: position.map(|pos| pos.x),
        y: position.map(|pos| pos.y),
        width: size.width,
        height: size.height,
    })
}

fn save_bounds(app: &AppHandle, tool: &str) -> Option<()> {
    let path = bounds_path(app, tool)?;
    let bounds = app
        .state::<ToolWindows>()
        .last_bounds
        .lock()
        .ok()?
        .get(tool)
        .copied()?;
    fs::create_dir_all(path.parent()?).ok()?;
    crate::data_dir::atomic(&path, &serde_json::to_vec(&bounds).ok()?).ok()?;
    Some(())
}

fn remember_bounds(window: &Window, tool: &str) {
    if let Some(bounds) = read_bounds(window)
        && let Ok(mut last) = window.state::<ToolWindows>().last_bounds.lock()
    {
        last.insert(tool.to_owned(), bounds);
    }
}

pub fn save_all_bounds(app: &AppHandle) {
    for tool in TOOLS {
        if app.get_webview_window(&format!("tool-{tool}")).is_some() {
            save_bounds(app, tool);
        }
    }
}

fn restore_bounds(window: &WebviewWindow, tool: &str) -> Option<()> {
    let path = bounds_path(window.app_handle(), tool)?;
    let bounds: Bounds = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    let monitors = window.available_monitors().ok()?;
    let monitor = monitors
        .iter()
        .find(|monitor| {
            let area = monitor.work_area();
            let (Some(x), Some(y)) = (bounds.x, bounds.y) else {
                return false;
            };
            let x = i64::from(x) + i64::from(bounds.width) / 2 - i64::from(area.position.x);
            let y = i64::from(y) + i64::from(bounds.height) / 2 - i64::from(area.position.y);
            (0..i64::from(area.size.width)).contains(&x)
                && (0..i64::from(area.size.height)).contains(&y)
        })
        .cloned()
        .or_else(|| window.primary_monitor().ok().flatten())
        .or_else(|| monitors.into_iter().next())?;
    let area = monitor.work_area();
    let inner = window.inner_size().ok()?;
    let outer = window.outer_size().ok()?;
    let frame_width = outer.width.saturating_sub(inner.width);
    let frame_height = outer.height.saturating_sub(inner.height);
    let (origin, available) = if area.size.width == 0 || area.size.height == 0 {
        (monitor.position(), monitor.size())
    } else {
        (&area.position, &area.size)
    };
    let max_width = available.width.saturating_sub(frame_width).max(1);
    let max_height = available.height.saturating_sub(frame_height).max(1);
    let min_width = ((640.0 * monitor.scale_factor()).round() as u32).clamp(1, max_width);
    let min_height = ((480.0 * monitor.scale_factor()).round() as u32).clamp(1, max_height);
    let width = bounds.width.clamp(min_width, max_width);
    let height = bounds.height.clamp(min_height, max_height);
    let clamp = |saved: i32, origin: i32, available: u32, occupied: u32| {
        i64::from(saved).clamp(
            i64::from(origin),
            i64::from(origin) + i64::from(available.saturating_sub(occupied)),
        ) as i32
    };
    if let (Some(x), Some(y)) = (bounds.x, bounds.y) {
        let _ = window.set_position(PhysicalPosition::new(
            clamp(
                x,
                origin.x,
                available.width,
                width.saturating_add(frame_width),
            ),
            clamp(
                y,
                origin.y,
                available.height,
                height.saturating_add(frame_height),
            ),
        ));
    }
    let _ = window.set_min_size(Some(PhysicalSize::new(min_width, min_height)));
    let _ = window.set_size(PhysicalSize::new(width, height));
    Some(())
}

fn focus(window: &WebviewWindow) -> tauri::Result<()> {
    if window.is_minimized().unwrap_or(false) {
        window.unminimize()?;
    }
    window.set_focus()
}

pub fn send_tunnel_prompt(app: &AppHandle) -> bool {
    let Some(main) = app.get_webview_window("main") else {
        return false;
    };
    let _ = focus(&main);
    app.emit_to("main", "werkterm-tool-tunnel-prompt", ())
        .is_ok()
}

#[tauri::command]
pub async fn open_tool_window(
    app: AppHandle,
    tool: String,
    create: bool,
    source: Option<Value>,
    transfer_id: Option<String>,
    existing_source: Option<Value>,
) -> Result<bool, String> {
    let (label, url) = tool_location(&tool)?;
    let main = app
        .get_webview_window("main")
        .ok_or("Main window is closed")?;
    let state = app.state::<ToolWindows>();
    let (window, created) = if let Some(window) = app.get_webview_window(&label) {
        (window, false)
    } else if create {
        let generation = transfer_id.clone().unwrap_or_else(|| {
            state
                .next_generation
                .fetch_add(1, Ordering::Relaxed)
                .to_string()
        });
        state
            .channels
            .lock()
            .map_err(|error| error.to_string())?
            .insert(label.clone(), ToolSubscription::new(generation.clone()));
        let builder = WebviewWindowBuilder::new(&app, &label, url)
            .title("Werkterm")
            .theme(main.theme().ok())
            .inner_size(960.0, 680.0)
            .min_inner_size(640.0, 480.0)
            .visible(false);
        // Tool windows keep their web storage apart from the main window. WebKitGTK ties the app's
        // custom protocol to the web context and Tauri registers it once per context, so an
        // incognito (ephemeral) context could not load the page ("The URL can't be shown").
        // There, each tool window gets a data directory in this process's locked profile.
        #[cfg(any(
            target_os = "linux",
            target_os = "dragonfly",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd"
        ))]
        let builder = match state.initialize_profile(&app) {
            Ok(directory) => builder.data_directory(directory.join(&label)),
            Err(error) => {
                remove_tool_subscription(&state, &label, &generation);
                return Err(error.to_string());
            }
        };
        #[cfg(not(any(
            target_os = "linux",
            target_os = "dragonfly",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd"
        )))]
        let builder = builder.incognito(true);
        let built = builder.build();
        let window = match built {
            Ok(window) => window,
            Err(error) => {
                remove_tool_subscription(&state, &label, &generation);
                return Err(error.to_string());
            }
        };
        let closed_app = app.clone();
        let closed_label = label.clone();
        let closed_tool = tool.clone();
        window.on_window_event(move |event| {
            if matches!(event, WindowEvent::Destroyed) {
                tool_destroyed(&closed_app, &closed_label, &closed_tool, &generation);
            }
        });
        if app.get_webview_window("main").is_none() {
            let _ = window.destroy();
            return Err("Main window is closed".into());
        }
        restore_bounds(&window, &tool);
        if let Err(error) = window.show() {
            let _ = window.destroy();
            return Err(error.to_string());
        }
        (window, true)
    } else {
        return Ok(false);
    };
    let source = if !created && transfer_id.is_some() {
        existing_source.or(source)
    } else {
        source
    };
    if tool == "certificates"
        && let Some(source) = source
    {
        let state = app.state::<ToolWindows>();
        let request = CertificateRequest {
            key: state.certificate_revision.fetch_add(1, Ordering::Relaxed) + 1,
            source,
        };
        let mut source = state
            .certificate_source
            .lock()
            .map_err(|error| error.to_string())?;
        *source = Some(request.clone());
        let _ = state.send(
            &label,
            None,
            serde_json::json!({ "kind": "certificate-source", "request": request }),
        );
    }
    // Some compositors deny focus stealing. The window still owns the tool.
    let _ = focus(&window);
    Ok(created || transfer_id.is_none())
}

#[tauri::command]
pub async fn dock_tool_window(
    app: AppHandle,
    tool: String,
    generation: String,
) -> Result<Option<Value>, String> {
    let (label, _) = tool_location(&tool)?;
    let state = app.state::<ToolWindows>();
    let window = state.dock_target(&label, &generation, || app.get_webview_window(&label))?;
    if state.closing.load(Ordering::Acquire) {
        return Err("Windows are closing".into());
    }
    let main = app
        .get_webview_window("main")
        .ok_or("Main window is closed")?;
    let source = if tool == "certificates" {
        app.state::<ToolWindows>()
            .certificate_source
            .lock()
            .map_err(|error| error.to_string())?
            .as_ref()
            .map(|request| request.source.clone())
    } else {
        None
    };
    destroy_transfer_window(&state, &window, &label, &generation, false).await?;
    let _ = focus(&main);
    Ok(source)
}

#[tauri::command]
pub async fn abort_tool_transfer(
    app: AppHandle,
    tool: String,
    generation: String,
) -> Result<(), String> {
    let (label, _) = tool_location(&tool)?;
    let state = app.state::<ToolWindows>();
    let window = state.dock_target(&label, &generation, || app.get_webview_window(&label))?;
    destroy_transfer_window(&state, &window, &label, &generation, true).await
}

async fn destroy_transfer_window(
    state: &ToolWindows,
    window: &WebviewWindow,
    label: &str,
    generation: &str,
    aborting: bool,
) -> Result<(), String> {
    let (send, receive) = tokio::sync::oneshot::channel();
    let send = Mutex::new(Some(send));
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed)
            && let Ok(mut send) = send.lock()
            && let Some(send) = send.take()
        {
            let _ = send.send(());
        }
    });
    let check_window = || {
        state.check_generation(label, generation).map_err(|error| {
            if error == "Tool window has changed" {
                "Tool window is closed".into()
            } else {
                error
            }
        })
    };
    check_window()?;
    if aborting {
        state.set_aborting_transfer(label, generation, true)?;
    }
    if let Err(error) = window.destroy() {
        if aborting {
            let _ = state.set_aborting_transfer(label, generation, false);
        }
        check_window()?;
        return Err(error.to_string());
    }
    if !matches!(
        tokio::time::timeout(std::time::Duration::from_secs(3), receive).await,
        Ok(Ok(()))
    ) {
        check_window()?;
        return Err("Tool window did not close".into());
    }
    Ok(())
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    let app = window.app_handle();
    if window.label() == "main" && matches!(event, WindowEvent::Destroyed) {
        save_all_bounds(app);
        for (label, tool_window) in app.webview_windows() {
            if label.starts_with("tool-") {
                let _ = tool_window.destroy();
            }
        }
    }
    let Some(tool) = window
        .label()
        .strip_prefix("tool-")
        .filter(|tool| TOOLS.contains(tool))
    else {
        return;
    };
    if matches!(
        event,
        WindowEvent::Moved(_) | WindowEvent::Resized(_) | WindowEvent::CloseRequested { .. }
    ) {
        remember_bounds(window, tool);
    }
}

fn remove_tool_subscription(
    state: &ToolWindows,
    label: &str,
    generation: &str,
) -> Option<ToolSubscription> {
    let mut channels = state.channels.lock().ok()?;
    tool_subscription(&channels, label, Some(generation)).ok()?;
    channels.remove(label)
}

fn tool_destroyed(app: &AppHandle, label: &str, tool: &str, generation: &str) {
    let state = app.state::<ToolWindows>();
    if remove_tool_subscription(&state, label, generation)
        .is_some_and(|subscription| !subscription.aborting_transfer)
    {
        save_bounds(app, tool);
        if tool == "keygen" {
            app.state::<Arc<crate::keygen::KeygenState>>().clear();
        } else if tool == "certificates" {
            if let Ok(mut source) = state.certificate_source.lock() {
                *source = None;
            }
            app.state::<crate::certs::watch::CertState>()
                .close_tool_window();
            app.state::<crate::npm::NpmManager>().close_tool_window();
            app.state::<crate::certs::server::ServerCertsManager>()
                .close_tool_window();
        }
    }
    if let Ok(mut messages) = state.messages.lock() {
        messages.push_back(ToolNotification {
            source: label.to_owned(),
            generation: generation.to_owned(),
            message: serde_json::json!({ "kind": "closed" }),
        });
    }
    let _ = app.emit_to("main", TOOL_MESSAGE_EVENT, ());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_only_known_tool_urls_and_labels() {
        for tool in TOOLS {
            let (label, url) = tool_location(tool).unwrap();
            assert_eq!(label, format!("tool-{tool}"));
            assert!(
                matches!(url, WebviewUrl::App(path) if path.to_str() == Some(format!("index.html?tool={tool}").as_str()))
            );
        }
        for invalid in [
            "",
            "Certificates",
            "../ascii",
            "ascii&tool=ports",
            "tool-keygen",
        ] {
            assert!(tool_location(invalid).is_err());
        }
    }

    #[test]
    fn validates_tool_message_permissions_and_shutdown() {
        let settings = serde_json::json!({ "kind": "settings", "patch": {} });
        let dock = serde_json::json!({ "kind": "dock" });
        let ready = serde_json::json!({ "kind": "ready" });
        let closed = serde_json::json!({ "kind": "closed" });
        let oversized = serde_json::json!({ "kind": "ready", "extra": "x".repeat(256 * 1024) });
        assert!(validate_tool_message("tool-ascii", &settings, false).is_err());
        assert!(validate_tool_message("tool-certificates", &settings, false).is_ok());
        assert!(validate_tool_message("tool-certificates", &settings, true).is_err());
        assert!(validate_tool_message("tool-ascii", &dock, true).is_err());
        assert!(validate_tool_message("tool-ascii", &ready, true).is_ok());
        assert!(validate_tool_message("tool-ascii", &closed, false).is_err());
        for kind in ["draft-applied", "draft-ignored"] {
            let ack = serde_json::json!({ "kind": kind });
            for tool in TOOLS {
                assert!(validate_tool_message(&format!("tool-{tool}"), &ack, true).is_ok());
            }
        }
        assert!(validate_tool_message("tool-ascii", &oversized, false).is_err());
        let reload = serde_json::json!({ "kind": "reload-tunnels" });
        assert!(validate_tool_message("tool-tunnels", &reload, false).is_ok());
        assert!(validate_tool_message("tool-certificates", &reload, false).is_err());
    }

    #[test]
    fn binds_messages_and_cleanup_to_the_window_generation() {
        let state = ToolWindows::default();
        state.channels.lock().unwrap().insert(
            "tool-ascii".into(),
            ToolSubscription::new("transfer-new".into()),
        );
        let message = serde_json::json!({ "kind": "closing" });
        assert_eq!(
            state.send("tool-ascii", Some("transfer-old"), message.clone()),
            Err("Tool window has changed".into())
        );
        assert_eq!(
            state.send("tool-ascii", Some("transfer-new"), message.clone()),
            Err("Tool window is not subscribed".into())
        );
        assert_eq!(
            state.send("tool-ports", None, message),
            Err("Tool window is closed".into())
        );
        // A late cleanup of an older window must not remove the newer one.
        assert!(remove_tool_subscription(&state, "tool-ascii", "transfer-old").is_none());
        assert!(state.channels.lock().unwrap().contains_key("tool-ascii"));
        assert!(
            !remove_tool_subscription(&state, "tool-ascii", "transfer-new")
                .unwrap()
                .aborting_transfer
        );
        assert!(state.channels.lock().unwrap().is_empty());
    }

    #[test]
    fn rejects_dock_from_an_old_generation_without_touching_the_current_window() {
        let state = ToolWindows::default();
        let label = "tool-ascii";
        state
            .channels
            .lock()
            .unwrap()
            .insert(label.into(), ToolSubscription::new("transfer-new".into()));
        let result = state.dock_target::<()>(label, "transfer-old", || {
            panic!("a stale dock must not acquire the current window")
        });
        assert_eq!(result, Err("Tool window has changed".into()));
        assert_eq!(
            state.dock_target(label, "transfer-new", || Some("current window")),
            Ok("current window")
        );
        assert_eq!(
            state.dock_target::<()>(label, "transfer-new", || None),
            Err("Tool window is closed".into())
        );
    }

    #[test]
    fn marks_only_the_matching_generation_as_aborted() {
        let state = ToolWindows::default();
        let label = "tool-keygen";
        state
            .channels
            .lock()
            .unwrap()
            .insert(label.into(), ToolSubscription::new("current".into()));
        assert!(state.set_aborting_transfer(label, "old", true).is_err());
        assert!(!state.channels.lock().unwrap()[label].aborting_transfer);
        state.set_aborting_transfer(label, "current", true).unwrap();
        assert!(
            remove_tool_subscription(&state, label, "current")
                .unwrap()
                .aborting_transfer
        );
    }

    #[test]
    fn validates_dock_with_draft() {
        let mut dock = serde_json::json!({
            "kind": "dock",
            "draft": { "version": 1, "tool": "ascii", "fields": { "query": "space" } }
        });
        assert!(validate_tool_message("tool-ascii", &dock, false).is_ok());
        assert!(validate_tool_message("tool-ascii", &dock, true).is_err());
        dock["draft"]["fields"]["query"] = Value::String("x".repeat(256 * 1024));
        assert!(validate_tool_message("tool-ascii", &dock, false).is_err());
    }

    #[test]
    fn scopes_application_commands_to_each_tool() {
        assert!(allows_command("main", "settings_save"));
        assert!(allows_command("main", "abort_tool_transfer"));
        for tool in TOOLS {
            assert!(!allows_command(
                &format!("tool-{tool}"),
                "abort_tool_transfer"
            ));
        }
        assert!(!allows_command("main", "tool_window_message"));
        assert!(!allows_command("main", "tool_window_subscribe"));
        assert!(allows_command("main", "tool_window_send"));
        assert!(allows_command("main", "tool_window_pull"));
        for tool in TOOLS {
            let label = format!("tool-{tool}");
            assert!(allows_command(&label, "tool_window_message"));
            assert!(allows_command(&label, "tool_window_subscribe"));
            assert!(!allows_command(&label, "tool_window_send"));
            assert!(!allows_command(&label, "tool_window_pull"));
        }
        assert!(!allows_command("unknown", "tool_window_send"));
        assert!(!allows_command("tool-unknown", "tool_window_message"));
        assert!(!allows_command("tool-certificates", "settings_save"));
        assert!(allows_command("tool-certificates", "cert_view_remote"));
        assert!(!allows_command("tool-ports", "cert_view_remote"));
        assert!(!allows_command("tool-unknown", "icon_sets_load"));
    }

    #[test]
    fn tool_capabilities_do_not_allow_event_emission() {
        let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("capabilities");
        let mut tool_capabilities = 0;
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
                continue;
            }
            let capability: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            let applies_to_tool = ["windows", "webviews"]
                .into_iter()
                .flat_map(|key| capability[key].as_array().into_iter().flatten())
                .any(|label| {
                    let label = label.as_str().unwrap();
                    label.starts_with("tool-") || label.contains(['*', '?', '['])
                });
            if applies_to_tool {
                tool_capabilities += 1;
                for permission in capability["permissions"].as_array().unwrap() {
                    let permission = permission
                        .as_str()
                        .or_else(|| permission["identifier"].as_str())
                        .unwrap();
                    assert!(
                        // core:event:default bundles allow-emit and allow-emit-to.
                        permission != "core:default"
                            && permission != "core:event:default"
                            && !permission.starts_with("core:event:allow-emit"),
                        "{} grants tool windows {permission}",
                        path.display(),
                    );
                }
            }
        }
        assert!(tool_capabilities > 0);
    }
}
