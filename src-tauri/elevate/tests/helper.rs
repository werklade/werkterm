//! Runs the real helper binary without elevation (plain child process, no UAC) and talks to
//! it over its pipe exactly like Werkterm does. Elevation itself only changes the token the
//! helper runs with, not this code path, so the release binary needs no test switch.
#![cfg(windows)]

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use werkterm_elevate::launch::{LaunchSpec, pipe_name};
use werkterm_elevate::pipe::{ConnectError, OpenError, connect, open_client, random_bytes};
use werkterm_elevate::protocol::{Message, encode_input, exit_code};
use werkterm_elevate::shell::ShellId;

const HELPER: &str = env!("CARGO_BIN_EXE_werkterm-elevate");

fn cmd() -> String {
    let root = std::env::var_os("SystemRoot").expect("SystemRoot");
    PathBuf::from(root)
        .join("System32")
        .join("cmd.exe")
        .to_string_lossy()
        .into_owned()
}

fn spec() -> LaunchSpec {
    LaunchSpec {
        pipe: pipe_name(&random_bytes().unwrap()),
        parent_pid: std::process::id(),
        token: random_bytes().unwrap(),
        cols: 80,
        rows: 24,
        shell: ShellId::Cmd,
        osc7: false,
    }
}

struct Helper(Child);

impl Helper {
    fn start(spec: &LaunchSpec) -> Self {
        Self::start_with_env(spec, &[])
    }

    /// `env`: extra variables in the helper's own environment (as from HKCU\Environment).
    fn start_with_env(spec: &LaunchSpec, env: &[(&str, &str)]) -> Self {
        Self(
            Command::new(HELPER)
                .args(spec.to_args().unwrap())
                .envs(env.iter().copied())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        )
    }

    fn exit_code(&mut self) -> Option<u32> {
        self.0
            .try_wait()
            .unwrap()
            .map(|status| status.code().unwrap_or(-1) as u32)
    }

