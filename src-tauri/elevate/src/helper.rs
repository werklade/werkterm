//! Server side: pipe, client checks, pseudo console and shell.

use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use werkterm_elevate::launch::{LaunchSpec, join_args};
use werkterm_elevate::pipe::{Pipe, client_pid, event};
use werkterm_elevate::protocol::{self, Decoder, Message, Peer, exit_code, tokens_equal};
use werkterm_elevate::trust;
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_PATH_NOT_FOUND,
    ERROR_PIPE_CONNECTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FlushFileBuffers, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Console::{
    COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, CreatePipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess, INFINITE,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcess, OpenProcessToken,
    PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, SetEvent,
    TerminateProcess, UpdateProcThreadAttribute, WaitForMultipleObjects,
};

/// Werkterm connects right after the UAC prompt; allow for a slow start.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(60);
/// The token is the first thing Werkterm sends after connecting.
const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
/// After the shell exited: time for the last output, the exit frame and the flush.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(3);
/// Input the shell has not taken yet; above this the helper ends the session.
const INPUT_QUEUE_LIMIT: usize = 16 * 1024 * 1024;
/// Same pseudo console flags as portable-pty (local tabs without elevation): inherit the
/// cursor (Werkterm answers the position request), resize quirk, win32 input mode.
const CONPTY_FLAGS: u32 = 0x1 | 0x2 | 0x4;
/// Client access in the DACL: FILE_GENERIC_READ | FILE_WRITE_DATA | FILE_WRITE_ATTRIBUTES |
/// FILE_WRITE_EA. No FILE_APPEND_DATA (= FILE_CREATE_PIPE_INSTANCE), WRITE_DAC or WRITE_OWNER.
const CLIENT_RIGHTS: u32 = 0x0012_019b;

pub fn main() -> ExitCode {
    let args: Option<Vec<String>> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.into_string().ok())
        .collect();
    let Some(spec) = args.and_then(|args| LaunchSpec::parse(args).ok()) else {
        return ExitCode::from(exit_code::USAGE);
    };
    match run(&spec) {
        Ok(()) => ExitCode::SUCCESS,
        Err(code) => ExitCode::from(code),
    }
}

