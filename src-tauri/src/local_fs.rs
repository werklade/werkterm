use crate::ssh::{DirEntry, DirListing};
use crate::ui_error::{UiError, ui_err};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

fn wsl_path_parts<'a>(distro: &str, path: &'a str) -> Result<Vec<&'a str>, String> {
    if distro.is_empty()
        || distro == "."
        || distro == ".."
        || distro
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
        || !path.starts_with('/')
        || path.contains('\\')
        || path.contains('\0')
    {
        return Err(ui_err("WSL_INVALID_PATH").into());
    }
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            value if value.contains(':') => return Err(ui_err("WSL_INVALID_PATH").into()),
            value => parts.push(value),
        }
    }
    Ok(parts)
}

#[cfg(test)]
fn wsl_unc_path(distro: &str, path: &str) -> Result<PathBuf, String> {
    Ok(wsl_unc_from_parts(distro, &wsl_path_parts(distro, path)?))
}

fn wsl_unc_from_parts(distro: &str, parts: &[&str]) -> PathBuf {
    let mut result = format!(r"\\wsl.localhost\{distro}");
    for part in parts {
        result.push('\\');
        result.push_str(part);
    }
    PathBuf::from(result)
}

fn decode_mount_field(field: &str) -> Option<String> {
    let mut bytes = field.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    while let Some((&byte, rest)) = bytes.split_first() {
        if let (b'\\', [a @ b'0'..=b'7', b @ b'0'..=b'7', c @ b'0'..=b'7', tail @ ..]) =
            (byte, rest)
        {
            let value = u16::from(a - b'0') * 64 + u16::from(b - b'0') * 8 + u16::from(c - b'0');
            decoded.push(u8::try_from(value).ok()?);
            bytes = tail;
        } else {
            if byte == b'\\' {
                return None;
            }
            decoded.push(byte);
            bytes = rest;
        }
    }
    String::from_utf8(decoded).ok()
}

struct Mount<'a> {
    id: u32,
    parent: u32,
    root: String,
    target: String,
    options: &'a str,
    fstype: &'a str,
    source: String,
    super_options: &'a str,
}

fn mount_path_components(path: &str) -> impl Iterator<Item = &str> + Clone {
    path.split('/').filter(|part| !part.is_empty())
}

fn valid_drive_component(part: &str) -> bool {
    !matches!(part, "" | "." | "..") && !part.contains([':', '\0', '\\', '/'])
}

fn valid_mount_path(path: &str) -> bool {
    path.starts_with('/')
        && !path.contains('\0')
        && mount_path_components(path).all(|part| !matches!(part, "." | ".."))
}

impl<'a> Mount<'a> {
    fn parse(line: &'a str) -> Option<Self> {
        if line.contains('\0') {
            return None;
        }
        // Spaces are escaped before " - ", but not in the 9p super options at the end.
        let (head, tail) = line.split_once(" - ")?;
        let mut fields = head.split(' ');
        let id = fields.next()?.parse().ok()?;
        let parent = fields.next()?.parse().ok()?;
        let (major, minor) = fields.next()?.split_once(':')?;
        major.parse::<u32>().ok()?;
        minor.parse::<u32>().ok()?;
        let root = decode_mount_field(fields.next()?)?;
        let target = decode_mount_field(fields.next()?)?;
        let options = fields.next()?;
        if fields.any(str::is_empty) {
            return None;
        }
        let mut fields = tail.splitn(3, ' ');
        let fstype = fields.next()?;
        let source = decode_mount_field(fields.next()?)?;
        let super_options = fields.next()?;
        if root.is_empty()
            || root.contains('\0')
            || !valid_mount_path(&target)
            || target.contains("//")
            || (target != "/" && target.ends_with('/'))
            || options.is_empty()
            || fstype.is_empty()
            || source.contains('\0')
            || super_options.is_empty()
        {
            return None;
        }
        Some(Self {
            id,
            parent,
            root,
            target,
            options,
            fstype,
            source,
            super_options,
        })
    }
}

