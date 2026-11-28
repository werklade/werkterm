//! Command line of the helper: what Werkterm hands over when it starts `werkterm-elevate`.
//!
//! Only the pipe name, Werkterm's process id, the one-time token, a shell id, the OSC 7
//! switch and the terminal size travel here: no program path, no arguments, no start folder
//! and never credentials. The elevated helper resolves and checks the program itself.

use crate::protocol::TOKEN_LEN;
use crate::shell::ShellId;
use std::fmt;

/// Every helper pipe starts with this; 32 lowercase hex digits (128 random bits) follow.
pub const PIPE_PREFIX: &str = r"\\.\pipe\werkterm-elevate-";
/// Random bytes in a pipe name.
pub const PIPE_RANDOM_LEN: usize = 16;
/// Largest accepted terminal side, as for ordinary local tabs.
pub const MAX_SIDE: u16 = 1000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchSpec {
    pub pipe: String,
    pub parent_pid: u32,
    pub token: [u8; TOKEN_LEN],
    pub cols: u16,
    pub rows: u16,
    pub shell: ShellId,
    /// PowerShell prompt hook for Follow Terminal Folder.
    pub osc7: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchError {
    Missing(&'static str),
    Duplicate(String),
    Unknown(String),
    Invalid(&'static str),
}

impl fmt::Display for LaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(name) => write!(f, "missing {name}"),
            Self::Duplicate(name) => write!(f, "{name} given twice"),
            Self::Unknown(name) => write!(f, "unknown argument {name}"),
            Self::Invalid(name) => write!(f, "invalid {name}"),
        }
    }
}

impl std::error::Error for LaunchError {}

/// Pipe name from fresh random bytes.
pub fn pipe_name(random: &[u8; PIPE_RANDOM_LEN]) -> String {
    format!("{PIPE_PREFIX}{}", hex(random))
}

fn valid_pipe_name(name: &str) -> bool {
    name.strip_prefix(PIPE_PREFIX).is_some_and(|rest| {
        rest.len() == PIPE_RANDOM_LEN * 2
            && rest
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let bytes = text.as_bytes();
    if bytes.len() != N * 2 {
        return None;
    }
    let digit = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    };
    let mut out = [0_u8; N];
    for (index, pair) in bytes.as_chunks::<2>().0.iter().enumerate() {
        out[index] = digit(pair[0])? << 4 | digit(pair[1])?;
    }
    Some(out)
}

impl LaunchSpec {
    /// Arguments for the helper (without the program name).
    pub fn to_args(&self) -> Result<Vec<String>, LaunchError> {
        self.validate()?;
        Ok(vec![
            "--pipe".to_owned(),
            self.pipe.clone(),
            "--parent".to_owned(),
            self.parent_pid.to_string(),
            "--token".to_owned(),
            hex(&self.token),
            "--cols".to_owned(),
            self.cols.to_string(),
            "--rows".to_owned(),
            self.rows.to_string(),
            "--shell".to_owned(),
            self.shell.as_arg(),
            "--osc7".to_owned(),
            u8::from(self.osc7).to_string(),
        ])
    }

    fn validate(&self) -> Result<(), LaunchError> {
        if !valid_pipe_name(&self.pipe) {
            return Err(LaunchError::Invalid("pipe"));
        }
        if self.parent_pid == 0 {
            return Err(LaunchError::Invalid("parent"));
        }
        if !(1..=MAX_SIDE).contains(&self.cols) {
            return Err(LaunchError::Invalid("cols"));
        }
        if !(1..=MAX_SIDE).contains(&self.rows) {
            return Err(LaunchError::Invalid("rows"));
        }
        if ShellId::parse(&self.shell.as_arg()).as_ref() != Ok(&self.shell) {
            return Err(LaunchError::Invalid("shell"));
        }
        Ok(())
    }

    /// Parses the helper arguments (without the program name). Every option is required
    /// exactly once; anything else, including extra positional arguments, is rejected.
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, LaunchError> {
        let mut args = args.into_iter();
        let mut values: [Option<String>; 7] = Default::default();
        const NAMES: [&str; 7] = [
            "--pipe", "--parent", "--token", "--cols", "--rows", "--shell", "--osc7",
        ];
        while let Some(name) = args.next() {
            let index = NAMES
                .iter()
                .position(|known| *known == name)
                .ok_or_else(|| LaunchError::Unknown(name.clone()))?;
            if values[index].is_some() {
                return Err(LaunchError::Duplicate(name));
            }
            values[index] = Some(args.next().ok_or(LaunchError::Missing("value"))?);
        }
        let [pipe, parent, token, cols, rows, shell, osc7] = values;
        let number = |value: Option<String>, name: &'static str| {
            let value = value.ok_or(LaunchError::Missing(name))?;
            // Plain decimal digits only (no sign, no spaces).
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err(LaunchError::Invalid(name));
            }
            value.parse::<u32>().map_err(|_| LaunchError::Invalid(name))
        };
        let side = |value: Option<String>, name: &'static str| {
            u16::try_from(number(value, name)?).map_err(|_| LaunchError::Invalid(name))
        };
        let spec = Self {
            pipe: pipe.ok_or(LaunchError::Missing("pipe"))?,
            parent_pid: number(parent, "parent")?,
            token: unhex(&token.ok_or(LaunchError::Missing("token"))?)
                .ok_or(LaunchError::Invalid("token"))?,
            cols: side(cols, "cols")?,
            rows: side(rows, "rows")?,
            shell: ShellId::parse(&shell.ok_or(LaunchError::Missing("shell"))?)
                .map_err(|_| LaunchError::Invalid("shell"))?,
            osc7: match osc7.ok_or(LaunchError::Missing("osc7"))?.as_str() {
                "0" => false,
                "1" => true,
                _ => return Err(LaunchError::Invalid("osc7")),
            },
        };
        spec.validate()?;
        Ok(spec)
    }
}

