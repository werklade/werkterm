//! Second backend of [`PtyManager`]: local shells as administrator (Windows, issue #19/#40).
//!
//! Werkterm never runs elevated. It starts the small helper `werkterm-elevate.exe` (next to
//! `werkterm.exe`) with the `runas` verb, i.e. the normal UAC prompt. The helper creates the
//! pseudo console and the shell and serves one named pipe; Werkterm is the client. Server
//! side = privileged side, so no medium-integrity process ever owns an endpoint the elevated
//! helper trusts (see the module docs of `werkterm_elevate`). Werkterm checks that the pipe's
//! server is the helper it started before the token leaves the process; the helper checks
//! the client's PID and the token. Same interface as ordinary local tabs: write, resize,
//! kill, output and exit callbacks.

use super::{PtyError, PtyManager, size};
use crate::ui_error::{UiError, ui_err};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use werkterm_elevate::launch::{LaunchSpec, join_args, pipe_name};
use werkterm_elevate::pipe::{ConnectError, Pipe, connect, random_bytes};
use werkterm_elevate::protocol::{MAX_PAYLOAD, Message, encode_input, exit_code};
use werkterm_elevate::shell::ShellId;
use windows_sys::Win32::Foundation::{ERROR_CANCELLED, WAIT_OBJECT_0};
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessId, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

/// File name of the helper next to `werkterm.exe` (Tauri sidecar without target triple).
pub(crate) const HELPER_EXE: &str = "werkterm-elevate.exe";
/// From the closed UAC prompt to the running shell.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) struct ElevatedSession {
    pipe: Arc<Pipe>,
    killed: Arc<AtomicBool>,
}

fn helper_path() -> Option<PathBuf> {
    let path = std::env::current_exe().ok()?.parent()?.join(HELPER_EXE);
    path.is_file().then_some(path)
}

/// Debug builds only: `WERKTERM_DEV_UNTRUSTED_HELPER=1` accepts a helper outside Program Files
/// (e.g. `npm run tauri dev` from a source folder). Release builds always check.
fn dev_untrusted_helper_allowed() -> bool {
    cfg!(debug_assertions)
        && std::env::var_os("WERKTERM_DEV_UNTRUSTED_HELPER").is_some_and(|value| value == "1")
}

