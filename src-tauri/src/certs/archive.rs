//! Local archive operations. The archive uses the same layout as the live store.
use super::{FAILED, base_directory, file_error, invalid, project, store};
use std::{
    ffi::OsStr,
    fs, io,
    path::{Component, Path, PathBuf},
    sync::Mutex,
};
use tauri::async_runtime::spawn_blocking;

pub(super) const NAME: &str = "_archive";
pub(super) const MAX_DELETE_ENTRIES: usize = 2000;
const MAX_DELETE_DEPTH: usize = 3;
static MUTATIONS: Mutex<()> = Mutex::new(());

pub(super) fn is_archive_name(name: &OsStr) -> bool {
    name.eq_ignore_ascii_case(NAME)
}

pub(super) fn archive_root(base: &Path) -> Result<Option<PathBuf>, String> {
    let path = base.join(NAME);
    #[cfg(target_os = "linux")]
    let path = if matches!(fs::symlink_metadata(&path), Err(error) if error.kind() == io::ErrorKind::NotFound)
    {
        let mut alternate = None;
        for entry in fs::read_dir(base).map_err(file_error)? {
            let entry = entry.map_err(file_error)?;
            let name = entry.file_name();
            if is_archive_name(&name)
                && alternate.as_ref().is_none_or(|first| &name < first)
                && entry.file_type().map_err(file_error)?.is_dir()
            {
                alternate = Some(name);
            }
        }
        match alternate {
            Some(name) => base.join(name),
            None => path,
        }
    } else {
        path
    };
    match fs::symlink_metadata(&path) {
        Ok(metadata) if real_dir(&path, &metadata).map_err(file_error)? => Ok(Some(path)),
        Ok(_) => Err(invalid("folder").into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(file_error(error)),
    }
}

pub(super) fn real_dir(_path: &Path, metadata: &fs::Metadata) -> io::Result<bool> {
    #[cfg(windows)]
    if metadata.is_dir() {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Ok(!name_surrogate(&windows_directory(_path)?)?);
        }
    }
    Ok(metadata.is_dir())
}

#[cfg(windows)]
fn windows_directory(path: &Path) -> io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

#[cfg(windows)]
fn name_surrogate(handle: &fs::File) -> io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_TAG_INFO, FileAttributeTagInfo, GetFileInformationByHandleEx,
    };
    let mut info = FILE_ATTRIBUTE_TAG_INFO::default();
    // SAFETY: the handle is live and the buffer matches the requested information class.
    if unsafe {
        GetFileInformationByHandleEx(
            handle.as_raw_handle(),
            FileAttributeTagInfo,
            (&mut info as *mut FILE_ATTRIBUTE_TAG_INFO).cast(),
            size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    // IsReparseTagNameSurrogate: symlinks and junctions redirect names, cloud placeholders do not.
    Ok(info.ReparseTag & 0x20000000 != 0)
}

fn ensure_dir(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if real_dir(path, &metadata).map_err(file_error)? => Ok(false),
        Ok(_) => Err(invalid("folder").into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            project::create_secure_dir(path)?;
            Ok(true)
        }
        Err(error) => Err(file_error(error)),
    }
}

fn checked_base(base_dir: &str) -> Result<PathBuf, String> {
    fs::canonicalize(base_directory(base_dir)?).map_err(file_error)
}

fn rebase_path(base_dir: &str, base: &Path, path: &Path) -> Result<PathBuf, String> {
    let relative = path
        .strip_prefix(base)
        .or_else(|_| path.strip_prefix(base_dir))
        .map_err(|_| String::from(invalid("folder")))?;
    if !relative.components().all(allowed_component) {
        return Err(invalid("folder").into());
    }
    Ok(base.join(relative))
}

fn allowed_component(component: Component<'_>) -> bool {
    let Component::Normal(_name) = component else {
        return false;
    };
    #[cfg(windows)]
    return _name
        .to_str()
        .is_some_and(|name| !name.ends_with(['.', ' ']) && !name.contains([':', '~']));
    #[cfg(not(windows))]
    true
}

/// Validates each component before doing any I/O through it. A root child can be a
/// request or a project. A grandchild must belong to a project.
fn relative_folder<'a>(root: &Path, path: &'a Path) -> Result<&'a Path, String> {
    let bad = || -> String { invalid("folder").into() };
    let relative = path.strip_prefix(root).map_err(|_| bad())?;
    let mut parts = relative.components();
    let Some(first @ Component::Normal(name)) = parts.next() else {
        return Err(bad());
    };
    let second = parts.next();
    if is_archive_name(name)
        || !allowed_component(first)
        || second.is_some_and(|part| !allowed_component(part))
        || parts.next().is_some()
    {
        return Err(bad());
    }
    let top = root.join(name);
    let valid_dir = |path: &Path| {
        fs::symlink_metadata(path)
            .and_then(|metadata| real_dir(path, &metadata))
            .unwrap_or(false)
    };
    if !valid_dir(&top)
        || (second.is_some() && (store::is_request_folder(&top) || !valid_dir(path)))
    {
        return Err(bad());
    }
    Ok(relative)
}

