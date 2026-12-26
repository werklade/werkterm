mod certs;
mod child_env;
mod commands;
mod data_dir;
mod designs;
mod dnd_debug;
mod drag_out;
pub mod editor;
mod folder_diff;
mod fonts;
mod icon_sets;
mod keygen;
#[cfg(any(target_os = "linux", test))]
pub mod linux_graphics;
pub mod local_fs;
mod local_ports;
mod macros;
mod monitor;
mod npm;
use certs::server;
#[cfg(any(target_os = "linux", test))]
mod pinch;
pub mod pty;
pub mod secrets;
pub mod serial;
mod session_log;
pub mod sessions;
pub mod shells;
pub mod ssh;
pub mod telnet;
mod terminal_colors;
mod tool_windows;
mod transfer_tree;
pub mod tunnels;
pub mod ui_error;
#[cfg(desktop)]
mod updater;
mod virtual_machine;
mod window_bounds;

use std::sync::Arc;

#[cfg(desktop)]
fn focus_main_window<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use tauri::Manager;
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Stops tunnels, terminals and session logs and clears the editor cache. Runs on
/// RunEvent::Exit and, on Windows, right before the updater starts the installer and exits.
/// Uses block_on, so it must not be called from an async worker thread.
fn shutdown(app: &tauri::AppHandle) {
    use tauri::Manager;
    tool_windows::save_all_bounds(app);
    let manager = app.state::<Arc<tunnels::TunnelManager>>();
    tauri::async_runtime::block_on(manager.stop_all());
    let _ = tauri::async_runtime::block_on(npm::npm_disconnect_all(app.state::<npm::NpmManager>()));
    let _ = tauri::async_runtime::block_on(server::server_certs_disconnect_all(
        app.state::<server::ServerCertsManager>(),
    ));
    app.state::<Arc<monitor::local::LocalMonitors>>().stop_all();
    telnet::stop_all();
    session_log::stop_all();
    let docs = app.state::<Arc<editor::EditorDocs>>();
    tauri::async_runtime::block_on(docs.retry_deletions());
    editor::clear_cache();
}

/// Registers state only; no request is made until update_check/update_install.
/// The plugin's own JS commands stay unreachable: no `updater:*` permission is granted.
#[cfg(desktop)]
fn updater_plugin() -> tauri::plugin::TauriPlugin<tauri::Wry, tauri_plugin_updater::Config> {
    tauri_plugin_updater::Builder::new().build()
}

