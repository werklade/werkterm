use super::{
    PHASE,
    discovery::{FolderItem, MAX_ENTRIES, ReadError, Remote, RemoteWrite, SudoStatus},
    error,
    exec::{
        ExecChannel, ExecOutput, PasswordSource, SessionChannel, collect, exec_capped,
        exec_with_stdin, negotiate_sudo, sudo_command,
    },
    parse::validate_remote_path,
    write::{
        FileEntry, FileKind, FileMeta, NewEntry, PERMISSION_BITS, WriteError, check_parents,
        validate_inspect_path, validate_write_file, validate_write_mode,
    },
};
use crate::{
    npm::transport::SshTransport,
    ssh::{
        quote, reply,
        sudo::{SEARCH, allowed_server},
    },
};
use russh_sftp::{
    client::{RawSftpSession, error::Error},
    protocol::{FileAttributes, Name, OpenFlags, Packet, StatusCode},
};
use std::{
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::time::{Instant, timeout, timeout_at};
use zeroize::Zeroizing;

const LSETSTAT: &str = "lsetstat@openssh.com";
const CLEANUP_BUDGET: Duration = Duration::from_secs(5);

struct SftpConnection {
    raw: RawSftpSession,
    extensions: HashMap<String, String>,
}

impl SftpConnection {
    async fn init(raw: RawSftpSession) -> Result<Self, Error> {
        let version = raw.init().await?;
        Ok(Self {
            raw,
            extensions: version.extensions,
        })
    }
}

#[derive(Default)]
pub(super) struct Sftp {
    normal: Option<SftpConnection>,
    elevated: Option<(SftpConnection, SudoStatus)>,
}

pub(super) struct SshRemote<'a> {
    pub transport: &'a SshTransport,
    pub sftp: &'a mut Sftp,
}

impl SshRemote<'_> {
    async fn session(&self) -> Result<SessionChannel, SudoStatus> {
        tokio::time::timeout(PHASE, self.transport.open_session())
            .await
            .map_err(|_| SudoStatus::Failed)?
            .map(SessionChannel::new)
            .map_err(|_| SudoStatus::Failed)
    }

    async fn with_sftp<T>(
        &mut self,
        elevated: bool,
        operation: impl AsyncFnOnce(&RawSftpSession) -> Result<T, ReadError>,
    ) -> Result<T, ReadError> {
        let deadline = Instant::now() + PHASE;
        self.with_sftp_result(
            elevated,
            async |connection| {
                timeout_at(deadline, operation(&connection.raw))
                    .await
                    .unwrap_or(Err(ReadError::Other))
            },
            |result| {
                keeps_sftp_session(result)
                    && !(elevated && matches!(result, Err(ReadError::Denied)))
            },
        )
        .await
    }

    async fn check_write_parents(
        &mut self,
        path: &str,
        elevated: bool,
        allowed_uids: &[u32],
    ) -> Result<(), WriteError> {
        if elevated && self.sftp.elevated.is_none() {
            return Err(WriteError::Failed(error("SUDO_FAILED")));
        }
        timeout(PHASE, check_parents(self, path, elevated, allowed_uids))
            .await
            .unwrap_or_else(|_| Err(WriteError::failed()))
    }

    async fn with_write_sftp(
        &mut self,
        elevated: bool,
        operation: impl AsyncFnOnce(&SftpConnection, &WriteSession) -> Result<(), WriteError>,
    ) -> Result<(), WriteError> {
        let session = WriteSession {
            elevated,
            reset: AtomicBool::new(false),
        };
        self.with_sftp_result(
            elevated,
            async |connection| operation(connection, &session).await,
            |_| !session.reset.load(Ordering::Relaxed),
        )
        .await
    }

    async fn with_sftp_result<T, E: From<ReadError>>(
        &mut self,
        elevated: bool,
        operation: impl AsyncFnOnce(&SftpConnection) -> Result<T, E>,
        keep_session: impl FnOnce(&Result<T, E>) -> bool,
    ) -> Result<T, E> {
        let (connection, status) = if elevated {
            let (connection, status) = self.sftp.elevated.take().ok_or(ReadError::Denied)?;
            (connection, Some(status))
        } else {
            let connection = match self.sftp.normal.take() {
                Some(connection) => connection,
                None => timeout(PHASE, open_sftp(self.transport))
                    .await
                    .map_err(|_| ReadError::Other)?
                    .map_err(|_| ReadError::Other)?,
            };
            (connection, None)
        };
        // Keep ownership outside the cache until the request and its cleanup finish.
        let result = operation(&connection).await;
        if keep_session(&result) {
            if let Some(status) = status {
                self.sftp.elevated = Some((connection, status));
            } else {
                self.sftp.normal = Some(connection);
            }
        }
        result
    }
}

