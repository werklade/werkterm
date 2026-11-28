use crate::pty::{PtyError, ShellKind, ShellSpec};
#[cfg(any(windows, test))]
use crate::pty::{bash_osc7_startup, powershell_args};
use crate::ui_error::ui_err;
use serde::Serialize;
#[cfg(any(windows, test))]
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShellProfile {
    pub id: String,
    pub kind: ShellKind,
    pub label: String,
    pub version: Option<String>,
    pub is_default: bool,
    /// Runs as administrator through the UAC helper (id prefix [`ADMIN_PREFIX`], Windows only).
    pub elevated: bool,
}

/// Id prefix of administrator profiles: `admin:cmd`, `admin:powershell`, `admin:pwsh:<path>`.
pub(crate) const ADMIN_PREFIX: &str = "admin:";

/// Base profile id of an administrator profile, `None` for ordinary profiles.
pub(crate) fn admin_base(id: &str) -> Option<&str> {
    id.strip_prefix(ADMIN_PREFIX)
}

/// The administrator variant of a local profile.
#[cfg(any(windows, test))]
fn admin_variant(profile: &ShellProfile) -> ShellProfile {
    ShellProfile {
        id: format!("{ADMIN_PREFIX}{}", profile.id),
        is_default: false,
        elevated: true,
        ..profile.clone()
    }
}

/// Adds an administrator entry after every local shell whose program lies in a folder only
/// administrators can change. An elevated start of a user-writable program (e.g. a pwsh in
/// the user profile) would let any process of the user plant code that later runs elevated.
#[cfg(any(windows, test))]
fn with_admin_profiles(
    profiles: Vec<(ShellProfile, Option<PathBuf>)>,
    protected: impl Fn(&Path) -> bool,
) -> Vec<ShellProfile> {
    let mut out = Vec::with_capacity(profiles.len() * 2);
    for (profile, program) in profiles {
        let admin = program
            .as_deref()
            .is_some_and(&protected)
            .then(|| admin_variant(&profile));
        out.push(profile);
        out.extend(admin);
    }
    out
}

/// True when `path` (canonical) lies below one of `roots` (canonical).
#[cfg(any(windows, test))]
fn below_any(path: &Path, roots: &[PathBuf]) -> bool {
    let key = path_key(path);
    roots.iter().any(|root| {
        let root = path_key(root);
        let root = root.trim_end_matches(['\\', '/']);
        !root.is_empty()
            && key.len() > root.len()
            && key.starts_with(root)
            && matches!(key.as_bytes()[root.len()], b'\\' | b'/')
    })
}

#[derive(Debug, PartialEq, Eq)]
pub struct WslDistro {
    pub name: String,
    pub default: bool,
    pub running: bool,
    pub version: Option<u8>,
}

pub fn parse_wsl_list(output: &[u8]) -> Vec<WslDistro> {
    let bytes = output.strip_prefix(&[0xff, 0xfe]).unwrap_or(output);
    let decoded = if bytes.len() != output.len()
        || (bytes.len() >= 2 && bytes.iter().take(64).skip(1).step_by(2).all(|&b| b == 0))
    {
        String::from_utf16_lossy(
            &bytes
                .as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(u16::from_le_bytes)
                .collect::<Vec<_>>(),
        )
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };

    decoded
        .replace('\0', "")
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .skip(1)
        .filter_map(|line| {
            let default = line.starts_with('*');
            let mut fields = line.strip_prefix('*').unwrap_or(line).split_whitespace();
            let name = fields.next()?;
            let version: u8 = fields.next_back()?.parse().ok()?;
            let state = fields.next()?;
            if name.to_ascii_lowercase().starts_with("docker-desktop") {
                return None;
            }
            Some(WslDistro {
                name: name.to_owned(),
                default,
                running: state.eq_ignore_ascii_case("Running") && fields.next().is_none(),
                version: Some(version),
            })
        })
        .collect()
}

#[cfg(any(windows, test))]
fn path_key(path: &Path) -> String {
    let key = path.to_string_lossy().to_lowercase();
    #[cfg(windows)]
    let key = key.replace('/', "\\");
    key
}

