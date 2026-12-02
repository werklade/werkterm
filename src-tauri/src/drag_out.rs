use crate::editor::{InstanceCache, clean_stale_instances, create_instance_cache};
use crate::transfer_tree::tree_name_ok;
#[cfg(windows)]
use crate::transfer_tree::windows_name_ok;
use crate::ui_error::{UiError, ui_err};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager, WebviewWindow};

static NEXT_STAGING_ID: AtomicU32 = AtomicU32::new(0);

pub fn init_cache(app: &AppHandle) -> Result<(), String> {
    let root = app
        .path()
        .app_cache_dir()
        .map_err(|err| ui_err("DRAG_OUT_FAILED").detail(err))?
        .join("drag-out");
    clean_stale_instances(&root).map_err(|err| ui_err("DRAG_OUT_FAILED").detail(err))?;
    app.manage(create_instance_cache(&root)?);
    Ok(())
}

#[cfg(any(windows, test))]
fn strip_verbatim(path: &str) -> std::borrow::Cow<'_, str> {
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{unc}").into();
    }
    if let Some(drive) = path.strip_prefix(r"\\?\")
        && matches!(
            drive.as_bytes(),
            [b'A'..=b'Z' | b'a'..=b'z', b':', b'\\', ..]
        )
    {
        return drive.into();
    }
    path.into()
}

fn plain_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    if let Some(path) = path.to_str() {
        return PathBuf::from(strip_verbatim(path).as_ref());
    }
    path.to_path_buf()
}

/// Staging folder of this instance; `None` if it could not be set up at start.
fn instance_root(app: &AppHandle) -> Option<PathBuf> {
    app.try_state::<InstanceCache>()
        .map(|cache| plain_path(&cache.path))
}

#[tauri::command]
pub fn drag_out_check_names(names: Vec<String>) -> Result<(), String> {
    #[cfg(windows)]
    let mut seen = std::collections::HashSet::new();
    if !valid_count(names.len()) {
        return Err(ui_err("DRAG_OUT_INVALID").into());
    }
    for name in names {
        if !tree_name_ok(&name) {
            return Err(ui_err("DRAG_OUT_INVALID").into());
        }
        #[cfg(windows)]
        if !windows_name_ok(&name) || !seen.insert(name.to_lowercase()) {
            return Err(ui_err("DRAG_OUT_INVALID").into());
        }
    }
    Ok(())
}

#[tauri::command]
pub fn drag_out_prepare(app: AppHandle) -> Result<String, String> {
    let failed = || ui_err("DRAG_OUT_FAILED");
    let root = instance_root(&app).ok_or_else(failed)?;
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| failed())?
        .as_millis();
    let counter = NEXT_STAGING_ID.fetch_add(1, Ordering::Relaxed);
    let dir = root.join(format!("{millis}-{counter}"));
    std::fs::create_dir(&dir).map_err(|_| failed())?;
    plain_path(&dir)
        .into_os_string()
        .into_string()
        .map_err(|_| failed().into())
}

fn inside_root(root: &Path, path: &Path) -> bool {
    path != root && path.starts_with(root)
}

fn valid_count(count: usize) -> bool {
    (1..=1000).contains(&count)
}

fn checked_relative<'a>(root: &Path, path: &'a Path) -> Result<&'a Path, UiError> {
    let invalid = || ui_err("DRAG_OUT_INVALID");
    if !inside_root(root, path) {
        return Err(invalid());
    }
    let relative = path.strip_prefix(root).map_err(|_| invalid())?;
    if !relative
        .components()
        .all(|part| matches!(part, std::path::Component::Normal(_)))
    {
        return Err(invalid());
    }
    Ok(relative)
}