    fn wait(&mut self, timeout: Duration) -> Option<u32> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(code) = self.exit_code() {
                return Some(code);
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn connect_to(
    helper: &mut Helper,
    spec: &LaunchSpec,
) -> Result<werkterm_elevate::pipe::Connected, ConnectError> {
    let pid = helper.0.id();
    let child = std::cell::RefCell::new(helper);
    connect(
        &spec.pipe,
        pid,
        &spec.token,
        Duration::from_secs(20),
        &|| child.borrow_mut().exit_code(),
    )
}

#[test]
fn runs_the_shell_and_reports_its_exit_code() {
    let spec = spec();
    let mut helper = Helper::start(&spec);
    let connected = connect_to(&mut helper, &spec).unwrap();
    assert_ne!(connected.shell_pid, 0);
    let pipe = connected.pipe;
    let mut decoder = connected.decoder;
    // ConPTY asks for the cursor position first (inherit-cursor flag), as for local tabs.
    pipe.write_all(&encode_input(b"\x1b[1;1R"), None).unwrap();
    // The helper chose System32 as start folder and disabled the current-folder search.
    pipe.write_all(
        &encode_input(
            b"echo werkterm-elevate-ok %NoDefaultCurrentDirectoryInExePath% & cd & exit 7\r",
        ),
        None,
    )
    .unwrap();
    pipe.send(
        &Message::Resize {
            cols: 100,
            rows: 30,
        },
        None,
    )
    .unwrap();
    let mut output = Vec::new();
    let code = loop {
        match pipe
            .receive(&mut decoder, Some(Duration::from_secs(20)))
            .unwrap()
        {
            Some(Message::Output(data)) => output.extend(data),
            Some(Message::Exit { code }) => break code,
            other => panic!("unexpected {other:?}"),
        }
    };
    assert_eq!(code, 7);
    let text = String::from_utf8_lossy(&output).to_lowercase();
    assert!(text.contains("werkterm-elevate-ok 1"), "{text}");
    let system = werkterm_elevate::trust::KnownFolders::query()
        .unwrap()
        .system;
    assert!(
        text.contains(&format!("{}\r\n", system.to_string_lossy().to_lowercase())),
        "{text}"
    );
    // After the exit frame the helper closes the pipe and ends normally.
    assert_eq!(
        pipe.receive(&mut decoder, Some(Duration::from_secs(10)))
            .unwrap(),
        None
    );
    assert!(pipe.peer_closed());
    assert_eq!(helper.wait(Duration::from_secs(10)), Some(0));
}

#[test]
fn input_reaches_the_shell_and_closing_the_pipe_ends_it() {
    let spec = spec();
    let mut helper = Helper::start(&spec);
    let connected = connect_to(&mut helper, &spec).unwrap();
    let shell_pid = connected.shell_pid;
    let pipe = connected.pipe;
    let mut decoder = connected.decoder;
    pipe.write_all(&encode_input(b"\x1b[1;1R"), None).unwrap();
    pipe.write_all(&encode_input(b"echo typed-%COMPUTERNAME%-line\r"), None)
        .unwrap();
    // Only the expanded variable proves that the shell ran the line (the echo of the typed
    // command shows %COMPUTERNAME% literally).
    let expected = format!("typed-{}-line", std::env::var("COMPUTERNAME").unwrap());
    let mut output = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !String::from_utf8_lossy(&output).contains(&expected) {
        assert!(
            Instant::now() < deadline,
            "{}",
            String::from_utf8_lossy(&output)
        );
        if let Some(Message::Output(data)) = pipe
            .receive(&mut decoder, Some(Duration::from_secs(20)))
            .unwrap()
        {
            output.extend(data);
        }
    }
    // Werkterm closes the tab: dropping the client ends helper and shell.
    drop(pipe);
    assert_eq!(helper.wait(Duration::from_secs(10)), Some(0));
    let deadline = Instant::now() + Duration::from_secs(10);
    while process_alive(shell_pid) {
        assert!(Instant::now() < deadline, "shell survived the helper");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn process_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    // SAFETY: plain OpenProcess/Wait/Close on a possibly stale PID.
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if handle.is_null() {
            return false;
        }
        let alive = WaitForSingleObject(handle, 0) == WAIT_TIMEOUT;
        CloseHandle(handle);
        alive
    }
}

#[test]
fn rejects_a_wrong_token_without_starting_the_shell() {
    let spec = spec();
    let mut helper = Helper::start(&spec);
    let mut wrong = spec.clone();
    wrong.token[0] ^= 0x80;
    match connect_to(&mut helper, &wrong) {
        Err(ConnectError::HelperEnded(code)) => {
            assert!(matches!(code, None | Some(6)), "{code:?}")
        }
        Err(other) => panic!("unexpected {other:?}"),
        Ok(_) => panic!("wrong token accepted"),
    }
    assert_eq!(
        helper.wait(Duration::from_secs(10)),
        Some(u32::from(exit_code::REJECTED))
    );
}

#[test]
fn rejects_a_client_that_is_not_the_named_parent() {
    // The helper expects another process (a waiting cmd) as its client.
    let mut other = Command::new(cmd())
        .args(["/D", "/C", "ping -n 30 127.0.0.1 >nul"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let spec = LaunchSpec {
        parent_pid: other.id(),
        ..spec()
    };
    let mut helper = Helper::start(&spec);
    let result = connect_to(&mut helper, &spec);
    let code = helper.wait(Duration::from_secs(10));
    let _ = other.kill();
    let _ = other.wait();
    assert!(
        matches!(result, Err(ConnectError::HelperEnded(_))),
        "{:?}",
        result.err()
    );
    assert_eq!(code, Some(u32::from(exit_code::REJECTED)));
}

#[test]
fn refuses_a_pipe_name_that_already_exists() {
    use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
    use windows_sys::Win32::System::Pipes::{CreateNamedPipeW, PIPE_TYPE_BYTE};
    let spec = spec();
    let name: Vec<u16> = spec.pipe.encode_utf16().chain([0]).collect();
    // A squatter creates the name first.
    // SAFETY: name is NUL-terminated; the handle is owned right after.
    let squatter = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_BYTE,
            255,
            0,
            0,
            0,
            std::ptr::null(),
        )
    };
    assert_ne!(
        squatter,
        windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE
    );
    // SAFETY: valid handle from CreateNamedPipeW.
    let squatter = unsafe { OwnedHandle::from_raw_handle(squatter) };
    let mut helper = Helper::start(&spec);
    assert_eq!(
        helper.wait(Duration::from_secs(10)),
        Some(u32::from(exit_code::PIPE))
    );
    // Werkterm would reach the squatter's pipe, but its server is not the helper: no token.
    let result = connect(
        &spec.pipe,
        helper.0.id(),
        &spec.token,
        Duration::from_secs(5),
        &|| None,
    );
    assert!(
        matches!(result, Err(ConnectError::Untrusted)),
        "{:?}",
        result.err()
    );
    drop(squatter);
}

#[test]
fn admits_one_client_only() {
    let spec = spec();
    let mut helper = Helper::start(&spec);
    let connected = connect_to(&mut helper, &spec).unwrap();
    assert!(matches!(open_client(&spec.pipe), Err(OpenError::Busy)));
    assert!(!connected.pipe.peer_closed());
    drop(connected);
    assert_eq!(helper.wait(Duration::from_secs(10)), Some(0));
}

#[test]
fn pipe_dacl_admits_only_the_current_user() {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
        SE_KERNEL_OBJECT,
    };
    use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;
    let spec = spec();
    let mut helper = Helper::start(&spec);
    let connected = connect_to(&mut helper, &spec).unwrap();
    let mut descriptor = std::ptr::null_mut();
    let mut text = std::ptr::null_mut();
    // SAFETY: valid pipe handle; outputs are freed with LocalFree.
    let sddl = unsafe {
        assert_eq!(
            GetSecurityInfo(
                connected.pipe.as_raw_handle(),
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut descriptor,
            ),
            0
        );
        assert_ne!(
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor,
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &mut text,
                std::ptr::null_mut(),
            ),
            0
        );
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        let sddl = String::from_utf16(std::slice::from_raw_parts(text, len)).unwrap();
        LocalFree(text.cast());
        LocalFree(descriptor);
        sddl
    };
    // Exactly one allow entry, for a user SID; protected (no inherited entries).
    assert!(sddl.starts_with("D:P(A;;"), "{sddl}");
    assert_eq!(sddl.matches("(A;").count(), 1, "{sddl}");
    // The trustee is a user account: a domain/local SID, or "LA" when the tests run as the
    // built-in Administrator (CI runners); never a group alias such as WD, AU, BU, IU or BA.
    let trustee = sddl
        .split(";;;")
        .nth(1)
        .and_then(|rest| rest.split(')').next())
        .unwrap_or_default();
    assert!(
        trustee.starts_with("S-1-5-21-") || trustee == "LA",
        "{sddl}"
    );
    drop(connected);
    assert_eq!(helper.wait(Duration::from_secs(10)), Some(0));
}

