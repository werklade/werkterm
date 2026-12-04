//! Owner-only access for private certificate material.
use std::{io, path::Path};

/// Windows: replaces the DACL of `path` with a protected one (no inherited entries) that
/// grants full control to the current user, SYSTEM and the Administrators group only.
/// With `inherit`, folders pass these entries on to new files and subfolders.
/// Elsewhere a no-op; Unix callers set the modes 0700/0600 themselves.
#[cfg(windows)]
pub(super) fn restrict_to_user(path: &Path, inherit: bool) -> io::Result<()> {
    let sid = win::current_user_sid()?;
    let flags = if inherit { "OICI" } else { "" };
    win::set_dacl(
        path,
        &format!("D:P(A;{flags};FA;;;{sid})(A;{flags};FA;;;SY)(A;{flags};FA;;;BA)"),
    )
}

#[cfg(not(windows))]
pub(super) fn restrict_to_user(_path: &Path, _inherit: bool) -> io::Result<()> {
    Ok(())
}

/// UI error for a failed [`restrict_to_user`]: file systems without ACLs (FAT/exFAT, some
/// network and WSL shares) get CERT_ACL_UNSUPPORTED, everything else the generic file error.
pub(super) fn restrict_error(error: io::Error) -> String {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{
            ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED,
        };
        let unsupported = [
            ERROR_INVALID_FUNCTION,
            ERROR_NOT_SUPPORTED,
            ERROR_INVALID_PARAMETER,
        ]
        .map(|code| code as i32);
        if error
            .raw_os_error()
            .is_some_and(|code| unsupported.contains(&code))
        {
            return crate::ui_error::ui_err("CERT_ACL_UNSUPPORTED")
                .detail(format!("{:?}", error.kind()))
                .into();
        }
    }
    super::file_error(error)
}

