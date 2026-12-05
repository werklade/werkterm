use super::{
    PHASE,
    discovery::{FolderItem, MAX_ENTRIES, ReadError, Remote, SudoStatus},
    error,
    exec::{
        ExecChannel, ExecOutput, PasswordSource, SessionChannel, collect, exec_capped,
        negotiate_sudo, sudo_command,
    },
    parse::validate_remote_path,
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
    protocol::{Name, OpenFlags, StatusCode},
};
use zeroize::Zeroizing;

#[derive(Default)]
pub(super) struct Sftp {
    normal: Option<RawSftpSession>,
    elevated: Option<(RawSftpSession, SudoStatus)>,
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
        let (mut raw, status) = if elevated {
            let (raw, status) = self.sftp.elevated.take().ok_or(ReadError::Denied)?;
            (Some(raw), Some(status))
        } else {
            (self.sftp.normal.take(), None)
        };
        // Keep ownership outside the cache until the request and its handle cleanup finish.
        // On cancellation or timeout, dropping the session closes all its handles.
        let result = tokio::time::timeout(PHASE, async {
            if raw.is_none() && !elevated {
                raw = Some(
                    open_sftp(self.transport)
                        .await
                        .map_err(|_| ReadError::Other)?,
                );
            }
            operation(raw.as_ref().ok_or(ReadError::Denied)?).await
        })
        .await;
        match result {
            Ok(result) => {
                if keeps_sftp_session(&result) {
                    if elevated {
                        self.sftp.elevated = raw.zip(status);
                    } else {
                        self.sftp.normal = raw;
                    }
                }
                result
            }
            Err(_) => Err(ReadError::Other),
        }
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
            raw.close(handle).await.map_err(|_| ReadError::Other)?;
            result.map(|mut bytes| std::mem::take(&mut *bytes))
        })
        .await
    }

    async fn list_dir(&mut self, path: &str, elevated: bool) -> Result<Vec<FolderItem>, ReadError> {
        self.with_sftp(elevated, async |raw| {
            let handle = raw.opendir(path).await.map_err(read_error)?.handle;
            let result = list_dir(raw, path, &handle).await;
            raw.close(handle).await.map_err(|_| ReadError::Other)?;
            result
        })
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

async fn open_sftp(transport: &SshTransport) -> Result<RawSftpSession, ()> {
    let mut guard = SessionChannel::new(transport.open_session().await.map_err(|_| ())?);
    let channel = guard.channel();
    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(|_| ())?;
    reply(channel).await.map_err(|_| ())?;
    init_sftp(guard).await
}

async fn init_sftp(channel: SessionChannel) -> Result<RawSftpSession, ()> {
    // russh's default channel stream reads Data and discards ExtendedData.
    let raw = RawSftpSession::new(channel.into_channel().into_stream());
    raw.init().await.map_err(|_| ())?;
    Ok(raw)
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
        return Err(ReadError::Other);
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
            return Err(ReadError::Other);
        }
        if chunk.len() > max - bytes.len() {
            return Err(ReadError::TooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
}

async fn list_dir(
    raw: &RawSftpSession,
    path: &str,
    handle: &str,
) -> Result<Vec<FolderItem>, ReadError> {
    let mut names = Vec::new();
    let mut read = 0;
    loop {
        let entries = match raw.readdir(handle).await {
            Ok(batch) if !batch.files.is_empty() => batch.files,
            Ok(_) => return Err(ReadError::Other),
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
            if name.is_empty() || name.contains('/') {
                continue;
            }
            let child = format!("{}/{name}", path.trim_end_matches('/'));
            if validate_remote_path(&child).is_err() {
                continue;
            }
            let file_type = if entry.attrs.permissions.is_none() {
                match raw.lstat(child).await {
                    Ok(attrs) => attrs.attrs.file_type(),
                    Err(error) if status(&error, StatusCode::NoSuchFile) => continue,
                    Err(error) => return Err(read_error(error)),
                }
            } else {
                entry.attrs.file_type()
            };
            let symlink = file_type.is_symlink();
            if symlink || file_type.is_dir() {
                names.push(FolderItem { name, symlink });
            }
        }
    }
}