fn move_with_suffix(from: &Path, parent: &Path) -> Result<String, String> {
    let name = from.file_name().ok_or(FAILED)?;
    for number in 1..=99 {
        let mut candidate = name.to_os_string();
        if number > 1 {
            candidate.push(format!("-{number}"));
        }
        let target = parent.join(candidate);
        match project::rename_no_replace(from, &target) {
            Ok(()) => return Ok(target.to_string_lossy().into_owned()),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::AlreadyExists | io::ErrorKind::DirectoryNotEmpty
                ) => {}
            // Windows can report access denied for an existing directory.
            #[cfg(windows)]
            Err(error)
                if error.kind() == io::ErrorKind::PermissionDenied
                    && fs::symlink_metadata(&target).is_ok() => {}
            Err(error) => return Err(project::rename_error(&target, error)),
        }
    }
    Err(invalid("folder_exhausted").into())
}

fn move_to_parent(path: &Path, parent: &Path, created_parent: bool) -> Result<String, String> {
    let result = move_with_suffix(path, parent);
    if result.is_err() && created_parent {
        let _ = remove_empty_dir(parent);
    }
    result
}

pub(super) fn checked_store_folder(base_dir: &str, path: &Path) -> Result<PathBuf, String> {
    let base = checked_base(base_dir)?;
    let path = rebase_path(base_dir, &base, path)?;
    relative_folder(&base, &path)?;
    Ok(path)
}

fn archive(base_dir: &str, path: &Path) -> Result<String, String> {
    let base = checked_base(base_dir)?;
    let path = rebase_path(base_dir, &base, path)?;
    let relative = relative_folder(&base, &path)?;
    let root = archive_root(&base)?;
    {
        let dir = checked_target(&base, root.as_deref(), &path)?;
        plan_delete(&dir, 1, &mut 0, &mut |_, _, _| {})?;
    }
    let root = root.unwrap_or_else(|| base.join(NAME));
    ensure_dir(&root)?;
    let parent = root.join(relative.parent().ok_or(FAILED)?);
    let created_parent = parent != root && ensure_dir(&parent)?;
    if parent != root && !created_parent && store::is_request_folder(&parent) {
        return Err(invalid("folder").into());
    }
    let target = move_to_parent(&path, &parent, created_parent)?;
    Ok(display_path(base_dir, &base, &target))
}

fn archived_folder<'a>(base: &Path, path: &'a Path) -> Result<(PathBuf, &'a Path), String> {
    let root = archive_root(base)?.ok_or_else(|| String::from(invalid("folder")))?;
    let relative = relative_folder(&root, path)?;
    Ok((root, relative))
}

fn clean_parent(root: &Path, path: &Path) {
    if let Some(parent) = path.parent()
        && parent != root
    {
        // A nonempty project remains untouched.
        let _ = remove_empty_dir(parent);
    }
}

fn restore(base_dir: &str, path: &Path) -> Result<String, String> {
    let base = checked_base(base_dir)?;
    let path = rebase_path(base_dir, &base, path)?;
    let (root, relative) = archived_folder(&base, &path)?;
    checked_target(&base, Some(&root), &path)?;
    let mut parent = base.join(relative.parent().ok_or(FAILED)?);
    let mut created_parent = parent != base && ensure_dir(&parent)?;
    // Loose certificate files left by the last request do not block restoration.
    if parent != base && !created_parent && has_request_files(&parent)? {
        let project = parent.file_name().ok_or(FAILED)?;
        let mut available = None;
        for number in 2..=99 {
            let mut name = project.to_os_string();
            name.push(format!("-{number}"));
            let candidate = base.join(name);
            match fs::symlink_metadata(&candidate) {
                Ok(_) => continue,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    project::create_secure_dir(&candidate)?;
                    available = Some(candidate);
                    break;
                }
                Err(error) => return Err(file_error(error)),
            }
        }
        parent = available.ok_or_else(|| String::from(invalid("folder_exhausted")))?;
        created_parent = true;
    }
    let target = move_to_parent(&path, &parent, created_parent)?;
    clean_parent(&root, &path);
    Ok(display_path(base_dir, &base, &target))
}