fn owned(handle: HANDLE) -> Option<OwnedHandle> {
    // SAFETY: the caller passes a handle it just received and owns.
    (!handle.is_null() && handle != INVALID_HANDLE_VALUE)
        .then(|| unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn run(spec: &LaunchSpec) -> Result<(), u8> {
    // Holding the handle keeps the PID from being reused while it is compared below.
    // SAFETY: plain OpenProcess; the result is checked.
    let parent = owned(unsafe {
        OpenProcess(
            PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
            0,
            spec.parent_pid,
        )
    })
    .ok_or(exit_code::PARENT)?;
    let job = kill_on_close_job().ok_or(exit_code::SPAWN)?;
    let sid = current_user_sid().ok_or(exit_code::PIPE)?;
    let server = create_pipe(&spec.pipe, &sid).ok_or(exit_code::PIPE)?;
    wait_for_client(&server, &parent).ok_or(exit_code::NO_CLIENT)?;
    // Only the Werkterm process that started us may talk to the shell.
    if client_pid(&server).ok() != Some(spec.parent_pid) {
        return Err(exit_code::REJECTED);
    }
    let pipe = Arc::new(Pipe::new(server).map_err(|_| exit_code::PIPE)?);
    let mut decoder = Decoder::new(Peer::Client);
    match pipe.receive(&mut decoder, Some(HELLO_TIMEOUT)) {
        Ok(Some(Message::Hello { token })) if tokens_equal(&token, &spec.token) => {}
        _ => return Err(exit_code::REJECTED),
    }
    let shell = match Shell::spawn(spec, &job) {
        Ok(shell) => shell,
        Err(error) => {
            let _ = pipe.send(&Message::Failed { error }, Some(DRAIN_TIMEOUT));
            flush(&pipe);
            return Err(exit_code::SPAWN);
        }
    };
    if pipe
        .send(&Message::Ready { pid: shell.pid }, Some(DRAIN_TIMEOUT))
        .is_err()
    {
        terminate(&job);
        return Ok(());
    }
    let console = Arc::new(shell.console);
    let stop = Arc::new(event().map_err(|_| exit_code::SPAWN)?);

    let (output_done, output_finished) = mpsc::channel();
    let output_pipe = Arc::clone(&pipe);
    let mut output = shell.output;
    std::thread::spawn(move || {
        let mut buffer = vec![0_u8; 16 * 1024];
        loop {
            match output.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    let frames = protocol::encode_output(&buffer[..count]);
                    if output_pipe.write_all(&frames, None).is_err() {
                        break;
                    }
                }
            }
        }
        let _ = output_done.send(());
    });

    // Writing to the console can block (full input pipe). It runs on its own thread so the
    // pipe reader below always notices a closed tab and stops the shell.
    let queued = Arc::new(AtomicUsize::new(0));
    let (input_tx, input_rx) = mpsc::channel::<Vec<u8>>();
    let writer_queued = Arc::clone(&queued);
    let mut input = shell.input;
    std::thread::spawn(move || {
        for data in input_rx {
            if input.write_all(&data).is_err() {
                break;
            }
            writer_queued.fetch_sub(data.len(), Ordering::AcqRel);
        }
    });

    let input_pipe = Arc::clone(&pipe);
    let input_console = Arc::clone(&console);
    let input_stop = Arc::clone(&stop);
    std::thread::spawn(move || {
        loop {
            match input_pipe.receive(&mut decoder, None) {
                Ok(Some(Message::Input(data))) => {
                    // The reader never waits for the shell, so a closed tab is always seen.
                    // A shell that leaves this much input untaken ends the session instead
                    // of buffering without limit or silently dropping part of the input.
                    if queued.load(Ordering::Acquire) + data.len() > INPUT_QUEUE_LIMIT {
                        break;
                    }
                    queued.fetch_add(data.len(), Ordering::AcqRel);
                    if input_tx.send(data).is_err() {
                        break;
                    }
                }
                Ok(Some(Message::Resize { cols, rows })) => input_console.resize(cols, rows),
                // EOF, error, or a frame the client must not send (a second Hello): stop.
                _ => break,
            }
        }
        // SAFETY: stop is a valid event handle kept alive by the Arc.
        unsafe { SetEvent(input_stop.as_raw_handle()) };
    });

    let handles = [
        shell.process.as_raw_handle(),
        parent.as_raw_handle(),
        stop.as_raw_handle(),
    ];
    // SAFETY: all three handles stay valid for the duration of the wait.
    let woke = unsafe { WaitForMultipleObjects(3, handles.as_ptr(), 0, INFINITE) };
    if woke != WAIT_OBJECT_0 {
        // Werkterm ended or closed the tab: end the shell and everything it started.
        pipe.shutdown();
        terminate(&job);
        return Ok(());
    }
    let mut code = 0;
    // SAFETY: the process handle is valid and the process has ended.
    unsafe { GetExitCodeProcess(shell.process.as_raw_handle(), &mut code) };
    // Closing the console can block until its output is read, so close it on its own
    // thread while the output thread keeps draining.
    let closing = Arc::clone(&console);
    std::thread::spawn(move || closing.close());
    // Only with the output drained is the pipe's write lock free; otherwise Werkterm stopped
    // reading, and the exit frame is skipped (the tab then reports a lost helper).
    if output_finished.recv_timeout(DRAIN_TIMEOUT).is_ok() {
        let _ = pipe.send(&Message::Exit { code }, Some(DRAIN_TIMEOUT));
        flush(&pipe);
    }
    pipe.shutdown();
    terminate(&job);
    Ok(())
}

fn terminate(job: &OwnedHandle) {
    // SAFETY: job is a valid job handle.
    unsafe { TerminateJobObject(job.as_raw_handle(), 1) };
}

/// Waits (bounded) until Werkterm has read everything written so far.
fn flush(pipe: &Arc<Pipe>) {
    let pipe = Arc::clone(pipe);
    let (done, finished) = mpsc::channel();
    std::thread::spawn(move || {
        // SAFETY: the pipe handle stays valid while the Arc is held.
        unsafe { FlushFileBuffers(pipe.raw()) };
        let _ = done.send(());
    });
    let _ = finished.recv_timeout(DRAIN_TIMEOUT);
}

