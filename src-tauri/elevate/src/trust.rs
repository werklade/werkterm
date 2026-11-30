//! Which executables may run elevated: the helper itself and the allowlisted shells.
//!
//! A program is trusted only if it lies at an exact, expected place below a known folder
//! (queried from the system, never from environment variables) and neither it nor any folder
//! between it and that known folder can be changed without administrator rights: owner
//! TrustedInstaller, SYSTEM or Administrators, and no allow entry with write-type rights for
//! anybody else. Junctions and symlinks are resolved first; a path that resolves elsewhere is
//! rejected. The rules are platform-neutral and unit-tested; reading the real security
//! descriptors exists only on Windows.

use std::fmt;
use std::path::{Path, PathBuf};

pub const TRUSTED_INSTALLER: &str =
    "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";
pub const LOCAL_SYSTEM: &str = "S-1-5-18";
pub const ADMINISTRATORS: &str = "S-1-5-32-544";
/// Only meaningful on inheritable entries, which are skipped anyway.
pub const CREATOR_OWNER: &str = "S-1-3-0";

/// Owners that need administrator rights to obtain.
pub const TRUSTED_OWNERS: [&str; 3] = [TRUSTED_INSTALLER, LOCAL_SYSTEM, ADMINISTRATORS];
/// The only principals that may hold write-type rights.
pub const TRUSTED_WRITERS: [&str; 8] = [
    TRUSTED_INSTALLER,
    LOCAL_SYSTEM,
    ADMINISTRATORS,
    CREATOR_OWNER,
    // Process trust labels (S-1-19-<protection>-<signer>): only protected processes with a
    // Windows or WinTcb signature carry them; MSIX package folders grant them write access.
    "S-1-19-512-4096",
    "S-1-19-512-8192",
    "S-1-19-1024-4096",
    "S-1-19-1024-8192",
];

/// Rights that allow replacing or redirecting a file or folder: FILE_WRITE_DATA (add file),
/// FILE_APPEND_DATA (add subfolder), FILE_DELETE_CHILD, DELETE, WRITE_DAC, WRITE_OWNER,
/// MAXIMUM_ALLOWED, GENERIC_ALL, GENERIC_WRITE.
pub const WRITE_RIGHTS: u32 = 0x0000_0002
    | 0x0000_0004
    | 0x0000_0040
    | 0x0001_0000
    | 0x0004_0000
    | 0x0008_0000
    | 0x0200_0000
    | 0x1000_0000
    | 0x4000_0000;

/// Folders also count FILE_WRITE_ATTRIBUTES (conservative: e.g. toggling attributes that
/// change how the folder is treated).
pub const DIRECTORY_WRITE_RIGHTS: u32 = WRITE_RIGHTS | 0x0000_0100;

/// On the drive root only rights that allow swapping or re-permissioning what lies below:
/// FILE_DELETE_CHILD, WRITE_DAC, WRITE_OWNER, MAXIMUM_ALLOWED, GENERIC_ALL, GENERIC_WRITE.
/// Adding files and folders (0x2, 0x4) is tolerated there: Authenticated Users hold it on
/// C:\ by default, and it cannot replace an existing folder.
pub const DRIVE_ROOT_WRITE_RIGHTS: u32 =
    0x0000_0040 | 0x0004_0000 | 0x0008_0000 | 0x0200_0000 | 0x1000_0000 | 0x4000_0000;

/// What is being checked: the program, a folder above it, or the drive root.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    File,
    Directory,
    DriveRoot,
}

impl Level {
    pub fn write_rights(self) -> u32 {
        match self {
            Self::File => WRITE_RIGHTS,
            Self::Directory => DIRECTORY_WRITE_RIGHTS,
            Self::DriveRoot => DRIVE_ROOT_WRITE_RIGHTS,
        }
    }
}

const ACCESS_ALLOWED: u8 = 0x00;
const ACCESS_DENIED: u8 = 0x01;
const ACCESS_DENIED_OBJECT: u8 = 0x06;
const ACCESS_ALLOWED_CALLBACK: u8 = 0x09;
const ACCESS_DENIED_CALLBACK: u8 = 0x0a;
const ACCESS_DENIED_CALLBACK_OBJECT: u8 = 0x0c;
const INHERIT_ONLY: u8 = 0x08;

/// One DACL entry as read from the file system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ace {
    pub kind: u8,
    pub flags: u8,
    pub mask: u32,
    pub sid: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrustError {
    /// File or folder missing.
    NotFound(PathBuf),
    /// Not at an expected place (or resolves somewhere else).
    Location(PathBuf),
    /// Owned by someone who could change it without elevation.
    Owner {
        path: PathBuf,
        sid: String,
    },
    /// Someone other than the trusted principals may write, delete or re-permission it.
    Writable {
        path: PathBuf,
        sid: String,
    },
    /// No DACL at all: everybody has full access.
    NullDacl(PathBuf),
    /// An entry type this check does not understand.
    UnexpectedAce {
        path: PathBuf,
        kind: u8,
    },
    /// The security descriptor cannot be read with the caller's rights.
    AccessDenied(PathBuf),
    Os(String),
}