fn has_request_files(path: &Path) -> Result<bool, String> {
    for entry in fs::read_dir(path).map_err(file_error)? {
        let entry = entry.map_err(file_error)?;
        if matches!(store::extension(&entry.path()).as_str(), "csr" | "key")
            && entry.file_type().map_err(file_error)?.is_file()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn display_path(base_dir: &str, base: &Path, path: &str) -> String {
    Path::new(path)
        .strip_prefix(base)
        .map(|relative| {
            Path::new(base_dir)
                .join(relative)
                .to_string_lossy()
                .into_owned()
        })
        .unwrap_or_else(|_| path.to_owned())
}

#[derive(serde::Serialize)]
pub struct ArchiveList {
    archived: bool,
    root: Option<PathBuf>,
    #[serde(flatten)]
    store: store::StoreList,
}

fn list(base_dir: &str) -> Result<ArchiveList, String> {
    let root = archive_root(&checked_base(base_dir)?)?;
    let store = match &root {
        Some(root) => store::list_root(root, store::LIMITS)?,
        None => store::StoreList::default(),
    };
    Ok(ArchiveList {
        archived: true,
        root,
        store,
    })
}

/// Keep each directory open while walking it. Linux traverses through the open descriptor;
/// Windows denies renames of the open directory by omitting FILE_SHARE_DELETE.
struct OpenDirectory {
    path: PathBuf,
    name: std::ffi::OsString,
    #[cfg(any(unix, windows))]
    _handle: fs::File,
}

impl OpenDirectory {
    fn open(path: &Path) -> io::Result<Self> {
        let name = path.file_name().unwrap_or_default().to_owned();
        #[cfg(target_os = "linux")]
        {
            use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};
            let handle = fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
                .open(path)?;
            Ok(Self {
                name,
                path: PathBuf::from(format!("/proc/self/fd/{}", handle.as_raw_fd())),
                _handle: handle,
            })
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
            let handle = windows_directory(path)?;
            let metadata = handle.metadata()?;
            if !metadata.is_dir()
                || (metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
                    && name_surrogate(&handle)?)
            {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            Ok(Self {
                name,
                path: path.to_owned(),
                _handle: handle,
            })
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            if !real_dir(path, &fs::symlink_metadata(path)?)? {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            Ok(Self {
                name,
                path: path.to_owned(),
                #[cfg(unix)]
                _handle: fs::File::open(path)?,
            })
        }
    }
}

#[cfg(any(unix, windows))]
fn identity(dir: &OpenDirectory) -> io::Result<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = dir._handle.metadata()?;
        Ok((metadata.dev(), metadata.ino()))
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the handle is live and the output buffer is correctly sized.
        if unsafe { GetFileInformationByHandle(dir._handle.as_raw_handle(), &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((
            u64::from(info.dwVolumeSerialNumber),
            (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        ))
    }
}

fn checked_target(
    base: &Path,
    archive: Option<&Path>,
    path: &Path,
) -> Result<OpenDirectory, String> {
    let target = OpenDirectory::open(path).map_err(file_error)?;
    #[cfg(any(unix, windows))]
    {
        let target_identity = identity(&target).map_err(file_error)?;
        for protected in std::iter::once(base).chain(archive) {
            let dir = OpenDirectory::open(protected).map_err(file_error)?;
            if target_identity == identity(&dir).map_err(file_error)? {
                return Err(invalid("folder").into());
            }
        }
    }
    Ok(target)
}

struct DeleteEntry {
    name: std::ffi::OsString,
    children: Option<Vec<DeleteEntry>>,
}

fn plan_delete(
    dir: &OpenDirectory,
    depth: usize,
    count: &mut usize,
    inspect: &mut impl FnMut(&Path, &OsStr, bool),
) -> Result<Vec<DeleteEntry>, String> {
    let available = if depth > MAX_DELETE_DEPTH {
        0
    } else {
        MAX_DELETE_ENTRIES - *count
    };
    let mut entries = fs::read_dir(&dir.path)
        .map_err(file_error)?
        .take(available + 1)
        .collect::<io::Result<Vec<_>>>()
        .map_err(file_error)?;
    if entries.len() > available {
        return Err(invalid("too_large").into());
    }
    *count += entries.len();
    entries.sort_unstable_by_key(fs::DirEntry::file_name);
    let mut plan = Vec::with_capacity(entries.len());
    for entry in entries {
        let path = entry.path();
        let kind = entry.file_type().map_err(file_error)?;
        let children = if kind.is_dir()
            && real_dir(&path, &fs::symlink_metadata(&path).map_err(file_error)?)
                .map_err(file_error)?
        {
            let child = OpenDirectory::open(&entry.path()).map_err(file_error)?;
            Some(plan_delete(&child, depth + 1, count, inspect)?)
        } else {
            inspect(&path, &dir.name, kind.is_file());
            None
        };
        plan.push(DeleteEntry {
            name: entry.file_name(),
            children,
        });
    }
    Ok(plan)
}

fn delete_entries(dir: &OpenDirectory, plan: Vec<DeleteEntry>) -> io::Result<()> {
    for entry in plan {
        let path = dir.path.join(entry.name);
        if let Some(children) = entry.children {
            {
                let child = OpenDirectory::open(&path)?;
                delete_entries(&child, children)?;
            }
            remove_empty_dir(&path)?;
        } else {
            let metadata = fs::symlink_metadata(&path)?;
            if real_dir(&path, &metadata)? {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            unlink(&path, &metadata)?;
        }
    }
    Ok(())
}

fn delete_archived(base_dir: &str, path: &Path) -> Result<(), String> {
    let base = checked_base(base_dir)?;
    let path = rebase_path(base_dir, &base, path)?;
    let (root, relative) = archived_folder(&base, &path)?;
    let base_dir = OpenDirectory::open(&base).map_err(file_error)?;
    let archive_dir = OpenDirectory::open(&base_dir.path.join(root.file_name().ok_or(FAILED)?))
        .map_err(file_error)?;
    let parent = relative
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty());
    let project_dir = parent
        .map(|parent| OpenDirectory::open(&archive_dir.path.join(parent)))
        .transpose()
        .map_err(file_error)?;
    let parent_dir = project_dir.as_ref().unwrap_or(&archive_dir);
    let target = parent_dir.path.join(relative.file_name().ok_or(FAILED)?);
    {
        let dir = checked_target(&base, Some(&root), &target)?;
        let plan = plan_delete(&dir, 1, &mut 0, &mut |_, _, _| {})?;
        // Secure overwrite is unreliable on SSDs. Remove directory entries only.
        delete_entries(&dir, plan).map_err(file_error)?;
    }
    remove_empty_dir(&target).map_err(file_error)?;
    drop(project_dir);
    if let Some(parent) = parent {
        let _ = remove_empty_dir(&archive_dir.path.join(parent));
    }
    Ok(())
}

fn remove_empty_dir(path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        super::secure::win::delete_entry(path, true)
    }
    #[cfg(not(windows))]
    {
        fs::remove_dir(path)
    }
}

fn unlink(path: &Path, metadata: &fs::Metadata) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTypeExt;
        if metadata.file_type().is_symlink_dir() || metadata.is_dir() {
            return remove_empty_dir(path);
        }
        super::secure::win::delete_entry(path, false)
    }
    #[cfg(not(windows))]
    {
        let _ = metadata;
        fs::remove_file(path)
    }
}

fn remove_info(base_dir: &str, path: &Path) -> Result<store::RemoveInfo, String> {
    let base = checked_base(base_dir)?;
    let path = rebase_path(base_dir, &base, path)?;
    let root = archive_root(&base)?;
    if path
        .strip_prefix(&base)
        .ok()
        .and_then(|rest| rest.components().next())
        .is_some_and(|part| matches!(part, Component::Normal(name) if is_archive_name(name)))
    {
        archived_folder(&base, &path)?;
    } else {
        relative_folder(&base, &path)?;
    }
    let dir = checked_target(&base, root.as_deref(), &path)?;
    let mut info = store::RemoveInfo::default();
    let now = super::view::now_unix();
    plan_delete(&dir, 1, &mut 0, &mut |file, folder, regular| {
        if regular {
            info.inspect(file, &folder.to_string_lossy(), now);
        } else {
            info.unclassified();
        }
    })?;
    Ok(info)
}

// The main folder is writable only by the user. Concurrent link swaps by another
// process running as that user are outside the archive commands' threat model.

async fn mutate<T: Send + 'static>(
    base_dir: String,
    path: String,
    action: fn(&str, &Path) -> Result<T, String>,
) -> Result<T, String> {
    spawn_blocking(move || {
        let _lock = MUTATIONS.lock().map_err(|_| FAILED)?;
        action(&base_dir, Path::new(&path))
    })
    .await
    .map_err(|_| FAILED)?
}

