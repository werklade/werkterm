//! Overlapped named-pipe I/O shared by Werkterm (client) and the helper (server).
//!
//! A synchronous pipe handle serialises all I/O on it, so a blocking read would also block
//! every write. Both ends therefore open the pipe with `FILE_FLAG_OVERLAPPED`; each read or
//! write waits for its own event and for the pipe's stop event, so [`Pipe::shutdown`] ends a
//! pending read at once.

use crate::protocol::{Decoder, MAX_PAYLOAD, Message};
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_NO_DATA,
    ERROR_PIPE_BUSY, ERROR_PIPE_NOT_CONNECTED, GENERIC_READ, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
    WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_WRITE_DATA, OPEN_EXISTING, ReadFile,
    SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{
    GetNamedPipeClientProcessId, GetNamedPipeServerProcessId, PeekNamedPipe,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};

/// Access the client asks for: read plus `FILE_WRITE_DATA`. Not `GENERIC_WRITE`, which would
/// include `FILE_APPEND_DATA` (= `FILE_CREATE_PIPE_INSTANCE`); the helper's DACL does not
/// grant that.
pub const CLIENT_ACCESS: u32 = GENERIC_READ | FILE_WRITE_DATA;
/// [`CLIENT_ACCESS`] after generic mapping: FILE_GENERIC_READ | FILE_WRITE_DATA.
pub const CLIENT_ACCESS_MAPPED: u32 = 0x0012_0089 | FILE_WRITE_DATA;

