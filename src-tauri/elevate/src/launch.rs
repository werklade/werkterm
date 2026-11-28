//! Command line of the helper: what Werkterm hands over when it starts `werkterm-elevate`.
//!
//! Only the pipe name, Werkterm's process id, the one-time token, the shell with its
//! arguments, the start folder and the terminal size travel here. Never credentials.

use crate::protocol::TOKEN_LEN;
use std::fmt;

/// Every helper pipe starts with this; 32 lowercase hex digits (128 random bits) follow.
pub const PIPE_PREFIX: &str = r"\\.\pipe\werkterm-elevate-";
/// Random bytes in a pipe name.
pub const PIPE_RANDOM_LEN: usize = 16;
/// Largest accepted terminal side, as for ordinary local tabs.
pub const MAX_SIDE: u16 = 1000;
/// CreateProcess accepts at most 32767 UTF-16 units; stay well below for the whole line.
pub const MAX_COMMAND_LINE: usize = 30_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchSpec {
    pub pipe: String,
    pub parent_pid: u32,
    pub token: [u8; TOKEN_LEN],
    pub cols: u16,
    pub rows: u16,
    pub cwd: Option<String>,
    pub program: String,
    pub args: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchError {
    Missing(&'static str),
    Duplicate(String),
    Unknown(String),
    Invalid(&'static str),
    TooLong(usize),
}

impl fmt::Display for LaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(name) => write!(f, "missing {name}"),
            Self::Duplicate(name) => write!(f, "{name} given twice"),
            Self::Unknown(name) => write!(f, "unknown argument {name}"),
            Self::Invalid(name) => write!(f, "invalid {name}"),
            Self::TooLong(len) => write!(f, "command line of {len} characters is too long"),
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

fn valid_text(text: &str) -> bool {
    !text.contains('\0')
}

impl LaunchSpec {
    /// Arguments for the helper (without the program name). Fails for values that cannot be
    /// passed on a Windows command line or a line that would be too long.
    pub fn to_args(&self) -> Result<Vec<String>, LaunchError> {
        self.validate()?;
        let mut args = vec![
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
        ];
        if let Some(cwd) = &self.cwd {
            args.extend(["--cwd".to_owned(), cwd.clone()]);
        }
        args.push("--".to_owned());
        args.push(self.program.clone());
        args.extend(self.args.iter().cloned());
        let len = join_args(&args).chars().count();
        if len > MAX_COMMAND_LINE {
            return Err(LaunchError::TooLong(len));
        }
        Ok(args)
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
        if self
            .cwd
            .as_deref()
            .is_some_and(|cwd| cwd.is_empty() || !valid_text(cwd))
        {
            return Err(LaunchError::Invalid("cwd"));
        }
        if self.program.is_empty() || !valid_text(&self.program) {
            return Err(LaunchError::Invalid("program"));
        }
        if !self.args.iter().all(|arg| valid_text(arg)) {
            return Err(LaunchError::Invalid("args"));
        }
        Ok(())
    }

    /// Parses the helper arguments (without the program name). Every option is required once,
    /// except `--cwd`; everything after `--` is the shell and its arguments.
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, LaunchError> {
        let mut args = args.into_iter();
        let mut pipe = None;
        let mut parent = None;
        let mut token = None;
        let mut cols = None;
        let mut rows = None;
        let mut cwd = None;
        loop {
            let name = args.next().ok_or(LaunchError::Missing("--"))?;
            if name == "--" {
                break;
            }
            let slot = match name.as_str() {
                "--pipe" => &mut pipe,
                "--parent" => &mut parent,
                "--token" => &mut token,
                "--cols" => &mut cols,
                "--rows" => &mut rows,
                "--cwd" => &mut cwd,
                _ => return Err(LaunchError::Unknown(name)),
            };
            if slot.is_some() {
                return Err(LaunchError::Duplicate(name));
            }
            *slot = Some(args.next().ok_or(LaunchError::Missing("value"))?);
        }
        let program = args.next().ok_or(LaunchError::Missing("program"))?;
        let number = |value: Option<String>, name: &'static str| {
            value
                .ok_or(LaunchError::Missing(name))?
                .parse::<u32>()
                .map_err(|_| LaunchError::Invalid(name))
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
            cwd,
            program,
            args: args.collect(),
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
            cwd: Some(r"C:\Users\Test User".to_owned()),
            program: r"C:\Program Files\PowerShell\7\pwsh.exe".to_owned(),
            args: vec![
                "-NoLogo".to_owned(),
                "-Command".to_owned(),
                r#"$a = "x"; Write-Host 'y' \"z\" C:\dir\ "#.to_owned(),
                String::new(),
                "--".to_owned(),
                "--pipe".to_owned(),
            ],
        }
    }

    #[test]
    fn round_trips_the_launch_spec() {
        let spec = spec();
        let args = spec.to_args().unwrap();
        assert_eq!(LaunchSpec::parse(args).unwrap(), spec);
        let without_cwd = LaunchSpec { cwd: None, ..spec };
        assert_eq!(
            LaunchSpec::parse(without_cwd.to_args().unwrap()).unwrap(),
            without_cwd
        );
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
                    cwd: Some(String::new()),
                    ..spec()
                },
                "cwd",
            ),
            (
                LaunchSpec {
                    program: String::new(),
                    ..spec()
                },
                "program",
            ),
            (
                LaunchSpec {
                    args: vec!["a\0b".into()],
                    ..spec()
                },
                "args",
            ),
        ];
        for (spec, name) in cases {
            assert_eq!(spec.to_args(), Err(LaunchError::Invalid(name)));
        }
        let long = LaunchSpec {
            args: vec!["x".repeat(MAX_COMMAND_LINE)],
            ..spec()
        };
        assert!(matches!(long.to_args(), Err(LaunchError::TooLong(_))));
    }

    #[test]
    fn parse_rejects_malformed_command_lines() {
        let good = spec().to_args().unwrap();
        let replace = |name: &str, value: &str| {
            let mut args = good.clone();
            let index = args.iter().position(|arg| arg == name).unwrap();
            args[index + 1] = value.to_owned();
            LaunchSpec::parse(args)
        };
        assert_eq!(
            replace("--token", &"5A".repeat(32)),
            Err(LaunchError::Invalid("token"))
        );
        assert_eq!(replace("--token", "00"), Err(LaunchError::Invalid("token")));
        assert_eq!(
            replace("--parent", "-1"),
            Err(LaunchError::Invalid("parent"))
        );
        assert_eq!(
            replace("--cols", "70000"),
            Err(LaunchError::Invalid("cols"))
        );
        let mut duplicate = vec!["--rows".to_owned(), "5".to_owned()];
        duplicate.extend(good.iter().cloned());
        assert_eq!(
            LaunchSpec::parse(duplicate),
            Err(LaunchError::Duplicate("--rows".into()))
        );
        assert_eq!(
            LaunchSpec::parse(["--elevate".to_owned()]),
            Err(LaunchError::Unknown("--elevate".into()))
        );
        let without_program: Vec<_> = good
            .iter()
            .take_while(|arg| *arg != "--")
            .cloned()
            .chain(["--".to_owned()])
            .collect();
        assert_eq!(
            LaunchSpec::parse(without_program),
            Err(LaunchError::Missing("program"))
        );
        let without_token: Vec<_> = good
            .iter()
            .enumerate()
            .filter(|(index, _)| {
                let at = good.iter().position(|arg| arg == "--token").unwrap();
                *index != at && *index != at + 1
            })
            .map(|(_, arg)| arg.clone())
            .collect();
        assert_eq!(
            LaunchSpec::parse(without_token),
            Err(LaunchError::Missing("token"))
        );
        assert_eq!(
            LaunchSpec::parse(Vec::new()),
            Err(LaunchError::Missing("--"))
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
        let mut args = vec![r"C:\Program Files\werkterm-elevate.exe".to_owned()];
        args.extend(spec().to_args().unwrap());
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