#[cfg(any(windows, test))]
fn pwsh_candidates(
    path_var: Option<&OsStr>,
    program_files: Option<&Path>,
    local_app_data: Option<&Path>,
    exists: impl Fn(&Path) -> bool,
) -> Vec<PathBuf> {
    let alias =
        local_app_data.map(|dir| dir.join("Microsoft").join("WindowsApps").join("pwsh.exe"));
    let alias_key = alias.as_deref().map(|path| {
        std::path::absolute(path).map_or_else(|_| path_key(path), |absolute| path_key(&absolute))
    });
    let from_path = path_var
        .into_iter()
        .flat_map(std::env::split_paths)
        .map(|dir| dir.join("pwsh.exe"));
    let mut installations: Vec<_> = program_files
        .and_then(|dir| dir.join("PowerShell").read_dir().ok())
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path().join("pwsh.exe"))
        .collect();
    installations.sort();

    let mut seen = std::collections::HashSet::new();
    let mut candidates: Vec<_> = from_path
        .chain(installations)
        .filter_map(|path| {
            let path = std::path::absolute(&path).unwrap_or(path);
            if alias_key
                .as_ref()
                .is_some_and(|key| *key == path_key(&path))
                || !exists(&path)
            {
                return None;
            }
            let path = path.canonicalize().unwrap_or(path);
            seen.insert(path_key(&path)).then_some(path)
        })
        .collect();
    if candidates.is_empty() {
        candidates.extend(alias.filter(|path| exists(path)));
    }
    candidates
}

fn profile_missing(id: &str) -> PtyError {
    let id = admin_base(id).unwrap_or(id);
    let name = id
        .strip_prefix("pwsh:")
        .or_else(|| id.strip_prefix("wsl:"))
        .unwrap_or(id);
    PtyError::Operation(ui_err("PTY_PROFILE_MISSING").arg("name", name))
}

#[cfg(any(windows, test))]
fn resolve_profile(
    id: &str,
    kind: ShellKind,
    shell_integration: bool,
    cmd: impl FnOnce() -> Option<PathBuf>,
    powershell: impl FnOnce() -> Option<PathBuf>,
    pwsh: impl FnOnce() -> Vec<PathBuf>,
    wsl_available: impl FnOnce() -> bool,
) -> Result<ShellSpec, PtyError> {
    let missing = || profile_missing(id);
    let (program, args) = match (kind, id) {
        (ShellKind::Local, "cmd") => (
            cmd().ok_or_else(missing)?.to_string_lossy().into_owned(),
            Vec::new(),
        ),
        (ShellKind::Local, "powershell") => (
            powershell()
                .ok_or_else(missing)?
                .to_string_lossy()
                .into_owned(),
            powershell_args(shell_integration),
        ),
        (ShellKind::Local, _) => {
            let requested = id.strip_prefix("pwsh:").ok_or_else(missing)?.to_lowercase();
            let candidate = pwsh()
                .into_iter()
                .find(|path| path.to_string_lossy().to_lowercase() == requested)
                .ok_or_else(missing)?;
            (
                candidate.to_string_lossy().into_owned(),
                powershell_args(shell_integration),
            )
        }
        (ShellKind::Wsl, _) => {
            let name = id.strip_prefix("wsl:").ok_or_else(missing)?;
            if !valid_wsl_name(name) || !wsl_available() {
                return Err(missing());
            }
            let mut args = vec!["-d".to_owned(), name.to_owned()];
            if shell_integration {
                args.extend(["-e".into(), "bash".into(), "-c".into(), bash_osc7_startup()]);
            }
            ("wsl.exe".into(), args)
        }
    };
    Ok(ShellSpec {
        program,
        args,
        env: Vec::new(),
    })
}

/// Resolves an administrator profile from its base id; only local Windows shells in a
/// protected folder qualify.
#[cfg(any(windows, test))]
fn resolve_admin(
    base: &str,
    kind: ShellKind,
    resolve: impl FnOnce(&str) -> Result<ShellSpec, PtyError>,
    protected: impl Fn(&Path) -> bool,
) -> Result<ShellSpec, PtyError> {
    if kind != ShellKind::Local || base.starts_with("wsl:") || admin_base(base).is_some() {
        return Err(profile_missing(base));
    }
    let spec = resolve(base)?;
    if !protected(Path::new(&spec.program)) {
        return Err(PtyError::Operation(
            ui_err("PTY_ELEVATE_UNSAFE_PATH").arg("name", spec.program.clone()),
        ));
    }
    Ok(spec)
}

