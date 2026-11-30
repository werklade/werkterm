//! Which shell the helper may start. Werkterm passes only one of these ids; the elevated
//! helper resolves the program path itself (see `trust`) and builds the arguments itself, so
//! no caller can make it run an arbitrary program behind the UAC prompt.

use std::ffi::OsString;
use std::fmt;

/// PowerShell prompt hook that reports the folder as OSC 7 (Follow Terminal Folder).
pub const POWERSHELL_OSC7: &str = r#"$Global:WerktermOriginalPrompt = $function:prompt; function Global:prompt { $p = $executionContext.SessionState.Path.CurrentLocation.ProviderPath; if ($p) { $uri = [System.Uri]::new($p); $u = $uri.AbsolutePath; $h = $env:COMPUTERNAME; if ($uri.IsUnc) { $u = '//' + $uri.Host + $u }; if (-not $u.StartsWith('/')) { $u = '/' + $u }; [Console]::Write(([char]27 + ']7;file://' + $h + $u + [char]7)) }; if ($Global:WerktermOriginalPrompt) { & $Global:WerktermOriginalPrompt } else { "PS $($executionContext.SessionState.Path.CurrentLocation)$('>' * ($nestedPromptLevel + 1)) " } }"#;

/// PowerShell arguments, with or without the OSC 7 prompt hook.
pub fn powershell_args(osc7: bool) -> Vec<String> {
    if osc7 {
        ["-NoLogo", "-NoExit", "-Command", POWERSHELL_OSC7]
            .map(str::to_owned)
            .to_vec()
    } else {
        vec!["-NoLogo".to_owned()]
    }
}

/// Prefixes of variables that make the .NET runtime load code (profilers, startup hooks):
/// set in `HKCU\Environment` they would load a user-chosen DLL into the elevated shell.
const BLOCKED_PREFIXES: [&str; 4] = ["COR_", "CORECLR_", "DOTNET_", "COMPLUS_"];

/// Environment for the elevated shell: the helper's environment (the user profile's after
/// `runas`) without runtime-injection variables and without `PSModulePath` (PowerShell then
/// uses its default), plus the terminal variables and `NoDefaultCurrentDirectoryInExePath=1`.
/// Sorted case-insensitively by UTF-16 code units, as CreateProcess expects.
pub fn shell_environment(
    vars: impl IntoIterator<Item = (OsString, OsString)>,
) -> Vec<(OsString, OsString)> {
    const SET: [(&str, &str); 3] = [
        ("TERM", "xterm-256color"),
        ("COLORTERM", "truecolor"),
        ("NoDefaultCurrentDirectoryInExePath", "1"),
    ];
    let mut out: Vec<_> = vars
        .into_iter()
        .filter(|(key, _)| {
            let upper = key.to_string_lossy().to_uppercase();
            !upper.is_empty()
                && !BLOCKED_PREFIXES
                    .iter()
                    .any(|prefix| upper.starts_with(prefix))
                && upper != "PSMODULEPATH"
                && !SET
                    .iter()
                    .any(|(name, _)| name.eq_ignore_ascii_case(&upper))
        })
        .chain(
            SET.iter()
                .map(|(key, value)| (OsString::from(key), OsString::from(value))),
        )
        .collect();
    // Ordinal UTF-16 order with ASCII case folding (no locale rules such as ß -> SS).
    out.sort_by_cached_key(|(key, _)| {
        key.to_string_lossy()
            .encode_utf16()
            .map(|unit| match unit {
                0x61..=0x7a => unit - 0x20,
                _ => unit,
            })
            .collect::<Vec<u16>>()
    });
    out
}

