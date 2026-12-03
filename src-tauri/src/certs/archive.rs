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
    match fs::symlink_metadata(&path) {
        Ok(metadata) if real_dir(&metadata) => Ok(Some(path)),
        Ok(_) => Err(invalid("folder").into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(file_error(error)),
    }
}

fn real_dir(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return false;
        }
    }
    metadata.is_dir()
}

fn ensure_dir(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if real_dir(&metadata) => Ok(false),
        Ok(_) => Err(invalid("folder").into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            project::create_secure_dir(path)?;
            Ok(true)
        }
        Err(error) => Err(file_error(error)),
    }
}

fn checked_base(base_dir: &str) -> Result<PathBuf, String> {
    let base = base_directory(base_dir)?;
    if !real_dir(&fs::symlink_metadata(&base).map_err(file_error)?) {
        return Err(invalid("base_dir").into());
    }
    Ok(base)
}

/// Validates each component before doing any I/O through it. A root child can be a
/// request or a project. A grandchild must belong to a project.
fn relative_folder<'a>(root: &Path, path: &'a Path) -> Result<&'a Path, String> {
    let bad = || -> String { invalid("folder").into() };
    let relative = path.strip_prefix(root).map_err(|_| bad())?;
    let mut parts = relative.components();
    let Some(Component::Normal(first)) = parts.next() else {
        return Err(bad());
    };
    if is_archive_name(first) {
        return Err(bad());
    }
    let top = root.join(first);
    if !fs::symlink_metadata(&top).is_ok_and(|metadata| real_dir(&metadata)) {
        return Err(bad());
    }
    if let Some(part) = parts.next()
        && (!matches!(part, Component::Normal(_))
            || parts.next().is_some()
            || store::is_request_folder(&top)
            || !fs::symlink_metadata(path).is_ok_and(|metadata| real_dir(&metadata)))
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
        let _ = fs::remove_dir(parent);
    }
    result
}

fn archive(base_dir: &str, path: &Path) -> Result<String, String> {
    let base = checked_base(base_dir)?;
    let relative = relative_folder(&base, path)?;
    let root = base.join(NAME);
    ensure_dir(&root)?;
    let parent = root.join(relative.parent().ok_or(FAILED)?);
    let created_parent = parent != root && ensure_dir(&parent)?;
    if parent != root && !created_parent && store::is_request_folder(&parent) {
        return Err(invalid("folder").into());
    }
    move_to_parent(path, &parent, created_parent)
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
        let _ = fs::remove_dir(parent);
    }
}

fn restore(base_dir: &str, path: &Path) -> Result<String, String> {
    let base = checked_base(base_dir)?;
    let (root, relative) = archived_folder(&base, path)?;
    let parent = base.join(relative.parent().ok_or(FAILED)?);
    // The last request may have left only loose certificate files behind,
    // temporarily making the original project look like a request.
    let created_parent = parent != base && ensure_dir(&parent)?;
    let target = move_to_parent(path, &parent, created_parent)?;
    clean_parent(&root, path);
    Ok(target)
}

#[derive(serde::Serialize)]
pub struct ArchiveList {
    archived: bool,
    #[serde(flatten)]
    store: store::StoreList,
}

fn list(base_dir: &str) -> Result<ArchiveList, String> {
    let store = match archive_root(&checked_base(base_dir)?)? {
        Some(root) => store::list_root(&root, store::LIMITS)?,
        None => store::StoreList::default(),
    };
    Ok(ArchiveList {
        archived: true,
        store,
    })
}

/// Keep each directory open while walking it. Linux traverses through the open descriptor;
/// Windows denies renames of the open directory by omitting FILE_SHARE_DELETE.
struct OpenDirectory {
    path: PathBuf,
    #[cfg(any(target_os = "linux", windows))]
    _handle: fs::File,
}

impl OpenDirectory {
    fn open(path: &Path) -> io::Result<Self> {
        #[cfg(target_os = "linux")]
        {
            use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};
            let handle = fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
                .open(path)?;
            Ok(Self {
                path: PathBuf::from(format!("/proc/self/fd/{}", handle.as_raw_fd())),
                _handle: handle,
            })
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::{
                FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
                FILE_SHARE_WRITE,
            };
            let handle = fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(path)?;
            if !real_dir(&handle.metadata()?) {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            Ok(Self {
                path: path.to_owned(),
                _handle: handle,
            })
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            if !real_dir(&fs::symlink_metadata(path)?) {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            Ok(Self {
                path: path.to_owned(),
            })
        }
    }
}

struct DeleteEntry {
    name: std::ffi::OsString,
    children: Option<Vec<DeleteEntry>>,
}

fn plan_delete(
    dir: &OpenDirectory,
    depth: usize,
    count: &mut usize,
) -> Result<Vec<DeleteEntry>, String> {
    let mut plan = Vec::new();
    for entry in fs::read_dir(&dir.path).map_err(file_error)? {
        *count += 1;
        if depth > MAX_DELETE_DEPTH || *count > MAX_DELETE_ENTRIES {
            return Err(invalid("too_large").into());
        }
        let entry = entry.map_err(file_error)?;
        let metadata = fs::symlink_metadata(entry.path()).map_err(file_error)?;
        let children = if real_dir(&metadata) {
            let child = OpenDirectory::open(&entry.path()).map_err(file_error)?;
            Some(plan_delete(&child, depth + 1, count)?)
        } else {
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
            fs::remove_dir(path)?;
        } else {
            let metadata = fs::symlink_metadata(&path)?;
            if real_dir(&metadata) {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            unlink(&path, &metadata)?;
        }
    }
    Ok(())
}

fn delete_archived(base_dir: &str, path: &Path) -> Result<(), String> {
    let base = checked_base(base_dir)?;
    let (_, relative) = archived_folder(&base, path)?;
    let base_dir = OpenDirectory::open(&base).map_err(file_error)?;
    let archive_dir = OpenDirectory::open(&base_dir.path.join(NAME)).map_err(file_error)?;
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
        let dir = OpenDirectory::open(&target).map_err(file_error)?;
        let plan = plan_delete(&dir, 1, &mut 0)?;
        // Secure overwrite is unreliable on SSDs. Remove directory entries only.
        delete_entries(&dir, plan).map_err(file_error)?;
    }
    fs::remove_dir(target).map_err(file_error)?;
    drop(project_dir);
    if let Some(parent) = parent {
        let _ = fs::remove_dir(archive_dir.path.join(parent));
    }
    Ok(())
}

fn unlink(path: &Path, metadata: &fs::Metadata) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTypeExt;
        if metadata.file_type().is_symlink_dir() || (!real_dir(metadata) && metadata.is_dir()) {
            return fs::remove_dir(path);
        }
        if metadata.permissions().readonly() && metadata.is_file() {
            super::secure::win::delete_file(path)
        } else {
            fs::remove_file(path)
        }
    }
    #[cfg(not(windows))]
    {
        let _ = metadata;
        fs::remove_file(path)
    }
}

fn remove_info(base_dir: &str, path: &Path) -> Result<store::RemoveInfo, String> {
    let base = checked_base(base_dir)?;
    let root = if path
        .strip_prefix(&base)
        .ok()
        .and_then(|path| path.components().next())
        .is_some_and(|part| matches!(part, Component::Normal(name) if is_archive_name(name)))
    {
        archived_folder(&base, path)?.0
    } else {
        relative_folder(&base, path)?;
        base
    };
    store::remove_info(&root, path)
}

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
        fs::remove_dir(&project).unwrap();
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