fn kill_on_close_job() -> Option<OwnedHandle> {
    // SAFETY: anonymous job with default security.
    let job = owned(unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) })?;
    // SAFETY: zeroed limit information is valid; only the kill flag is set.
    let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: info has the size passed.
    let ok = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            std::mem::size_of_val(&info) as u32,
        )
    };
    (ok != 0).then_some(job)
}

/// String SID of the user this helper runs as (the same user as Werkterm after a normal
/// UAC consent; another account after an over-the-shoulder prompt, which Werkterm then
/// cannot open).
fn current_user_sid() -> Option<String> {
    let mut token = std::ptr::null_mut();
    // SAFETY: own process pseudo handle; the token handle is owned below.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return None;
    }
    let token = owned(token)?;
    let mut buffer = vec![0_u64; 64];
    let mut needed = 0;
    // SAFETY: buffer is writable for its byte size and suitably aligned for TOKEN_USER.
    let ok = unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buffer.as_mut_ptr().cast(),
            (buffer.len() * 8) as u32,
            &mut needed,
        )
    };
    if ok == 0 {
        return None;
    }
    // SAFETY: GetTokenInformation filled a TOKEN_USER at the start of the buffer.
    let sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let mut text = std::ptr::null_mut();
    // SAFETY: sid points into buffer; text is freed with LocalFree.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return None;
    }
    // SAFETY: text is a NUL-terminated string allocated by the system.
    let result = unsafe {
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        let value = String::from_utf16(std::slice::from_raw_parts(text, len)).ok();
        LocalFree(text.cast());
        value
    };
    result.filter(|sid| {
        sid.starts_with("S-1-") && sid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// Security descriptor of the pipe: protected DACL with a single allow entry for the user
/// (no Everyone, no Authenticated Users, no Administrators), medium integrity label so the
/// non-elevated Werkterm of that user can connect.
pub(crate) fn pipe_sddl(user_sid: &str) -> String {
    format!("D:P(A;;0x{CLIENT_RIGHTS:x};;;{user_sid})S:(ML;;NWNR;;;ME)")
}

struct LocalSecurityDescriptor(PSECURITY_DESCRIPTOR);

impl Drop for LocalSecurityDescriptor {
    fn drop(&mut self) {
        // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
        unsafe { LocalFree(self.0) };
    }
}

fn create_pipe(name: &str, user_sid: &str) -> Option<OwnedHandle> {
    let sddl = wide(&pipe_sddl(user_sid));
    let mut descriptor = std::ptr::null_mut();
    // SAFETY: sddl is NUL-terminated; the descriptor is freed by the guard.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            std::ptr::null_mut(),
        )
    } == 0
    {
        return None;
    }
    let descriptor = LocalSecurityDescriptor(descriptor);
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    let name = wide(name);
    // FIRST_PIPE_INSTANCE: fails if anyone created this name before us (squatting).
    // One instance only, local clients only.
    // SAFETY: name is NUL-terminated and attributes outlive the call.
    let handle = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            protocol::MAX_PAYLOAD as u32,
            protocol::MAX_PAYLOAD as u32,
            0,
            &attributes,
        )
    };
    owned(handle)
}

/// Waits for the one client, at most [`CONNECT_TIMEOUT`] and only while Werkterm runs.
fn wait_for_client(server: &OwnedHandle, parent: &OwnedHandle) -> Option<()> {
    let connected = event().ok()?;
    // SAFETY: an all-zero OVERLAPPED is valid; the event is set below.
    let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
    overlapped.hEvent = connected.as_raw_handle();
    // SAFETY: overlapped outlives the operation (completed or cancelled below).
    if unsafe { ConnectNamedPipe(server.as_raw_handle(), &mut overlapped) } != 0 {
        return Some(());
    }
    // SAFETY: reads the thread's last error right after the call.
    match unsafe { GetLastError() } {
        ERROR_PIPE_CONNECTED => return Some(()),
        ERROR_IO_PENDING => {}
        _ => return None,
    }
    let handles = [connected.as_raw_handle(), parent.as_raw_handle()];
    let timeout = CONNECT_TIMEOUT.as_millis() as u32;
    // SAFETY: both handles are valid.
    let woke = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, timeout) };
    let mut transferred = 0;
    // SAFETY: the operation belongs to overlapped; it is cancelled and awaited if still open.
    unsafe {
        if woke == WAIT_OBJECT_0 {
            return (GetOverlappedResult(server.as_raw_handle(), &overlapped, &mut transferred, 0)
                != 0)
                .then_some(());
        }
        CancelIoEx(server.as_raw_handle(), &overlapped);
        GetOverlappedResult(server.as_raw_handle(), &overlapped, &mut transferred, 1);
    }
    None
}