#[cfg(windows)]
fn validate_windows_path(root: &Path, path: &Path) -> Result<(), UiError> {
    use std::path::{Component, Prefix};

    let relative = checked_relative(root, path)?;
    let shell_path = matches!(
        path.components().next(),
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::UNC(..))
    );
    if !shell_path
        || path
            .to_str()
            .is_none_or(|path| path.encode_utf16().count() >= 260)
        || !relative.iter().all(|part| {
            part.to_str()
                .is_some_and(|name| tree_name_ok(name) && windows_name_ok(name))
        })
    {
        return Err(ui_err("DRAG_OUT_INVALID"));
    }
    Ok(())
}

fn checked_path(root: &Path, canonical_root: &Path, path: &Path) -> Result<PathBuf, UiError> {
    checked_relative(root, path)?;
    let canonical = path
        .canonicalize()
        .map_err(|_| ui_err("DRAG_OUT_INVALID"))?;
    checked_relative(canonical_root, &canonical)?;
    Ok(canonical)
}

#[tauri::command]
pub async fn drag_out_discard(app: AppHandle, dir: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = instance_root(&app).ok_or_else(|| ui_err("DRAG_OUT_FAILED"))?;
        let canonical_root = root
            .canonicalize()
            .map_err(|_| ui_err("DRAG_OUT_INVALID"))?;
        let dir = checked_path(&root, &canonical_root, Path::new(&dir))?;
        if !dir.is_dir() {
            return Err(ui_err("DRAG_OUT_INVALID"));
        }
        std::fs::remove_dir_all(dir).map_err(|err| ui_err("DRAG_OUT_FAILED").detail(err))
    })
    .await
    .map_err(|err| ui_err("DRAG_OUT_FAILED").detail(err))??;
    Ok(())
}

fn validate_paths(app: &AppHandle, paths: Vec<String>) -> Result<Vec<PathBuf>, UiError> {
    let invalid = || ui_err("DRAG_OUT_INVALID");
    if !valid_count(paths.len()) {
        return Err(invalid());
    }
    let root = instance_root(app).ok_or_else(invalid)?;
    let canonical_root = root.canonicalize().map_err(|_| invalid())?;
    paths
        .into_iter()
        .map(|path| {
            let path = PathBuf::from(path);
            #[cfg(windows)]
            validate_windows_path(&root, &path)?;
            let path = checked_path(&root, &canonical_root, &path)?;
            let metadata = path.metadata().map_err(|_| invalid())?;
            if !metadata.is_file() && !metadata.is_dir() {
                return Err(invalid());
            }
            let path = plain_path(&path);
            #[cfg(windows)]
            validate_windows_path(&plain_path(&canonical_root), &path)?;
            Ok(path)
        })
        .collect()
}

#[tauri::command]
pub async fn drag_out_start(
    app: AppHandle,
    window: WebviewWindow,
    paths: Vec<String>,
) -> Result<(), String> {
    let paths = validate_paths(&app, paths)?;
    let (send, receive) = tokio::sync::oneshot::channel();
    let drag_window = window.clone();
    window
        .run_on_main_thread(move || {
            let _ = send.send(native_drag(&drag_window, paths));
        })
        .map_err(|err| ui_err("DRAG_OUT_FAILED").detail(err))?;
    receive.await.map_err(|_| ui_err("DRAG_OUT_FAILED"))??;
    Ok(())
}

#[cfg(windows)]
fn native_drag(window: &WebviewWindow, paths: Vec<PathBuf>) -> Result<(), UiError> {
    drag::start_drag(
        window,
        drag::DragItem::Files(paths),
        drag::Image::Raw(include_bytes!("../icons/32x32.png").to_vec()),
        |_result, _pos| {},
        drag::Options::default(),
    )
    .map_err(|err| UiError::new("DRAG_OUT_FAILED").detail(err))
}

#[cfg(target_os = "linux")]
use gtk_drag::native_drag;

#[cfg(target_os = "linux")]
mod gtk_drag {
    use super::*;
    use gtk::{gdk, glib, prelude::*};
    use std::cell::RefCell;

    struct ActiveDrag {
        window: gtk::ApplicationWindow,
        context: gdk::DragContext,
        handlers: Vec<glib::SignalHandlerId>,
    }