impl fmt::Display for TrustError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(path) => write!(f, "{} not found", path.display()),
            Self::Location(path) => write!(f, "{} is not in a protected location", path.display()),
            Self::Owner { path, sid } => write!(f, "{} is owned by {sid}", path.display()),
            Self::Writable { path, sid } => write!(f, "{} is writable by {sid}", path.display()),
            Self::NullDacl(path) => write!(f, "{} has no access control list", path.display()),
            Self::UnexpectedAce { path, kind } => {
                write!(
                    f,
                    "{} has an unexpected entry of type {kind}",
                    path.display()
                )
            }
            Self::AccessDenied(path) => write!(f, "{}: access denied", path.display()),
            Self::Os(error) => f.write_str(error),
        }
    }
}

impl std::error::Error for TrustError {}

/// Checks owner and DACL of one file or folder.
pub fn check_security(
    path: &Path,
    level: Level,
    owner: &str,
    dacl: Option<&[Ace]>,
) -> Result<(), TrustError> {
    if !TRUSTED_OWNERS.contains(&owner) {
        return Err(TrustError::Owner {
            path: path.to_owned(),
            sid: owner.to_owned(),
        });
    }
    let dacl = dacl.ok_or_else(|| TrustError::NullDacl(path.to_owned()))?;
    for ace in dacl {
        match ace.kind {
            // Deny entries only take rights away.
            ACCESS_DENIED
            | ACCESS_DENIED_OBJECT
            | ACCESS_DENIED_CALLBACK
            | ACCESS_DENIED_CALLBACK_OBJECT => {}
            ACCESS_ALLOWED | ACCESS_ALLOWED_CALLBACK => {
                // Inherit-only entries apply to children created later, not to this object.
                if ace.flags & INHERIT_ONLY != 0 || ace.mask & level.write_rights() == 0 {
                    continue;
                }
                if !TRUSTED_WRITERS.contains(&ace.sid.as_str()) {
                    return Err(TrustError::Writable {
                        path: path.to_owned(),
                        sid: ace.sid.clone(),
                    });
                }
            }
            kind => {
                return Err(TrustError::UnexpectedAce {
                    path: path.to_owned(),
                    kind,
                });
            }
        }
    }
    Ok(())
}

/// Case-insensitive comparison key without the `\\?\` prefix of canonical Windows paths.
pub fn path_key(path: &Path) -> String {
    let text = path.to_string_lossy().replace('/', "\\");
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    text.trim_end_matches('\\').to_lowercase()
}

/// `file` and every folder above it up to and including `root`; `None` if `file` is not
/// strictly below `root`.
pub fn chain(file: &Path, root: &Path) -> Option<Vec<PathBuf>> {
    let root_key = path_key(root);
    if root_key.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    let mut current = Some(file);
    while let Some(path) = current {
        out.push(path.to_owned());
        if path_key(path) == root_key {
            return (out.len() > 1).then_some(out);
        }
        current = path.parent();
    }
    None
}

/// Reparse tag of app execution aliases (`%LOCALAPPDATA%\Microsoft\WindowsApps\*.exe`).
pub const IO_REPARSE_TAG_APPEXECLINK: u32 = 0x8000_001b;

/// Contents of an app execution alias. Untrusted: any process of the user can write it, so it
/// only helps to find a package folder; the program is checked at its real place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppExecLink {
    pub package_family: String,
    pub app_id: String,
    pub target: String,
}