/// Fresh bytes from the system CSPRNG (`BCryptGenRandom`).
pub fn random_bytes<const N: usize>() -> io::Result<[u8; N]> {
    let mut bytes = [0_u8; N];
    let len = u32::try_from(N).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    // SAFETY: bytes is writable for N bytes; no algorithm handle with the system RNG flag.
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            len,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status != 0 {
        return Err(io::Error::other(format!(
            "BCryptGenRandom failed: 0x{status:08x}"
        )));
    }
    Ok(bytes)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Why a client could not open the pipe.
#[derive(Debug)]
pub enum OpenError {
    /// No pipe with this name (yet).
    NotFound,
    /// The DACL does not allow this user, e.g. the helper runs under another account.
    AccessDenied,
    /// The only instance is already connected to someone else.
    Busy,
    Other(io::Error),
}

/// Opens the client end once (no retry, no waiting). Identification-level impersonation
/// only: the server learns who connects but cannot act as the client.
pub fn open_client(name: &str) -> Result<OwnedHandle, OpenError> {
    let name = wide(name);
    // SAFETY: name is NUL-terminated; no security attributes or template.
    let handle = unsafe {
        CreateFileW(
            name.as_ptr(),
            CLIENT_ACCESS,
            0,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        let error = io::Error::last_os_error();
        return Err(match error.raw_os_error().map(|code| code as u32) {
            Some(ERROR_FILE_NOT_FOUND) => OpenError::NotFound,
            Some(ERROR_ACCESS_DENIED) => OpenError::AccessDenied,
            Some(ERROR_PIPE_BUSY) => OpenError::Busy,
            _ => OpenError::Other(error),
        });
    }
    // SAFETY: CreateFileW returned a valid handle that nobody else owns.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// Process id of the server of a connected client handle.
pub fn server_pid(handle: &impl AsRawHandle) -> io::Result<u32> {
    let mut pid = 0;
    // SAFETY: the borrowed handle is a valid pipe handle.
    if unsafe { GetNamedPipeServerProcessId(handle.as_raw_handle(), &mut pid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(pid)
}

/// Process id of the client of a connected server handle.
pub fn client_pid(handle: &impl AsRawHandle) -> io::Result<u32> {
    let mut pid = 0;
    // SAFETY: the borrowed handle is a valid pipe handle.
    if unsafe { GetNamedPipeClientProcessId(handle.as_raw_handle(), &mut pid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(pid)
}

/// Manual-reset event, initially not signalled.
pub fn event() -> io::Result<OwnedHandle> {
    // SAFETY: no name, default security.
    let handle = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: CreateEventW returned a valid handle that nobody else owns.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn timeout_ms(timeout: Option<Duration>) -> u32 {
    timeout.map_or(INFINITE, |timeout| {
        u32::try_from(timeout.as_millis())
            .unwrap_or(INFINITE - 1)
            .min(INFINITE - 1)
    })
}

/// One connected pipe end (overlapped handle).
pub struct Pipe {
    handle: OwnedHandle,
    stop: OwnedHandle,
    read_event: Mutex<OwnedHandle>,
    write_event: Mutex<OwnedHandle>,
    /// Reused by `receive` (one 64 KiB buffer per pipe instead of one per call).
    receive_buffer: Mutex<Vec<u8>>,
}

impl AsRawHandle for Pipe {
    fn as_raw_handle(&self) -> RawHandle {
        self.handle.as_raw_handle()
    }
}

impl Pipe {
    /// Wraps a connected handle that was opened or created with `FILE_FLAG_OVERLAPPED`.
    pub fn new(handle: OwnedHandle) -> io::Result<Self> {
        Ok(Self {
            handle,
            stop: event()?,
            read_event: Mutex::new(event()?),
            write_event: Mutex::new(event()?),
            receive_buffer: Mutex::new(Vec::new()),
        })
    }

    pub fn raw(&self) -> RawHandle {
        self.handle.as_raw_handle()
    }

    /// Ends pending and future reads and writes with an error. The handle itself is closed
    /// when the last owner drops the pipe.
    pub fn shutdown(&self) {
        // SAFETY: stop is a valid event handle.
        unsafe { SetEvent(self.stop.as_raw_handle()) };
    }

    fn stopped(&self) -> bool {
        // SAFETY: stop is a valid event handle.
        unsafe { WaitForSingleObject(self.stop.as_raw_handle(), 0) == WAIT_OBJECT_0 }
    }

    /// Waits for a started overlapped operation; cancels it on stop or timeout and waits for
    /// the cancellation, so `overlapped` and the buffer are never used after returning.
    fn complete(
        &self,
        started: bool,
        overlapped: &mut OVERLAPPED,
        timeout: Option<Duration>,
    ) -> io::Result<usize> {
        if !started {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                return Err(error);
            }
        }
        let handles = [overlapped.hEvent, self.stop.as_raw_handle()];
        // SAFETY: both handles are valid events.
        let wait = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, timeout_ms(timeout)) };
        let mut transferred = 0;
        if wait == WAIT_OBJECT_0 {
            // SAFETY: the operation has completed; overlapped belongs to it.
            if unsafe { GetOverlappedResult(self.raw(), overlapped, &mut transferred, 0) } == 0 {
                return Err(io::Error::last_os_error());
            }
            return Ok(transferred as usize);
        }
        // SAFETY: cancel only this operation, then wait until the system no longer uses it.
        unsafe {
            CancelIoEx(self.raw(), overlapped);
            if GetOverlappedResult(self.raw(), overlapped, &mut transferred, 1) != 0 {
                // Completed before the cancellation took effect.
                return Ok(transferred as usize);
            }
        }
        Err(if wait == WAIT_TIMEOUT {
            io::Error::from(io::ErrorKind::TimedOut)
        } else {
            io::Error::new(io::ErrorKind::Interrupted, "pipe shut down")
        })
    }

    /// True once the other side closed the pipe (or after [`Pipe::shutdown`]). Does not read.
    pub fn peer_closed(&self) -> bool {
        if self.stopped() {
            return true;
        }
        let mut available = 0;
        // SAFETY: valid pipe handle; no buffer, only the byte count is queried.
        let ok = unsafe {
            PeekNamedPipe(
                self.raw(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                &mut available,
                std::ptr::null_mut(),
            )
        };
        ok == 0
            && [ERROR_BROKEN_PIPE, ERROR_PIPE_NOT_CONNECTED, ERROR_NO_DATA]
                .map(|code| Some(code as i32))
                .contains(&io::Error::last_os_error().raw_os_error())
    }

    /// Reads up to `buffer.len()` bytes; `Ok(0)` when the other side closed the pipe.
    pub fn read(&self, buffer: &mut [u8], timeout: Option<Duration>) -> io::Result<usize> {
        if self.stopped() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "pipe shut down"));
        }
        let event = self
            .read_event
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        // SAFETY: an all-zero OVERLAPPED is valid; the event is set below.
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = event.as_raw_handle();
        let len = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        // SAFETY: buffer stays borrowed until `complete` has finished the operation.
        let started = unsafe {
            ReadFile(
                self.raw(),
                buffer.as_mut_ptr(),
                len,
                std::ptr::null_mut(),
                &mut overlapped,
            )
        } != 0;
        match self.complete(started, &mut overlapped, timeout) {
            Err(error)
                if [ERROR_BROKEN_PIPE, ERROR_PIPE_NOT_CONNECTED, ERROR_NO_DATA]
                    .map(|code| Some(code as i32))
                    .contains(&error.raw_os_error()) =>
            {
                Ok(0)
            }
            result => result,
        }
    }

    /// Writes all bytes (several frames may be passed at once; they stay together).
    pub fn write_all(&self, mut data: &[u8], timeout: Option<Duration>) -> io::Result<()> {
        let deadline = timeout.map(|timeout| Instant::now() + timeout);
        let event = self
            .write_event
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        while !data.is_empty() {
            if self.stopped() {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "pipe shut down"));
            }
            // SAFETY: an all-zero OVERLAPPED is valid; the event is set below.
            let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
            overlapped.hEvent = event.as_raw_handle();
            let len = u32::try_from(data.len()).unwrap_or(u32::MAX);
            // SAFETY: data stays borrowed until `complete` has finished the operation.
            let started = unsafe {
                WriteFile(
                    self.raw(),
                    data.as_ptr(),
                    len,
                    std::ptr::null_mut(),
                    &mut overlapped,
                )
            } != 0;
            let remaining = deadline.map(|end| end.saturating_duration_since(Instant::now()));
            let written = self.complete(started, &mut overlapped, remaining)?;
            if written == 0 {
                return Err(io::Error::from(io::ErrorKind::WriteZero));
            }
            data = &data[written..];
        }
        Ok(())
    }

    /// Encodes and writes one frame.
    pub fn send(&self, message: &Message, timeout: Option<Duration>) -> io::Result<()> {
        let frame = crate::protocol::encode(message).map_err(io::Error::other)?;
        self.write_all(&frame, timeout)
    }

    /// Reads until `decoder` yields one message. `Ok(None)` when the pipe closed first.
    pub fn receive(
        &self,
        decoder: &mut Decoder,
        timeout: Option<Duration>,
    ) -> io::Result<Option<Message>> {
        let deadline = timeout.map(|timeout| Instant::now() + timeout);
        let mut buffer = self
            .receive_buffer
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        buffer.resize(MAX_PAYLOAD, 0);
        loop {
            if let Some(message) = decoder.next_message().map_err(io::Error::other)? {
                return Ok(Some(message));
            }
            let remaining = deadline.map(|end| end.saturating_duration_since(Instant::now()));
            if remaining.is_some_and(|left| left.is_zero()) {
                return Err(io::Error::from(io::ErrorKind::TimedOut));
            }
            match self.read(&mut buffer, remaining)? {
                0 => return Ok(None),
                count => decoder.push(&buffer[..count]),
            }
        }
    }
}

/// Why [`connect`] failed.
#[derive(Debug)]
pub enum ConnectError {
    /// The helper ended before the shell ran (its exit code, if already known).
    HelperEnded(Option<u32>),
    /// The pipe DACL does not admit this user: the helper runs under another account.
    AccessDenied,
    /// The pipe is served by another process or already taken: never send the token there.
    Untrusted,
    /// Neither a pipe nor an answer within the time limit.
    TimedOut,
    /// The helper could not start the shell (Win32 error code).
    ShellFailed(u32),
    Io(io::Error),
}

/// A pipe whose server is the expected helper and whose shell runs.
pub struct Connected {
    pub pipe: Pipe,
    /// May already hold output that arrived together with `Ready`.
    pub decoder: Decoder,
    pub shell_pid: u32,
}

/// Client side of the handshake: open the pipe (waiting while the helper starts), check that
/// its server is `helper_pid` before sending anything, send the token, wait for `Ready`.
/// `helper_exit` reports the helper's exit code once it has ended. The caller must keep a
/// handle to the helper process open, so its PID cannot be reused meanwhile.
pub fn connect(
    name: &str,
    helper_pid: u32,
    token: &[u8; crate::protocol::TOKEN_LEN],
    timeout: Duration,
    helper_exit: &dyn Fn() -> Option<u32>,
) -> Result<Connected, ConnectError> {
    let deadline = Instant::now() + timeout;
    let ended = || {
        // The exit code may lag a moment behind the closed pipe.
        let until = Instant::now() + Duration::from_secs(1);
        loop {
            if let Some(code) = helper_exit() {
                return ConnectError::HelperEnded(Some(code));
            }
            if Instant::now() >= until {
                return ConnectError::HelperEnded(None);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let handle = loop {
        match open_client(name) {
            Ok(handle) => break handle,
            Err(OpenError::NotFound) => {
                if let Some(code) = helper_exit() {
                    return Err(ConnectError::HelperEnded(Some(code)));
                }
                if Instant::now() >= deadline {
                    return Err(ConnectError::TimedOut);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(OpenError::AccessDenied) => return Err(ConnectError::AccessDenied),
            Err(OpenError::Busy) => return Err(ConnectError::Untrusted),
            Err(OpenError::Other(error)) => return Err(ConnectError::Io(error)),
        }
    };
    if server_pid(&handle).map_err(ConnectError::Io)? != helper_pid {
        return Err(ConnectError::Untrusted);
    }
    let pipe = Pipe::new(handle).map_err(ConnectError::Io)?;
    let remaining = || deadline.saturating_duration_since(Instant::now());
    let timed = |error: io::Error| {
        if error.kind() == io::ErrorKind::TimedOut {
            ConnectError::TimedOut
        } else {
            ConnectError::Io(error)
        }
    };
    if let Err(error) = pipe.send(&Message::Hello { token: *token }, Some(remaining())) {
        return Err(if error.kind() == io::ErrorKind::BrokenPipe {
            ended()
        } else {
            timed(error)
        });
    }
    let mut decoder = Decoder::new(crate::protocol::Peer::Helper);
    match pipe
        .receive(&mut decoder, Some(remaining()))
        .map_err(timed)?
    {
        Some(Message::Ready { pid }) => Ok(Connected {
            pipe,
            decoder,
            shell_pid: pid,
        }),
        Some(Message::Failed { error }) => Err(ConnectError::ShellFailed(error)),
        Some(_) => Err(ConnectError::Untrusted),
        None => Err(ended()),
    }
}
