use crate::ui_error::ui_err;

use super::{
    discovery::{ReadError, Remote},
    parse::validate_remote_path,
};

pub(super) const MAX_WRITE_BYTES: usize = 64 * 1024;
pub(super) const PERMISSION_BITS: u32 = 0o7777;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FileKind {
    File,
    Dir,
    Link,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FileMeta {
    pub kind: FileKind,
    pub mode: u32,
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    pub size: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct FileEntry {
    pub name: String,
    pub meta: FileMeta,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum WriteError {
    UnsafePath,
    Exists,
    Denied,
    NotFound,
    InvalidMode,
    TooLarge,
    Failed(String),
}

impl WriteError {
    pub(super) fn failed() -> Self {
        Self::Failed("SERVER_CERTS_WRITE_FAILED".into())
    }

    pub(super) fn incomplete(path: &str) -> Self {
        Self::Failed(
            ui_err("SERVER_CERTS_WRITE_INCOMPLETE")
                .arg("path", path)
                .into(),
        )
    }

    pub(super) fn code(&self) -> &str {
        match self {
            Self::UnsafePath => "SERVER_CERTS_WRITE_UNSAFE_PATH",
            Self::Exists => "SERVER_CERTS_WRITE_EXISTS",
            Self::Denied => "SERVER_CERTS_WRITE_DENIED",
            Self::NotFound => "SERVER_CERTS_FILE_MISSING",
            Self::InvalidMode => "SERVER_CERTS_WRITE_INVALID_MODE",
            Self::TooLarge => "SERVER_CERTS_WRITE_TOO_LARGE",
            Self::Failed(message) => crate::ui_error::code_of(message).unwrap_or(message),
        }
    }
}

impl From<WriteError> for String {
    fn from(error: WriteError) -> Self {
        match error {
            WriteError::Failed(message) => message,
            _ => error.code().into(),
        }
    }
}

impl From<ReadError> for WriteError {
    fn from(error: ReadError) -> Self {
        match error {
            ReadError::NotFound => Self::NotFound,
            ReadError::Denied => Self::Denied,
            ReadError::InvalidPath => Self::Failed("SERVER_CERTS_INVALID_PATH".into()),
            _ => Self::failed(),
        }
    }
}

pub(super) fn validate_write_path(path: &str) -> Result<(), ReadError> {
    validate_remote_path(path).map_err(|_| ReadError::InvalidPath)?;
    if path.contains("${")
        || path[1..]
            .split('/')
            .any(|part| matches!(part, "" | "." | ".."))
    {
        return Err(ReadError::InvalidPath);
    }
    Ok(())
}

pub(super) fn validate_inspect_path(path: &str) -> Result<(), ReadError> {
    if path == "/" {
        return Ok(());
    }
    validate_write_path(path)
}

// Root is accepted by check_parents independently of the SSH login UID.
pub(super) async fn write_login_uid(remote: &mut impl Remote) -> Option<u32> {
    remote.exec("id -u").await.ok().and_then(|output| {
        if output.exit != Some(0) {
            return None;
        }
        std::str::from_utf8(&output.stdout)
            .ok()?
            .trim()
            .parse::<u32>()
            .ok()
    })
}

pub(super) async fn check_parents(
    remote: &mut impl RemoteWrite,
    path: &str,
    elevated: bool,
    allowed_uids: &[u32],
) -> Result<(), WriteError> {
    check_parents_with_planned(remote, path, elevated, allowed_uids, &[]).await
}

pub(super) async fn check_parents_with_planned(
    remote: &mut impl RemoteWrite,
    path: &str,
    elevated: bool,
    allowed_uids: &[u32],
    planned_dirs: &[(&str, FileMeta)],
) -> Result<(), WriteError> {
    validate_write_path(path)?;
    let ancestors = std::iter::once("/").chain(
        path.match_indices('/')
            .skip(1)
            .map(|(index, _)| &path[..index]),
    );
    for ancestor in ancestors {
        let meta = match remote.lstat(ancestor, elevated).await {
            Err(ReadError::NotFound) => planned_dirs
                .iter()
                .find_map(|(path, meta)| (*path == ancestor).then_some(*meta))
                .ok_or(ReadError::NotFound)?,
            result => result?,
        };
        if meta.kind != FileKind::Dir
            || (meta.mode & 0o022 != 0 && meta.mode & 0o1000 == 0)
            || !meta
                .uid
                .is_some_and(|uid| uid == 0 || allowed_uids.contains(&uid))
        {
            return Err(WriteError::UnsafePath);
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) struct NewEntry {
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    pub mode: u32,
}

pub(super) fn validate_write_mode(mode: u32) -> Result<(), WriteError> {
    if mode & 0o6000 != 0 {
        return Err(WriteError::InvalidMode);
    }
    Ok(())
}

pub(super) fn validate_write_file(path: &str, bytes: &[u8]) -> Result<(), WriteError> {
    validate_write_path(path)?;
    if bytes.len() > MAX_WRITE_BYTES {
        return Err(WriteError::TooLarge);
    }
    Ok(())
}

// Enable the elevated SFTP session before issuing elevated writes.
pub(super) trait RemoteWrite: Remote {
    fn lstat(
        &mut self,
        path: &str,
        elevated: bool,
    ) -> impl Future<Output = Result<FileMeta, ReadError>> + Send;
    fn list_files(
        &mut self,
        path: &str,
        elevated: bool,
    ) -> impl Future<Output = Result<Vec<FileEntry>, ReadError>> + Send;
    fn mkdir_exclusive(
        &mut self,
        path: &str,
        entry: NewEntry,
        elevated: bool,
        allowed_uids: &[u32],
    ) -> impl Future<Output = Result<(), WriteError>> + Send;
    fn set_owner_mode(
        &mut self,
        path: &str,
        uid: Option<u32>,
        gid: Option<u32>,
        mode: u32,
        elevated: bool,
        allowed_uids: &[u32],
    ) -> impl Future<Output = Result<(), WriteError>> + Send;
    fn remove_file(
        &mut self,
        path: &str,
        elevated: bool,
        allowed_uids: &[u32],
    ) -> impl Future<Output = Result<(), WriteError>> + Send;
    fn remove_dir(
        &mut self,
        path: &str,
        elevated: bool,
        allowed_uids: &[u32],
    ) -> impl Future<Output = Result<(), WriteError>> + Send;
    fn write_new_file(
        &mut self,
        path: &str,
        bytes: &[u8],
        entry: NewEntry,
        elevated: bool,
        allowed_uids: &[u32],
    ) -> impl Future<Output = Result<(), WriteError>> + Send;
}