    thread_local! {
        static ACTIVE: RefCell<Option<ActiveDrag>> = const { RefCell::new(None) };
    }

    fn cleanup() {
        if let Some(ActiveDrag {
            window, handlers, ..
        }) = ACTIVE.take()
        {
            for handler in handlers {
                window.disconnect(handler);
            }
            window.drag_source_unset();
        }
    }

    fn is_active(context: &gdk::DragContext) -> bool {
        ACTIVE.with_borrow(|active| active.as_ref().is_some_and(|drag| &drag.context == context))
    }

    pub(super) fn native_drag(window: &WebviewWindow, paths: Vec<PathBuf>) -> Result<(), UiError> {
        let failed = || ui_err("DRAG_OUT_FAILED");
        let window = window.gtk_window().map_err(|err| failed().detail(err))?;
        let uris = paths
            .iter()
            .map(|path| glib::filename_to_uri(path, None))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|err| failed().detail(err))?;

        let pointer = gdk::Display::default()
            .and_then(|display| display.default_seat())
            .and_then(|seat| seat.pointer())
            .ok_or_else(failed)?;
        let (_, _, _, modifiers) = window
            .window()
            .ok_or_else(failed)?
            .device_position(&pointer);
        if !modifiers.contains(gdk::ModifierType::BUTTON1_MASK) {
            return Err(failed());
        }
        cleanup();
        let copy = gdk::DragAction::COPY;
        window.drag_source_set(gdk::ModifierType::BUTTON1_MASK, &[], copy);
        window.drag_source_add_uri_targets();
        let Some(targets) = window.drag_source_get_target_list() else {
            window.drag_source_unset();
            return Err(failed());
        };

        let Some(context) = window.drag_begin_with_coordinates(
            &targets,
            copy,
            1,
            gtk::current_event().as_ref(),
            -1,
            -1,
        ) else {
            window.drag_source_unset();
            return Err(failed());
        };
        let handlers = vec![
            window.connect_drag_data_get(move |_, context, data, _, _| {
                if is_active(context) {
                    let uris: Vec<&str> = uris.iter().map(|uri| uri.as_str()).collect();
                    data.set_uris(&uris);
                }
            }),
            window.connect_drag_end(|_, context| {
                if is_active(context) {
                    cleanup();
                }
            }),
            window.connect_drag_failed(|_, context, _| {
                if is_active(context) {
                    cleanup();
                }
                glib::Propagation::Proceed
            }),
        ];
        ACTIVE.set(Some(ActiveDrag {
            window,
            context,
            handlers,
        }));
        Ok(())
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
fn native_drag(_: &WebviewWindow, _: Vec<PathBuf>) -> Result<(), UiError> {
    Err(ui_err("DRAG_OUT_FAILED"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_out_strips_only_drive_and_unc_verbatim_prefixes() {
        for (verbatim, plain) in [
            (r"\\?\C:\cache\file", r"C:\cache\file"),
            (r"\\?\UNC\server\share", r"\\server\share"),
            (r"\\?\Volume{abc}\file", r"\\?\Volume{abc}\file"),
            (r"\\?\C:relative", r"\\?\C:relative"),
            (r"C:\cache\file", r"C:\cache\file"),
            ("/cache/file", "/cache/file"),
        ] {
            assert_eq!(strip_verbatim(verbatim), plain);
        }
    }

    #[test]
    fn drag_out_paths_must_be_strict_descendants() {
        let root = Path::new("/cache/drag-out");
        assert!(inside_root(root, Path::new("/cache/drag-out/batch/file")));
        assert!(!inside_root(root, root));
        assert!(!inside_root(root, Path::new("/cache/drag-outside/file")));
        assert!(!inside_root(root, Path::new("/cache/file")));
        assert!(checked_relative(root, Path::new("/cache/drag-out/../outside/file")).is_err());
    }

    #[test]
    fn drag_out_count_is_bounded() {
        assert!(!valid_count(0));
        assert!(valid_count(1));
        assert!(valid_count(1000));
        assert!(!valid_count(1001));
    }
}
