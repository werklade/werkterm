//! Project folders: one optional level between the base folder and the request folders.
use super::{
    FAILED, base_directory, exists_error, file_error, invalid,
    secure::{restrict_error, restrict_to_user},
    store,
};
use crate::ui_error::ui_err;
use std::{
    fs, io,
    path::{Component, Path, PathBuf},
};
use tauri::async_runtime::spawn_blocking;

const MAX_NAME_CHARS: usize = 64;

/// Checks a project folder name and returns it trimmed. The rules hold on every platform,
/// so a folder created under Linux stays usable under Windows.
pub(super) fn validate_project_name(name: &str) -> Result<&str, String> {
    let name = name.trim();
    if super::archive::is_archive_name(name.as_ref()) {
        return Err(invalid("reserved").into());
    }
    let count = name.chars().count();
    let forbidden = |ch: char| {
        ch.is_control()
            || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            // Invisible and bidi characters, which the overview would show escaped.
            || matches!(ch, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
    };
    if !(1..=MAX_NAME_CHARS).contains(&count)
        || name.chars().any(forbidden)
        || name == "."
        || name == ".."
        || name.ends_with(['.', ' '])
        || is_reserved_device(name)
    {
        return Err(invalid("project").into());
    }
    Ok(name)
}

/// True if `name` is usable as is (valid and already trimmed).
pub(super) fn is_listable_project_name(name: &str) -> bool {
    validate_project_name(name).is_ok_and(|valid| valid == name)
}

/// Windows device names (CON, PRN, AUX, NUL, CONIN$, CONOUT$, COM1-9, LPT1-9 and COM/LPT
/// with superscript 1-3), also with an extension, in any case.
fn is_reserved_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let upper = stem.to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let Some(number) = upper
        .strip_prefix("COM")
        .or_else(|| upper.strip_prefix("LPT"))
    else {
        return false;
    };
    let mut chars = number.chars();
    matches!(
        (chars.next(), chars.next()),
        (Some('1'..='9' | '\u{B9}' | '\u{B2}' | '\u{B3}'), None)
    )
}

fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir())
}

/// The existing project folder `name` in `base`: an invalid name gives detail "project",
/// a valid one that is missing, a symlink or a request folder "project_missing".
pub(super) fn project_dir(base: &Path, name: &str) -> Result<PathBuf, String> {
    let path = base.join(validate_project_name(name)?);
    if is_real_dir(&path) && !store::is_request_folder(&path) {
        Ok(path)
    } else {
        Err(invalid("project_missing").into())
    }
}

fn create_project(base_dir: &str, name: &str) -> Result<PathBuf, String> {
    let base = base_directory(base_dir)?;
    let name = validate_project_name(name)?;
    // One name per project on every platform: "Kunde" and "kunde" would clash on Windows.
    let lower = name.to_lowercase();
    let layout = store::layout(&base, store::LIMITS).map_err(file_error)?;
    // EXISTS names the folder that is already there.
    if let Some((_, existing)) = layout
        .projects
        .iter()
        .find(|(existing, _)| existing.to_lowercase() == lower)
    {
        return Err(exists_error(existing, io::ErrorKind::AlreadyExists.into()));
    }
    let path = base.join(name);
    create_secure_dir(&path)?;
    Ok(path)
}

pub(super) fn create_secure_dir(path: &Path) -> Result<(), String> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            return Err(exists_error(path, error));
        }
        Err(error) => return Err(file_error(error)),
    }
    if let Err(error) = secure_folder(path) {
        let _ = fs::remove_dir(path);
        return Err(error);
    }
    Ok(())
}

/// Unix: mode 0700 regardless of the umask. Windows: an owner-only DACL that request
/// folders created inside inherit.
fn secure_folder(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(file_error)?;
    }
    restrict_to_user(path, true).map_err(restrict_error)
}

#[tauri::command]
pub async fn cert_store_create_project(base_dir: String, name: String) -> Result<String, String> {
    spawn_blocking(move || {
        create_project(&base_dir, &name).map(|path| path.to_string_lossy().into_owned())
    })
    .await
    .map_err(|_| FAILED)?
}