#[tauri::command]
pub async fn cert_store_archive(base_dir: String, path: String) -> Result<String, String> {
    mutate(base_dir, path, archive).await
}

#[tauri::command]
pub async fn cert_store_archive_list(base_dir: String) -> Result<ArchiveList, String> {
    spawn_blocking(move || list(&base_dir))
        .await
        .map_err(|_| FAILED)?
}

#[tauri::command]
pub async fn cert_store_restore(base_dir: String, path: String) -> Result<String, String> {
    mutate(base_dir, path, restore).await
}

#[tauri::command]
pub async fn cert_store_delete_archived(base_dir: String, path: String) -> Result<(), String> {
    mutate(base_dir, path, delete_archived).await
}

#[tauri::command]
pub async fn cert_store_remove_info(
    base_dir: String,
    path: String,
) -> Result<store::RemoveInfo, String> {
    mutate(base_dir, path, remove_info).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{CertificateParams, KeyPair};
    use serde_json::Value;

    fn request(path: &Path) {
        fs::create_dir_all(path).unwrap();
        fs::write(path.join("request.csr"), b"csr").unwrap();
    }

    fn json(value: impl serde::Serialize) -> Value {
        serde_json::to_value(value).unwrap()
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn moves_root_and_nested_requests_and_projects_without_replacing() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let base_str = base.to_str().unwrap();
        let loose = base.join("loose");
        let project = base.join("project");
        let nested = project.join("nested");
        request(&loose);
        request(&nested);
        let archived_loose = base.join(NAME).join("loose");
        assert_eq!(
            archive(base_str, &loose).unwrap(),
            archived_loose.to_str().unwrap()
        );
        request(&loose);
        let suffixed = base.join(NAME).join("loose-2");
        assert_eq!(
            archive(base_str, &loose).unwrap(),
            suffixed.to_str().unwrap()
        );
        request(&loose);
        let restored = base.join("loose-2");
        assert_eq!(
            restore(base_str, &archived_loose).unwrap(),
            restored.to_str().unwrap()
        );
        assert!(loose.join("request.csr").exists());

        let archived_nested = base.join(NAME).join("project").join("nested");
        assert_eq!(
            archive(base_str, &nested).unwrap(),
            archived_nested.to_str().unwrap()
        );
        remove_empty_dir(&project).unwrap();
        assert_eq!(
            restore(base_str, &archived_nested).unwrap(),
            nested.to_str().unwrap()
        );
        assert!(!base.join(NAME).join("project").exists());

        let archived_project = base.join(NAME).join("project");
        assert_eq!(
            archive(base_str, &project).unwrap(),
            archived_project.to_str().unwrap()
        );
        let archive_list = json(list(base_str).unwrap());
        assert_eq!(archive_list["archived"], true);
        assert!(
            archive_list["entries"]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| { entry["folderName"] == "nested" && entry["project"] == "project" })
        );
        fs::create_dir(&project).unwrap();
        let renamed = base.join("project-2");
        assert_eq!(
            restore(base_str, &archived_project).unwrap(),
            renamed.to_str().unwrap()
        );
        assert!(renamed.join("nested/request.csr").exists());
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn restores_the_last_request_to_a_project_that_kept_a_loose_certificate() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let base_str = base.to_str().unwrap();
        let project = base.join("project");
        let nested = project.join("nested");
        request(&nested);
        fs::write(project.join("ca.crt"), b"ca").unwrap();
        let archived = archive(base_str, &nested).unwrap();
        assert!(store::is_request_folder(&project));
        assert_eq!(
            restore(base_str, Path::new(&archived)).unwrap(),
            nested.to_str().unwrap()
        );
        assert!(!store::is_request_folder(&project));
        assert!(project.join("ca.crt").exists());
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn reports_exhausted_suffixes() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let source = base.join("same");
        request(&source);
        request(&base.join(NAME).join("same"));
        for number in 2..=99 {
            request(&base.join(NAME).join(format!("same-{number}")));
        }
        assert_eq!(
            archive(base.to_str().unwrap(), &source).unwrap_err(),
            String::from(invalid("folder_exhausted"))
        );
        assert!(source.join("request.csr").exists());
    }

    #[test]
    fn rejects_paths_outside_the_action_scope() {
        let temp = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let base = temp.path();
        let base_str = base.to_str().unwrap();
        let root = base.join(NAME);
        let live = base.join("live");
        let archived = root.join("archived");
        request(&live);
        request(&archived);
        for path in [base, other.path(), &root, &archived] {
            assert!(archive(base_str, path).is_err());
        }
        for path in [base, other.path(), &root, &live] {
            assert!(restore(base_str, path).is_err());
            assert!(delete_archived(base_str, path).is_err());
        }
        assert_eq!(
            project::validate_project_name(NAME).unwrap_err(),
            String::from(invalid("reserved"))
        );
        assert!(live.exists() && archived.exists());
    }

    #[test]
    fn refuses_targets_with_the_identity_of_either_protected_directory() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let root = base.join(NAME);
        let request = root.join("request");
        fs::create_dir_all(&request).unwrap();
        assert!(checked_target(base, Some(&root), base).is_err());
        assert!(checked_target(base, Some(&root), &root).is_err());
        assert!(checked_target(base, Some(&root), &request).is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn rejects_windows_alias_components_before_opening_them() {
        use std::{ffi::OsString, os::windows::ffi::OsStringExt};
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        for name in [
            OsString::from("..."),
            OsString::from("_archive."),
            OsString::from("_archive "),
            OsString::from("_archive::$INDEX_ALLOCATION"),
            OsString::from("ARCHIV~1"),
            OsString::from_wide(&[0xD800]),
        ] {
            assert!(!allowed_component(Component::Normal(&name)));
            assert!(rebase_path(base.to_str().unwrap(), base, &base.join(&name)).is_err());
            assert!(
                rebase_path(
                    base.to_str().unwrap(),
                    base,
                    &base.join("project").join(&name)
                )
                .is_err()
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn deleting_an_archive_unlinks_a_junction_without_touching_its_target() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let live = base.join("live");
        let archived = base.join(NAME).join("archived");
        request(&live);
        request(&archived);
        let junction = archived.join("junction");
        let output = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&junction)
            .arg(&live)
            .output();
        // mklink /J needs no administrator rights: a failure is a test failure, not a skip.
        assert!(
            output.is_ok_and(|output| output.status.success()),
            "mklink /J failed"
        );
        set_readonly(&archived, true);
        let base = base.to_str().unwrap();
        assert!(delete_archived(base, &junction).is_err());
        assert_eq!(json(remove_info(base, &archived).unwrap())["requests"], 1);
        delete_archived(base, &archived).unwrap();
        assert!(!junction.exists());
        assert!(live.join("request.csr").exists());
    }

    #[cfg(unix)]
    #[test]
    fn accepts_a_symlink_as_the_configured_main_folder() {
        let temp = tempfile::tempdir().unwrap();
        let real = temp.path().join("real");
        let alias = temp.path().join("alias");
        request(&real.join("one"));
        std::os::unix::fs::symlink(&real, &alias).unwrap();
        let base = alias.to_str().unwrap();
        let output = archive(base, &alias.join("one")).unwrap();
        let archived = Path::new(&output);
        assert!(real.join("_archive/one/request.csr").exists());
        assert_eq!(json(remove_info(base, archived).unwrap())["requests"], 1);
        restore(base, archived).unwrap();
        assert!(real.join("one/request.csr").exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn selects_the_archive_spelling_consistently_for_listing_and_mutations() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let upper = base.join("_ARCHIVE");
        let mixed = base.join("_Archive");
        request(&upper.join("old"));
        request(&mixed.join("other"));
        let base_str = base.to_str().unwrap();
        let live = base.join("live");
        request(&live);
        assert_eq!(archive_root(base).unwrap(), Some(upper.clone()));
        let archive_list = json(list(base_str).unwrap());
        assert_eq!(archive_list["entries"][0]["folderName"], "old");
        assert_eq!(
            store::layout(base, store::LIMITS).unwrap().requests,
            vec![(live.clone(), None)]
        );
        assert_eq!(
            archive(base_str, &live).unwrap(),
            upper.join("live").to_str().unwrap()
        );
        delete_archived(base_str, &upper.join("old")).unwrap();
        assert!(mixed.join("other/request.csr").exists());
        let exact = base.join(NAME);
        fs::create_dir(&exact).unwrap();
        assert_eq!(archive_root(base).unwrap(), Some(exact));
    }

    #[test]
    fn restores_to_a_suffixed_project_when_the_original_contains_request_files() {
        for extension in ["csr", "key"] {
            let temp = tempfile::tempdir().unwrap();
            let base = temp.path();
            let project = base.join("project");
            let archived = base.join("_archive/project/request");
            request(&archived);
            fs::create_dir(&project).unwrap();
            fs::write(project.join(format!("live.{extension}")), b"live").unwrap();
            fs::create_dir(base.join("project-2")).unwrap();
            let expected = base.join("project-3").join("request");
            assert_eq!(
                restore(base.to_str().unwrap(), &archived).unwrap(),
                expected.to_str().unwrap()
            );
            assert!(expected.join("request.csr").exists());
            assert!(!project.join("request").exists());
        }
    }

    #[test]
    fn inspects_nested_archive_files_and_counts_only_leaf_certificates() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let project = base.join("_archive/project");
        let nested = project.join("request/old");
        fs::create_dir_all(&nested).unwrap();
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::new(vec!["example.test".into()]).unwrap();
        fs::write(
            nested.join("cert.crt"),
            params.self_signed(&key).unwrap().pem(),
        )
        .unwrap();
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        fs::write(
            nested.join("ca.cer"),
            params.self_signed(&key).unwrap().der(),
        )
        .unwrap();
        fs::write(nested.join("private.pem"), key.serialize_pem()).unwrap();
        fs::write(nested.join("bundle.pfx"), b"opaque").unwrap();
        fs::write(nested.join("invalid.crt"), b"invalid").unwrap();
        fs::File::create(nested.join("oversized.pem"))
            .unwrap()
            .set_len(5 * 1024 * 1024)
            .unwrap();
        let info = json(remove_info(base.to_str().unwrap(), &project).unwrap());
        assert_eq!(info["certificates"], 1);
        assert_eq!(info["keys"], 1);
        assert_eq!(info["unknown"], 3);
        assert_eq!(info["validCertificates"].as_array().unwrap().len(), 1);
        assert_eq!(info["validCertificates"][0]["folder"], "old");
    }

    #[test]
    fn live_layout_ignores_archive_before_spending_the_budget() {
        let temp = tempfile::tempdir().unwrap();
        request(&temp.path().join(NAME).join("project/archived"));
        request(&temp.path().join("live"));
        let layout = store::layout(
            temp.path(),
            store::Limits {
                base_entries: 1,
                ..store::LIMITS
            },
        )
        .unwrap();
        assert!(!layout.truncated);
        assert!(layout.projects.is_empty());
        assert_eq!(layout.requests, vec![(temp.path().join("live"), None)]);
    }

    #[cfg(windows)]
    #[test]
    fn deletes_an_archived_root_request_with_owner_only_acls() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let base_str = base.to_str().unwrap();
        let live = base.join("example.test-2026-12-04");
        fs::create_dir_all(&live).unwrap();
        super::super::secure::restrict_to_user(&live, true).unwrap();
        fs::write(live.join("request.csr"), b"csr").unwrap();
        fs::write(live.join("private.key"), b"key").unwrap();
        super::super::secure::restrict_to_user(&live.join("private.key"), false).unwrap();
        let archived = archive(base_str, &live).unwrap();
        eprintln!("archived to {archived}");
        let target = base.join(NAME).join("example.test-2026-12-04");
        delete_archived(base_str, &target).unwrap();
        assert!(!target.exists());
    }

    #[cfg(windows)]
    fn set_readonly(path: &Path, readonly: bool) {
        let mut permissions = fs::metadata(path).unwrap().permissions();
        permissions.set_readonly(readonly);
        fs::set_permissions(path, permissions).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn deletes_readonly_archived_requests_and_prunes_the_readonly_project() {
        for relative in ["root-request", "project/request"] {
            let temp = tempfile::tempdir().unwrap();
            let base = temp.path();
            let base_str = base.to_str().unwrap();
            let root = base.join(NAME);
            let live = base.join(relative);
            let target = root.join(relative);
            let project = root.join("project");
            request(&live);
            fs::create_dir(&root).unwrap();

            set_readonly(&root, true);
            let archived = archive(base_str, &live);
            set_readonly(&root, false);
            archived.unwrap();

            let nested = target.join("nested");
            fs::create_dir(&nested).unwrap();
            let file = nested.join("readonly.key");
            fs::write(&file, b"key").unwrap();
            let paths = [&root, &project, &target, &nested, &file];
            for path in paths.into_iter().filter(|path| path.exists()) {
                set_readonly(path, true);
            }
            let result = delete_archived(base_str, &target);
            for path in paths.into_iter().filter(|path| path.exists()) {
                set_readonly(path, false);
            }

            result.unwrap();
            assert!(!live.exists());
            assert!(!target.exists());
            assert!(!project.exists());
            assert!(base.is_dir());
            assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
            temp.close().unwrap();
        }
    }

    #[cfg(windows)]
    #[test]
    fn refuses_to_delete_a_nonempty_readonly_directory() {
        use windows_sys::Win32::Foundation::ERROR_DIR_NOT_EMPTY;

        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("request");
        request(&directory);
        set_readonly(&directory, true);
        let result = remove_empty_dir(&directory);
        if directory.exists() {
            set_readonly(&directory, false);
        }

        assert_eq!(
            result.unwrap_err().raw_os_error(),
            Some(ERROR_DIR_NOT_EMPTY as i32)
        );
        assert_eq!(fs::read(directory.join("request.csr")).unwrap(), b"csr");
        temp.close().unwrap();
    }

    #[test]
    fn deletes_requests_and_projects_and_prunes_only_empty_parents() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let base_str = base.to_str().unwrap();
        let project = base.join(NAME).join("project");
        request(&project.join("one"));
        request(&project.join("two"));
        delete_archived(base_str, &project.join("one")).unwrap();
        assert!(project.join("two/request.csr").exists());
        assert!(!project.join("one").exists());
        delete_archived(base_str, &project.join("two")).unwrap();
        assert!(!project.exists());
        request(&project.join("three"));
        delete_archived(base_str, &project).unwrap();
        assert!(!project.exists());
        assert!(base.join(NAME).exists());
    }

    #[cfg(unix)]
    #[test]
    fn unlinks_internal_symlinks_and_rejects_symlink_targets() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let base_str = base.to_str().unwrap();
        let live = base.join("live");
        let archived = base.join(NAME).join("archived");
        request(&live);
        request(&archived);
        let alias = base.join(NAME).join("alias");
        symlink(&live, &alias).unwrap();
        assert!(delete_archived(base_str, &alias).is_err());
        assert!(restore(base_str, &alias).is_err());
        let live_alias = base.join("live-alias");
        symlink(&live, &live_alias).unwrap();
        assert!(archive(base_str, &live_alias).is_err());
        symlink(&live, archived.join("directory-link")).unwrap();
        symlink(live.join("request.csr"), archived.join("file-link")).unwrap();
        delete_archived(base_str, &archived).unwrap();
        assert!(!archived.exists());
        assert!(live.join("request.csr").exists());
    }

    #[test]
    fn summarizes_and_deletes_an_archive_larger_than_an_overview_folder() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let base_str = base.to_str().unwrap();
        let folder = base.join(NAME).join("wide");
        request(&folder);
        for number in 0..store::MAX_FOLDER_ENTRIES {
            fs::write(folder.join(number.to_string()), []).unwrap();
        }
        assert_eq!(json(remove_info(base_str, &folder).unwrap())["requests"], 1);
        delete_archived(base_str, &folder).unwrap();
        assert!(!folder.exists());
    }

    #[test]
    fn deletion_over_budget_does_not_remove_any_entry() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let base_str = base.to_str().unwrap();
        let root = base.join(NAME);
        let deep = root.join("deep");
        request(&deep);
        fs::create_dir_all(deep.join("a/b/c/d")).unwrap();
        let wide = root.join("wide");
        request(&wide);
        for number in 0..MAX_DELETE_ENTRIES {
            fs::write(wide.join(number.to_string()), []).unwrap();
        }
        for path in [&deep, &wide] {
            assert_eq!(
                remove_info(base_str, path).unwrap_err(),
                String::from(invalid("too_large"))
            );
            assert_eq!(
                delete_archived(base_str, path).unwrap_err(),
                String::from(invalid("too_large"))
            );
            assert!(path.join("request.csr").exists());
        }
        assert!(deep.join("a/b/c/d").is_dir());
        assert_eq!(fs::read_dir(wide).unwrap().count(), MAX_DELETE_ENTRIES + 1);
    }

    #[test]
    fn summarizes_live_and_archived_requests_including_only_unexpired_certificates() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let base_str = base.to_str().unwrap();
        let project = base.join("project");
        let now = time::OffsetDateTime::now_utc();
        for (name, end) in [
            ("valid", now + time::Duration::days(30)),
            ("expired", now - time::Duration::days(1)),
        ] {
            let path = project.join(name);
            request(&path);
            let mut params = CertificateParams::new(vec!["example.test".into()]).unwrap();
            params.not_before = now - time::Duration::days(2);
            params.not_after = end;
            let key = KeyPair::generate().unwrap();
            let certificate = params.self_signed(&key).unwrap();
            fs::write(path.join("cert.crt"), certificate.pem()).unwrap();
            fs::write(path.join("private.key"), key.serialize_pem()).unwrap();
        }
        let info = json(remove_info(base_str, &project).unwrap());
        assert_eq!(info["requests"], 2);
        assert_eq!(info["keys"], 2);
        assert_eq!(info["certificates"], 2);
        let valid = info["validCertificates"].as_array().unwrap();
        assert_eq!(valid.len(), 1);
        assert_eq!(valid[0]["folder"], "valid");
        assert_eq!(
            valid[0]["notAfter"],
            (now + time::Duration::days(30)).unix_timestamp()
        );
        assert_eq!(
            valid[0]["sha256"].as_str().unwrap().replace(':', "").len(),
            64
        );
        fs::create_dir(base.join(NAME)).unwrap();
        let archived = base.join(NAME).join("project");
        fs::rename(project, &archived).unwrap();
        assert_eq!(json(remove_info(base_str, &archived).unwrap()), info);
    }
}