/// The helper next to werkterm.exe, accepted only where only administrators can replace it
/// (all-users install below Program Files, e.g. MSI). A per-user install (NSIS, below
/// %LOCALAPPDATA%) lets any process of the user swap the file and have it run elevated after
/// the expected UAC click.
pub(super) fn trusted_helper_path() -> Result<PathBuf, PtyError> {
    let path =
        helper_path().ok_or_else(|| PtyError::Operation(ui_err("PTY_ELEVATE_HELPER_MISSING")))?;
    if dev_untrusted_helper_allowed() {
        return Ok(path);
    }
    let resolved = werkterm_elevate::trust::trusted_helper(&path).map_err(|error| {
        PtyError::Operation(ui_err("PTY_ELEVATE_HELPER_UNTRUSTED").detail(error))
    })?;
    let text = resolved.to_string_lossy();
    Ok(match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with(r"UNC\") => PathBuf::from(rest),
        _ => resolved.clone(),
    })
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn failed(detail: impl std::fmt::Display) -> PtyError {
    PtyError::Operation(ui_err("PTY_ELEVATE_FAILED").detail(detail))
}

/// Starts the helper through UAC. Blocks until the prompt is answered.
fn start_helper(
    helper: &std::path::Path,
    args: &[String],
    window: isize,
) -> Result<OwnedHandle, PtyError> {
    let file = wide(&helper.to_string_lossy());
    let parameters = wide(&join_args(args));
    let verb = wide("runas");
    // SAFETY: zeroed SHELLEXECUTEINFOW is valid; the fields used are set below.
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
    info.hwnd = window as _;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = parameters.as_ptr();
    info.nShow = SW_HIDE;
    // The shell API may use COM; this is a short-lived blocking worker thread.
    // SAFETY: balanced with CoUninitialize below when it succeeded.
    let com = unsafe {
        CoInitializeEx(
            std::ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        )
    } >= 0;
    // SAFETY: all strings are NUL-terminated and outlive the call.
    let ok = unsafe { ShellExecuteExW(&mut info) } != 0;
    let error = std::io::Error::last_os_error();
    if com {
        // SAFETY: CoInitializeEx succeeded on this thread.
        unsafe { CoUninitialize() };
    }
    if !ok {
        if error.raw_os_error() == Some(ERROR_CANCELLED as i32) {
            return Err(PtyError::Operation(ui_err("PTY_ELEVATE_CANCELLED")));
        }
        return Err(failed(error));
    }
    if info.hProcess.is_null() {
        return Err(failed("no process handle"));
    }
    // SAFETY: SEE_MASK_NOCLOSEPROCESS hands the process handle to us.
    Ok(unsafe { OwnedHandle::from_raw_handle(info.hProcess) })
}

fn exit_code_of(process: &OwnedHandle) -> Option<u32> {
    // SAFETY: valid process handle with at least SYNCHRONIZE and query rights.
    unsafe {
        if WaitForSingleObject(process.as_raw_handle(), 0) != WAIT_OBJECT_0 {
            return None;
        }
        let mut code = 0;
        (GetExitCodeProcess(process.as_raw_handle(), &mut code) != 0).then_some(code)
    }
}

/// UI error for a helper that ended before the shell ran.
fn ended_error(code: Option<u32>) -> PtyError {
    PtyError::Operation(match code.and_then(|code| u8::try_from(code).ok()) {
        Some(exit_code::REJECTED) => ui_err("PTY_ELEVATE_REJECTED"),
        Some(exit_code::PIPE) => ui_err("PTY_ELEVATE_REJECTED"),
        code => UiError::new("PTY_ELEVATE_HELPER_EXIT").arg(
            "code",
            code.map_or_else(|| "?".to_owned(), |code| code.to_string()),
        ),
    })
}

fn connect_error(error: ConnectError) -> PtyError {
    match error {
        ConnectError::HelperEnded(code) => ended_error(code),
        ConnectError::AccessDenied => PtyError::Operation(ui_err("PTY_ELEVATE_OTHER_ACCOUNT")),
        ConnectError::Untrusted => PtyError::Operation(ui_err("PTY_ELEVATE_REJECTED")),
        ConnectError::TimedOut => PtyError::Operation(ui_err("PTY_ELEVATE_TIMEOUT")),
        ConnectError::ShellFailed(code) => PtyError::Operation(
            ui_err("PTY_ELEVATE_SHELL_FAILED")
                .detail(std::io::Error::from_raw_os_error(code as i32)),
        ),
        ConnectError::Io(error) => failed(error),
    }
}

impl PtyManager {
    /// Starts the allowlisted `shell` as administrator (the helper resolves its path itself). `window` is the owner window of the UAC prompt (0 for
    /// none). `on_lost` receives a wire-format notice when the helper vanishes without
    /// reporting an exit; `on_exit` follows in every case.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_elevated(
        &self,
        shell: &ShellId,
        osc7: bool,
        cols: u16,
        rows: u16,
        window: isize,
        on_data: Box<dyn FnMut(Vec<u8>) + Send>,
        on_lost: Box<dyn FnOnce(String) + Send>,
        on_exit: Box<dyn FnOnce(Option<u32>) + Send>,
    ) -> Result<u32, PtyError> {
        // Checked again right before the launch, not only when the menu was built.
        let helper = trusted_helper_path()?;
        self.spawn_with_helper(shell, osc7, cols, rows, on_data, on_lost, on_exit, |args| {
            start_helper(&helper, args, window)
        })
    }

    /// Everything after choosing how the helper starts: `launch_helper` gets the helper
    /// arguments and returns its process handle (UAC in production, a plain child process
    /// in tests).
    #[allow(clippy::too_many_arguments)]
    fn spawn_with_helper(
        &self,
        shell: &ShellId,
        osc7: bool,
        cols: u16,
        rows: u16,
        mut on_data: Box<dyn FnMut(Vec<u8>) + Send>,
        on_lost: Box<dyn FnOnce(String) + Send>,
        on_exit: Box<dyn FnOnce(Option<u32>) + Send>,
        launch_helper: impl FnOnce(&[String]) -> Result<OwnedHandle, PtyError>,
    ) -> Result<u32, PtyError> {
        let size = size(cols, rows)?;
        let launch = LaunchSpec {
            pipe: pipe_name(&random_bytes().map_err(failed)?),
            parent_pid: std::process::id(),
            token: random_bytes().map_err(failed)?,
            cols: size.cols,
            rows: size.rows,
            shell: shell.clone(),
            osc7,
        };
        let args = launch.to_args().map_err(failed)?;
        let id = self
            .next_id
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .map_err(|_| PtyError::IdExhausted)?;
        let process = launch_helper(&args)?;
        // SAFETY: valid process handle; it stays open until connect returned, so the PID
        // compared there cannot be reused by another process.
        let helper_pid = unsafe { GetProcessId(process.as_raw_handle()) };
        let connected = connect(
            &launch.pipe,
            helper_pid,
            &launch.token,
            CONNECT_TIMEOUT,
            &|| exit_code_of(&process),
        )
        .map_err(connect_error)?;
        drop(process);

        let pipe = Arc::new(connected.pipe);
        let killed = Arc::new(AtomicBool::new(false));
        let mut decoder = connected.decoder;
        let reader_pipe = Arc::clone(&pipe);
        let reader_killed = Arc::clone(&killed);
        let sessions = Arc::clone(&self.elevated);
        let mut elevated = self.elevated.lock().map_err(|_| PtyError::Poisoned)?;
        std::thread::Builder::new()
            .name(format!("pty-elevated-{id}"))
            .spawn(move || {
                let mut exit = None;
                let mut buffer = vec![0_u8; MAX_PAYLOAD];
                'read: loop {
                    loop {
                        match decoder.next_message() {
                            Ok(Some(Message::Output(data))) => on_data(data),
                            Ok(Some(Message::Exit { code })) => {
                                exit = Some(code);
                                break 'read;
                            }
                            Ok(None) => break,
                            // Anything else from the helper is a protocol violation.
                            Ok(Some(_)) | Err(_) => break 'read,
                        }
                    }
                    match reader_pipe.read(&mut buffer, None) {
                        Ok(0) | Err(_) => break,
                        Ok(count) => decoder.push(&buffer[..count]),
                    }
                }
                // Closing our end makes the helper end the shell (if it still runs).
                reader_pipe.shutdown();
                let removed = match sessions.lock() {
                    Ok(mut sessions) => sessions.remove(&id),
                    Err(poisoned) => poisoned.into_inner().remove(&id),
                };
                drop(removed);
                drop(reader_pipe);
                if exit.is_none() && !reader_killed.load(Ordering::Acquire) {
                    on_lost(ui_err("PTY_ELEVATE_LOST").to_string());
                }
                on_exit(exit);
            })
            .map_err(|error| {
                pipe.shutdown();
                failed(error)
            })?;
        elevated.insert(id, ElevatedSession { pipe, killed });
        Ok(id)
    }

    /// `None` when `id` is not an elevated session.
    pub(super) fn elevated_write(&self, id: u32, data: &[u8]) -> Option<Result<(), PtyError>> {
        let pipe = {
            let sessions = match self.elevated.lock() {
                Ok(sessions) => sessions,
                Err(_) => return Some(Err(PtyError::Poisoned)),
            };
            Arc::clone(&sessions.get(&id)?.pipe)
        };
        // One write_all per call: the pipe serialises writers, so the frames of this input
        // stay together and in order.
        let frames = encode_input(data);
        Some(pipe.write_all(&frames, None).map_err(super::operation))
    }

    pub(super) fn elevated_resize(
        &self,
        id: u32,
        cols: u16,
        rows: u16,
    ) -> Option<Result<(), PtyError>> {
        let pipe = {
            let sessions = match self.elevated.lock() {
                Ok(sessions) => sessions,
                Err(_) => return Some(Err(PtyError::Poisoned)),
            };
            Arc::clone(&sessions.get(&id)?.pipe)
        };
        Some(size(cols, rows).and_then(|size| {
            pipe.send(
                &Message::Resize {
                    cols: size.cols,
                    rows: size.rows,
                },
                None,
            )
            .map_err(super::operation)
        }))
    }

    pub(super) fn elevated_kill(&self, id: u32) -> Option<Result<(), PtyError>> {
        let session = match self.elevated.lock() {
            Ok(mut sessions) => sessions.remove(&id)?,
            Err(_) => return Some(Err(PtyError::Poisoned)),
        };
        session.killed.store(true, Ordering::Release);
        session.pipe.shutdown();
        Some(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex};

    /// The helper built next to the test binary (`cargo build -p werkterm-elevate`).
    fn built_helper() -> Option<PathBuf> {
        // The test binary sits in target/<profile>/deps or, with newer cargo, deeper in
        // target/<profile>/build/<pkg>/<hash>/out; the helper is in target/<profile>.
        let exe = std::env::current_exe().ok()?;
        exe.ancestors()
            .skip(1)
            .map(|dir| dir.join(HELPER_EXE))
            .find(|path| path.is_file())
    }

    /// The built helper must be found and used when CI asks for it (no silent skip).
    fn required() -> bool {
        std::env::var_os("WERKTERM_REQUIRE_ELEVATE_HELPER").is_some_and(|value| value == "1")
    }

    fn unelevated(
        helper: &std::path::Path,
        args: &[String],
    ) -> Result<(OwnedHandle, u32), PtyError> {
        let child = std::process::Command::new(helper)
            .args(args)
            .spawn()
            .map_err(failed)?;
        let pid = child.id();
        Ok((OwnedHandle::from(child), pid))
    }

    struct Tab {
        id: u32,
        output: Arc<Mutex<Vec<u8>>>,
        lost: mpsc::Receiver<String>,
        exit: mpsc::Receiver<Option<u32>>,
        helper_pid: u32,
    }

    /// Runs the real helper unelevated: the same code as after a UAC consent.
    fn open(manager: &PtyManager, helper: &std::path::Path, shell: &ShellId) -> Tab {
        let output = Arc::new(Mutex::new(Vec::new()));
        let received = Arc::clone(&output);
        let (lost_tx, lost) = mpsc::channel();
        let (exit_tx, exit) = mpsc::channel();
        let mut helper_pid = 0;
        let id = manager
            .spawn_with_helper(
                shell,
                false,
                80,
                24,
                Box::new(move |bytes| received.lock().unwrap().extend(bytes)),
                Box::new(move |notice| {
                    let _ = lost_tx.send(notice);
                }),
                Box::new(move |code| {
                    let _ = exit_tx.send(code);
                }),
                |args| {
                    let (handle, pid) = unelevated(helper, args)?;
                    helper_pid = pid;
                    Ok(handle)
                },
            )
            .unwrap();
        // ConPTY asks for the cursor position first, as for local tabs.
        manager.write(id, b"\x1b[1;1R").unwrap();
        Tab {
            id,
            output,
            lost,
            exit,
            helper_pid,
        }
    }

    fn wait_for(tab: &Tab, text: &str) {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !String::from_utf8_lossy(&tab.output.lock().unwrap()).contains(text) {
            assert!(
                std::time::Instant::now() < deadline,
                "{text:?} missing in {}",
                String::from_utf8_lossy(&tab.output.lock().unwrap())
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn elevated_backend_behaves_like_a_local_tab() {
        let Some(helper) = built_helper() else {
            assert!(
                !required(),
                "werkterm-elevate.exe missing next to the test binary"
            );
            eprintln!("skipped: build werkterm-elevate first (cargo build -p werkterm-elevate)");
            return;
        };
        let manager = PtyManager::default();
        let shell = ShellId::Cmd;

        // Input, resize and a regular shell exit with its code.
        let tab = open(&manager, &helper, &shell);
        let expected = format!("in-{}-out", std::env::var("COMPUTERNAME").unwrap());
        manager
            .write(tab.id, b"echo in-%COMPUTERNAME%-out\r")
            .unwrap();
        wait_for(&tab, &expected);
        manager.resize(tab.id, 120, 40).unwrap();
        assert!(matches!(
            manager.resize(tab.id, 0, 40),
            Err(PtyError::InvalidSize)
        ));
        manager.write(tab.id, b"exit 5\r").unwrap();
        assert_eq!(
            tab.exit.recv_timeout(Duration::from_secs(20)).unwrap(),
            Some(5)
        );
        assert!(tab.lost.try_recv().is_err());
        assert!(matches!(
            manager.write(tab.id, b"x"),
            Err(PtyError::UnknownSession(_))
        ));

        // Closing the tab: no notice, exit without code, session gone.
        let tab = open(&manager, &helper, &shell);
        manager.kill(tab.id).unwrap();
        assert_eq!(
            tab.exit.recv_timeout(Duration::from_secs(20)).unwrap(),
            None
        );
        assert!(tab.lost.try_recv().is_err());
        assert!(matches!(
            manager.kill(tab.id),
            Err(PtyError::UnknownSession(_))
        ));

        // A helper that dies leaves a translated notice in the tab.
        let tab = open(&manager, &helper, &shell);
        let status = std::process::Command::new("taskkill")
            .args(["/F", "/PID", &tab.helper_pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
        assert_eq!(
            tab.exit.recv_timeout(Duration::from_secs(20)).unwrap(),
            None
        );
        assert_eq!(tab.lost.try_recv().unwrap(), "PTY_ELEVATE_LOST");
        assert!(manager.elevated.lock().unwrap().is_empty());
    }

    #[test]
    fn reports_start_problems_as_ui_errors() {
        let Some(helper) = built_helper() else {
            assert!(
                !required(),
                "werkterm-elevate.exe missing next to the test binary"
            );
            eprintln!("skipped: build werkterm-elevate first (cargo build -p werkterm-elevate)");
            return;
        };
        let manager = PtyManager::default();
        let missing = ShellId::Pwsh {
            x86: false,
            folder: "werkterm-missing".into(),
        };
        let error = manager
            .spawn_with_helper(
                &missing,
                false,
                80,
                24,
                Box::new(|_| {}),
                Box::new(|_| {}),
                Box::new(|_| {}),
                |args| unelevated(&helper, args).map(|(handle, _)| handle),
            )
            .map(|_| ())
            .unwrap_err()
            .to_string();
        assert!(error.starts_with("PTY_ELEVATE_SHELL_FAILED: "), "{error}");
        let declined = manager.spawn_with_helper(
            &ShellId::Cmd,
            false,
            80,
            24,
            Box::new(|_| {}),
            Box::new(|_| {}),
            Box::new(|_| {}),
            |_| Err(PtyError::Operation(ui_err("PTY_ELEVATE_CANCELLED"))),
        );
        assert_eq!(
            declined.map(|_| ()).unwrap_err().to_string(),
            "PTY_ELEVATE_CANCELLED"
        );
        assert!(manager.elevated.lock().unwrap().is_empty());
    }

    #[test]
    fn helper_outside_program_files_is_not_trusted() {
        // Test binaries live in the source tree, which the user can write.
        if let Some(helper) = built_helper() {
            assert!(matches!(
                werkterm_elevate::trust::trusted_helper(&helper),
                Err(werkterm_elevate::trust::TrustError::Location(_))
            ));
        }
        // No helper next to the test binary itself (target/debug/deps): missing, not trusted.
        let error = trusted_helper_path().map(|_| ()).unwrap_err().to_string();
        assert!(
            error.starts_with("PTY_ELEVATE_HELPER_MISSING")
                || error.starts_with("PTY_ELEVATE_HELPER_UNTRUSTED"),
            "{error}"
        );
        if !dev_untrusted_helper_allowed() {
            assert!(!crate::pty::elevation_available());
        }
    }

    #[test]
    fn maps_helper_exit_codes() {
        assert_eq!(
            ended_error(Some(u32::from(exit_code::REJECTED))).to_string(),
            "PTY_ELEVATE_REJECTED"
        );
        assert_eq!(
            ended_error(Some(9)).to_string(),
            r#"PTY_ELEVATE_HELPER_EXIT: {"args":{"code":"9"}}"#
        );
        assert_eq!(
            connect_error(ConnectError::AccessDenied).to_string(),
            "PTY_ELEVATE_OTHER_ACCOUNT"
        );
        assert_eq!(
            connect_error(ConnectError::TimedOut).to_string(),
            "PTY_ELEVATE_TIMEOUT"
        );
    }
}