/// Names of the project folders that pass [`validate_project_name`], sorted; classifies the
/// folders without reading certificate files.
fn project_names(base_dir: &str) -> Result<Vec<String>, String> {
    let base = base_directory(base_dir)?;
    let layout = store::layout(&base, store::LIMITS).map_err(file_error)?;
    let mut names: Vec<String> = layout
        .projects
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| is_listable_project_name(name))
        .collect();
    names.sort_unstable();
    names.dedup();
    Ok(names)
}

#[tauri::command]
pub async fn cert_store_projects(base_dir: String) -> Result<Vec<String>, String> {
    spawn_blocking(move || project_names(&base_dir))
        .await
        .map_err(|_| FAILED)?
}

/// Parent of a request folder that may be moved: the base folder (the folder must classify
/// as a request folder) or a project folder in it.
fn request_parent(base: &Path, folder: &Path) -> Result<PathBuf, String> {
    let bad = || -> String { invalid("folder").into() };
    if !folder.is_absolute()
        || folder
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
    {
        return Err(bad());
    }
    let parent = folder.parent().ok_or_else(bad)?;
    if folder
        .strip_prefix(base)
        .ok()
        .and_then(|path| path.components().next())
        .is_some_and(
            |part| matches!(part, Component::Normal(name) if super::archive::is_archive_name(name)),
        )
    {
        return Err(bad());
    }
    // symlink_metadata: neither the folder nor its project folder may be a symlink/junction.
    if folder.file_name().is_none() || !is_real_dir(folder) {
        return Err(bad());
    }
    if parent == base {
        if store::is_request_folder(folder) {
            return Ok(parent.to_path_buf());
        }
    } else if parent.parent() == Some(base)
        && is_real_dir(parent)
        && !store::is_request_folder(parent)
    {
        return Ok(parent.to_path_buf());
    }
    Err(bad())
}

fn move_request(base_dir: &str, folder: &str, project: Option<&str>) -> Result<PathBuf, String> {
    let base = base_directory(base_dir)?;
    let folder = PathBuf::from(folder);
    let parent = request_parent(&base, &folder)?;
    let target_dir = match project {
        Some(name) => project_dir(&base, name)?,
        // In the base folder only a folder with request files stays a request folder.
        None if store::has_request_files(&folder) => base,
        None => return Err(invalid("folder").into()),
    };
    if target_dir == parent {
        return Err(invalid("same_place").into());
    }
    let target = target_dir.join(folder.file_name().ok_or(FAILED)?);
    rename_no_replace(&folder, &target).map_err(|error| rename_error(&target, error))?;
    Ok(target)
}

pub(super) fn rename_error(target: &Path, error: io::Error) -> String {
    match error.kind() {
        io::ErrorKind::AlreadyExists | io::ErrorKind::DirectoryNotEmpty => {
            exists_error(target, error)
        }
        io::ErrorKind::Unsupported => ui_err("CERT_FAILED").detail("noreplace_unsupported").into(),
        _ => file_error(error),
    }
}

#[tauri::command]
pub async fn cert_store_move(
    base_dir: String,
    folder: String,
    project: Option<String>,
) -> Result<String, String> {
    spawn_blocking(move || {
        move_request(&base_dir, &folder, project.as_deref())
            .map(|path| path.to_string_lossy().into_owned())
    })
    .await
    .map_err(|_| FAILED)?
}

/// Renames `from` to `to`, failing with AlreadyExists instead of replacing an existing entry
/// (also an empty folder). Windows: a rename on one volume keeps the folder's own DACL.
#[cfg(windows)]
pub(super) fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    use super::secure::win::wide;
    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS},
        Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW},
    };
    let (from, to) = (wide(from), wide(to));
    // SAFETY: both paths are NUL-terminated; without MOVEFILE_REPLACE_EXISTING an existing
    // target is never replaced.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) } != 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    let exists = [ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS].map(|code| code as i32);
    if error
        .raw_os_error()
        .is_some_and(|code| exists.contains(&code))
    {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, error));
    }
    Err(error)
}