/// Longest accepted folder name below `PowerShell\` (e.g. `7`, `7-preview`).
pub const MAX_FOLDER_LEN: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShellId {
    /// `<System32>\cmd.exe`
    Cmd,
    /// `<System32>\WindowsPowerShell\v1.0\powershell.exe`
    WindowsPowerShell,
    /// `<Program Files>\PowerShell\<folder>\pwsh.exe` (`x86`: Program Files (x86)).
    Pwsh { x86: bool, folder: String },
    /// `<Program Files>\WindowsApps\<package folder>\pwsh.exe` (MSIX package from winget or
    /// the Store), e.g. `Microsoft.PowerShell_7.7.0.0_x64__8wekyb3d8bbwe`.
    PwshMsix { folder: String },
}

/// Package family names (name + Microsoft publisher id) of the PowerShell MSIX packages.
pub const MSIX_FAMILIES: [&str; 3] = [
    "Microsoft.PowerShell_8wekyb3d8bbwe",
    "Microsoft.PowerShellPreview_8wekyb3d8bbwe",
    "Microsoft.PowerShell-LTS_8wekyb3d8bbwe",
];

/// Exactly `Microsoft.PowerShell[Preview|-LTS]_<n>.<n>.<n>.<n>_<x64|arm64>__8wekyb3d8bbwe`
/// (each `<n>` 1-5 digits); no other characters, so no path separators or traversal.
pub fn valid_msix_folder(folder: &str) -> bool {
    let Some((name, rest)) = folder.split_once('_') else {
        return false;
    };
    if !MSIX_FAMILIES
        .iter()
        .any(|family| family.strip_suffix("_8wekyb3d8bbwe") == Some(name))
    {
        return false;
    }
    let Some(rest) = rest.strip_suffix("__8wekyb3d8bbwe") else {
        return false;
    };
    let Some((version, arch)) = rest.split_once('_') else {
        return false;
    };
    let parts: Vec<&str> = version.split('.').collect();
    matches!(arch, "x64" | "arm64")
        && parts.len() == 4
        && parts
            .iter()
            .all(|part| (1..=5).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit()))
}

/// Version part of a valid package folder name (`7.7.0.0`).
pub fn msix_version(folder: &str) -> Option<&str> {
    valid_msix_folder(folder)
        .then(|| folder.split('_').nth(1))
        .flatten()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvalidShell;

impl fmt::Display for InvalidShell {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("unknown shell id")
    }
}

impl std::error::Error for InvalidShell {}