#[cfg(windows)]
pub(super) mod win {
    use std::{
        io,
        os::windows::{
            ffi::OsStrExt,
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
        },
        path::Path,
    };
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::{
            ACL,
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
                SDDL_REVISION_1, SE_FILE_OBJECT, SetNamedSecurityInfoW,
            },
            DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetTokenInformation,
            PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, TOKEN_QUERY,
            TOKEN_USER, TokenUser,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };

    /// Replaces the DACL of `path` with the one in `sddl` (protected if it starts "D:P").
    pub(in super::super) fn set_dacl(path: &Path, sddl: &str) -> io::Result<()> {
        let descriptor = Descriptor::from_sddl(sddl)?;
        let (mut present, mut defaulted) = (0, 0);
        let mut dacl: *mut ACL = std::ptr::null_mut();
        // SAFETY: the descriptor is valid; the DACL pointer points into it and is used while
        // the descriptor is alive.
        let ok = unsafe {
            GetSecurityDescriptorDacl(descriptor.0, &mut present, &mut dacl, &mut defaulted)
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        if present == 0 || dacl.is_null() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let path = wide(path);
        // SetNamedSecurityInfoW (unlike SetFileSecurityW) marks the DACL auto-inherited, so
        // new children show these entries as inherited.
        // SAFETY: path is NUL-terminated; dacl stays valid for the call; owner, group and
        // SACL are not changed (null).
        let status = unsafe {
            SetNamedSecurityInfoW(
                path.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                dacl,
                std::ptr::null(),
            )
        };
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        Ok(())
    }

    /// Deletes the opened entry, clearing read-only on legacy filesystems if needed.
    pub(in super::super) fn delete_entry(path: &Path, directory: bool) -> io::Result<()> {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY;
        use windows_sys::Win32::Storage::FileSystem::{
            DELETE, FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
            FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO_EX, FILE_READ_ATTRIBUTES,
            FILE_WRITE_ATTRIBUTES, FileDispositionInfoEx, SetFileInformationByHandle,
        };
        // IGNORE_READONLY_ATTRIBUTE also needs FILE_WRITE_ATTRIBUTES on the handle (MS-FSA).
        let file = open_delete_entry(
            path,
            directory,
            DELETE | FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES,
        )?;
        // BACKUP_SEMANTICS opens files too: check the type of the entry actually opened, so a
        // folder swapped for a file (or the reverse) is refused instead of deleted.
        // The attribute, not is_dir(): a junction opened as a reparse point reports a symlink.
        if (file.metadata()?.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0) != directory {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let info = FILE_DISPOSITION_INFO_EX {
            Flags: FILE_DISPOSITION_FLAG_DELETE
                | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS
                | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
        };
        // SAFETY: the handle and the correctly sized disposition structure are live.
        if unsafe {
            SetFileInformationByHandle(
                file.as_raw_handle(),
                FileDispositionInfoEx,
                (&info as *const FILE_DISPOSITION_INFO_EX).cast(),
                size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
            )
        } == 0
        {
            let error = io::Error::last_os_error();
            if !legacy_delete_required(&error) {
                return Err(error);
            }
            drop(file);
            return delete_entry_legacy(path, directory);
        }
        Ok(())
    }

    pub(super) fn legacy_delete_required(error: &io::Error) -> bool {
        use windows_sys::Win32::Foundation::{ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED};
        error.raw_os_error().is_some_and(|code| {
            code == ERROR_INVALID_PARAMETER as i32 || code == ERROR_NOT_SUPPORTED as i32
        })
    }

    fn open_delete_entry(path: &Path, directory: bool, access: u32) -> io::Result<std::fs::File> {
        use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt};
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE,
            FILE_SHARE_READ, FILE_SHARE_WRITE,
        };
        let mut flags = FILE_FLAG_OPEN_REPARSE_POINT;
        if directory {
            flags |= FILE_FLAG_BACKUP_SEMANTICS;
        }
        OpenOptions::new()
            .access_mode(access)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(flags)
            .open(path)
    }

    pub(super) fn delete_entry_legacy(path: &Path, directory: bool) -> io::Result<()> {
        use std::fs;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_READONLY,
            FILE_BASIC_INFO, FILE_READ_ATTRIBUTES, FILE_WRITE_ATTRIBUTES, FileBasicInfo,
            GetFileInformationByHandleEx, SetFileInformationByHandle,
        };
        let file = open_delete_entry(
            path,
            directory,
            FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES,
        )?;
        let mut info = FILE_BASIC_INFO::default();
        let size = size_of::<FILE_BASIC_INFO>() as u32;
        // SAFETY: the live file handle and buffer match the FileBasicInfo class.
        if unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileBasicInfo,
                (&mut info as *mut FILE_BASIC_INFO).cast(),
                size,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        if (info.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != directory {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let original = info.FileAttributes;
        let set_attributes = |attributes: u32| {
            let info = FILE_BASIC_INFO {
                FileAttributes: attributes,
                ..Default::default()
            };
            // SAFETY: this updates attributes on the entry opened without following links.
            unsafe {
                SetFileInformationByHandle(
                    file.as_raw_handle(),
                    FileBasicInfo,
                    (&info as *const FILE_BASIC_INFO).cast(),
                    size,
                )
            }
        };
        let cleared = original & FILE_ATTRIBUTE_READONLY != 0;
        if cleared {
            let attributes = original & !FILE_ATTRIBUTE_READONLY;
            let attributes = if attributes == 0 {
                FILE_ATTRIBUTE_NORMAL
            } else {
                attributes
            };
            if set_attributes(attributes) == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        // RemoveDirectoryW and DeleteFileW remove links themselves. The handle shares delete
        // access, so it stays open to restore read-only if the removal fails (e.g. not empty).
        let result = if directory {
            fs::remove_dir(path)
        } else {
            fs::remove_file(path)
        };
        if result.is_err() && cleared {
            set_attributes(original);
        }
        drop(file);
        result
    }

    /// NUL-terminated wide path for Win32 calls without the MAX_PATH limit: made absolute
    /// and normalised (separators, `.` and `..`), then prefixed with `\\?\` (UNC paths with
    /// `\\?\UNC\`) unless it already has a device prefix.
    pub(in super::super) fn wide(path: &Path) -> Vec<u16> {
        let units = |text: &str| text.encode_utf16().collect::<Vec<u16>>();
        let raw: Vec<u16> = path.as_os_str().encode_wide().collect();
        if raw.starts_with(&units(r"\\?\")) || raw.starts_with(&units(r"\\.\")) {
            return raw.into_iter().chain(Some(0)).collect();
        }
        let full = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let text: Vec<u16> = full
            .as_os_str()
            .encode_wide()
            .map(|unit| {
                if unit == u16::from(b'/') {
                    u16::from(b'\\')
                } else {
                    unit
                }
            })
            .collect();
        let mut result = if text.starts_with(&units(r"\\?\")) || text.starts_with(&units(r"\\.\")) {
            Vec::new()
        } else if text.starts_with(&units(r"\\")) {
            let mut prefix = units(r"\\?\UNC\");
            prefix.extend_from_slice(&text[2..]);
            prefix.push(0);
            return prefix;
        } else if text.len() >= 3 && text[1] == u16::from(b':') && text[2] == u16::from(b'\\') {
            units(r"\\?\")
        } else {
            Vec::new()
        };
        result.extend_from_slice(&text);
        result.push(0);
        result
    }

    /// Security descriptor allocated by the system; freed with LocalFree.
    pub(in super::super) struct Descriptor(pub(in super::super) PSECURITY_DESCRIPTOR);

    impl Descriptor {
        pub(in super::super) fn from_sddl(sddl: &str) -> io::Result<Self> {
            let sddl: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
            let mut descriptor = std::ptr::null_mut();
            // SAFETY: sddl is NUL-terminated; the descriptor is owned by the returned guard.
            let ok = unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    sddl.as_ptr(),
                    SDDL_REVISION_1,
                    &mut descriptor,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(descriptor))
        }
    }

    impl Drop for Descriptor {
        fn drop(&mut self) {
            // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
            unsafe { LocalFree(self.0) };
        }
    }

    /// String form ("S-1-5-...") of a SID.
    pub(in super::super) fn sid_string(sid: PSID) -> io::Result<String> {
        let mut text = std::ptr::null_mut();
        // SAFETY: sid points to a valid SID; text is freed with LocalFree below.
        if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: text is a NUL-terminated string allocated by the system.
        let value = unsafe {
            let len = (0..).take_while(|&i| *text.add(i) != 0).count();
            let value = String::from_utf16(std::slice::from_raw_parts(text, len));
            LocalFree(text.cast());
            value
        };
        value
            .ok()
            .filter(|sid| {
                sid.starts_with("S-1-")
                    && sid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
            .ok_or_else(|| io::ErrorKind::InvalidData.into())
    }

    /// SID of the user the process token belongs to.
    pub(in super::super) fn current_user_sid() -> io::Result<String> {
        let mut token = std::ptr::null_mut();
        // SAFETY: own process pseudo handle; the token handle is owned below.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: OpenProcessToken returned a valid handle that nothing else owns.
        let token = unsafe { OwnedHandle::from_raw_handle(token) };
        let mut needed = 0;
        // SAFETY: size query with an empty buffer; only `needed` is written.
        unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                std::ptr::null_mut(),
                0,
                &mut needed,
            )
        };
        if needed == 0 {
            return Err(io::Error::last_os_error());
        }
        // u64 elements keep the buffer aligned for TOKEN_USER.
        let mut buffer = vec![0_u64; (needed as usize).div_ceil(8)];
        // SAFETY: buffer is writable for at least `needed` bytes and suitably aligned.
        let ok = unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                buffer.as_mut_ptr().cast(),
                needed,
                &mut needed,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: GetTokenInformation filled a TOKEN_USER at the start of the buffer;
        // its SID points into the same buffer, which outlives the conversion.
        let sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };
        sid_string(sid)
    }
}

#[cfg(all(test, windows))]
pub(super) mod tests {
    use super::{win, *};
    use std::fs;
    use windows_sys::Win32::{
        Foundation::ERROR_INSUFFICIENT_BUFFER,
        Security::{
            ACCESS_ALLOWED_ACE, ACL, ACL_SIZE_INFORMATION, AclSizeInformation,
            CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION, GetAce, GetAclInformation,
            GetFileSecurityW, GetSecurityDescriptorControl, GetSecurityDescriptorDacl,
            INHERITED_ACE, OBJECT_INHERIT_ACE, SE_DACL_PROTECTED,
        },
        Storage::FileSystem::FILE_ALL_ACCESS,
    };

    /// (protected, [(ace type, ace flags, access mask, sid)]) of the file's DACL.
    pub(in super::super) fn read_dacl(path: &Path) -> (bool, Vec<(u8, u8, u32, String)>) {
        let path = win::wide(path);
        let mut needed = 0;
        // SAFETY: size query; only `needed` is written.
        let ok = unsafe {
            GetFileSecurityW(
                path.as_ptr(),
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                0,
                &mut needed,
            )
        };
        assert_eq!(ok, 0);
        assert_eq!(
            io::Error::last_os_error().raw_os_error(),
            Some(ERROR_INSUFFICIENT_BUFFER as i32)
        );
        let mut buffer = vec![0_u64; (needed as usize).div_ceil(8)];
        let descriptor = buffer.as_mut_ptr().cast();
        // SAFETY: the buffer holds `needed` bytes, aligned for a security descriptor.
        let ok = unsafe {
            GetFileSecurityW(
                path.as_ptr(),
                DACL_SECURITY_INFORMATION,
                descriptor,
                needed,
                &mut needed,
            )
        };
        assert_ne!(ok, 0, "{}", io::Error::last_os_error());
        let (mut control, mut revision) = (0, 0);
        let (mut present, mut defaulted) = (0, 0);
        let mut acl: *mut ACL = std::ptr::null_mut();
        let mut size = ACL_SIZE_INFORMATION {
            AceCount: 0,
            AclBytesInUse: 0,
            AclBytesFree: 0,
        };
        // SAFETY: descriptor was filled by GetFileSecurityW; the out pointers are valid.
        unsafe {
            assert_ne!(
                GetSecurityDescriptorControl(descriptor, &mut control, &mut revision),
                0
            );
            assert_ne!(
                GetSecurityDescriptorDacl(descriptor, &mut present, &mut acl, &mut defaulted),
                0
            );
            assert!(present != 0 && !acl.is_null());
            assert_ne!(
                GetAclInformation(
                    acl,
                    (&mut size as *mut ACL_SIZE_INFORMATION).cast(),
                    size_of::<ACL_SIZE_INFORMATION>() as u32,
                    AclSizeInformation,
                ),
                0
            );
        }
        let aces = (0..size.AceCount)
            .map(|index| {
                let mut ace = std::ptr::null_mut();
                // SAFETY: index < AceCount; every ACE here is an ACCESS_ALLOWED_ACE (type
                // checked by the caller), whose SID starts at SidStart.
                unsafe {
                    assert_ne!(GetAce(acl, index, &mut ace), 0);
                    let ace = ace.cast::<ACCESS_ALLOWED_ACE>();
                    let sid = win::sid_string((&raw mut (*ace).SidStart).cast()).unwrap();
                    (
                        (*ace).Header.AceType,
                        (*ace).Header.AceFlags,
                        (*ace).Mask,
                        sid,
                    )
                }
            })
            .collect();
        (control & SE_DACL_PROTECTED != 0, aces)
    }

    fn expected(flags: u32) -> Vec<(u8, u8, u32, String)> {
        let user = win::current_user_sid().unwrap();
        let mut aces: Vec<_> = [user.as_str(), "S-1-5-18", "S-1-5-32-544"]
            .into_iter()
            .map(|sid| (0, flags as u8, FILE_ALL_ACCESS, sid.to_owned()))
            .collect();
        aces.sort();
        aces
    }

    pub(in super::super) fn assert_owner_only(path: &Path, flags: u32) {
        let (protected, mut aces) = read_dacl(path);
        aces.sort();
        assert!(protected);
        assert_eq!(aces, expected(flags));
    }

    #[test]
    fn maps_missing_acl_support_to_its_own_code() {
        for code in [1, 50, 87] {
            assert!(
                restrict_error(io::Error::from_raw_os_error(code))
                    .starts_with("CERT_ACL_UNSUPPORTED")
            );
        }
        assert!(restrict_error(io::Error::from_raw_os_error(5)).starts_with("CERT_FAILED"));
    }

    #[test]
    fn legacy_delete_clears_read_only_and_only_retries_unsupported_errors() {
        for code in [50, 87] {
            assert!(win::legacy_delete_required(&io::Error::from_raw_os_error(
                code
            )));
        }
        assert!(!win::legacy_delete_required(&io::Error::from_raw_os_error(
            5
        )));
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("readonly.key");
        fs::write(&path, b"key").unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions).unwrap();
        win::delete_entry_legacy(&path, false).unwrap();
        assert!(!path.exists());

        let empty = temp.path().join("empty");
        let full = temp.path().join("full");
        for dir in [&empty, &full] {
            fs::create_dir(dir).unwrap();
        }
        fs::write(full.join("keep.txt"), b"keep").unwrap();
        for dir in [&empty, &full] {
            let mut permissions = fs::metadata(dir).unwrap().permissions();
            permissions.set_readonly(true);
            fs::set_permissions(dir, permissions).unwrap();
        }
        win::delete_entry_legacy(&empty, true).unwrap();
        assert!(!empty.exists());
        let error = win::delete_entry_legacy(&full, true).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(145)); // ERROR_DIR_NOT_EMPTY
        assert!(full.join("keep.txt").exists());
        let mut permissions = fs::metadata(&full).unwrap().permissions();
        assert!(
            permissions.readonly(),
            "read-only must be restored after a failed removal"
        );
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(&full, permissions).unwrap();
    }

    #[test]
    fn prefixes_long_path_forms() {
        let text = |path: &str| String::from_utf16(&win::wide(Path::new(path))).unwrap();
        assert_eq!(text(r"C:/certs\a/../b.pem"), "\\\\?\\C:\\certs\\b.pem\0");
        assert_eq!(
            text(r"\\server\share\b.pem"),
            "\\\\?\\UNC\\server\\share\\b.pem\0"
        );
        assert_eq!(text(r"\\?\C:\certs\b.pem"), "\\\\?\\C:\\certs\\b.pem\0");
    }

    #[test]
    fn restricts_paths_longer_than_max_path() {
        let temp = tempfile::tempdir().unwrap();
        let mut folder = temp.path().to_path_buf();
        while folder.as_os_str().len() < 300 {
            folder.push("a".repeat(40));
        }
        fs::create_dir_all(&folder).unwrap();
        restrict_to_user(&folder, true).unwrap();
        assert_owner_only(&folder, OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE);
    }

    #[test]
    fn restricts_a_folder_to_user_system_and_administrators() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("request");
        fs::create_dir(&folder).unwrap();
        let (protected, _) = read_dacl(&folder);
        assert!(!protected);
        restrict_to_user(&folder, true).unwrap();
        assert_owner_only(&folder, OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE);

        // New files inherit exactly these entries.
        let file = folder.join("example.key");
        fs::write(&file, b"key").unwrap();
        let (protected, mut aces) = read_dacl(&file);
        aces.sort();
        assert!(!protected);
        assert_eq!(aces, expected(INHERITED_ACE));

        restrict_to_user(&file, false).unwrap();
        assert_owner_only(&file, 0);
    }
}
