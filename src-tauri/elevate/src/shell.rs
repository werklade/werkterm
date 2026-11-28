//! Which shell the helper may start. Werkterm passes only one of these ids; the elevated
//! helper resolves the program path itself (see `trust`) and builds the arguments itself, so
//! no caller can make it run an arbitrary program behind the UAC prompt.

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
    /// `cmd`, `powershell`, `pwsh:<folder>` or `pwsh-x86:<folder>`; nothing else.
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
        }
    }

    /// Arguments after the program. cmd keeps the system code page (no `chcp`).
    pub fn args(&self, osc7: bool) -> Vec<String> {
        match self {
            Self::Cmd => Vec::new(),
            Self::WindowsPowerShell | Self::Pwsh { .. } => powershell_args(osc7),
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