#[cfg(not(desktop))]
fn updater_plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::new("updater").build()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
        focus_main_window(app);
    }));

    builder
        .manage(window_bounds::WindowBounds::default())
        .manage(tool_windows::ToolWindows::default())
        .manage(Arc::new(tunnels::TunnelManager::default()))
        .manage(npm::NpmManager::default())
        .manage(server::ServerCertsManager::default())
        .manage(Arc::new(keygen::KeygenState::default()))
        .manage(certs::watch::CertState::default())
        .manage(Arc::new(editor::EditorDocs::default()))
        .setup(|app| {
            window_bounds::show_main(app.handle())?;
            #[cfg(any(
                target_os = "linux",
                target_os = "dragonfly",
                target_os = "freebsd",
                target_os = "netbsd",
                target_os = "openbsd"
            ))]
            {
                use tauri::Manager;
                if let Err(error) = app
                    .state::<tool_windows::ToolWindows>()
                    .initialize_profile(app.handle())
                {
                    eprintln!("{error}");
                }
            }
            // Dragging out is optional: without a staging folder the commands report an error.
            let _ = drag_out::init_cache(app.handle());
            editor::init_cache(app.handle()).map_err(std::io::Error::other)?;
            #[cfg(target_os = "linux")]
            pinch::install(app.handle());
            Ok(())
        })
        .on_window_event(|window, event| {
            tool_windows::on_window_event(window, event);
            if dnd_debug::enabled() {
                dnd_debug::log(window, event);
            }
        })
        .manage(Arc::new(pty::PtyManager::default()))
        .manage(Arc::new(monitor::local::LocalMonitors::default()))
        .manage(Arc::new(ssh::SshManager::default()))
        .manage(Arc::new(commands::PendingPrompts::default()))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(updater_plugin())
        .invoke_handler(tool_windows::restrict(tauri::generate_handler![
            tool_windows::open_tool_window,
            tool_windows::tool_window_message,
            tool_windows::tool_window_subscribe,
            tool_windows::tool_window_send,
            tool_windows::tool_window_pull,
            tunnels::set_tool_windows_closing,
            tool_windows::dock_tool_window,
            tool_windows::abort_tool_transfer,
            npm::npm_fetch,
            npm::npm_upload_certificate,
            npm::npm_create_letsencrypt,
            npm::npm_renew_certificate,
            npm::npm_delete_certificate,
            npm::npm_assign_certificate,
            npm::npm_disconnect,
            npm::npm_disconnect_all,
            npm::npm_set_password,
            npm::npm_has_password,
            npm::npm_delete_password,
            server::server_certs_scan,
            server::server_certs_renewal_plan,
            server::server_certs_renewal_prepare,
            server::server_certs_install_plan,
            server::server_certs_install,
            server::server_certs_reload,
            server::server_certs_verify_served,
            server::server_certs_detect_store,
            server::server_certs_cancel_detect,
            server::server_certs_disconnect,
            server::server_certs_disconnect_all,
            server::server_certs_set_password,
            server::server_certs_has_password,
            server::server_certs_delete_password,
            drag_out::drag_out_check_names,
            drag_out::drag_out_prepare,
            drag_out::drag_out_discard,
            drag_out::drag_out_start,
            data_dir::data_dir_status,
            data_dir::data_dir_inspect,
            data_dir::data_dir_set,
            data_dir::data_dir_reset_pointer,
            data_dir::settings_load,
            data_dir::settings_save,
            data_dir::data_dir_fingerprint,
            data_dir::app_restart,
            #[cfg(desktop)]
            updater::update_info,
            #[cfg(desktop)]
            updater::update_check,
            #[cfg(desktop)]
            updater::update_install,
            designs::designs_list,
            designs::designs_save,
            designs::designs_delete,
            designs::designs_export,
            designs::designs_import,
            fonts::fonts_list_system,
            fonts::fonts_list_imported,
            fonts::fonts_import,
            fonts::fonts_read,
            fonts::fonts_delete,
            icon_sets::icon_sets_list,
            icon_sets::icon_sets_load,
            icon_sets::icon_sets_import,
            icon_sets::icon_sets_delete,
            icon_sets::icon_sets_export_template,
            folder_diff::folder_diff_compare,
            folder_diff::folder_diff_cancel,
            folder_diff::folder_diff_kind,
            macros::macros_list,
            macros::macro_save,
            macros::macro_delete,
            telnet::telnet_connect,
            telnet::terminal_write,
            telnet::terminal_resize,
            telnet::terminal_close,
            telnet::terminal_cancel_connect,
            telnet::serial_break,
            serial::serial_ports,
            serial::serial_connect,
            serial::serial_permission_fix_options,
            local_fs::save_text_file,
            session_log::session_log_start,
            session_log::session_log_stop,
            session_log::session_log_open_folder,
            tunnels::tunnels_list,
            tunnels::tunnel_save,
            tunnels::tunnel_delete,
            tunnels::tunnel_start,
            tunnels::tool_tunnel_start,
            tunnels::tunnel_stop,
            tunnels::tunnel_list_status,
            tunnels::tunnel_subscribe_status,
            tunnels::tunnel_autostart,
            keygen::keygen_begin,
            keygen::keygen_generate,
            keygen::keygen_save,
            keygen::keygen_close,
            certs::request::cert_request_create,
            certs::renewal_record::cert_renewal_create_local,
            certs::store::cert_store_list,
            certs::archive::cert_store_archive,
            certs::archive::cert_store_archive_list,
            certs::archive::cert_store_restore,
            certs::archive::cert_store_delete_archived,
            certs::archive::cert_store_remove_info,
            certs::project::cert_store_create_project,
            certs::project::cert_store_move,
            certs::project::cert_store_projects,
            certs::export::cert_store_export,
            certs::bundle::cert_renewal_import,
            certs::bundle::cert_renewal_install_material,
            certs::renewal_record::cert_renewal_mark_installed,
            certs::watch::cert_store_watch,
            certs::watch::cert_store_unwatch,
            certs::view::cert_view_file,
            certs::view::cert_view_remote,
            certs::view::cert_view_wsl,
            certs::fetch::cert_fetch_chain,
            local_ports::local_ports,
            sessions::recent::recent_list,
            sessions::recent::recent_add,
            sessions::recent::recent_clear,
            sessions::recent::last_tabs_list,
            sessions::recent::last_tabs_save,
            commands::local_shell_name,
            commands::local_identity,
            commands::platform,
            virtual_machine::virtual_machine,
            terminal_colors::import_mobaxterm_colors,
            editor::editor_open_remote,
            editor::editor_open_local,
            editor::editor_save,
            editor::editor_reload,
            editor::editor_close,
            commands::pty_spawn,
            commands::pty_write,
            commands::pty_resize,
            commands::pty_kill,
            commands::available_shells,
            commands::available_shell_profiles,
            commands::elevation_hint,
            ssh::monitor::ssh_monitor_start,
            ssh::ssh_remote_hostname,
            ssh::monitor::ssh_monitor_stop,
            monitor::local::local_monitor_start,
            monitor::local::local_monitor_stop,
            commands::ssh_connect,
            commands::ssh_cancel_connect,
            commands::ssh_owned_prompts,
            commands::ssh_answer_host_key,
            commands::ssh_answer_secret,
            commands::ssh_write,
            commands::ssh_resize,
            commands::ssh_login_shell_is_bash,
            commands::ssh_close,
            commands::ssh_list_dir,
            commands::ssh_sudo_enable,
            commands::ssh_sudo_disable,
            commands::ssh_chmod,
            ssh::permissions::local_chmod,
            ssh::permissions::local_count_entries,
            commands::ssh_download,
            commands::ssh_upload,
            commands::ssh_cancel_transfer,
            commands::ssh_list_tree,
            commands::ssh_ensure_dir,
            commands::local_list_tree,
            commands::local_ensure_dir,
            commands::ssh_mkdir,
            commands::ssh_create_file,
            commands::ssh_rename,
            commands::ssh_move,
            commands::ssh_count_entries,
            commands::ssh_delete,
            commands::local_list_dir,
            sessions::sessions_list,
            sessions::sessions_folders,
            sessions::sessions_move,
            sessions::sessions_rename_folder,
            sessions::sessions_restore_layout,
            sessions::sessions_create_folder,
            sessions::sessions_remove_folder,
            sessions::sessions_export,
            sessions::sessions_export_preview,
            sessions::sessions_import_werkterm,
            sessions::sessions_save,
            sessions::sessions_set_tab_color,
            sessions::sessions_delete,
            sessions::sessions_delete_many,
            sessions::sessions_delete_folder,
            sessions::sessions_keyring_available,
            sessions::sessions_import_default_path,
            sessions::sessions_import_preview,
            sessions::sessions_key_files_exist,
            sessions::sessions_import_commit
        ]))
        .build(tauri::generate_context!())
        .unwrap_or_else(|error| {
            eprintln!("error while running tauri application: {error}");
            std::process::exit(1);
        })
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                shutdown(app);
            }
        });
}

// The unit-test executable does not inherit Tauri's Windows application manifest.
// Native dialog symbols pulled in by the prompt lifecycle need Common Controls v6.
#[cfg(all(test, windows))]
mod windows_test_manifest {
    macro_rules! manifest_dependency {
        ($directive:literal) => {
            #[used]
            #[unsafe(link_section = ".drectve")]
            static MANIFEST_DEPENDENCY: [u8; $directive.len()] = *$directive;
        };
    }
    manifest_dependency!(b" /MANIFESTDEPENDENCY:\"type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'\" ");
}