fn wsl_drive_path(mountinfo: &str, parts: &[&str]) -> Option<PathBuf> {
    let mut ids = HashSet::new();
    let mut mounts = Vec::new();
    let mut children = HashMap::<_, Vec<_>>::new();
    for line in mountinfo.split('\n').filter(|line| !line.is_empty()) {
        let mount = Mount::parse(line)?;
        if !ids.insert(mount.id) {
            return None;
        }
        mounts.push(mount);
    }

    let mut roots = Vec::new();
    let mut selected = None;
    for mount in &mounts {
        if (mount.target == "/" && mount.id == mount.parent) || !ids.contains(&mount.parent) {
            roots.push(mount);
            if mount.target == "/" && selected.replace(mount).is_some() {
                return None;
            }
        } else {
            children.entry(mount.parent).or_default().push(mount);
        }
    }

    // With unique IDs and one parent per mount, any unreachable entry belongs
    // to a parent chain with a cycle.
    let mut reachable = 0;
    while let Some(mount) = roots.pop() {
        reachable += 1;
        if let Some(children) = children.get(&mount.id) {
            roots.extend(children);
        }
    }
    if reachable != mounts.len() {
        return None;
    }

    let mut mount = selected?;
    let mut length = 0;
    while let Some(next) = children.get(&mount.id).and_then(|children| {
        children
            .iter()
            .rev()
            .filter_map(|child| {
                let target = mount_path_components(&child.target);
                let length = target.clone().count();
                // An absolute path never enters a mount stacked on the root itself.
                (length > 0 && length <= parts.len() && target.eq(parts[..length].iter().copied()))
                    .then_some((*child, length))
            })
            .min_by_key(|(_, length)| *length)
    }) {
        (mount, length) = next;
    }

    if !(mount.fstype == "drvfs"
        || mount.fstype == "9p"
            && mount
                .super_options
                .split([',', ';'])
                .any(|token| token == "aname=drvfs"))
        || [mount.options, mount.super_options]
            .iter()
            .any(|options| options.split(',').any(|token| token == "ro"))
        || !mount.root.starts_with('/')
        || mount.root.ends_with("//deleted")
        || !parts.iter().all(|part| valid_drive_component(part))
    {
        return None;
    }
    let source = &mount.source;
    let [drive, b':', ..] = source.as_bytes() else {
        return None;
    };
    if !drive.is_ascii_alphabetic() {
        return None;
    }
    let rest = &source[2..];
    if !rest.is_empty() && !rest.starts_with(['\\', '/']) {
        return None;
    }
    let source_parts = rest.split(['\\', '/']).filter(|part| !part.is_empty());
    let mut result = format!("\\\\?\\{}:\\", drive.to_ascii_uppercase() as char);
    for (index, part) in source_parts
        .chain(mount_path_components(&mount.root))
        .chain(parts[length..].iter().copied())
        .enumerate()
    {
        if !valid_drive_component(part) {
            return None;
        }
        if index != 0 {
            result.push('\\');
        }
        result.push_str(part);
    }
    Some(PathBuf::from(result))
}