/// A plain folder name: letters, digits, `.`, `-`, `_`; not starting with `.`.
pub fn valid_folder(folder: &str) -> bool {
    !folder.is_empty()
        && folder.len() <= MAX_FOLDER_LEN
        && !folder.starts_with('.')
        && folder
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

impl ShellId {
    /// `cmd`, `powershell`, `pwsh:<folder>`, `pwsh-x86:<folder>` or
    /// `pwsh-msix:<package folder>`; nothing else.
    pub fn parse(text: &str) -> Result<Self, InvalidShell> {
        let pwsh = |x86: bool, folder: &str| {
            valid_folder(folder)
                .then(|| Self::Pwsh {
                    x86,
                    folder: folder.to_owned(),
                })
                .ok_or(InvalidShell)
        };
        match text {
            "cmd" => Ok(Self::Cmd),
            "powershell" => Ok(Self::WindowsPowerShell),
            _ => match text.split_once(':') {
                Some(("pwsh", folder)) => pwsh(false, folder),
                Some(("pwsh-x86", folder)) => pwsh(true, folder),
                Some(("pwsh-msix", folder)) if valid_msix_folder(folder) => Ok(Self::PwshMsix {
                    folder: folder.to_owned(),
                }),
                _ => Err(InvalidShell),
            },
        }
    }

    /// Command line form, inverse of [`ShellId::parse`].
    pub fn as_arg(&self) -> String {
        match self {
            Self::Cmd => "cmd".to_owned(),
            Self::WindowsPowerShell => "powershell".to_owned(),
            Self::Pwsh { x86: false, folder } => format!("pwsh:{folder}"),
            Self::Pwsh { x86: true, folder } => format!("pwsh-x86:{folder}"),
            Self::PwshMsix { folder } => format!("pwsh-msix:{folder}"),
        }
    }

    /// Arguments after the program. cmd keeps the system code page (no `chcp`).
    pub fn args(&self, osc7: bool) -> Vec<String> {
        match self {
            Self::Cmd => Vec::new(),
            Self::WindowsPowerShell | Self::Pwsh { .. } | Self::PwshMsix { .. } => {
                powershell_args(osc7)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_known_shells() {
        for (text, id) in [
            ("cmd", ShellId::Cmd),
            ("powershell", ShellId::WindowsPowerShell),
            (
                "pwsh:7",
                ShellId::Pwsh {
                    x86: false,
                    folder: "7".into(),
                },
            ),
            (
                "pwsh-x86:7-preview",
                ShellId::Pwsh {
                    x86: true,
                    folder: "7-preview".into(),
                },
            ),
        ] {
            assert_eq!(ShellId::parse(text), Ok(id.clone()));
            assert_eq!(id.as_arg(), text);
        }
        for text in [
            "",
            "CMD",
            "cmd.exe",
            r"C:\Windows\System32\cmd.exe",
            "C:/evil.exe",
            "pwsh",
            "pwsh:",
            "pwsh:..",
            "pwsh:.hidden",
            r"pwsh:7\..\..\evil",
            "pwsh:7/../evil",
            "pwsh:7 x",
            "pwsh:7:8",
            "pwsh-arm:7",
            "wsl:Ubuntu",
            &format!("pwsh:{}", "7".repeat(MAX_FOLDER_LEN + 1)),
        ] {
            assert_eq!(ShellId::parse(text), Err(InvalidShell), "{text:?}");
        }
    }

    #[test]
    fn strips_runtime_injection_variables() {
        let vars = [
            ("Path", r"C:\Windows\system32"),
            ("COR_ENABLE_PROFILING", "1"),
            ("cor_profiler", "{guid}"),
            ("COR_PROFILER_PATH", r"C:\evil.dll"),
            ("CORECLR_PROFILER_PATH_64", r"C:\evil.dll"),
            ("DOTNET_STARTUP_HOOKS", r"C:\evil.dll"),
            ("ComPlus_ProfAPI_ProfilerCompatibilitySetting", "x"),
            ("PSModulePath", r"C:\Users\me\mods"),
            ("TERM", "dumb"),
            ("nodefaultcurrentdirectoryinexepath", "0"),
            ("CORE_KEEP", "kept"),
            ("USERNAME", "me"),
        ]
        .map(|(key, value)| (OsString::from(key), OsString::from(value)));
        let out: Vec<(String, String)> = shell_environment(vars)
            .into_iter()
            .map(|(key, value)| (key.into_string().unwrap(), value.into_string().unwrap()))
            .collect();
        let expected: Vec<(String, String)> = [
            ("COLORTERM", "truecolor"),
            ("CORE_KEEP", "kept"),
            ("NoDefaultCurrentDirectoryInExePath", "1"),
            ("Path", r"C:\Windows\system32"),
            ("TERM", "xterm-256color"),
            ("USERNAME", "me"),
        ]
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .to_vec();
        assert_eq!(out, expected);
    }

    #[test]
    fn parses_only_powershell_msix_package_folders() {
        for folder in [
            "Microsoft.PowerShell_7.7.0.0_x64__8wekyb3d8bbwe",
            "Microsoft.PowerShell_7.10.12345.0_arm64__8wekyb3d8bbwe",
            "Microsoft.PowerShellPreview_7.8.0.1_x64__8wekyb3d8bbwe",
            "Microsoft.PowerShell-LTS_7.6.10.0_x64__8wekyb3d8bbwe",
            "Microsoft.PowerShell-LTS_7.6.10.0_arm64__8wekyb3d8bbwe",
        ] {
            let text = format!("pwsh-msix:{folder}");
            let id = ShellId::parse(&text).unwrap();
            assert_eq!(
                id,
                ShellId::PwshMsix {
                    folder: folder.into()
                }
            );
            assert_eq!(id.as_arg(), text);
            assert_eq!(id.args(false), ["-NoLogo"]);
        }
        assert_eq!(
            msix_version("Microsoft.PowerShell_7.7.0.0_x64__8wekyb3d8bbwe"),
            Some("7.7.0.0")
        );
        assert_eq!(
            msix_version("Microsoft.PowerShell-LTS_7.6.10.0_x64__8wekyb3d8bbwe"),
            Some("7.6.10.0")
        );
        for folder in [
            "",
            "Microsoft.PowerShell-lts_7.6.10.0_x64__8wekyb3d8bbwe",
            "Microsoft.PowerShellLTS_7.6.10.0_x64__8wekyb3d8bbwe",
            "Microsoft.PowerShell-LTS-_7.6.10.0_x64__8wekyb3d8bbwe",
            "Microsoft.PowerShell-LTSPreview_7.6.10.0_x64__8wekyb3d8bbwe",
            "Microsoft.PowerShell-_7.6.10.0_x64__8wekyb3d8bbwe",
            "Microsoft.PowerShell-LTS_7.6.10.0_x64__otherpublisher",
            "Microsoft.PowerShell-LTS_7.6.10.0_x86__8wekyb3d8bbwe",
            "Microsoft.PowerShell_7.7.0.0_x64__8wekyb3d8bbwf",
            "Microsoft.PowerShell_7.7.0.0_x64__evilpublisher1",
            "Microsoft.PowerShell_7.7.0.0_x86__8wekyb3d8bbwe",
            "Microsoft.PowerShell_7.7.0.0_neutral__8wekyb3d8bbwe",
            "Microsoft.PowerShell_7.7.0_x64__8wekyb3d8bbwe",
            "Microsoft.PowerShell_7.7.0.0.1_x64__8wekyb3d8bbwe",
            "Microsoft.PowerShell_7.7.0.a_x64__8wekyb3d8bbwe",
            "Microsoft.PowerShell_7.7.0.123456_x64__8wekyb3d8bbwe",
            "Microsoft.PowerShell_7.7.0.0_x64_8wekyb3d8bbwe",
            "Microsoft.PowerShell_7.7.0.0_x64__8wekyb3d8bbwe ",
            "Microsoft.PowerShell_7.7.0.0_x64__8wekyb3d8bbwe\\..",
            "..\\Microsoft.PowerShell_7.7.0.0_x64__8wekyb3d8bbwe",
            "Microsoft.PowerShell_7.7.0.0_x64__8wekyb3d8bbwe/pwsh.exe",
            "microsoft.powershell_7.7.0.0_x64__8wekyb3d8bbwe",
            "Microsoft.WindowsTerminal_1.0.0.0_x64__8wekyb3d8bbwe",
            "Microsoft.PowerShell_+7.7.0.0_x64__8wekyb3d8bbwe",
        ] {
            assert!(!valid_msix_folder(folder), "{folder:?}");
            assert_eq!(
                ShellId::parse(&format!("pwsh-msix:{folder}")),
                Err(InvalidShell)
            );
        }
        assert_eq!(ShellId::parse("pwsh-msix"), Err(InvalidShell));
    }

    #[test]
    fn builds_arguments_itself() {
        assert!(ShellId::Cmd.args(true).is_empty());
        assert_eq!(ShellId::WindowsPowerShell.args(false), ["-NoLogo"]);
        let args = ShellId::Pwsh {
            x86: false,
            folder: "7".into(),
        }
        .args(true);
        assert_eq!(args[..3], ["-NoLogo", "-NoExit", "-Command"]);
        assert_eq!(args[3], POWERSHELL_OSC7);
    }
}