/// Quotes one argument for the Microsoft C runtime / `CommandLineToArgvW` rules.
pub fn quote_arg(arg: &str, out: &mut String) {
    if !arg.is_empty() && !arg.contains([' ', '\t', '\n', '\x0b', '"']) {
        out.push_str(arg);
        return;
    }
    out.push('"');
    let mut backslashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
}

/// Joins arguments into one command line (space-separated, each quoted as needed).
pub fn join_args<S: AsRef<str>>(args: &[S]) -> String {
    let mut line = String::new();
    for (index, arg) in args.iter().enumerate() {
        if index > 0 {
            line.push(' ');
        }
        quote_arg(arg.as_ref(), &mut line);
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> LaunchSpec {
        LaunchSpec {
            pipe: pipe_name(&[0xab; PIPE_RANDOM_LEN]),
            parent_pid: 4242,
            token: [0x5a; TOKEN_LEN],
            cols: 120,
            rows: 40,
            shell: ShellId::Pwsh {
                x86: false,
                folder: "7-preview".into(),
            },
            osc7: true,
        }
    }

    #[test]
    fn round_trips_the_launch_spec() {
        for spec in [
            spec(),
            LaunchSpec {
                shell: ShellId::Cmd,
                osc7: false,
                ..spec()
            },
        ] {
            assert_eq!(LaunchSpec::parse(spec.to_args().unwrap()).unwrap(), spec);
        }
    }

    #[test]
    fn rejects_bad_values() {
        let cases: Vec<(LaunchSpec, &str)> = vec![
            (
                LaunchSpec {
                    pipe: r"\\.\pipe\other".into(),
                    ..spec()
                },
                "pipe",
            ),
            (
                LaunchSpec {
                    pipe: format!("{PIPE_PREFIX}{}", "AB".repeat(16)),
                    ..spec()
                },
                "pipe",
            ),
            (
                LaunchSpec {
                    parent_pid: 0,
                    ..spec()
                },
                "parent",
            ),
            (LaunchSpec { cols: 0, ..spec() }, "cols"),
            (
                LaunchSpec {
                    rows: MAX_SIDE + 1,
                    ..spec()
                },
                "rows",
            ),
            (
                LaunchSpec {
                    shell: ShellId::Pwsh {
                        x86: false,
                        folder: r"..\..\evil".into(),
                    },
                    ..spec()
                },
                "shell",
            ),
        ];
        for (spec, name) in cases {
            assert_eq!(spec.to_args(), Err(LaunchError::Invalid(name)));
        }
    }

    #[test]
    fn parse_rejects_programs_paths_and_malformed_lines() {
        let good = spec().to_args().unwrap();
        let replace = |name: &str, value: &str| {
            let mut args = good.clone();
            let index = args.iter().position(|arg| arg == name).unwrap();
            args[index + 1] = value.to_owned();
            LaunchSpec::parse(args)
        };
        for (name, value) in [
            ("--token", "5A".repeat(32)),
            ("--token", "00".to_owned()),
            ("--parent", "-1".to_owned()),
            ("--parent", "+5".to_owned()),
            ("--cols", "70000".to_owned()),
            ("--shell", r"C:\evil.exe".to_owned()),
            ("--shell", "pwsh:../evil".to_owned()),
            ("--osc7", "yes".to_owned()),
        ] {
            assert!(
                matches!(replace(name, &value), Err(LaunchError::Invalid(_))),
                "{name} {value}"
            );
        }
        // The former passthrough of program, arguments and start folder is gone.
        for extra in [
            vec!["--".to_owned(), r"C:\evil.exe".to_owned()],
            vec!["--cwd".to_owned(), r"C:\".to_owned()],
            vec!["--program".to_owned(), r"C:\evil.exe".to_owned()],
            vec![r"C:\evil.exe".to_owned()],
        ] {
            let mut args = good.clone();
            args.extend(extra.clone());
            assert!(
                matches!(LaunchSpec::parse(args), Err(LaunchError::Unknown(_))),
                "{extra:?}"
            );
        }
        let mut duplicate = vec!["--rows".to_owned(), "5".to_owned()];
        duplicate.extend(good.iter().cloned());
        assert_eq!(
            LaunchSpec::parse(duplicate),
            Err(LaunchError::Duplicate("--rows".into()))
        );
        let without_shell: Vec<_> = good[..good.len() - 4]
            .iter()
            .cloned()
            .chain(["--osc7".to_owned(), "0".to_owned()])
            .collect();
        assert_eq!(
            LaunchSpec::parse(without_shell),
            Err(LaunchError::Missing("shell"))
        );
        assert_eq!(
            LaunchSpec::parse(Vec::new()),
            Err(LaunchError::Missing("pipe"))
        );
    }

    #[test]
    fn quotes_like_the_microsoft_runtime() {
        for (arg, quoted) in [
            ("plain", "plain"),
            ("", r#""""#),
            ("two words", r#""two words""#),
            (r"C:\dir\", r"C:\dir\"),
            (r"C:\a dir\", r#""C:\a dir\\""#),
            (r#"say "hi""#, r#""say \"hi\"""#),
            (r#"a\"b"#, r#""a\\\"b""#),
            ("tab\there", "\"tab\there\""),
        ] {
            let mut out = String::new();
            quote_arg(arg, &mut out);
            assert_eq!(out, quoted, "{arg:?}");
        }
        assert_eq!(join_args(&["a b", "c"]), r#""a b" c"#);
    }

    #[cfg(windows)]
    #[test]
    fn windows_parses_the_joined_line_back() {
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::UI::Shell::CommandLineToArgvW;
        let mut args = vec![r"C:\Program Files\PowerShell\7\pwsh.exe".to_owned()];
        args.extend(crate::shell::powershell_args(true));
        args.extend([
            r"\\server\share\".to_owned(),
            r#"\"#.to_owned(),
            r#""""#.to_owned(),
            "ä 😀".to_owned(),
        ]);
        let line: Vec<u16> = join_args(&args).encode_utf16().chain([0]).collect();
        let mut count = 0;
        // SAFETY: line is NUL-terminated; the result is freed with LocalFree below.
        let argv = unsafe { CommandLineToArgvW(line.as_ptr(), &mut count) };
        assert!(!argv.is_null());
        let parsed: Vec<String> = (0..count as usize)
            .map(|index| {
                // SAFETY: argv holds count NUL-terminated strings.
                unsafe {
                    let arg = *argv.add(index);
                    let len = (0..).take_while(|&i| *arg.add(i) != 0).count();
                    String::from_utf16(std::slice::from_raw_parts(arg, len)).unwrap()
                }
            })
            .collect();
        // SAFETY: argv was allocated by CommandLineToArgvW.
        unsafe { LocalFree(argv.cast()) };
        assert_eq!(parsed, args);
    }
}