impl Remote for SshRemote<'_> {
    async fn exec(&mut self, command: &str) -> Result<ExecOutput, String> {
        tokio::time::timeout(PHASE, async {
            let mut channel = SessionChannel::new(self.transport.open_session().await?);
            exec_capped(&mut channel, command, PHASE).await
        })
        .await
        .map_err(|_| error("SERVER_CERTS_TIMEOUT"))?
    }

    async fn exec_with_stdin(
        &mut self,
        command: &str,
        stdin: &[u8],
        password: Option<&PasswordSource<'_>>,
        stdout_limit: usize,
    ) -> Result<ExecOutput, String> {
        let mut channel = self
            .session()
            .await
            .map_err(|_| error("SERVER_CERTS_EXEC_FAILED"))?;
        exec_with_stdin(&mut channel, command, stdin, password, stdout_limit, PHASE).await
    }

    async fn elevated_dump(
        &mut self,
        action: &str,
        get_password: &PasswordSource<'_>,
    ) -> Result<(SudoStatus, ExecOutput), SudoStatus> {
        let mut channel = self.session().await?;
        let (status, buffered) =
            negotiate_sudo(&mut channel, &sudo_command(action), get_password, PHASE).await?;
        let output = tokio::time::timeout(PHASE, collect(&mut channel, buffered))
            .await
            .map_err(|_| SudoStatus::Failed)?
            .map_err(|_| SudoStatus::Failed)?;
        let _ = tokio::time::timeout(PHASE, channel.close()).await;
        Ok((status, output))
    }

    async fn enable_sftp(
        &mut self,
        get_password: &PasswordSource<'_>,
    ) -> Result<SudoStatus, SudoStatus> {
        if let Some((_, status)) = &self.sftp.elevated {
            return Ok(*status);
        }
        let output = self.exec(SEARCH).await.map_err(|_| SudoStatus::Failed)?;
        let path = std::str::from_utf8(&output.stdout)
            .map_err(|_| SudoStatus::Failed)?
            .trim();
        if output.exit != Some(0) || !allowed_server(path) {
            return Err(SudoStatus::Failed);
        }
        let command = sudo_command(&format!("exec {}", quote(path)));
        let mut channel = self.session().await?;
        let (status, _) = negotiate_sudo(&mut channel, &command, get_password, PHASE).await?;
        let raw = tokio::time::timeout(PHASE, init_sftp(channel))
            .await
            .map_err(|_| SudoStatus::Failed)?
            .map_err(|_| SudoStatus::Failed)?;
        self.sftp.elevated = Some((raw, status));
        Ok(status)
    }

    async fn read_file(
        &mut self,
        path: &str,
        max_bytes: usize,
        elevated: bool,
    ) -> Result<Vec<u8>, ReadError> {
        self.with_sftp(elevated, async |raw| {
            let attrs = raw.stat(path).await.map_err(read_error)?.attrs;
            check_file(&attrs, max_bytes)?;
            let handle = raw
                .open(path, OpenFlags::READ, Default::default())
                .await
                .map_err(read_error)?
                .handle;
            let result = read_file(raw, &handle, max_bytes).await;
            raw.close(handle).await.map_err(read_error)?;
            result.map(|mut bytes| std::mem::take(&mut *bytes))
        })
        .await
    }

    async fn list_dir(&mut self, path: &str, elevated: bool) -> Result<Vec<FolderItem>, ReadError> {
        self.with_sftp(elevated, async |raw| list_dir(raw, path).await)
            .await
    }

    async fn read_link(&mut self, path: &str, elevated: bool) -> Result<String, ReadError> {
        self.with_sftp(elevated, async |raw| link_reply(raw.readlink(path).await))
            .await
    }
}

pub(super) fn keeps_sftp_session<T>(result: &Result<T, ReadError>) -> bool {
    !matches!(result, Err(ReadError::Other))
}

pub(super) fn link_reply(reply: Result<Name, Error>) -> Result<String, ReadError> {
    let mut names = reply.map_err(read_error)?.files;
    match names.pop() {
        Some(entry) if names.is_empty() => Ok(entry.filename),
        _ => Err(ReadError::InvalidReply),
    }
}

async fn open_sftp(transport: &SshTransport) -> Result<SftpConnection, ()> {
    let mut guard = SessionChannel::new(transport.open_session().await.map_err(|_| ())?);
    let channel = guard.channel();
    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(|_| ())?;
    reply(channel).await.map_err(|_| ())?;
    init_sftp(guard).await
}

async fn init_sftp(channel: SessionChannel) -> Result<SftpConnection, ()> {
    // russh's default channel stream reads Data and discards ExtendedData.
    let raw = RawSftpSession::new(channel.into_channel().into_stream());
    SftpConnection::init(raw).await.map_err(|_| ())
}

fn status(error: &Error, code: StatusCode) -> bool {
    matches!(error, Error::Status(status) if status.status_code == code)
}

