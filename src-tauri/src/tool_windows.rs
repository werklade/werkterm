use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, Window, WindowEvent,
};

const TOOL_MESSAGE_EVENT: &str = "werkterm-tool-message";
const TOOLS: [&str; 5] = ["ascii", "keygen", "certificates", "ports", "tunnels"];

fn tool_location(tool: &str) -> Result<(String, WebviewUrl), String> {
    if !TOOLS.contains(&tool) {
        return Err("Unknown tool".into());
    }
    Ok((
        format!("tool-{tool}"),
        WebviewUrl::App(format!("index.html?tool={tool}").into()),
    ))
}

#[derive(Default)]
pub struct ToolWindows {
    pub(crate) closing: AtomicBool,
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
fn allows_command(label: &str, command: &str) -> bool {
    if label == "main" {
        return command != "tool_window_message";
    }
    let Some(tool) = label
        .strip_prefix("tool-")
        .filter(|tool| TOOLS.contains(tool))
    else {
        return false;
    };
    if matches!(command, "icon_sets_load" | "tool_window_message") {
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
            "get_certificate_source"
                | "ssh_owned_prompts"
                | "ssh_answer_host_key"
                | "ssh_answer_secret"
                | "cert_view_file"
                | "cert_view_remote"
                | "cert_view_wsl"
                | "cert_fetch_chain"
                | "cert_request_create"
                | "cert_store_list"
                | "cert_store_export"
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

pub fn restrict(
    handle: impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool,
) -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool {
    move |invoke| {
        if allows_command(
            invoke.message.webview_ref().label(),
            invoke.message.command(),
        ) {
            handle(invoke)
        } else {
            invoke.resolver.reject("Command unavailable in this window");
            true
        }
    }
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
    validate_tool_message(
        source,
        &message,
        app.state::<ToolWindows>().closing.load(Ordering::Acquire),
    )?;
    app.emit_to(
        "main",
        TOOL_MESSAGE_EVENT,
        serde_json::json!({ "source": source, "message": message }),
    )
    .map_err(|error| error.to_string())
}

fn validate_tool_message(source: &str, message: &Value, closing: bool) -> Result<(), String> {
    match (source, message.get("kind").and_then(Value::as_str)) {
        (_, Some("ready")) | ("tool-tunnels", Some("reload-tunnels")) => {}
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
) -> Result<bool, String> {
    let (label, url) = tool_location(&tool)?;
    let main = app
        .get_webview_window("main")
        .ok_or("Main window is closed")?;
    let window = if let Some(window) = app.get_webview_window(&label) {
        window
    } else if create {
        let window = WebviewWindowBuilder::new(&app, &label, url)
            .title("Werkterm")
            .theme(main.theme().ok())
            .inner_size(960.0, 680.0)
            .min_inner_size(640.0, 480.0)
            .visible(false)
            .build()
            .map_err(|error| error.to_string())?;
        if app.get_webview_window("main").is_none() {
            let _ = window.destroy();
            return Err("Main window is closed".into());
        }
        restore_bounds(&window, &tool);
        if let Err(error) = window.show() {
            let _ = window.destroy();
            return Err(error.to_string());
        }
        window
    } else {
        return Ok(false);
    };
    if tool == "certificates"
        && let Some(source) = source
    {
        let state = app.state::<ToolWindows>();
        let request = CertificateRequest {
            key: state.certificate_revision.fetch_add(1, Ordering::Relaxed) + 1,
            source,
        };
        *state
            .certificate_source
            .lock()
            .map_err(|error| error.to_string())? = Some(request.clone());
        let _ = app.emit_to(&label, "werkterm-certificate-source", request);
    }
    // Some compositors deny focus stealing. The window still owns the tool.
    let _ = focus(&window);
    Ok(true)
}

#[tauri::command]
pub fn get_certificate_source(
    window: WebviewWindow,
    state: tauri::State<'_, ToolWindows>,
) -> Result<Option<CertificateRequest>, String> {
    if window.label() != "tool-certificates" {
        return Err("Expected certificate tool window".into());
    }
    Ok(state
        .certificate_source
        .lock()
        .map_err(|error| error.to_string())?
        .clone())
}

#[tauri::command]
pub async fn dock_tool_window(app: AppHandle, tool: String) -> Result<Option<Value>, String> {
    let (label, _) = tool_location(&tool)?;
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
    if let Some(window) = app.get_webview_window(&label) {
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
        if app.get_webview_window(&label).is_some() {
            window.destroy().map_err(|error| error.to_string())?;
            tokio::time::timeout(std::time::Duration::from_secs(3), receive)
                .await
                .map_err(|_| "Tool window did not close")?
                .map_err(|_| "Tool window did not close")?;
        }
    }
    let _ = focus(&main);
    Ok(source)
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
    match event {
        WindowEvent::Moved(_) | WindowEvent::Resized(_) | WindowEvent::CloseRequested { .. } => {
            remember_bounds(window, tool);
        }
        WindowEvent::Destroyed => {
            save_bounds(app, tool);
            let _ = app.emit_to(
                "main",
                TOOL_MESSAGE_EVENT,
                serde_json::json!({
                    "source": window.label(),
                    "message": { "kind": "closed" },
                }),
            );
            if tool == "keygen" {
                app.state::<Arc<crate::keygen::KeygenState>>().clear();
            } else if tool == "certificates" {
                if let Ok(mut source) = app.state::<ToolWindows>().certificate_source.lock() {
                    *source = None;
                }
                app.state::<crate::certs::watch::CertState>()
                    .close_tool_window();
                app.state::<crate::npm::NpmManager>().close_tool_window();
            }
        }
        _ => {}
    }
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
        assert!(validate_tool_message("tool-ascii", &oversized, false).is_err());
    }

    #[test]
    fn scopes_application_commands_to_each_tool() {
        assert!(allows_command("main", "settings_save"));
        assert!(!allows_command("main", "tool_window_message"));
        for tool in TOOLS {
            assert!(allows_command(
                &format!("tool-{tool}"),
                "tool_window_message"
            ));
        }
        assert!(!allows_command("tool-unknown", "tool_window_message"));
        assert!(!allows_command("tool-certificates", "settings_save"));
        assert!(allows_command("tool-certificates", "cert_view_remote"));
        assert!(!allows_command("tool-ports", "cert_view_remote"));
        assert!(!allows_command("tool-unknown", "icon_sets_load"));
    }
}