/// Linux: renameat2 with RENAME_NOREPLACE. Without it (old kernel, file system without
/// support) the move is refused: check-then-rename could replace an empty folder.
#[cfg(target_os = "linux")]
pub(super) fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let from_c = CString::new(from.as_os_str().as_bytes())?;
    let to_c = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both paths are NUL-terminated C strings that outlive the call.
    let result = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            from_c.as_ptr(),
            libc::AT_FDCWD,
            to_c.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ENOSYS | libc::EINVAL) => Err(io::Error::new(io::ErrorKind::Unsupported, error)),
        _ => Err(error),
    }
}

/// Other systems have no atomic no-replace rename here: refuse instead of check-then-rename.
#[cfg(not(any(windows, target_os = "linux")))]
pub(super) fn rename_no_replace(_from: &Path, _to: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(dir: &Path) -> PathBuf {
        fs::create_dir(dir).unwrap();
        fs::write(dir.join("example.com.csr"), b"csr").unwrap();
        dir.to_path_buf()
    }

    fn base_str(path: &Path) -> &str {
        path.to_str().unwrap()
    }

    fn project_error() -> String {
        invalid("project").into()
    }

    fn missing_error() -> String {
        invalid("project_missing").into()
    }

    #[test]
    fn validates_project_names() {
        for name in [
            "Kunde A",
            "  trimmed  ",
            "a",
            "x".repeat(64).as_str(),
            "con-sole",
            "COM10",
            "LPT0",
            "nul_",
            "COM\u{B9}0",
            "CONIN",
            "conout$x",
            "LPT\u{2074}",
        ] {
            assert!(validate_project_name(name).is_ok(), "{name}");
        }
        assert_eq!(validate_project_name("  trimmed  ").unwrap(), "trimmed");
        for name in [
            "",
            "   ",
            "x".repeat(65).as_str(),
            "a/b",
            "a\\b",
            "a:b",
            "a*b",
            "a?b",
            "a\"b",
            "a<b",
            "a>b",
            "a|b",
            "a\tb",
            "a\u{7f}b",
            "a\u{202e}b",
            ".",
            "..",
            "name.",
            "name. ",
            "CON",
            "con",
            "con.txt",
            "Prn.tar.gz",
            "AUX",
            "nul",
            "COM1",
            "com9.log",
            "LPT1",
            "lpt5.x",
            "CONIN$",
            "conin$.txt",
            "CONOUT$",
            "Conout$.log",
            "COM\u{B9}",
            "com\u{B2}.txt",
            "COM\u{B3}",
            "LPT\u{B9}",
            "lpt\u{B2}",
            "LPT\u{B3}.tar.gz",
        ] {
            assert_eq!(
                validate_project_name(name).unwrap_err(),
                project_error(),
                "{name:?}"
            );
        }
        // Inner trailing space before the extension of a device name is still a device.
        assert!(validate_project_name("con .txt").is_err());
    }

    #[test]
    fn creates_projects_once_and_owner_only() {
        let temp = tempfile::tempdir().unwrap();
        let base = base_str(temp.path());
        let path = create_project(base, " Kunde A ").unwrap();
        assert_eq!(path, temp.path().join("Kunde A"));
        assert!(path.is_dir());
        #[cfg(windows)]
        {
            use windows_sys::Win32::Security::{CONTAINER_INHERIT_ACE, OBJECT_INHERIT_ACE};
            super::super::secure::tests::assert_owner_only(
                &path,
                OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE,
            );
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o700
            );
        }
        let error = create_project(base, "Kunde A").unwrap_err();
        assert!(error.starts_with("EXISTS"), "{error}");
        assert!(error.contains("Kunde A"), "{error}");
        // Differs only in case: refused on every platform, naming the existing folder.
        let error = create_project(base, "KUNDE a").unwrap_err();
        assert!(error.starts_with("EXISTS"), "{error}");
        assert!(error.contains("Kunde A"), "{error}");
        assert_eq!(
            create_project(base, "con.txt").unwrap_err(),
            project_error()
        );
        assert!(
            create_project(base_str(&temp.path().join("missing")), "x")
                .unwrap_err()
                .contains("base_dir")
        );
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
    }

    #[test]
    fn moves_requests_between_base_and_projects() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let base = base_str(root);
        create_project(base, "one").unwrap();
        create_project(base, "two").unwrap();
        let folder = request(&root.join("example.com-2026-12-03"));

        // Base -> project.
        let moved = move_request(base, folder.to_str().unwrap(), Some("one")).unwrap();
        assert_eq!(moved, root.join("one").join("example.com-2026-12-03"));
        assert!(moved.join("example.com.csr").is_file());
        assert!(!folder.exists());
        // Project -> other project.
        let moved = move_request(base, moved.to_str().unwrap(), Some("two")).unwrap();
        assert_eq!(moved, root.join("two").join("example.com-2026-12-03"));
        // Same place.
        assert_eq!(
            move_request(base, moved.to_str().unwrap(), Some("two")).unwrap_err(),
            String::from(invalid("same_place"))
        );
        // Project -> base.
        let moved = move_request(base, moved.to_str().unwrap(), None).unwrap();
        assert_eq!(moved, folder);
        assert_eq!(
            move_request(base, moved.to_str().unwrap(), None).unwrap_err(),
            String::from(invalid("same_place"))
        );
        // Invalid project names, and valid ones that are missing or no project folder.
        let other = request(&root.join("other.example-2026-12-03"));
        for (project, expected) in [
            ("..", project_error()),
            ("a/b", project_error()),
            ("con", project_error()),
            ("missing", missing_error()),
            ("other.example-2026-12-03", missing_error()),
        ] {
            assert_eq!(
                move_request(base, folder.to_str().unwrap(), Some(project)).unwrap_err(),
                expected,
                "{project}"
            );
        }
        assert!(other.is_dir() && folder.is_dir());
    }

    #[test]
    fn only_request_folders_move_and_only_with_request_files_into_the_base() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let base = base_str(root);
        create_project(base, "one").unwrap();
        let folder_error = String::from(invalid("folder"));
        // A base folder with a loose CA chain next to a request folder is a project.
        let mixed = root.join("mixed");
        fs::create_dir(&mixed).unwrap();
        fs::write(mixed.join("ca-chain.pem"), b"").unwrap();
        request(&mixed.join("r"));
        assert_eq!(
            move_request(base, mixed.to_str().unwrap(), Some("one")).unwrap_err(),
            folder_error
        );
        // Its request folder moves.
        let moved = move_request(base, mixed.join("r").to_str().unwrap(), Some("one")).unwrap();
        assert_eq!(moved, root.join("one").join("r"));
        // A request folder without request files may not go into the base folder, where it
        // would become a project folder.
        let empty = root.join("one").join("empty");
        fs::create_dir(&empty).unwrap();
        assert_eq!(
            move_request(base, empty.to_str().unwrap(), None).unwrap_err(),
            folder_error
        );
        create_project(base, "two").unwrap();
        assert_eq!(
            move_request(base, empty.to_str().unwrap(), Some("two")).unwrap(),
            root.join("two").join("empty")
        );
    }

    #[test]
    fn lists_valid_project_names_only() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        for folder in ["b-project", "a-project", "bad\u{202e}name", "request"] {
            fs::create_dir(root.join(folder)).unwrap();
        }
        fs::write(root.join("request").join("x.csr"), b"").unwrap();
        // Unreadable as a certificate, but never parsed here.
        fs::write(root.join("a-project").join("loose.crt.txt"), b"x").unwrap();
        assert_eq!(
            project_names(base_str(root)).unwrap(),
            ["a-project", "b-project"]
        );
        assert!(
            project_names(base_str(&root.join("missing")))
                .unwrap_err()
                .contains("base_dir")
        );
    }

    #[test]
    fn maps_rename_errors() {
        let target = Path::new("target");
        assert!(rename_error(target, io::ErrorKind::AlreadyExists.into()).starts_with("EXISTS"));
        assert!(
            rename_error(target, io::ErrorKind::DirectoryNotEmpty.into()).starts_with("EXISTS")
        );
        assert_eq!(
            rename_error(target, io::ErrorKind::Unsupported.into()),
            String::from(ui_err("CERT_FAILED").detail("noreplace_unsupported"))
        );
        assert!(
            rename_error(target, io::ErrorKind::PermissionDenied.into()).starts_with("CERT_FAILED")
        );
    }

    #[test]
    fn never_replaces_an_existing_target() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let base = base_str(root);
        create_project(base, "one").unwrap();
        let folder = request(&root.join("example.com-2026-12-03"));
        // An empty folder with the same name (rename(2) would replace it on Linux).
        let empty = root.join("one").join("example.com-2026-12-03");
        fs::create_dir(&empty).unwrap();
        let error = move_request(base, folder.to_str().unwrap(), Some("one")).unwrap_err();
        assert!(error.starts_with("EXISTS"), "{error}");
        assert!(folder.join("example.com.csr").is_file());
        assert_eq!(fs::read_dir(&empty).unwrap().count(), 0);
        // A file with the same name.
        fs::remove_dir(&empty).unwrap();
        fs::write(&empty, b"file").unwrap();
        let error = move_request(base, folder.to_str().unwrap(), Some("one")).unwrap_err();
        assert!(error.starts_with("EXISTS"), "{error}");
        assert_eq!(fs::read(&empty).unwrap(), b"file");
        assert!(folder.is_dir());
    }

    #[test]
    fn refuses_folders_outside_the_layout() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let base_dir = root.join("base");
        fs::create_dir(&base_dir).unwrap();
        let base = base_str(&base_dir);
        create_project(base, "one").unwrap();
        let outside = request(&root.join("outside"));
        let nested = request(&base_dir.join("req"));
        // A subfolder without request files keeps `req` a request folder; it is no request
        // folder of its own.
        let deep = nested.join("deep");
        fs::create_dir(&deep).unwrap();
        let deeper_in_project = base_dir.join("one").join("r").join("x");
        fs::create_dir_all(&deeper_in_project).unwrap();
        let folder_error = String::from(invalid("folder"));
        for folder in [
            outside.clone(),
            deep,
            deeper_in_project,
            // Not a request folder: a project folder itself.
            base_dir.join("one"),
            base_dir.join("missing"),
            base_dir.join("one").join("..").join("req"),
            PathBuf::from("relative"),
            base_dir.clone(),
        ] {
            assert_eq!(
                move_request(base, folder.to_str().unwrap(), Some("one")).unwrap_err(),
                folder_error,
                "{}",
                folder.display()
            );
        }
        assert!(outside.is_dir());

        // Symlinked request folder (Windows: only if symlinks may be created here).
        let link = base_dir.join("link-2026-12-03");
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(&outside, &link).is_ok();
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_dir(&outside, &link).is_ok();
        if linked {
            assert_eq!(
                move_request(base, link.to_str().unwrap(), Some("one")).unwrap_err(),
                folder_error
            );
            // Nor a request folder inside a symlinked project.
            let project_link = base_dir.join("linked-project");
            #[cfg(unix)]
            std::os::unix::fs::symlink(root, &project_link).unwrap();
            #[cfg(windows)]
            std::os::windows::fs::symlink_dir(root, &project_link).unwrap();
            assert_eq!(
                move_request(base, project_link.join("outside").to_str().unwrap(), None)
                    .unwrap_err(),
                folder_error
            );
            assert!(outside.join("example.com.csr").is_file());
        }
        // A symlinked project is no move target.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(base_dir.join("one"), base_dir.join("alias")).unwrap();
            assert_eq!(
                move_request(base, nested.to_str().unwrap(), Some("alias")).unwrap_err(),
                missing_error()
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn keeps_the_protected_dacl_when_moving() {
        use windows_sys::Win32::Security::{CONTAINER_INHERIT_ACE, OBJECT_INHERIT_ACE};
        let temp = tempfile::tempdir().unwrap();
        let base = base_str(temp.path());
        fs::create_dir(temp.path().join("open")).unwrap();
        let folder = request(&temp.path().join("example.com-2026-12-03"));
        restrict_to_user(&folder, true).unwrap();
        let moved = move_request(base, folder.to_str().unwrap(), Some("open")).unwrap();
        super::super::secure::tests::assert_owner_only(
            &moved,
            OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE,
        );
    }
}