fn read_error(error: Error) -> ReadError {
    match error {
        Error::Status(reply) => match reply.status_code {
            StatusCode::NoSuchFile => ReadError::NotFound,
            StatusCode::PermissionDenied => ReadError::Denied,
            StatusCode::NoConnection | StatusCode::ConnectionLost => ReadError::Other,
            _ => ReadError::InvalidReply,
        },
        Error::UnexpectedPacket | Error::Limited(_) => ReadError::InvalidReply,
        Error::IO(_) | Error::Timeout | Error::UnexpectedBehavior(_) => ReadError::Other,
    }
}

fn check_file(attrs: &russh_sftp::protocol::FileAttributes, max: usize) -> Result<(), ReadError> {
    if attrs.size.is_some_and(|size| size > max as u64) {
        return Err(ReadError::TooLarge);
    }
    if attrs.permissions.is_some() && !attrs.file_type().is_file() {
        return Err(ReadError::InvalidReply);
    }
    Ok(())
}

async fn read_file(
    raw: &RawSftpSession,
    handle: &str,
    max: usize,
) -> Result<Zeroizing<Vec<u8>>, ReadError> {
    let attrs = raw.fstat(handle).await.map_err(read_error)?.attrs;
    check_file(&attrs, max)?;
    // Reserve the entire cap once so a growing file cannot leave unwiped copies
    // of private key bytes in freed allocations.
    let mut bytes = Zeroizing::new(Vec::with_capacity(max));
    loop {
        let chunk = match raw
            .read(
                handle,
                bytes.len() as u64,
                ((max - bytes.len() + 1).min(32 * 1024)) as u32,
            )
            .await
        {
            Ok(data) => Zeroizing::new(data.data),
            Err(error) if status(&error, StatusCode::Eof) => {
                return Ok(bytes);
            }
            Err(error) => return Err(read_error(error)),
        };
        if chunk.is_empty() {
            return Err(ReadError::InvalidReply);
        }
        if chunk.len() > max - bytes.len() {
            return Err(ReadError::TooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
}

async fn list_dir(raw: &RawSftpSession, path: &str) -> Result<Vec<FolderItem>, ReadError> {
    list_entries(raw, path, false, |entry| match entry.meta.kind {
        FileKind::Dir | FileKind::Link => Some(FolderItem {
            name: entry.name,
            symlink: entry.meta.kind == FileKind::Link,
        }),
        _ => None,
    })
    .await
}

async fn list_entries<T>(
    raw: &RawSftpSession,
    path: &str,
    reject_variables: bool,
    map: impl Fn(FileEntry) -> Option<T>,
) -> Result<Vec<T>, ReadError> {
    let handle = raw.opendir(path).await.map_err(read_error)?.handle;
    let result = read_entries(raw, path, &handle, reject_variables, map).await;
    raw.close(handle).await.map_err(read_error)?;
    result
}

async fn read_entries<T>(
    raw: &RawSftpSession,
    path: &str,
    handle: &str,
    reject_variables: bool,
    map: impl Fn(FileEntry) -> Option<T>,
) -> Result<Vec<T>, ReadError> {
    let mut names = Vec::new();
    let mut read = 0;
    loop {
        let entries = match raw.readdir(handle).await {
            Ok(batch) if !batch.files.is_empty() => batch.files,
            Ok(_) => return Err(ReadError::InvalidReply),
            Err(error) if status(&error, StatusCode::Eof) => return Ok(names),
            Err(error) => return Err(read_error(error)),
        };
        for entry in entries {
            let name = entry.filename;
            if matches!(name.as_str(), "." | "..") {
                continue;
            }
            read += 1;
            if read > MAX_ENTRIES {
                return Err(ReadError::TooLarge);
            }
            let Some(child) = entry_path(path, &name) else {
                continue;
            };
            if reject_variables && child.contains("${") {
                continue;
            }
            let attrs = if entry.attrs.permissions.is_none() {
                match raw.lstat(child).await {
                    Ok(reply) => reply.attrs,
                    Err(error) if status(&error, StatusCode::NoSuchFile) => continue,
                    Err(error) => return Err(read_error(error)),
                }
            } else {
                entry.attrs
            };
            names.extend(map(FileEntry {
                name,
                meta: file_meta(attrs),
            }));
        }
    }
}

pub(super) fn entry_path(path: &str, name: &str) -> Option<String> {
    if name.is_empty() || name.contains('/') || matches!(name, "." | "..") {
        return None;
    }
    validate_remote_path(&format!("{}/{name}", path.trim_end_matches('/'))).ok()
}

fn file_meta(attrs: FileAttributes) -> FileMeta {
    let permissions = attrs.permissions.unwrap_or_default();
    // POSIX file types are values of the type field, not independent bits.
    let kind = match permissions & 0o170000 {
        0o100000 => FileKind::File,
        0o040000 => FileKind::Dir,
        0o120000 => FileKind::Link,
        _ => FileKind::Other,
    };
    FileMeta {
        kind,
        mode: permissions & PERMISSION_BITS,
        uid: attrs.uid,
        gid: attrs.gid,
        size: attrs.size.unwrap_or_default(),
    }
}

pub(super) fn write_status(status: StatusCode) -> WriteError {
    match status {
        StatusCode::NoSuchFile => WriteError::NotFound,
        StatusCode::PermissionDenied => WriteError::Denied,
        _ => WriteError::failed(),
    }
}

fn resets_write_session(error: &Error, elevated: bool) -> bool {
    match error {
        Error::Status(reply) => match reply.status_code {
            StatusCode::NoConnection | StatusCode::ConnectionLost => true,
            StatusCode::PermissionDenied => elevated,
            _ => false,
        },
        Error::IO(_) | Error::Timeout | Error::UnexpectedBehavior(_) => true,
        Error::UnexpectedPacket | Error::Limited(_) => false,
    }
}

struct WriteSession {
    elevated: bool,
    reset: AtomicBool,
}

impl WriteSession {
    fn error(&self, error: Error) -> WriteError {
        if resets_write_session(&error, self.elevated) {
            self.reset.store(true, Ordering::Relaxed);
        }
        match error {
            Error::Status(reply) => write_status(reply.status_code),
            _ => WriteError::failed(),
        }
    }

    async fn require_missing(&self, raw: &RawSftpSession, path: &str) -> Result<(), WriteError> {
        match raw.lstat(path).await {
            Ok(_) => Err(WriteError::Exists),
            Err(error) if status(&error, StatusCode::NoSuchFile) => Ok(()),
            Err(error) => Err(self.error(error)),
        }
    }

    async fn bounded<T>(
        &self,
        budget: Duration,
        operation: impl Future<Output = Result<T, WriteError>>,
    ) -> Result<T, WriteError> {
        match timeout(budget, operation).await {
            Ok(result) => result,
            Err(_) => {
                self.reset.store(true, Ordering::Relaxed);
                Err(WriteError::failed())
            }
        }
    }

    async fn create<T>(
        &self,
        raw: &RawSftpSession,
        path: &str,
        state: &mut Creation,
        request: impl Future<Output = Result<T, Error>>,
    ) -> Result<T, WriteError> {
        self.require_missing(raw, path).await?;
        *state = Creation::Pending;
        match request.await {
            Ok(reply) => {
                *state = Creation::Confirmed;
                Ok(reply)
            }
            Err(err) => {
                if matches!(&err, Error::Status(reply) if !matches!(
                    reply.status_code, StatusCode::NoConnection | StatusCode::ConnectionLost
                )) || matches!(&err, Error::Limited(_))
                {
                    *state = Creation::Absent;
                }
                Err(self.create_error(raw, path, err).await)
            }
        }
    }

    async fn create_error(&self, raw: &RawSftpSession, path: &str, error: Error) -> WriteError {
        // SFTP v3 reports collisions as Failure. Check for an entry to distinguish them.
        if status(&error, StatusCode::Failure) {
            match raw.lstat(path).await {
                Ok(_) => return WriteError::Exists,
                Err(probe_error) => {
                    self.error(probe_error);
                }
            }
        }
        self.error(error)
    }
}

fn mode_attrs(mode: u32) -> FileAttributes {
    FileAttributes {
        permissions: Some(mode & PERMISSION_BITS),
        ..Default::default()
    }
}

fn new_file_request() -> (OpenFlags, FileAttributes) {
    (
        OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE,
        mode_attrs(0o600),
    )
}

fn new_dir_attrs() -> FileAttributes {
    mode_attrs(0o700)
}

async fn apply_owner_mode<F: Future<Output = Result<(), WriteError>>>(
    entry: NewEntry,
    mut set: impl FnMut(FileAttributes) -> F,
) -> Result<(), WriteError> {
    if entry.uid.is_some() || entry.gid.is_some() {
        // SFTP v3 sends IDs as a pair. POSIX chown uses -1 to leave an ID alone.
        set(FileAttributes {
            uid: Some(entry.uid.unwrap_or(u32::MAX)),
            gid: Some(entry.gid.unwrap_or(u32::MAX)),
            ..Default::default()
        })
        .await?;
    }
    set(mode_attrs(entry.mode)).await
}

enum Creation {
    Absent,
    Pending,
    Confirmed,
}

async fn finish_create(
    session: &WriteSession,
    path: &str,
    state: Creation,
    result: Result<(), WriteError>,
    cleanup: impl Future<Output = Result<(), WriteError>>,
) -> Result<(), WriteError> {
    if result.is_ok() {
        return result;
    }
    match state {
        Creation::Absent => result,
        // Without an exclusive-create acknowledgement, removing the path could
        // delete an entry created by someone else.
        Creation::Pending => {
            session.reset.store(true, Ordering::Relaxed);
            Err(WriteError::incomplete(path))
        }
        Creation::Confirmed => {
            session
                .bounded(CLEANUP_BUDGET, cleanup)
                .await
                .map_err(|_| WriteError::incomplete(path))?;
            result
        }
    }
}

fn use_setstat(advertised: bool, extension_status: Option<StatusCode>) -> bool {
    !advertised
        || matches!(
            extension_status,
            Some(StatusCode::OpUnsupported | StatusCode::Failure)
        )
}

fn lsetstat_payload(path: &str, attrs: &FileAttributes) -> Result<Vec<u8>, WriteError> {
    russh_sftp::ser::to_bytes(&(path, attrs))
        .map(|bytes| bytes.to_vec())
        .map_err(|_| WriteError::failed())
}

async fn require_kind(
    raw: &RawSftpSession,
    session: &WriteSession,
    path: &str,
    expected: Option<FileKind>,
) -> Result<FileKind, WriteError> {
    let attrs = raw
        .lstat(path)
        .await
        .map_err(|error| session.error(error))?
        .attrs;
    let kind = file_meta(attrs).kind;
    if matches!(kind, FileKind::File | FileKind::Dir)
        && expected.is_none_or(|expected| kind == expected)
    {
        Ok(kind)
    } else {
        Err(WriteError::UnsafePath)
    }
}

async fn set_path_attrs(
    connection: &SftpConnection,
    session: &WriteSession,
    path: &str,
    attrs: FileAttributes,
    expected: Option<FileKind>,
) -> Result<(), WriteError> {
    let raw = &connection.raw;
    let advertised = connection.extensions.contains_key(LSETSTAT);
    let status = if advertised {
        let reply = raw
            .extended(LSETSTAT, lsetstat_payload(path, &attrs)?)
            .await;
        match reply {
            Ok(Packet::Status(reply)) => Some(reply),
            Ok(_) => return Err(WriteError::failed()),
            Err(Error::Status(reply)) => Some(reply),
            Err(error) => return Err(session.error(error)),
        }
    } else {
        None
    };
    if use_setstat(advertised, status.as_ref().map(|reply| reply.status_code)) {
        let kind = require_kind(raw, session, path, expected).await?;
        raw.setstat(path, attrs)
            .await
            .map_err(|error| session.error(error))?;
        require_kind(raw, session, path, Some(kind)).await?;
    } else if let Some(reply) = status
        && reply.status_code != StatusCode::Ok
    {
        return Err(session.error(Error::Status(reply)));
    }
    Ok(())
}

async fn mkdir_exclusive(
    connection: &SftpConnection,
    session: &WriteSession,
    path: &str,
    entry: NewEntry,
) -> Result<(), WriteError> {
    let raw = &connection.raw;
    let mut state = Creation::Absent;
    let result = session
        .bounded(PHASE, async {
            session
                .create(raw, path, &mut state, raw.mkdir(path, new_dir_attrs()))
                .await?;
            require_kind(raw, session, path, Some(FileKind::Dir)).await?;
            apply_owner_mode(entry, |attrs| async move {
                set_path_attrs(connection, session, path, attrs, Some(FileKind::Dir)).await
            })
            .await
        })
        .await;
    finish_create(session, path, state, result, async {
        raw.rmdir(path)
            .await
            .map_err(|error| session.error(error))?;
        Ok(())
    })
    .await
}

async fn write_new_file(
    raw: &RawSftpSession,
    session: &WriteSession,
    path: &str,
    bytes: &[u8],
    entry: NewEntry,
) -> Result<(), WriteError> {
    let mut state = Creation::Absent;
    let mut handle = None;
    let result = session
        .bounded(PHASE, async {
            let (flags, attrs) = new_file_request();
            let opened = session
                .create(raw, path, &mut state, raw.open(path, flags, attrs))
                .await?;
            let file = handle.insert(opened.handle);
            let chunk_size = 32 * 1024;
            for (index, chunk) in bytes.chunks(chunk_size).enumerate() {
                raw.write(file.as_str(), (index * chunk_size) as u64, chunk.to_vec())
                    .await
                    .map_err(|error| session.error(error))?;
            }
            let file = file.as_str();
            apply_owner_mode(entry, |attrs| async move {
                raw.fsetstat(file, attrs)
                    .await
                    .map_err(|error| session.error(error))?;
                Ok(())
            })
            .await?;
            raw.close(file)
                .await
                .map_err(|error| session.error(error))?;
            Ok(())
        })
        .await;
    finish_create(session, path, state, result, async {
        if let Some(handle) = handle {
            // Reserve most of the cleanup budget for removal, even if close stalls.
            let _ = session
                .bounded(Duration::from_secs(1), async {
                    raw.close(handle)
                        .await
                        .map_err(|error| session.error(error))?;
                    Ok(())
                })
                .await;
        }
        raw.remove(path)
            .await
            .map_err(|error| session.error(error))?;
        Ok(())
    })
    .await
}

impl RemoteWrite for SshRemote<'_> {
    async fn lstat(&mut self, path: &str, elevated: bool) -> Result<FileMeta, ReadError> {
        validate_inspect_path(path)?;
        self.with_sftp(elevated, async |raw| {
            let reply = raw.lstat(path).await.map_err(read_error)?;
            Ok(file_meta(reply.attrs))
        })
        .await
    }

    async fn list_files(
        &mut self,
        path: &str,
        elevated: bool,
    ) -> Result<Vec<FileEntry>, ReadError> {
        validate_inspect_path(path)?;
        self.with_sftp(elevated, async |raw| {
            list_entries(raw, path, true, |entry| {
                (entry.meta.kind != FileKind::Other).then_some(entry)
            })
            .await
        })
        .await
    }

    async fn mkdir_exclusive(
        &mut self,
        path: &str,
        entry: NewEntry,
        elevated: bool,
        allowed_uids: &[u32],
    ) -> Result<(), WriteError> {
        validate_write_mode(entry.mode)?;
        self.check_write_parents(path, elevated, allowed_uids)
            .await?;
        self.with_write_sftp(elevated, async |connection, session| {
            mkdir_exclusive(connection, session, path, entry).await
        })
        .await
    }

    async fn set_owner_mode(
        &mut self,
        path: &str,
        uid: Option<u32>,
        gid: Option<u32>,
        mode: u32,
        elevated: bool,
        allowed_uids: &[u32],
    ) -> Result<(), WriteError> {
        validate_write_mode(mode)?;
        self.check_write_parents(path, elevated, allowed_uids)
            .await?;
        self.with_write_sftp(elevated, async |connection, session| {
            session
                .bounded(
                    PHASE,
                    apply_owner_mode(NewEntry { uid, gid, mode }, |attrs| async move {
                        set_path_attrs(connection, session, path, attrs, None).await
                    }),
                )
                .await
        })
        .await
    }

    async fn remove_file(
        &mut self,
        path: &str,
        elevated: bool,
        allowed_uids: &[u32],
    ) -> Result<(), WriteError> {
        self.check_write_parents(path, elevated, allowed_uids)
            .await?;
        self.with_write_sftp(elevated, async |connection, session| {
            session
                .bounded(PHASE, async {
                    connection
                        .raw
                        .remove(path)
                        .await
                        .map_err(|error| session.error(error))?;
                    Ok(())
                })
                .await
        })
        .await
    }

    async fn remove_dir(
        &mut self,
        path: &str,
        elevated: bool,
        allowed_uids: &[u32],
    ) -> Result<(), WriteError> {
        self.check_write_parents(path, elevated, allowed_uids)
            .await?;
        self.with_write_sftp(elevated, async |connection, session| {
            session
                .bounded(PHASE, async {
                    connection
                        .raw
                        .rmdir(path)
                        .await
                        .map_err(|error| session.error(error))?;
                    Ok(())
                })
                .await
        })
        .await
    }

    async fn write_new_file(
        &mut self,
        path: &str,
        bytes: &[u8],
        entry: NewEntry,
        elevated: bool,
        allowed_uids: &[u32],
    ) -> Result<(), WriteError> {
        validate_write_file(path, bytes)?;
        validate_write_mode(entry.mode)?;
        self.check_write_parents(path, elevated, allowed_uids)
            .await?;
        self.with_write_sftp(elevated, async |connection, session| {
            write_new_file(&connection.raw, session, path, bytes, entry).await
        })
        .await
    }
}

#[cfg(test)]
mod write_tests {
    use super::*;
    use russh_sftp::protocol::Status;

    fn test_session() -> WriteSession {
        WriteSession {
            elevated: false,
            reset: AtomicBool::new(false),
        }
    }

    #[test]
    fn setstat_fallback_uses_extension_availability_and_status() {
        assert!(use_setstat(false, None));
        for code in [StatusCode::Failure, StatusCode::OpUnsupported] {
            assert!(use_setstat(true, Some(code)));
        }
        for code in [
            StatusCode::Ok,
            StatusCode::PermissionDenied,
            StatusCode::NoSuchFile,
        ] {
            assert!(!use_setstat(true, Some(code)));
        }
    }

    #[test]
    fn lsetstat_payload_encodes_path_and_attributes_in_wire_order() {
        let attrs = FileAttributes {
            uid: Some(21),
            gid: Some(42),
            permissions: Some(0o750),
            ..Default::default()
        };
        assert_eq!(
            lsetstat_payload("/a", &attrs).unwrap(),
            [
                0, 0, 0, 2, b'/', b'a', 0, 0, 0, 6, 0, 0, 0, 21, 0, 0, 0, 42, 0, 0, 1, 232,
            ]
        );
    }

    #[tokio::test]
    async fn create_timeout_preserves_cleanup_and_failed_cleanup_reports_path() {
        let session = test_session();
        let result = session
            .bounded(Duration::ZERO, std::future::pending())
            .await;
        assert!(session.reset.load(Ordering::Relaxed));
        let mut cleaned = false;
        let error = finish_create(&session, "/partial", Creation::Confirmed, result, async {
            cleaned = true;
            Err(WriteError::Denied)
        })
        .await
        .unwrap_err();
        assert!(cleaned);
        assert_eq!(error.code(), "SERVER_CERTS_WRITE_INCOMPLETE");
        assert_eq!(
            String::from(error),
            r#"SERVER_CERTS_WRITE_INCOMPLETE: {"args":{"path":"/partial"}}"#
        );
    }

    #[test]
    fn exclusive_create_requests_start_restrictive() {
        let (flags, attrs) = new_file_request();
        assert_eq!(
            flags.bits(),
            (OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE).bits()
        );
        assert_eq!(attrs.permissions, Some(0o600));
        assert_eq!(new_dir_attrs().permissions, Some(0o700));
        assert_eq!((attrs.uid, attrs.gid), (None, None));
    }

    #[tokio::test]
    async fn ownership_precedes_permissions_and_failure_triggers_cleanup() {
        let entry = NewEntry {
            uid: Some(21),
            gid: None,
            mode: 0o100750,
        };
        for owner_fails in [false, true] {
            let mut requests = Vec::new();
            let result = apply_owner_mode(entry, |attrs| {
                requests.push(attrs);
                std::future::ready(if owner_fails {
                    Err(WriteError::Denied)
                } else {
                    Ok(())
                })
            })
            .await;
            let mut cleaned = false;
            let result = finish_create(
                &test_session(),
                "/test",
                Creation::Confirmed,
                result,
                async {
                    cleaned = true;
                    Ok(())
                },
            )
            .await;

            assert_eq!(requests.len(), if owner_fails { 1 } else { 2 });
            let owner = &requests[0];
            assert_eq!(
                (owner.uid, owner.gid, owner.permissions),
                (Some(21), Some(u32::MAX), None)
            );
            assert_eq!((owner.size, owner.atime, owner.mtime), (None, None, None));
            assert_eq!(cleaned, owner_fails);
            if owner_fails {
                assert_eq!(result, Err(WriteError::Denied));
            } else {
                let mode = &requests[1];
                assert_eq!(
                    (mode.uid, mode.gid, mode.permissions),
                    (None, None, Some(0o750))
                );
                assert_eq!(result, Ok(()));
            }
        }
    }

    #[test]
    fn only_channel_failures_and_elevated_denial_reset_write_sessions() {
        for elevated in [false, true] {
            for (status_code, resets) in [
                (StatusCode::Failure, false),
                (StatusCode::NoSuchFile, false),
                (StatusCode::OpUnsupported, false),
                (StatusCode::PermissionDenied, elevated),
                (StatusCode::NoConnection, true),
                (StatusCode::ConnectionLost, true),
            ] {
                let error = Error::Status(Status {
                    id: 1,
                    status_code,
                    error_message: String::new(),
                    language_tag: String::new(),
                });
                assert_eq!(resets_write_session(&error, elevated), resets);
            }
            assert!(resets_write_session(&Error::Timeout, elevated));
            assert!(resets_write_session(&Error::IO("closed".into()), elevated));
            assert!(!resets_write_session(&Error::UnexpectedPacket, elevated));
        }
    }
}

#[cfg(test)]
mod sftp_tests {
    use super::*;
    use russh_sftp::{
        protocol::{Attrs, File, Handle, Status, Version},
        server::Handler,
    };

    #[derive(Default)]
    struct MemorySftp {
        entries: HashMap<String, u32>,
        content: Vec<u8>,
        listed: bool,
    }

    fn ok(id: u32) -> Status {
        Status {
            id,
            status_code: StatusCode::Ok,
            error_message: String::new(),
            language_tag: String::new(),
        }
    }

    fn handle(id: u32, path: String) -> Handle {
        Handle { id, handle: path }
    }

    impl Handler for MemorySftp {
        type Error = StatusCode;

        fn unimplemented(&self) -> Self::Error {
            StatusCode::OpUnsupported
        }

        async fn init(
            &mut self,
            _: u32,
            _: HashMap<String, String>,
        ) -> Result<Version, StatusCode> {
            let mut version = Version::new();
            version
                .extensions
                .insert("test@example.com".into(), "1".into());
            Ok(version)
        }

        async fn lstat(&mut self, id: u32, path: String) -> Result<Attrs, StatusCode> {
            let permissions = *self.entries.get(&path).ok_or(StatusCode::NoSuchFile)?;
            Ok(Attrs {
                id,
                attrs: FileAttributes {
                    permissions: Some(permissions),
                    ..Default::default()
                },
            })
        }

        async fn mkdir(
            &mut self,
            id: u32,
            path: String,
            attrs: FileAttributes,
        ) -> Result<Status, StatusCode> {
            assert_eq!(attrs.permissions, Some(0o700));
            let collision = path == "/collision";
            self.entries.insert(path, 0o040700);
            if collision {
                return Err(StatusCode::Failure);
            }
            Ok(ok(id))
        }

        async fn setstat(
            &mut self,
            id: u32,
            path: String,
            attrs: FileAttributes,
        ) -> Result<Status, StatusCode> {
            assert_eq!(path, "/dir");
            self.entries
                .insert(path, 0o040000 | attrs.permissions.unwrap());
            Ok(ok(id))
        }

        async fn open(
            &mut self,
            id: u32,
            path: String,
            flags: OpenFlags,
            attrs: FileAttributes,
        ) -> Result<Handle, StatusCode> {
            assert_eq!(
                flags.bits(),
                (OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE).bits()
            );
            assert_eq!(attrs.permissions, Some(0o600));
            self.entries.insert(path.clone(), 0o100600);
            self.content.clear();
            Ok(handle(id, path))
        }

        async fn write(
            &mut self,
            id: u32,
            _: String,
            offset: u64,
            data: Vec<u8>,
        ) -> Result<Status, StatusCode> {
            assert_eq!(offset, self.content.len() as u64);
            self.content.extend_from_slice(&data);
            Ok(ok(id))
        }

        async fn fsetstat(
            &mut self,
            id: u32,
            path: String,
            attrs: FileAttributes,
        ) -> Result<Status, StatusCode> {
            assert_eq!(self.content, b"leaf");
            if path == "/bad" {
                return Err(StatusCode::Failure);
            }
            self.entries
                .insert(path, 0o100000 | attrs.permissions.unwrap());
            Ok(ok(id))
        }

        async fn close(&mut self, id: u32, _: String) -> Result<Status, StatusCode> {
            Ok(ok(id))
        }

        async fn remove(&mut self, id: u32, path: String) -> Result<Status, StatusCode> {
            assert_eq!(path, "/bad");
            self.entries.remove(&path).ok_or(StatusCode::NoSuchFile)?;
            Ok(ok(id))
        }

        async fn opendir(&mut self, id: u32, path: String) -> Result<Handle, StatusCode> {
            Ok(handle(id, path))
        }

        async fn readdir(&mut self, id: u32, _: String) -> Result<Name, StatusCode> {
            if std::mem::replace(&mut self.listed, true) {
                return Err(StatusCode::Eof);
            }
            let files = [".", "..", "visible"].map(|name| {
                File::new(
                    name,
                    FileAttributes {
                        permissions: Some(0o040700),
                        ..Default::default()
                    },
                )
            });
            Ok(Name {
                id,
                files: files.into(),
            })
        }
    }

    async fn connection() -> SftpConnection {
        let (client, server) = tokio::io::duplex(64 * 1024);
        russh_sftp::server::run(server, MemorySftp::default()).await;
        SftpConnection::init(RawSftpSession::new(client))
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn exclusive_creates_over_sftp() {
        let connection = connection().await;
        assert_eq!(connection.extensions["test@example.com"], "1");
        assert!(!connection.extensions.contains_key(LSETSTAT));
        let session = WriteSession {
            elevated: false,
            reset: AtomicBool::new(false),
        };
        let entry = NewEntry {
            uid: None,
            gid: None,
            mode: 0o750,
        };
        mkdir_exclusive(&connection, &session, "/dir", entry)
            .await
            .unwrap();
        assert_eq!(
            connection
                .raw
                .lstat("/dir")
                .await
                .unwrap()
                .attrs
                .permissions,
            Some(0o040750)
        );
        assert_eq!(
            mkdir_exclusive(&connection, &session, "/collision", entry).await,
            Err(WriteError::Exists)
        );
        assert_eq!(
            connection
                .raw
                .lstat("/collision")
                .await
                .unwrap()
                .attrs
                .permissions,
            Some(0o040700)
        );

        write_new_file(&connection.raw, &session, "/good", b"leaf", entry)
            .await
            .unwrap();
        assert_eq!(
            connection
                .raw
                .lstat("/good")
                .await
                .unwrap()
                .attrs
                .permissions,
            Some(0o100750)
        );
        assert_eq!(
            write_new_file(&connection.raw, &session, "/bad", b"leaf", entry).await,
            Err(WriteError::failed())
        );
        assert!(status(
            &connection.raw.lstat("/bad").await.unwrap_err(),
            StatusCode::NoSuchFile
        ));
    }

    #[tokio::test]
    async fn list_dir_skips_dot_entries() {
        let connection = connection().await;
        let names = list_dir(&connection.raw, "/").await.unwrap();
        assert_eq!(
            names.into_iter().map(|item| item.name).collect::<Vec<_>>(),
            ["visible"]
        );
    }
}