struct Console(Mutex<Option<HPCON>>);

impl Console {
    fn resize(&self, cols: u16, rows: u16) {
        let size = coord(cols, rows);
        if let Some(console) = *self.0.lock().unwrap_or_else(PoisonError::into_inner) {
            // SAFETY: console stays open while the lock is held.
            unsafe { ResizePseudoConsole(console, size) };
        }
    }

    fn close(&self) {
        let console = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(console) = console {
            // SAFETY: taken out of the slot, so it is closed exactly once.
            unsafe { ClosePseudoConsole(console) };
        }
    }
}

/// UTF-16 environment block (`key=value\0...\0`) for CreateProcessW.
fn environment_block() -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    let mut block = Vec::new();
    for (key, value) in werkterm_elevate::shell::shell_environment(std::env::vars_os()) {
        block.extend(key.encode_wide());
        block.push(u16::from(b'='));
        block.extend(value.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

/// `C:\...` instead of the `\\?\C:\...` form of canonical paths, for argv[0].
fn plain_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with(r"UNC\") => rest.to_owned(),
        _ => text.into_owned(),
    }
}

fn coord(cols: u16, rows: u16) -> COORD {
    let side = |value: u16| value.clamp(1, werkterm_elevate::launch::MAX_SIDE) as i16;
    COORD {
        X: side(cols),
        Y: side(rows),
    }
}

struct Shell {
    console: Console,
    process: OwnedHandle,
    input: File,
    output: File,
    pid: u32,
}

fn last_error() -> u32 {
    // SAFETY: reads the thread's last error.
    unsafe { GetLastError() }
}

fn anonymous_pipe() -> Result<(OwnedHandle, OwnedHandle), u32> {
    let (mut read, mut write) = (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: both out pointers are valid; the handles are owned right after.
    if unsafe { CreatePipe(&mut read, &mut write, std::ptr::null(), 0) } == 0 {
        return Err(last_error());
    }
    Ok((owned(read).ok_or(0_u32)?, owned(write).ok_or(0_u32)?))
}

struct AttributeList(Vec<u64>);

impl AttributeList {
    fn new() -> Result<Self, u32> {
        let mut size = 0;
        // SAFETY: size query with a null list.
        unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size) };
        let mut list = Self(vec![0; size.div_ceil(8)]);
        // SAFETY: the buffer has the requested size.
        if unsafe { InitializeProcThreadAttributeList(list.ptr(), 1, 0, &mut size) } == 0 {
            list.0.clear();
            return Err(last_error());
        }
        Ok(list)
    }

    fn ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.0.as_mut_ptr().cast()
    }
}

impl Drop for AttributeList {
    fn drop(&mut self) {
        if !self.0.is_empty() {
            // SAFETY: initialised in new().
            unsafe { DeleteProcThreadAttributeList(self.ptr()) };
        }
    }
}