pub fn wsl_local_path(distro: &str, path: &str) -> Result<PathBuf, String> {
    let parts = wsl_path_parts(distro, path)?;
    const LIMIT: usize = 1024 * 1024;
    let mountinfo_path = wsl_unc_from_parts(distro, &["proc", "1", "mountinfo"]);
    let mut mountinfo = String::new();
    if std::fs::File::open(mountinfo_path)
        .and_then(|file| file.take(LIMIT as u64).read_to_string(&mut mountinfo))
        .is_ok()
        && mountinfo.len() < LIMIT
        && let Some(drive_path) = wsl_drive_path(&mountinfo, &parts)
    {
        return Ok(drive_path);
    }
    Ok(wsl_unc_from_parts(distro, &parts))
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn parse_realpath_output(stdout: &[u8]) -> Option<String> {
    let path = std::str::from_utf8(stdout).ok()?;
    let path = path.strip_suffix('\n').unwrap_or(path);
    if path.starts_with('/') && !path.contains(['\n', '\0', '\\']) {
        Some(path.to_owned())
    } else {
        None
    }
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn parse_symlink_dir_names(stdout: &[u8]) -> HashSet<String> {
    stdout
        .split(|&byte| byte == 0)
        .filter_map(|name| std::str::from_utf8(name).ok())
        .filter(|name| !matches!(*name, "" | "." | "..") && !name.contains('/'))
        .map(str::to_owned)
        .collect()
}

#[cfg(windows)]
fn wsl_exec(distro: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    let mut command = Command::new("wsl.exe");
    command
        .creation_flags(0x0800_0000)
        .stdin(Stdio::null())
        .args(["-d", distro, "--exec"]);
    command
}

#[cfg(windows)]
fn wsl_realpath(distro: &str, path: &str) -> Option<String> {
    wsl_path_parts(distro, path).ok()?;
    let output = wsl_exec(distro)
        .args(["realpath", "-e", "--", path])
        .output()
        .ok()?;
    if output.status.success() {
        parse_realpath_output(&output.stdout)
    } else {
        None
    }
}

#[cfg(not(windows))]
fn wsl_realpath(_distro: &str, _path: &str) -> Option<String> {
    None
}

#[cfg(windows)]
fn wsl_symlink_dirs(distro: &str, dir: &str) -> HashSet<String> {
    if wsl_path_parts(distro, dir).is_err() {
        return HashSet::new();
    }
    match wsl_exec(distro)
        .args([
            "find",
            dir,
            "-mindepth",
            "1",
            "-maxdepth",
            "1",
            "-type",
            "l",
            "-xtype",
            "d",
            "-printf",
            "%f\\0",
        ])
        .output()
    {
        Ok(output) if output.status.success() => parse_symlink_dir_names(&output.stdout),
        _ => HashSet::new(),
    }
}

#[cfg(not(windows))]
fn wsl_symlink_dirs(_distro: &str, _dir: &str) -> HashSet<String> {
    HashSet::new()
}

pub fn wsl_resolved_local_path(distro: &str, path: &str) -> Option<PathBuf> {
    wsl_local_path(distro, &wsl_realpath(distro, path)?).ok()
}

/// Drop the Windows verbatim prefix that `canonicalize` adds (`\\?\C:\x`, `\\?\UNC\srv\x`).
fn display_local_path(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        path.to_owned()
    }
}

pub fn list_local_dir(path: String, wsl_distro: Option<String>) -> Result<DirListing, String> {
    let (directory, mut display_path) = if let Some(distro) = &wsl_distro {
        if !cfg!(windows) {
            return Err(ui_err("WSL_WINDOWS_ONLY").into());
        }
        let directory = wsl_local_path(distro, &path)?;
        (directory, path)
    } else {
        let directory = if path.is_empty() {
            std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
                .map(PathBuf::from)
                .ok_or_else(|| String::from(ui_err("HOME_NOT_FOUND")))?
        } else {
            PathBuf::from(path)
        };
        let directory = directory
            .canonicalize()
            .map_err(|error| String::from(UiError::new("LOCAL_FS_RESOLVE").detail(error)))?;
        let display_path = display_local_path(&directory.to_string_lossy());
        (directory, display_path)
    };
    let directory_entries = std::fs::read_dir(&directory)
        .or_else(|original_error| {
            if let Some(distro) = &wsl_distro
                && let Some(resolved) = wsl_realpath(distro, &display_path)
                && resolved != display_path
                && let Ok(directory) = wsl_local_path(distro, &resolved)
                && let Ok(directory_entries) = std::fs::read_dir(directory)
            {
                display_path = resolved;
                return Ok(directory_entries);
            }
            Err(original_error)
        })
        .map_err(|error| String::from(UiError::new("LOCAL_FS_READ_DIR").detail(error)))?;
    let mut entries = Vec::new();
    for entry in directory_entries {
        let entry =
            entry.map_err(|error| String::from(UiError::new("LOCAL_FS_READ_DIR").detail(error)))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "." || name == ".." {
            continue;
        }
        // Windows denies opening drive mounts in the WSL share (/mnt/c); the listing itself has the data.
        let metadata = std::fs::symlink_metadata(entry.path())
            .or_else(|_| entry.metadata())
            .map_err(|error| String::from(UiError::new("LOCAL_FS_METADATA").detail(error)))?;
        let kind = if metadata.is_symlink() {
            "symlink"
        } else if metadata.is_dir() {
            "dir"
        } else if metadata.is_file() {
            "file"
        } else {
            "other"
        };
        entries.push(DirEntry {
            #[cfg(unix)]
            uid: Some(std::os::unix::fs::MetadataExt::uid(&metadata)),
            #[cfg(not(unix))]
            uid: None,
            #[cfg(unix)]
            gid: Some(std::os::unix::fs::MetadataExt::gid(&metadata)),
            #[cfg(not(unix))]
            gid: None,
            user: None,
            group: None,
            name,
            kind: kind.to_owned(),
            size: metadata.len(),
            permissions: permissions(&metadata),
            modified: metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|time| time.as_secs()),
            target_is_dir: wsl_distro.is_none() && metadata.is_symlink() && entry.path().is_dir(),
        });
    }
    if let Some(distro) = &wsl_distro
        && entries.iter().any(|entry| entry.kind == "symlink")
    {
        let symlink_dirs = wsl_symlink_dirs(distro, &display_path);
        for entry in &mut entries {
            if entry.kind == "symlink" {
                entry.target_is_dir = symlink_dirs.contains(&entry.name);
            }
        }
    }
    entries.sort_by(|a, b| {
        (a.kind != "dir")
            .cmp(&(b.kind != "dir"))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(DirListing {
        sudo: false,
        path: display_path,
        mode: "local".to_owned(),
        entries,
    })
}

#[cfg(unix)]
fn permissions(metadata: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o7777
}

#[cfg(not(unix))]
fn permissions(metadata: &std::fs::Metadata) -> u32 {
    let mode = if metadata.is_dir() { 0o755 } else { 0o644 };
    if metadata.permissions().readonly() {
        mode & !0o222
    } else {
        mode
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_realpath_output() {
        for (output, expected) in [
            (&b"/"[..], "/"),
            (b"/home/alice", "/home/alice"),
            ("/home/alice/café\n".as_bytes(), "/home/alice/café"),
        ] {
            assert_eq!(parse_realpath_output(output).as_deref(), Some(expected));
        }
        for output in [
            &b""[..],
            b"\n",
            b"home/alice\n",
            b"/home\n/alice",
            b"/home\n\n",
            b"/home\0alice",
            b"/home\\alice",
            b"/home/\xff",
        ] {
            assert_eq!(parse_realpath_output(output), None);
        }
    }

    #[test]
    fn parses_symlink_dir_names() {
        assert!(parse_symlink_dir_names(b"").is_empty());
        assert_eq!(
            parse_symlink_dir_names(
                b"first\0\0.\0..\0nested/name\0\xff\0with\nnewline\0first\0last\0"
            ),
            HashSet::from([
                "first".to_owned(),
                "with\nnewline".to_owned(),
                "last".to_owned()
            ])
        );
    }

    #[test]
    fn display_path_drops_verbatim_prefix() {
        assert_eq!(display_local_path(r"\\?\C:\Users\alice"), r"C:\Users\alice");
        assert_eq!(display_local_path(r"\\?\UNC\srv\share"), r"\\srv\share");
        assert_eq!(display_local_path("/home/alice"), "/home/alice");
    }

    #[test]
    fn converts_wsl_paths_without_escaping_share() {
        assert_eq!(
            wsl_unc_path("Ubuntu", "/home/alice").unwrap(),
            PathBuf::from(r"\\wsl.localhost\Ubuntu\home\alice")
        );
        assert_eq!(
            wsl_unc_path("Ubuntu-24.04", "/").unwrap(),
            PathBuf::from(r"\\wsl.localhost\Ubuntu-24.04")
        );
        assert_eq!(
            wsl_unc_path("Ubuntu", "/../../home").unwrap(),
            PathBuf::from(r"\\wsl.localhost\Ubuntu\home")
        );
        for (distro, path) in [
            ("", "/"),
            ("../x", "/"),
            ("Ubuntu", "relative"),
            ("Ubuntu", "/a\\b"),
            ("Ubuntu", "/a:b"),
        ] {
            assert_eq!(wsl_unc_path(distro, path).unwrap_err(), "WSL_INVALID_PATH");
        }
    }

    const ROOT: &str = "260 1 0:1 / / rw - ext4 /dev/root rw";
    const C_MOUNT: &str =
        r"261 260 0:70 / /mnt/c rw,noatime - 9p C:\134 rw,aname=drvfs;path=C:\;uid=1000";

    #[test]
    fn resolves_wsl_drive_paths() {
        let mounts = format!(
            r"{C_MOUNT}
262 260 0:71 / /mnt/d rw - 9p d:\134 rw,aname=drvfs
263 260 0:70 / /win/c rw - drvfs C: rw
264 260 0:70 / /c rw - drvfs C:\134base\040dir/sub rw
265 260 0:71 / /space\040dir rw - drvfs D:/base rw
359 260 0:70 /Windows /media rw,noatime - 9p C:\134 rw,aname=drvfs;path=C:\;uid=1000
360 260 0:72 net:[123] /network rw - nsfs nsfs rw
{ROOT}"
        );
        for (path, expected) in [
            ("/mnt/c", r"\\?\C:\"),
            ("/mnt/c/Users/Alice", r"\\?\C:\Users\Alice"),
            ("/mnt/c/dir/../NUL. ", r"\\?\C:\NUL. "),
            ("/mnt/d", r"\\?\D:\"),
            ("/win/c/folder", r"\\?\C:\folder"),
            ("/c/file", r"\\?\C:\base dir\sub\file"),
            ("/space dir/folder", r"\\?\D:\base\folder"),
            ("/media/win.ini", r"\\?\C:\Windows\win.ini"),
        ] {
            let parts = wsl_path_parts("Ubuntu", path).unwrap();
            assert_eq!(wsl_drive_path(&mounts, &parts), Some(expected.into()));
        }
        assert_eq!(wsl_drive_path(&mounts, &["network"]), None);
        assert_eq!(
            wsl_drive_path("260 260 0:1 / / rw - drvfs E: rw", &[]),
            Some(r"\\?\E:\".into())
        );
    }

    #[test]
    fn follows_visible_mounts_in_parent_order() {
        let mounts = format!("{ROOT}\n{C_MOUNT}");
        for (extra, parts) in [
            ("262 260 0:71 / /mnt rw - tmpfs tmpfs rw", &["mnt", "c"][..]),
            (
                "262 261 0:71 / /mnt/c/cache rw - tmpfs tmpfs rw",
                &["mnt", "c", "cache", "x"],
            ),
            ("", &["mnt", "cd"]),
            ("", &["mnt", "C"]),
        ] {
            assert_eq!(wsl_drive_path(&format!("{mounts}\n{extra}"), parts), None);
        }
        let stacked = format!(
            "{mounts}\n263 262 0:72 / /mnt/c rw - drvfs E: rw\n262 261 0:71 / /mnt/c rw - drvfs D: rw"
        );
        assert_eq!(
            wsl_drive_path(&stacked, &["mnt", "c"]),
            Some(r"\\?\E:\".into())
        );

        let tied = format!("{mounts}\n262 260 0:71 / /mnt/c rw shared:1 master:2 - drvfs D: rw");
        assert_eq!(
            wsl_drive_path(&tied, &["mnt", "c"]),
            Some(r"\\?\D:\".into())
        );

        let empty_source = "263 260 0:72 / /other rw - tmpfs  rw";
        assert_eq!(
            wsl_drive_path(&format!("{mounts}\n{empty_source}"), &["mnt", "c"]),
            Some(r"\\?\C:\".into())
        );
    }

    #[test]
    fn rejects_invalid_mount_tables() {
        for line in [
            "262 260 0:71 / /other rw - tmpfs tmpfs",
            "x 260 0:71 / /other rw - tmpfs tmpfs rw",
            "262 260 0:71 / other rw - tmpfs tmpfs rw",
            r"262 260 0:71 / /other\777 rw - tmpfs tmpfs rw",
            r"262 260 0:71 / /other rw - tmpfs bad\08x rw",
            "261 260 0:71 / /other rw - tmpfs tmpfs rw",
            "262 1 0:71 / / rw - tmpfs tmpfs rw",
            "262 262 0:71 / /other rw - tmpfs tmpfs rw",
            "262 263 0:71 / /other rw - tmpfs tmpfs rw\n263 262 0:72 / /other/sub rw - tmpfs tmpfs rw",
        ] {
            assert_eq!(
                wsl_drive_path(&format!("{ROOT}\n{C_MOUNT}\n{line}"), &["mnt", "c"]),
                None,
                "{line}"
            );
        }
        assert_eq!(wsl_drive_path(C_MOUNT, &["mnt", "c"]), None);
    }

    #[test]
    fn rejects_unusable_selected_mounts() {
        for fields in [
            r"/ /mnt/c rw - drvfs \134\134server\134share rw",
            "/ /mnt/c rw - 9p C: rw,aname=other;path=aname=drvfs",
            "/ /mnt/c rw - 9p C: rw,aname=drvfs-other",
            "/ /mnt/c ro,noatime - drvfs C: rw",
            "/ /mnt/c rw - 9p C: rw,aname=drvfs,ro",
            "/ /mnt/c rw - drvfs  rw",
            "/root//deleted /mnt/c rw - drvfs C: rw",
            r"/root\134sub /mnt/c rw - drvfs C: rw",
            "/ /mnt/c rw - drvfs C:relative rw",
            "/ /mnt/c rw - drvfs C:/../sub rw",
            "/ /mnt/c rw - drvfs C:/./sub rw",
            "/ /mnt/c rw - drvfs C:/other: rw",
            r"/ /mnt/c rw - drvfs C:/nul\000 rw",
        ] {
            assert_eq!(
                wsl_drive_path(&format!("{ROOT}\n261 260 0:70 {fields}"), &["mnt", "c"]),
                None,
                "{fields}"
            );
        }
        assert_eq!(
            wsl_drive_path(&format!("{ROOT}\n{C_MOUNT}"), &["mnt", "c", r"dir\file"]),
            None
        );
    }

    #[test]
    fn handles_measured_kernel_mountinfo() {
        let base = r"260 67 8:32 / / rw - ext4 /dev/sdc rw
354 260 0:70 / /mnt/c rw,noatime - 9p C:\134 rw,aname=drvfs;path=C:\;uid=1000";
        let spaces = format!(
            "{base}\n{}",
            r"383 260 0:84 / /media rw,relatime - 9p C:\134Program\040Files rw,aname=drvfs;path=C:\Program Files;symlinkroot=/mnt/,cache=0x5"
        );
        let cgroup = format!("{base}\n278 260 0:25 /.. /sys/fs/cgroup rw - cgroup2 cgroup rw");
        let root_tmpfs = format!("{base}\n390 260 0:90 / / rw - tmpfs none rw");
        for table in [&spaces, &cgroup, &root_tmpfs] {
            assert_eq!(
                wsl_drive_path(table, &["mnt", "c"]),
                Some(r"\\?\C:\".into()),
                "{table}"
            );
        }
        assert_eq!(
            wsl_drive_path(&spaces, &["media", "x"]),
            Some(r"\\?\C:\Program Files\x".into())
        );
        let root_bind = format!(
            "{base}\n{}",
            r"383 260 0:70 /Windows / rw - 9p C:\134 rw,aname=drvfs"
        );
        assert_eq!(wsl_drive_path(&root_bind, &["home", "x"]), None);
        let escape = format!(
            "{base}\n{}",
            r"391 260 0:70 /../x /media rw - 9p C:\134 rw,aname=drvfs"
        );
        assert_eq!(wsl_drive_path(&escape, &["media", "x"]), None);
    }

    #[test]
    fn lists_and_sorts_temp_directory() {
        let directory = std::env::temp_dir().join(format!(
            "werkterm-local-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&directory).unwrap();
        std::fs::create_dir(directory.join("zFolder")).unwrap();
        std::fs::write(directory.join("Beta file"), b"hello").unwrap();
        std::fs::write(directory.join("alpha"), b"x").unwrap();
        let listing = list_local_dir(directory.to_string_lossy().into_owned(), None).unwrap();
        assert_eq!(listing.mode, "local");
        assert_eq!(
            listing
                .entries
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            ["zFolder", "alpha", "Beta file"]
        );
        assert_eq!(listing.entries[0].kind, "dir");
        assert_eq!(listing.entries[2].size, 5);
        assert!(listing.entries[2].modified.is_some());
        assert_eq!(listing.entries[2].permissions & !0o7777, 0);
        std::fs::remove_dir_all(directory).unwrap();
    }
}

/// Save-dialog callers have already confirmed replacement of existing files.
#[tauri::command]
pub fn save_text_file(path: String, contents: String) -> Result<(), String> {
    let path = PathBuf::from(path);
    if !path.is_absolute() {
        return Err(ui_err("PATH_NOT_ABSOLUTE").into());
    }
    std::fs::write(path, contents.as_bytes())
        .map_err(|error| UiError::new("FILE_ACCESS_FAILED").detail(error).into())
}

#[cfg(test)]
mod export_tests {
    #[test]
    fn rejects_relative_export_path() {
        assert_eq!(
            super::save_text_file("relative.txt".into(), "text".into()).unwrap_err(),
            "PATH_NOT_ABSOLUTE"
        );
    }
}