/// Parses the reparse buffer of an app execution alias: tag, length, reserved, then version 3
/// and NUL-terminated UTF-16 strings (package family, application id, target path, ...).
pub fn parse_app_exec_link(buffer: &[u8]) -> Option<AppExecLink> {
    let word = |at: usize| Some(u32::from_le_bytes(buffer.get(at..at + 4)?.try_into().ok()?));
    if word(0)? != IO_REPARSE_TAG_APPEXECLINK {
        return None;
    }
    let length = usize::from(u16::from_le_bytes(buffer.get(4..6)?.try_into().ok()?));
    let data = buffer.get(8..8 + length)?;
    if u32::from_le_bytes(data.get(..4)?.try_into().ok()?) != 3 {
        return None;
    }
    let units: Vec<u16> = data[4..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    let mut strings = units.split(|&unit| unit == 0);
    let mut next = || String::from_utf16(strings.next()?).ok();
    let (package_family, app_id, target) = (next()?, next()?, next()?);
    (!package_family.is_empty() && !target.is_empty()).then_some(AppExecLink {
        package_family,
        app_id,
        target,
    })
}

/// Package folder of a PowerShell MSIX `pwsh.exe` path: exactly
/// `<windows_apps>\<valid package folder>\pwsh.exe` (case-insensitive comparison).
pub fn msix_folder_of(path: &Path, windows_apps: &Path) -> Option<String> {
    if !path.file_name()?.to_str()?.eq_ignore_ascii_case("pwsh.exe") {
        return None;
    }
    let folder = path.parent()?;
    if path_key(folder.parent()?) != path_key(windows_apps) {
        return None;
    }
    let name = folder.file_name()?.to_str()?;
    crate::shell::valid_msix_folder(name).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link_buffer(version: u32, strings: &[&str]) -> Vec<u8> {
        let mut data = version.to_le_bytes().to_vec();
        for text in strings {
            for unit in text.encode_utf16().chain([0]) {
                data.extend(unit.to_le_bytes());
            }
        }
        let mut buffer = IO_REPARSE_TAG_APPEXECLINK.to_le_bytes().to_vec();
        buffer.extend((data.len() as u16).to_le_bytes());
        buffer.extend([0, 0]);
        buffer.extend(data);
        buffer
    }

    #[test]
    fn parses_app_execution_aliases() {
        for (family, target) in [
            (
                "Microsoft.PowerShell_8wekyb3d8bbwe",
                r"C:\Program Files\WindowsApps\Microsoft.PowerShell_7.7.0.0_x64__8wekyb3d8bbwe\pwsh.exe",
            ),
            (
                "Microsoft.PowerShell-LTS_8wekyb3d8bbwe",
                r"C:\Program Files\WindowsApps\Microsoft.PowerShell-LTS_7.6.10.0_x64__8wekyb3d8bbwe\pwsh.exe",
            ),
        ] {
            let app_id = format!("{family}!App");
            let buffer = link_buffer(3, &[family, &app_id, target, "0"]);
            let link = parse_app_exec_link(&buffer).unwrap();
            assert!(crate::shell::MSIX_FAMILIES.contains(&link.package_family.as_str()));
            assert_eq!(
                link,
                AppExecLink {
                    package_family: family.into(),
                    app_id,
                    target: target.into(),
                }
            );
            let mut other_tag = buffer.clone();
            other_tag[0] = 0x0c;
            assert_eq!(parse_app_exec_link(&other_tag), None);
            assert_eq!(parse_app_exec_link(&buffer[..buffer.len() - 4]), None);
        }
        assert_eq!(parse_app_exec_link(&link_buffer(2, &["a", "b", "c"])), None);
        assert_eq!(parse_app_exec_link(&link_buffer(3, &["a", "b"])), None);
        assert_eq!(parse_app_exec_link(&[]), None);
    }

    // Windows path syntax (backslashes, drive letters).
    #[cfg(windows)]
    #[test]
    fn finds_the_package_folder_only_directly_below_windows_apps() {
        let apps = Path::new(r"C:\Program Files\WindowsApps");
        let folder = "Microsoft.PowerShell_7.7.0.0_x64__8wekyb3d8bbwe";
        assert_eq!(
            msix_folder_of(&apps.join(folder).join("pwsh.exe"), apps),
            Some(folder.to_owned())
        );
        assert_eq!(
            msix_folder_of(
                &Path::new(r"\\?\c:\program files\windowsapps")
                    .join(folder)
                    .join("PWSH.EXE"),
                apps
            ),
            Some(folder.to_owned())
        );
        for path in [
            apps.join(folder).join("powershell.exe"),
            apps.join(folder).join("sub").join("pwsh.exe"),
            apps.join("Microsoft.PowerShell_7.7.0.0_x64__otherpublisher")
                .join("pwsh.exe"),
            Path::new(r"C:\Users\me\AppData\Local\Microsoft\WindowsApps")
                .join(folder)
                .join("pwsh.exe"),
            Path::new(r"D:\WindowsApps").join(folder).join("pwsh.exe"),
        ] {
            assert_eq!(msix_folder_of(&path, apps), None, "{}", path.display());
        }
    }

    fn allow(sid: &str, mask: u32) -> Ace {
        Ace {
            kind: ACCESS_ALLOWED,
            flags: 0,
            mask,
            sid: sid.to_owned(),
        }
    }

    const USERS: &str = "S-1-5-32-545";
    const READ_EXECUTE: u32 = 0x0012_00a9;
    const FULL: u32 = 0x001f_01ff;

    #[test]
    fn accepts_system_style_permissions() {
        let path = Path::new("cmd.exe");
        let dacl = [
            allow(TRUSTED_INSTALLER, FULL),
            allow(ADMINISTRATORS, READ_EXECUTE),
            allow(LOCAL_SYSTEM, READ_EXECUTE),
            allow(USERS, READ_EXECUTE),
            allow("S-1-15-2-1", READ_EXECUTE),
            Ace {
                flags: INHERIT_ONLY | 0x03,
                ..allow(CREATOR_OWNER, 0x1000_0000)
            },
            // Inheritable "modify" for users only affects new children, as on C:\.
            Ace {
                flags: INHERIT_ONLY | 0x03,
                ..allow(USERS, 0x0013_01bf)
            },
            Ace {
                kind: ACCESS_DENIED,
                ..allow("S-1-1-0", FULL)
            },
        ];
        for owner in TRUSTED_OWNERS {
            assert_eq!(
                check_security(path, Level::File, owner, Some(&dacl)),
                Ok(())
            );
        }
    }

    #[test]
    fn levels_differ_for_folders_and_the_drive_root() {
        let path = Path::new("x");
        let authenticated = "S-1-5-11";
        let check = |level, mask| {
            check_security(
                path,
                level,
                LOCAL_SYSTEM,
                Some(&[allow(authenticated, mask)]),
            )
        };
        // Default C:\: Authenticated Users may add folders (and files) to the root itself.
        assert!(check(Level::DriveRoot, 0x0000_0004).is_ok());
        assert!(check(Level::DriveRoot, 0x0000_0002).is_ok());
        assert!(check(Level::Directory, 0x0000_0004).is_err());
        for mask in [
            0x0000_0040,
            0x0004_0000,
            0x0008_0000,
            0x0200_0000,
            0x1000_0000,
            0x4000_0000,
        ] {
            assert!(check(Level::DriveRoot, mask).is_err(), "{mask:#x}");
        }
        // FILE_WRITE_ATTRIBUTES counts on folders, not on the file.
        assert!(check(Level::Directory, 0x0000_0100).is_err());
        assert!(check(Level::File, 0x0000_0100).is_ok());
        assert!(matches!(
            check_security(path, Level::DriveRoot, "S-1-5-21-1-2-3-1001", Some(&[])),
            Err(TrustError::Owner { .. })
        ));
    }

    #[test]
    fn rejects_user_owned_writable_and_unknown() {
        let path = Path::new("x");
        let user = "S-1-5-21-1-2-3-1001";
        assert!(matches!(
            check_security(path, Level::File, user, Some(&[])),
            Err(TrustError::Owner { .. })
        ));
        assert_eq!(
            check_security(path, Level::File, ADMINISTRATORS, None),
            Err(TrustError::NullDacl(path.to_owned()))
        );
        for (sid, mask) in [
            (user, 0x0000_0002),
            (USERS, 0x0000_0004),
            ("S-1-5-11", 0x0000_0040),
            ("S-1-1-0", 0x0001_0000),
            ("S-1-5-4", 0x0004_0000),
            (USERS, 0x0008_0000),
            (USERS, 0x1000_0000),
            (USERS, 0x4000_0000),
            (USERS, 0x0200_0000),
            (USERS, 0x0013_01bf),
        ] {
            let result = check_security(
                path,
                Level::File,
                TRUSTED_INSTALLER,
                Some(&[allow(sid, mask)]),
            );
            assert!(
                matches!(result, Err(TrustError::Writable { .. })),
                "{sid} {mask:#x}"
            );
            let callback = Ace {
                kind: ACCESS_ALLOWED_CALLBACK,
                ..allow(sid, mask)
            };
            assert!(
                check_security(path, Level::File, TRUSTED_INSTALLER, Some(&[callback])).is_err()
            );
        }
        // FILE_WRITE_ATTRIBUTES/EA alone cannot replace the file.
        assert!(
            check_security(
                path,
                Level::File,
                LOCAL_SYSTEM,
                Some(&[allow(USERS, 0x0012_0110)])
            )
            .is_ok()
        );
        for kind in [0x05, 0x0b, 0x11, 0x7f] {
            let ace = Ace {
                kind,
                ..allow(USERS, 0)
            };
            assert!(matches!(
                check_security(path, Level::File, LOCAL_SYSTEM, Some(&[ace])),
                Err(TrustError::UnexpectedAce { .. })
            ));
        }
    }

    // Windows path syntax (backslashes, drive letters).
    #[cfg(windows)]
    #[test]
    fn walks_from_the_file_up_to_the_root() {
        let chain = chain(
            Path::new(r"\\?\C:\Program Files\PowerShell\7\pwsh.exe"),
            Path::new(r"C:\Program Files\"),
        )
        .unwrap();
        let keys: Vec<_> = chain.iter().map(|path| path_key(path)).collect();
        assert_eq!(
            keys,
            [
                r"c:\program files\powershell\7\pwsh.exe",
                r"c:\program files\powershell\7",
                r"c:\program files\powershell",
                r"c:\program files",
            ]
        );
        assert!(
            super::chain(
                Path::new(r"C:\Program Files"),
                Path::new(r"C:\Program Files")
            )
            .is_none()
        );
        assert!(
            super::chain(
                Path::new(r"C:\Program Files (x86)\a.exe"),
                Path::new(r"C:\Program Files")
            )
            .is_none()
        );
        assert!(
            super::chain(
                Path::new(r"D:\Program Files\a.exe"),
                Path::new(r"C:\Program Files")
            )
            .is_none()
        );
        assert!(super::chain(Path::new(r"C:\a.exe"), Path::new("")).is_none());
    }
}

#[cfg(windows)]
pub use os::*;

#[cfg(windows)]
mod os {
    use super::*;
    use crate::shell::ShellId;
    use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HLOCAL, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT,
    };
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, GetAce,
        OWNER_SECURITY_INFORMATION, PSID,
    };
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    use windows_sys::Win32::UI::Shell::{
        FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86, FOLDERID_Windows, KF_FLAG_DEFAULT,
        SHGetKnownFolderPath,
    };

    fn wide(path: &Path) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    unsafe fn from_wide(text: *const u16) -> String {
        // SAFETY: the caller passes a NUL-terminated string.
        unsafe {
            let len = (0..).take_while(|&i| *text.add(i) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
        }
    }

    fn known_folder(id: &windows_sys::core::GUID) -> Option<PathBuf> {
        let mut path = std::ptr::null_mut();
        // SAFETY: valid GUID; the returned string is freed with CoTaskMemFree.
        let result = unsafe {
            SHGetKnownFolderPath(id, KF_FLAG_DEFAULT as u32, std::ptr::null_mut(), &mut path)
        };
        let value =
            (result >= 0 && !path.is_null()).then(|| PathBuf::from(unsafe { from_wide(path) }));
        // SAFETY: allocated by SHGetKnownFolderPath (null is allowed).
        unsafe { CoTaskMemFree(path.cast()) };
        value.filter(|path| path.is_absolute())
    }

    /// System folders from the shell's known-folder API and GetSystemDirectoryW; immune to
    /// environment variables such as %SystemRoot% or %ProgramFiles% (HKCU\Environment).
    #[derive(Clone, Debug)]
    pub struct KnownFolders {
        pub windows: PathBuf,
        pub system: PathBuf,
        pub program_files: Option<PathBuf>,
        pub program_files_x86: Option<PathBuf>,
    }

    impl KnownFolders {
        pub fn query() -> Result<Self, TrustError> {
            let mut buffer = [0_u16; 520];
            // SAFETY: the buffer length is passed.
            let len =
                unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
            if len == 0 || len >= buffer.len() {
                return Err(TrustError::Os(std::io::Error::last_os_error().to_string()));
            }
            let system = PathBuf::from(String::from_utf16_lossy(&buffer[..len]));
            let windows = known_folder(&FOLDERID_Windows)
                .ok_or_else(|| TrustError::Os("Windows folder unknown".into()))?;
            Ok(Self {
                windows,
                system,
                program_files: known_folder(&FOLDERID_ProgramFiles),
                program_files_x86: known_folder(&FOLDERID_ProgramFilesX86),
            })
        }

        /// The one place a shell may be, and the known folder its check chain ends at.
        pub fn shell_location(&self, id: &ShellId) -> Option<(PathBuf, PathBuf)> {
            match id {
                ShellId::Cmd => Some((self.system.join("cmd.exe"), self.windows.clone())),
                ShellId::WindowsPowerShell => Some((
                    self.system
                        .join("WindowsPowerShell")
                        .join("v1.0")
                        .join("powershell.exe"),
                    self.windows.clone(),
                )),
                ShellId::Pwsh { x86, folder } => {
                    let root = if *x86 {
                        self.program_files_x86.clone()
                    } else {
                        self.program_files.clone()
                    }?;
                    Some((root.join("PowerShell").join(folder).join("pwsh.exe"), root))
                }
                // The chain check covers WindowsApps and the package folder too.
                ShellId::PwshMsix { folder } => {
                    let root = self.program_files.clone()?;
                    Some((root.join("WindowsApps").join(folder).join("pwsh.exe"), root))
                }
            }
        }

        fn program_roots(&self) -> impl Iterator<Item = (bool, &PathBuf)> {
            [
                (false, self.program_files.as_ref()),
                (true, self.program_files_x86.as_ref()),
            ]
            .into_iter()
            .filter_map(|(x86, root)| Some((x86, root?)))
        }
    }

    /// Reads owner and DACL of a file or folder.
    fn read_security(path: &Path) -> Result<(String, Option<Vec<Ace>>), TrustError> {
        let name = wide(path);
        let (mut owner, mut dacl, mut descriptor): (PSID, *mut ACL, _) = (
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        // SAFETY: name is NUL-terminated; the descriptor is freed with LocalFree below and
        // owner/dacl point into it.
        let status = unsafe {
            GetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                std::ptr::null_mut(),
                &mut dacl,
                std::ptr::null_mut(),
                &mut descriptor,
            )
        };
        if status == 5 {
            return Err(TrustError::AccessDenied(path.to_owned()));
        }
        if status != ERROR_SUCCESS {
            return Err(TrustError::Os(
                std::io::Error::from_raw_os_error(status as i32).to_string(),
            ));
        }
        let result = (|| {
            let owner = sid_string(owner).ok_or_else(|| TrustError::Os("owner SID".into()))?;
            if dacl.is_null() {
                return Ok((owner, None));
            }
            // SAFETY: dacl points to a valid ACL inside the descriptor.
            let count = unsafe { (*dacl).AceCount };
            let mut aces = Vec::with_capacity(usize::from(count));
            for index in 0..u32::from(count) {
                let mut ace = std::ptr::null_mut();
                // SAFETY: index < AceCount.
                if unsafe { GetAce(dacl, index, &mut ace) } == 0 {
                    return Err(TrustError::Os(std::io::Error::last_os_error().to_string()));
                }
                // SAFETY: every ACE starts with ACE_HEADER.
                let header = unsafe { *ace.cast::<ACE_HEADER>() };
                let (mask, sid) = if matches!(header.AceType, 0x00 | 0x01 | 0x09 | 0x0a) {
                    // SAFETY: these types share the ACCESS_ALLOWED_ACE layout (mask + SID).
                    let entry = ace.cast::<ACCESS_ALLOWED_ACE>();
                    unsafe {
                        (
                            (*entry).Mask,
                            sid_string((&raw mut (*entry).SidStart).cast()).unwrap_or_default(),
                        )
                    }
                } else {
                    (0, String::new())
                };
                aces.push(Ace {
                    kind: header.AceType,
                    flags: header.AceFlags,
                    mask,
                    sid,
                });
            }
            Ok((owner, Some(aces)))
        })();
        // SAFETY: allocated by GetNamedSecurityInfoW.
        unsafe { LocalFree(descriptor as HLOCAL) };
        result
    }

    fn sid_string(sid: PSID) -> Option<String> {
        let mut text = std::ptr::null_mut();
        // SAFETY: sid is valid; text is freed with LocalFree.
        if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
            return None;
        }
        // SAFETY: NUL-terminated system string.
        let value = unsafe { from_wide(text) };
        // SAFETY: allocated by ConvertSidToStringSidW.
        unsafe { LocalFree(text.cast()) };
        Some(value)
    }

    fn canonical(path: &Path) -> Result<PathBuf, TrustError> {
        path.canonicalize().map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => TrustError::NotFound(path.to_owned()),
            _ => TrustError::Os(error.to_string()),
        })
    }

    /// How strict [`verify`] is about security descriptors it cannot read.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Mode {
        /// Every element must be readable and pass (the elevated helper, the real gate).
        Strict,
        /// Non-elevated pre-check in Werkterm (menu, before UAC): folders above the program's
        /// own folder may be unreadable, e.g. `C:\Program Files\WindowsApps`, whose DACL only
        /// administrators and packaged apps may read. File and own folder must still pass.
        Precheck,
    }

    /// `file` must exist at exactly this place below `root` (no link pointing elsewhere),
    /// and it and every folder up to the drive root must pass [`check_security`].
    pub fn verify(file: &Path, root: &Path) -> Result<PathBuf, TrustError> {
        verify_with(file, root, Mode::Strict)
    }

    pub fn verify_with(file: &Path, root: &Path, mode: Mode) -> Result<PathBuf, TrustError> {
        let relative = file
            .strip_prefix(root)
            .map_err(|_| TrustError::Location(file.to_owned()))?;
        let root = canonical(root)?;
        let resolved = canonical(file)?;
        if path_key(&resolved) != path_key(&root.join(relative)) || !resolved.is_file() {
            return Err(TrustError::Location(file.to_owned()));
        }
        let chain = chain(&resolved, &root).ok_or_else(|| TrustError::Location(file.to_owned()))?;
        // Top-down from the drive root: once a folder passed, nobody without administrator
        // rights can swap or re-permission anything below it any more, so each later check
        // sees a stable state. Bottom-up would let a writable folder replace the already
        // checked file and then drop its own write entry before the folder is checked.
        let above: Vec<&Path> = root.ancestors().skip(1).collect();
        let mut steps: Vec<(&Path, Level)> = above
            .iter()
            .rev()
            .enumerate()
            .map(|(index, path)| {
                (
                    *path,
                    if index == 0 {
                        Level::DriveRoot
                    } else {
                        Level::Directory
                    },
                )
            })
            .collect();
        steps.extend(chain.iter().rev().map(|path| {
            let level = if path == &resolved {
                Level::File
            } else {
                Level::Directory
            };
            (path.as_path(), level)
        }));
        let own_folder = resolved.parent().map(path_key);
        for (path, level) in steps {
            let (owner, dacl) = match read_security(path) {
                Err(TrustError::AccessDenied(_))
                    if mode == Mode::Precheck
                        && level != Level::File
                        && Some(path_key(path)) != own_folder =>
                {
                    continue;
                }
                result => result?,
            };
            check_security(path, level, &owner, dacl.as_deref())?;
        }
        // The path must still resolve to the same place after the checks.
        if path_key(&canonical(file)?) != path_key(&resolved) {
            return Err(TrustError::Location(file.to_owned()));
        }
        Ok(resolved)
    }

    /// Path of an allowlisted shell after all checks (elevated helper).
    pub fn trusted_shell(id: &ShellId) -> Result<PathBuf, TrustError> {
        trusted_shell_with(id, Mode::Strict)
    }

    /// Same check with the given strictness ([`Mode::Precheck`] in the non-elevated Werkterm).
    pub fn trusted_shell_with(id: &ShellId, mode: Mode) -> Result<PathBuf, TrustError> {
        let folders = KnownFolders::query()?;
        let (file, root) = folders
            .shell_location(id)
            .ok_or_else(|| TrustError::Location(PathBuf::from(id.as_arg())))?;
        verify_with(&file, &root, mode)
    }

    /// Shell id of an installed pwsh.exe if it sits at an allowlisted place.
    pub fn pwsh_shell_id(path: &Path) -> Option<ShellId> {
        let folders = KnownFolders::query().ok()?;
        if let Some(id) = msix_shell_id(path, &folders) {
            return Some(id);
        }
        let resolved = path.canonicalize().ok()?;
        let folder = resolved.parent()?.file_name()?.to_str()?.to_owned();
        if !resolved
            .file_name()?
            .to_str()?
            .eq_ignore_ascii_case("pwsh.exe")
            || !crate::shell::valid_folder(&folder)
        {
            return None;
        }
        folders.program_roots().find_map(|(x86, root)| {
            let expected = root
                .canonicalize()
                .ok()?
                .join("PowerShell")
                .join(&folder)
                .join("pwsh.exe");
            (path_key(&expected) == path_key(&resolved)).then(|| ShellId::Pwsh {
                x86,
                folder: folder.clone(),
            })
        })
    }

    /// Reads the app execution alias at `path` without following it.
    pub fn read_app_exec_link(path: &Path) -> Option<AppExecLink> {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::Storage::FileSystem::{
            CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
            OPEN_EXISTING,
        };
        use windows_sys::Win32::System::IO::DeviceIoControl;
        const FSCTL_GET_REPARSE_POINT: u32 = 0x0009_00a8;
        let name = wide(path);
        // SAFETY: name is NUL-terminated; the handle is closed below.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut buffer = vec![0_u8; 16 * 1024];
        let mut returned = 0;
        // SAFETY: valid handle; the output buffer has the passed size.
        let ok = unsafe {
            DeviceIoControl(
                handle,
                FSCTL_GET_REPARSE_POINT,
                std::ptr::null(),
                0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        // SAFETY: opened above.
        unsafe { CloseHandle(handle) };
        (ok != 0)
            .then(|| parse_app_exec_link(&buffer[..returned as usize]))
            .flatten()
    }

    /// PowerShell MSIX package behind `path`: either the package's own `pwsh.exe` or an app
    /// execution alias of the PowerShell package family pointing there. The alias data is
    /// untrusted and only names the folder; the helper checks the real file itself.
    fn msix_shell_id(path: &Path, folders: &KnownFolders) -> Option<ShellId> {
        let windows_apps = folders.program_files.as_ref()?.join("WindowsApps");
        let target = match read_app_exec_link(path) {
            Some(link) if crate::shell::MSIX_FAMILIES.contains(&link.package_family.as_str()) => {
                PathBuf::from(link.target)
            }
            Some(_) => return None,
            None => path.to_owned(),
        };
        let folder = msix_folder_of(&target, &windows_apps)?;
        Some(ShellId::PwshMsix { folder })
    }

    /// The helper may run elevated only from below Program Files (all-users install, e.g. MSI)
    /// with the same owner and DACL rules as the shells.
    pub fn trusted_helper(path: &Path) -> Result<PathBuf, TrustError> {
        let folders = KnownFolders::query()?;
        let resolved = canonical(path)?;
        for (_, root) in folders.program_roots() {
            let Ok(root) = root.canonicalize() else {
                continue;
            };
            if chain(&resolved, &root).is_some() {
                let relative = resolved
                    .strip_prefix(&root)
                    .map_err(|_| TrustError::Location(path.to_owned()))?
                    .to_owned();
                return verify(&root.join(relative), &root);
            }
        }
        Err(TrustError::Location(path.to_owned()))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn known_folders_ignore_the_environment() {
            let folders = KnownFolders::query().unwrap();
            assert!(folders.system.starts_with(&folders.windows));
            assert!(folders.program_files.is_some());
        }

        #[test]
        fn system_shells_are_trusted() {
            let cmd = trusted_shell(&ShellId::Cmd).unwrap();
            assert!(
                path_key(&cmd).ends_with(r"\system32\cmd.exe"),
                "{}",
                cmd.display()
            );
            trusted_shell(&ShellId::WindowsPowerShell).unwrap();
            assert!(matches!(
                trusted_shell(&ShellId::Pwsh {
                    x86: false,
                    folder: "werkterm-missing".into()
                }),
                Err(TrustError::NotFound(_))
            ));
        }

        #[test]
        fn user_files_and_writable_system_folders_are_not() {
            let file =
                std::env::temp_dir().join(format!("werkterm-trust-{}.exe", std::process::id()));
            std::fs::write(&file, b"").unwrap();
            let helper = trusted_helper(&file);
            let root = file.parent().unwrap().to_owned();
            let user = verify(&file, &root);
            std::fs::remove_file(&file).unwrap();
            assert!(matches!(helper, Err(TrustError::Location(_))), "{helper:?}");
            assert!(
                matches!(
                    user,
                    Err(TrustError::Owner { .. } | TrustError::Writable { .. })
                ),
                "{user:?}"
            );
            // C:\Windows\Tasks and C:\Windows\Temp let users create files: a prefix match on
            // %SystemRoot% would have trusted programs planted there.
            let windows = KnownFolders::query().unwrap().windows;
            for folder in ["Tasks", "Temp"] {
                let path = windows.join(folder);
                if let Ok((owner, dacl)) = read_security(&path) {
                    assert!(
                        check_security(&path, Level::Directory, &owner, dacl.as_deref()).is_err(),
                        "{folder}"
                    );
                }
            }
            let outside = verify(
                &windows.join("System32").join("cmd.exe"),
                &std::env::temp_dir(),
            );
            assert!(matches!(outside, Err(TrustError::Location(_))));
        }

        /// Uses the PowerShell MSIX package if this machine has one (winget/Store); never
        /// fails without it.
        #[test]
        fn msix_pwsh_is_found_through_its_alias_and_trusted() {
            let Some(local) = std::env::var_os("LOCALAPPDATA") else {
                return;
            };
            let alias = PathBuf::from(local)
                .join("Microsoft")
                .join("WindowsApps")
                .join("pwsh.exe");
            let Some(link) = read_app_exec_link(&alias) else {
                eprintln!("skipped: no pwsh app execution alias on this machine");
                return;
            };
            if !crate::shell::MSIX_FAMILIES.contains(&link.package_family.as_str()) {
                eprintln!("skipped: pwsh alias belongs to {}", link.package_family);
                return;
            }
            let id = pwsh_shell_id(&alias).expect("alias maps to a package folder");
            let ShellId::PwshMsix { folder } = &id else {
                panic!("unexpected {id:?}");
            };
            assert!(link.target.contains(folder.as_str()));
            let path = trusted_shell_with(&id, Mode::Precheck).unwrap();
            // Unelevated, WindowsApps itself is unreadable: the strict check (helper) must
            // then refuse instead of skipping it; elevated it passes.
            match trusted_shell(&id) {
                Ok(strict) => assert_eq!(path_key(&strict), path_key(&path)),
                Err(error) => assert!(matches!(error, TrustError::AccessDenied(_)), "{error}"),
            }
            assert!(
                path_key(&path)
                    .ends_with(&format!(r"\windowsapps\{}\pwsh.exe", folder.to_lowercase()))
            );
            // The alias itself is never a shell location.
            assert!(verify(&alias, alias.parent().unwrap().parent().unwrap()).is_err());
        }

        #[test]
        fn maps_only_program_files_pwsh() {
            assert_eq!(
                pwsh_shell_id(Path::new(r"C:\does-not-exist\pwsh.exe")),
                None
            );
            if let Some(path) = KnownFolders::query()
                .unwrap()
                .shell_location(&ShellId::Pwsh {
                    x86: false,
                    folder: "7".into(),
                })
                .map(|(file, _)| file)
                .filter(|file| file.is_file())
            {
                assert_eq!(
                    pwsh_shell_id(&path),
                    Some(ShellId::Pwsh {
                        x86: false,
                        folder: "7".into()
                    })
                );
            }
        }
    }
}