impl Shell {
    /// Starts the shell suspended in a new pseudo console, puts it into the job, resumes it.
    /// Errors are Win32 codes for the `Failed` frame.
    fn spawn(spec: &LaunchSpec, job: &OwnedHandle) -> Result<Self, u32> {
        // Only allowlisted shells at their administrator-protected place, resolved here in
        // the elevated process (never a path from the command line).
        let program = trust::trusted_shell(&spec.shell).map_err(|error| match error {
            trust::TrustError::NotFound(_) => ERROR_FILE_NOT_FOUND,
            _ => ERROR_ACCESS_DENIED,
        })?;
        let program = plain_path(&program);
        // Start in System32, not in the user's folders: cmd searches the current folder
        // before PATH, so a planted ping.bat there would run elevated.
        let cwd = trust::KnownFolders::query()
            .map_err(|_| ERROR_PATH_NOT_FOUND)?
            .system;
        let (input_read, input_write) = anonymous_pipe()?;
        let (output_read, output_write) = anonymous_pipe()?;
        let mut console = 0;
        // SAFETY: valid pipe ends; the console duplicates them, ours are dropped below.
        let result = unsafe {
            CreatePseudoConsole(
                coord(spec.cols, spec.rows),
                input_read.as_raw_handle(),
                output_write.as_raw_handle(),
                CONPTY_FLAGS,
                &mut console,
            )
        };
        if result < 0 {
            return Err(result as u32);
        }
        let console = Console(Mutex::new(Some(console)));
        drop((input_read, output_write));

        let mut attributes = AttributeList::new()?;
        let hpc = console
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .unwrap_or(0);
        // SAFETY: the pseudo console attribute takes the HPCON value itself.
        if unsafe {
            UpdateProcThreadAttribute(
                attributes.ptr(),
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                hpc as *const std::ffi::c_void,
                std::mem::size_of::<HPCON>(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        } == 0
        {
            return Err(last_error());
        }
        // SAFETY: zeroed startup information is valid; fields are set below.
        let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
        startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        // Invalid std handles: the shell must use the pseudo console, never handles the
        // helper may have been started with.
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
        startup.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
        startup.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
        startup.lpAttributeList = attributes.ptr();

        let mut line = vec![program.clone()];
        line.extend(spec.shell.args(spec.osc7));
        let mut command_line = wide(&join_args(&line));
        let program = wide(&program);
        let cwd = wide(&cwd.to_string_lossy());
        // Explicit environment: the helper's (user profile incl. HKCU\Environment) without
        // the .NET profiler/startup-hook variables, so no user-chosen DLL loads elevated.
        let environment = environment_block();
        // SAFETY: zeroed process information is valid output storage.
        let mut info: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: all strings are NUL-terminated; command_line is mutable as required.
        let created = unsafe {
            CreateProcessW(
                program.as_ptr(),
                command_line.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED,
                environment.as_ptr().cast(),
                cwd.as_ptr(),
                &startup.StartupInfo,
                &mut info,
            )
        };
        if created == 0 {
            let error = last_error();
            console.close();
            return Err(error);
        }
        let process = owned(info.hProcess).ok_or(0_u32)?;
        let thread = owned(info.hThread).ok_or(0_u32)?;
        // SAFETY: job and process handles are valid.
        if unsafe { AssignProcessToJobObject(job.as_raw_handle(), process.as_raw_handle()) } == 0 {
            let error = last_error();
            // SAFETY: the suspended process never ran.
            unsafe { TerminateProcess(process.as_raw_handle(), 1) };
            console.close();
            return Err(error);
        }
        // SAFETY: thread is the primary thread of the suspended process.
        unsafe { ResumeThread(thread.as_raw_handle()) };
        Ok(Self {
            console,
            process,
            input: File::from(input_write),
            output: File::from(output_read),
            pid: info.dwProcessId,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipe_dacl_names_only_the_user() {
        let sddl = pipe_sddl("S-1-5-21-1-2-3-1001");
        assert_eq!(
            sddl,
            "D:P(A;;0x12019b;;;S-1-5-21-1-2-3-1001)S:(ML;;NWNR;;;ME)"
        );
        for group in ["WD", "AU", "BA", "AN", "BU"] {
            assert!(!sddl.contains(&format!(";;;{group})")), "{group}");
        }
        // FILE_APPEND_DATA (0x4) would allow creating pipe instances.
        assert_eq!(CLIENT_RIGHTS & 0x4, 0);
        assert_eq!(CLIENT_RIGHTS & 0x000c_0000, 0, "no WRITE_DAC/WRITE_OWNER");
        assert_eq!(
            CLIENT_RIGHTS & werkterm_elevate::pipe::CLIENT_ACCESS_MAPPED,
            werkterm_elevate::pipe::CLIENT_ACCESS_MAPPED
        );
    }

    #[test]
    fn reads_the_current_user_sid() {
        let sid = current_user_sid().unwrap();
        assert!(sid.starts_with("S-1-5-"), "{sid}");
    }
}