#[cfg(any(windows, test))]
fn valid_wsl_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name.chars().count() <= 64
        && !name.chars().any(|c| c.is_whitespace() || c.is_control())
}

#[cfg(any(windows, test))]
fn powershell_path(system_root: &Path) -> PathBuf {
    system_root
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe")
}

pub fn detect_profiles() -> Vec<ShellProfile> {
    #[cfg(windows)]
    {
        windows::detect()
    }
    #[cfg(not(windows))]
    Vec::new()
}

pub(crate) fn resolve_installed_profile(
    id: &str,
    kind: ShellKind,
    shell_integration: bool,
) -> Result<ShellSpec, PtyError> {
    #[cfg(windows)]
    {
        let resolve = |id: &str| {
            resolve_profile(
                id,
                kind,
                shell_integration,
                || windows::cmd_path(&windows::system_root()),
                || windows::installed_powershell(&windows::system_root()),
                windows::installed_pwsh_candidates,
                || crate::pty::program_in_path("wsl.exe"),
            )
        };
        match admin_base(id) {
            Some(base) => resolve_admin(base, kind, resolve, windows::protected_program),
            None => resolve(id),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (kind, shell_integration);
        Err(profile_missing(id))
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::ffi::c_void;
    use std::io::Read;
    use std::os::windows::{ffi::OsStrExt, process::CommandExt};
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
    };

    pub(super) fn system_root() -> PathBuf {
        std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_default()
    }

    pub(super) fn cmd_path(system_root: &Path) -> Option<PathBuf> {
        Some(system_root.join("System32").join("cmd.exe"))
            .filter(|path| path.is_absolute() && path.is_file())
            .or_else(|| {
                let path = std::path::absolute(std::env::var_os("ComSpec")?).ok()?;
                path.is_file().then_some(path)
            })
    }

    pub(super) fn installed_powershell(system_root: &Path) -> Option<PathBuf> {
        let path = powershell_path(system_root);
        (system_root.is_absolute() && path.is_file()).then_some(path)
    }

    /// Folders only administrators can change: %SystemRoot% and the Program Files folders.
    fn protected_roots() -> Vec<PathBuf> {
        [
            "SystemRoot",
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramW6432",
        ]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .filter(|root| root.is_absolute())
        .filter_map(|root| root.canonicalize().ok())
        .collect()
    }

    /// The program, with links resolved, lies in a protected folder.
    pub(super) fn protected_program(path: &Path) -> bool {
        path.is_absolute()
            && path
                .canonicalize()
                .is_ok_and(|path| below_any(&path, &protected_roots()))
    }

    pub(super) fn installed_pwsh_candidates() -> Vec<PathBuf> {
        pwsh_candidates(
            std::env::var_os("PATH").as_deref(),
            std::env::var_os("ProgramFiles").as_deref().map(Path::new),
            std::env::var_os("LOCALAPPDATA").as_deref().map(Path::new),
            |path| {
                path.symlink_metadata()
                    .is_ok_and(|metadata| !metadata.is_dir())
            },
        )
    }

    pub(super) fn detect() -> Vec<ShellProfile> {
        let system_root = system_root();
        let cmd_path = cmd_path(&system_root);
        let candidates = installed_pwsh_candidates();
        let mut pwsh: Vec<_> = candidates
            .into_iter()
            .map(|path| {
                let version = product_version(&path);
                let preview = version
                    .as_ref()
                    .is_some_and(|value| value.to_lowercase().contains("preview"))
                    || path
                        .parent()
                        .and_then(Path::file_name)
                        .is_some_and(|folder| {
                            folder.to_string_lossy().to_lowercase().contains("preview")
                        });
                let label = match &version {
                    Some(value) => format!("PowerShell {value}"),
                    None if preview => "PowerShell 7 (Preview)".to_owned(),
                    None => "PowerShell 7".to_owned(),
                };
                let version_numbers = version.as_deref().map(|value| {
                    value
                        .split(|c: char| !c.is_ascii_digit())
                        .filter_map(|part| part.parse::<u32>().ok())
                        .collect::<Vec<_>>()
                });
                (
                    preview,
                    version_numbers,
                    ShellProfile {
                        id: format!("pwsh:{}", path.display()),
                        kind: ShellKind::Local,
                        label,
                        version,
                        is_default: false,
                        elevated: false,
                    },
                    path,
                )
            })
            .collect();
        pwsh.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
        let mut local: Vec<_> = pwsh
            .into_iter()
            .map(|(_, _, profile, path)| (profile, Some(path)))
            .collect();

        if let Some(path) = installed_powershell(&system_root) {
            local.push((
                ShellProfile {
                    id: "powershell".into(),
                    kind: ShellKind::Local,
                    label: "Windows PowerShell 5.1".into(),
                    version: Some("5.1".into()),
                    is_default: false,
                    elevated: false,
                },
                Some(path),
            ));
        }
        if let Some(path) = cmd_path {
            local.push((
                ShellProfile {
                    id: "cmd".into(),
                    kind: ShellKind::Local,
                    label: "cmd".into(),
                    version: None,
                    is_default: false,
                    elevated: false,
                },
                Some(path),
            ));
        }
        let mut profiles = with_admin_profiles(local, protected_program);

        let mut distros = wsl_output().map_or_else(Vec::new, |bytes| parse_wsl_list(&bytes));
        distros.sort_by_cached_key(|distro| (!distro.default, distro.name.to_lowercase()));
        profiles.extend(distros.into_iter().map(|distro| ShellProfile {
            id: format!("wsl:{}", distro.name),
            kind: ShellKind::Wsl,
            label: distro.name,
            version: distro.version.map(|version| version.to_string()),
            is_default: distro.default,
            elevated: false,
        }));
        profiles
    }

    fn wsl_output() -> Option<Vec<u8>> {
        if !crate::pty::program_in_path("wsl.exe") {
            return None;
        }
        let mut child = Command::new("wsl.exe")
            .args(["--list", "--verbose"])
            .creation_flags(0x0800_0000)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut stdout = child.stdout.take().expect("stdout was piped");
        // Drain the pipe concurrently so large listings can finish before the deadline.
        let (send, receive) = mpsc::channel();
        let reader = thread::Builder::new().spawn(move || {
            let mut bytes = Vec::new();
            if stdout.read_to_end(&mut bytes).is_ok() {
                let _ = send.send(bytes);
            }
        });
        if reader.is_ok() {
            loop {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    break;
                }
                match child.try_wait() {
                    Ok(Some(status)) => {
                        return status
                            .success()
                            .then(|| {
                                receive
                                    .recv_timeout(
                                        deadline.saturating_duration_since(Instant::now()),
                                    )
                                    .ok()
                            })
                            .flatten();
                    }
                    Ok(None) => thread::sleep(remaining.min(Duration::from_millis(20))),
                    Err(_) => break,
                }
            }
        }
        let _ = child.kill();
        // Reap the process without extending the caller's deadline.
        let _ = thread::Builder::new().spawn(move || child.wait());
        None
    }

    fn product_version(path: &Path) -> Option<String> {
        let filename: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: filename is NUL-terminated and the output handle is optional.
        let size = unsafe { GetFileVersionInfoSizeW(filename.as_ptr(), std::ptr::null_mut()) };
        if size == 0 {
            return None;
        }
        let mut buffer = vec![0_u32; (size as usize).div_ceil(4)];
        // SAFETY: buffer is writable for at least size bytes.
        if unsafe { GetFileVersionInfoW(filename.as_ptr(), 0, size, buffer.as_mut_ptr().cast()) }
            == 0
        {
            return None;
        }

        let query = |key: &str| -> Option<(*mut c_void, usize)> {
            let key: Vec<_> = key.encode_utf16().chain([0]).collect();
            let mut data = std::ptr::null_mut();
            let mut length = 0;
            // SAFETY: buffer holds a version resource and key is NUL-terminated.
            let ok = unsafe {
                VerQueryValueW(buffer.as_ptr().cast(), key.as_ptr(), &mut data, &mut length)
            };
            (ok != 0 && !data.is_null()).then_some((data, length as usize))
        };

        if let Some((data, length)) = query(r"\VarFileInfo\Translation") {
            for index in 0..length / 4 {
                // SAFETY: the translation block contains length bytes of language/codepage pairs.
                let pair = unsafe { data.cast::<[u16; 2]>().add(index).read_unaligned() };
                let key = format!(
                    r"\StringFileInfo\{:04x}{:04x}\ProductVersion",
                    pair[0], pair[1]
                );
                if let Some((value, length)) = query(&key) {
                    // SAFETY: a string query returns length UTF-16 code units.
                    let units = unsafe { std::slice::from_raw_parts(value.cast::<u16>(), length) };
                    let version = String::from_utf16_lossy(units.split(|&unit| unit == 0).next()?);
                    if let Some(token) = version.split_whitespace().next() {
                        return Some(token.to_owned());
                    }
                }
            }
        }

        let (data, length) = query(r"\")?;
        if length < std::mem::size_of::<VS_FIXEDFILEINFO>() {
            return None;
        }
        // SAFETY: the root query returns a VS_FIXEDFILEINFO of the checked size.
        let fixed = unsafe { data.cast::<VS_FIXEDFILEINFO>().read_unaligned() };
        let ms = fixed.dwProductVersionMS;
        let ls = fixed.dwProductVersionLS;
        (fixed.dwSignature == 0xfeef04bd && (ms != 0 || ls != 0))
            .then(|| format!("{}.{}.{}.{}", ms >> 16, ms & 0xffff, ls >> 16, ls & 0xffff))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wsl_list_in_each_encoding() {
        let listing = "\r\n  NAME            STATUS          VERSION\r\n\
                       * Ubuntu          rUnNiNg         2\r\n\
                         Debian          Stopped         1\r\n\
                         D\0istro         Wird ausgeführt 2\r\n\
                         docker-desktop  Running         2\r\n\
                         Docker-Desktop-Data Stopped     2\r\n\
                         no-state        2\r\n\
                         malformed       Running\r\n\
                         bad-version     Stopped         x\r\n\
                         extra-field     Running         2 trailing\r\n";
        let utf16: Vec<_> = listing.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let with_bom = [&[0xff, 0xfe], utf16.as_slice()].concat();
        let expected = [
            WslDistro {
                name: "Ubuntu".into(),
                default: true,
                running: true,
                version: Some(2),
            },
            WslDistro {
                name: "Debian".into(),
                default: false,
                running: false,
                version: Some(1),
            },
            WslDistro {
                name: "Distro".into(),
                default: false,
                running: false,
                version: Some(2),
            },
        ];
        for bytes in [listing.as_bytes(), &utf16, &with_bom] {
            assert_eq!(parse_wsl_list(bytes), expected);
        }
    }

    #[test]
    fn rejects_wsl_errors_and_empty_output() {
        for bytes in [
            &b""[..],
            b"\r\n",
            b"Windows Subsystem for Linux has no installed distributions.\r\n",
            b"\xff\x12\x03\r\n",
        ] {
            assert!(parse_wsl_list(bytes).is_empty());
        }
    }

    #[test]
    fn collects_pwsh_in_source_order_without_duplicates_or_redundant_alias() {
        let root =
            std::env::temp_dir().join(format!("werkterm-pwsh-candidates-{}", std::process::id()));
        let first = root.join("first");
        let second = root.join("second");
        let installations = root.join("program-files");
        let stable = installations.join("PowerShell").join("7");
        let preview = installations.join("PowerShell").join("7-preview");
        let app_data = root.join("app-data");
        let alias = app_data.join("Microsoft").join("WindowsApps");
        std::fs::create_dir_all(&stable).unwrap();
        std::fs::create_dir_all(&preview).unwrap();
        let uppercase = root.join("FIRST");
        let path = std::env::join_paths([&first, &uppercase, &second, &alias, &stable]).unwrap();
        let found = pwsh_candidates(Some(&path), Some(&installations), Some(&app_data), |_| true);
        let alias_only = std::env::join_paths([&alias]).unwrap();
        let found_alias = pwsh_candidates(Some(&alias_only), None, Some(&app_data), |_| true);
        let found_none =
            pwsh_candidates(Some(&path), Some(&installations), Some(&app_data), |_| {
                false
            });
        std::fs::remove_dir_all(&root).unwrap();

        assert_eq!(
            found,
            [first, second, stable, preview]
                .map(|dir| std::path::absolute(dir.join("pwsh.exe")).unwrap())
        );
        assert_eq!(found_alias, [alias.join("pwsh.exe")]);
        assert!(found_none.is_empty());
    }

    #[test]
    fn resolves_installed_profiles_and_preserves_argument_boundaries() {
        let root = Path::new("/Windows");
        let cmd = root.join("System32").join("cmd.exe");
        let distro = "Distro;literal";
        let resolve = |id, kind, integrate| {
            resolve_profile(
                id,
                kind,
                integrate,
                || {
                    assert_eq!(id, "cmd");
                    Some(cmd.clone())
                },
                || {
                    assert_eq!(id, "powershell");
                    Some(powershell_path(root))
                },
                || {
                    assert!(id.starts_with("pwsh:"));
                    vec![PathBuf::from("/Apps/pwsh.exe")]
                },
                || {
                    assert!(id.starts_with("wsl:"));
                    true
                },
            )
        };
        for (id, program) in [
            ("pwsh:/apps/PWSH.EXE", "/Apps/pwsh.exe".into()),
            ("powershell", powershell_path(root)),
        ] {
            let plain = resolve(id, ShellKind::Local, false).unwrap();
            assert_eq!(plain.program, program.to_string_lossy());
            assert_eq!(plain.args, ["-NoLogo"]);
            assert_eq!(
                resolve(id, ShellKind::Local, true).unwrap().args,
                powershell_args(true)
            );
        }
        let cmd_spec = resolve("cmd", ShellKind::Local, true).unwrap();
        assert_eq!(cmd_spec.program, cmd.to_string_lossy());
        assert!(cmd_spec.args.is_empty());

        let wsl = resolve("wsl:Distro;literal", ShellKind::Wsl, false).unwrap();
        assert_eq!(wsl.program, "wsl.exe");
        assert_eq!(wsl.args, ["-d", distro]);
        assert_eq!(
            resolve("wsl:Distro;literal", ShellKind::Wsl, true)
                .unwrap()
                .args,
            ["-d", distro, "-e", "bash", "-c", &bash_osc7_startup()]
        );

        for (id, kind, name) in [
            ("wsl:Distro;literal", ShellKind::Local, distro),
            ("cmd", ShellKind::Wsl, "cmd"),
            ("pwsh:/unknown.exe", ShellKind::Local, "/unknown.exe"),
            ("unknown", ShellKind::Local, "unknown"),
        ] {
            let error = resolve(id, kind, false).unwrap_err().to_string();
            assert_eq!(
                error,
                format!(r#"PTY_PROFILE_MISSING: {{"args":{{"name":"{name}"}}}}"#)
            );
        }
    }

    #[test]
    fn validates_wsl_names_before_checking_availability() {
        for name in ["", "-Ubuntu", "Ubuntu 24", "Ubuntu\x07", &"é".repeat(65)] {
            let id = format!("wsl:{name}");
            assert!(
                resolve_profile(
                    &id,
                    ShellKind::Wsl,
                    false,
                    || panic!("unexpected cmd lookup"),
                    || panic!("unexpected PowerShell lookup"),
                    || panic!("unexpected pwsh lookup"),
                    || panic!("invalid name should skip PATH lookup"),
                )
                .is_err()
            );
        }
        assert!(valid_wsl_name(&"é".repeat(64)));
        let spec = resolve_profile(
            "wsl:Ubuntu-24.04",
            ShellKind::Wsl,
            false,
            || panic!("unexpected cmd lookup"),
            || panic!("unexpected PowerShell lookup"),
            || panic!("unexpected pwsh lookup"),
            || true,
        )
        .unwrap();
        assert_eq!(spec.args, ["-d", "Ubuntu-24.04"]);
    }

    #[test]
    fn rejects_profiles_with_missing_executables() {
        for (id, kind) in [
            ("cmd", ShellKind::Local),
            ("powershell", ShellKind::Local),
            ("pwsh:/Apps/pwsh.exe", ShellKind::Local),
            ("wsl:Ubuntu-24.04", ShellKind::Wsl),
        ] {
            assert!(
                resolve_profile(id, kind, false, || None, || None, Vec::new, || false).is_err()
            );
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn installed_profiles_are_unavailable_on_other_platforms() {
        assert!(detect_profiles().is_empty());
        assert!(resolve_installed_profile("cmd", ShellKind::Local, false).is_err());
        assert!(resolve_installed_profile("admin:cmd", ShellKind::Local, false).is_err());
    }

    fn local(id: &str, label: &str) -> ShellProfile {
        ShellProfile {
            id: id.into(),
            kind: ShellKind::Local,
            label: label.into(),
            version: None,
            is_default: false,
            elevated: false,
        }
    }

    #[test]
    fn adds_administrator_entries_only_for_protected_programs() {
        let wsl = ShellProfile {
            kind: ShellKind::Wsl,
            is_default: true,
            ..local("wsl:Debian", "Debian")
        };
        let profiles = with_admin_profiles(
            vec![
                (
                    local("pwsh:/user/pwsh.exe", "PowerShell 7.5"),
                    Some("/user/pwsh.exe".into()),
                ),
                (
                    local("pwsh:/programs/pwsh.exe", "PowerShell 7.4"),
                    Some("/programs/pwsh.exe".into()),
                ),
                (local("cmd", "cmd"), Some("/system/cmd.exe".into())),
                (wsl, None),
            ],
            |path| !path.starts_with("/user"),
        );
        let summary: Vec<_> = profiles
            .iter()
            .map(|profile| (profile.id.as_str(), profile.elevated, profile.is_default))
            .collect();
        assert_eq!(
            summary,
            [
                ("pwsh:/user/pwsh.exe", false, false),
                ("pwsh:/programs/pwsh.exe", false, false),
                ("admin:pwsh:/programs/pwsh.exe", true, false),
                ("cmd", false, false),
                ("admin:cmd", true, false),
                ("wsl:Debian", false, true),
            ]
        );
        assert_eq!(profiles[2].label, "PowerShell 7.4");
        assert_eq!(profiles[2].kind, ShellKind::Local);
        assert_eq!(admin_base("admin:cmd"), Some("cmd"));
        assert_eq!(admin_base("cmd"), None);
    }

    #[test]
    fn checks_protected_folders_by_path_components() {
        let roots = [PathBuf::from("/Windows"), PathBuf::from("/Program Files/")];
        for (path, protected) in [
            ("/Windows/System32/cmd.exe", true),
            ("/windows/system32/CMD.EXE", true),
            ("/Program Files/PowerShell/7/pwsh.exe", true),
            ("/WindowsApps/pwsh.exe", false),
            ("/Program Files (x86)Evil/pwsh.exe", false),
            ("/Windows", false),
            ("/Users/test/pwsh.exe", false),
        ] {
            assert_eq!(below_any(Path::new(path), &roots), protected, "{path}");
        }
        assert!(!below_any(Path::new("/x"), &[PathBuf::new()]));
    }

    #[cfg(windows)]
    #[test]
    fn system_shells_are_protected_and_user_files_are_not() {
        let cmd = windows::cmd_path(&windows::system_root()).unwrap();
        assert!(windows::protected_program(&cmd));
        let user_file =
            std::env::temp_dir().join(format!("werkterm-protected-{}.exe", std::process::id()));
        std::fs::write(&user_file, b"").unwrap();
        let protected = windows::protected_program(&user_file);
        std::fs::remove_file(&user_file).unwrap();
        assert!(!protected);
        assert!(!windows::protected_program(Path::new("cmd.exe")));
        let profiles = detect_profiles();
        assert!(
            profiles
                .iter()
                .any(|profile| profile.id == "admin:cmd" && profile.elevated)
        );
        assert!(
            profiles
                .iter()
                .all(|profile| profile.elevated == profile.id.starts_with(ADMIN_PREFIX))
        );
    }

    #[test]
    fn resolves_administrator_profiles_through_the_base_profile() {
        let cmd = || {
            Ok(ShellSpec {
                program: "/Windows/System32/cmd.exe".into(),
                args: Vec::new(),
                env: Vec::new(),
            })
        };
        let spec = resolve_admin("cmd", ShellKind::Local, |_| cmd(), |_| true).unwrap();
        assert_eq!(spec.program, "/Windows/System32/cmd.exe");
        assert_eq!(
            resolve_admin("cmd", ShellKind::Local, |_| cmd(), |_| false)
                .unwrap_err()
                .to_string(),
            r#"PTY_ELEVATE_UNSAFE_PATH: {"args":{"name":"/Windows/System32/cmd.exe"}}"#
        );
        for (base, kind) in [
            ("wsl:Debian", ShellKind::Local),
            ("cmd", ShellKind::Wsl),
            ("admin:cmd", ShellKind::Local),
        ] {
            assert!(
                resolve_admin(base, kind, |_| panic!("must not resolve {base}"), |_| true).is_err()
            );
        }
        assert_eq!(
            profile_missing("admin:pwsh:/apps/pwsh.exe").to_string(),
            r#"PTY_PROFILE_MISSING: {"args":{"name":"/apps/pwsh.exe"}}"#
        );
    }
}