#[test]
fn ends_when_werkterm_ends_before_connecting() {
    let mut parent = Command::new(cmd())
        .args(["/D", "/C", "ping -n 30 127.0.0.1 >nul"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let spec = LaunchSpec {
        parent_pid: parent.id(),
        ..spec()
    };
    let mut helper = Helper::start(&spec);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(helper.exit_code(), None, "helper must wait for its client");
    parent.kill().unwrap();
    let _ = parent.wait();
    assert_eq!(
        helper.wait(Duration::from_secs(10)),
        Some(u32::from(exit_code::NO_CLIENT))
    );
}

#[test]
fn rejects_invalid_command_lines() {
    let mut with_program = spec().to_args().unwrap();
    with_program.extend(["--".to_owned(), cmd()]);
    let mut with_cwd = spec().to_args().unwrap();
    with_cwd.extend(["--cwd".to_owned(), r"C:\".to_owned()]);
    let mut path_as_shell = spec().to_args().unwrap();
    let at = path_as_shell
        .iter()
        .position(|arg| arg == "--shell")
        .unwrap();
    path_as_shell[at + 1] = cmd();
    for args in [
        vec![],
        vec!["--pipe".to_owned()],
        vec!["--".to_owned(), "x".to_owned()],
        with_program,
        with_cwd,
        path_as_shell,
    ] {
        let status = Command::new(HELPER).args(&args).status().unwrap();
        assert_eq!(status.code(), Some(i32::from(exit_code::USAGE)), "{args:?}");
    }
}

#[test]
fn reports_a_shell_that_cannot_start() {
    let missing = LaunchSpec {
        shell: ShellId::Pwsh {
            x86: false,
            folder: "werkterm-missing".to_owned(),
        },
        ..spec()
    };
    let mut helper = Helper::start(&missing);
    match connect_to(&mut helper, &missing) {
        // ERROR_FILE_NOT_FOUND
        Err(ConnectError::ShellFailed(error)) => assert_eq!(error, 2),
        other => panic!("unexpected {:?}", other.err()),
    }
    assert_eq!(
        helper.wait(Duration::from_secs(10)),
        Some(u32::from(exit_code::SPAWN))
    );
}

#[test]
fn runtime_injection_variables_do_not_reach_the_shell() {
    let spec = spec();
    let mut helper = Helper::start_with_env(
        &spec,
        &[
            ("COR_ENABLE_PROFILING", "1"),
            ("COR_PROFILER_PATH", r"C:\werkterm-evil.dll"),
            ("CORECLR_PROFILER_PATH", r"C:\werkterm-evil.dll"),
            ("DOTNET_STARTUP_HOOKS", r"C:\werkterm-evil.dll"),
            ("COMPLUS_Version", "x"),
            ("PSModulePath", r"C:\werkterm-evil"),
            ("WERKTERM_KEEP", "kept"),
        ],
    );
    let connected = connect_to(&mut helper, &spec).unwrap();
    let pipe = connected.pipe;
    let mut decoder = connected.decoder;
    pipe.write_all(&encode_input(b"\x1b[1;1R"), None).unwrap();
    // cmd leaves unset variables literally; the typed line itself shows %WERKTERM_KEEP%.
    pipe.write_all(
        &encode_input(
            b"echo [%COR_ENABLE_PROFILING%,%COR_PROFILER_PATH%,%CORECLR_PROFILER_PATH%,%DOTNET_STARTUP_HOOKS%,%COMPLUS_Version%,%PSModulePath%,%WERKTERM_KEEP%] & exit 3\r",
        ),
        None,
    )
    .unwrap();
    let mut output = Vec::new();
    let code = loop {
        match pipe
            .receive(&mut decoder, Some(Duration::from_secs(20)))
            .unwrap()
        {
            Some(Message::Output(data)) => output.extend(data),
            Some(Message::Exit { code }) => break code,
            other => panic!("unexpected {other:?}"),
        }
    };
    assert_eq!(code, 3);
    let text = String::from_utf8_lossy(&output);
    assert!(
        text.contains("[%COR_ENABLE_PROFILING%,%COR_PROFILER_PATH%,%CORECLR_PROFILER_PATH%,%DOTNET_STARTUP_HOOKS%,%COMPLUS_Version%,%PSModulePath%,kept]"),
        "{text}"
    );
    assert!(!text.contains("werkterm-evil"), "{text}");
}
