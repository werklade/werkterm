use std::path::{Path, PathBuf};

use super::{ImportCandidate, ImportGateway, ImportPreview, SavedSession};
use crate::ui_error::ui_err;

pub struct ImportBases {
    pub home: PathBuf,
    pub app_data: PathBuf,
    pub documents: PathBuf,
}

pub fn expand_key_path(value: &str, bases: &ImportBases) -> String {
    // MobaXterm writes Windows separators after its placeholders. Convert only
    // these relative suffixes when their injected destination is a Unix path;
    // literal paths may intentionally contain backslashes and stay untouched.
    let unix_relative = [
        ("_ProfileDir_", &bases.home),
        ("_AppDataDir_", &bases.app_data),
        ("_MyDocuments_", &bases.documents),
        ("_CurrentDrive_", &bases.home),
    ]
    .into_iter()
    .any(|(prefix, base)| value.starts_with(prefix) && base.to_string_lossy().starts_with('/'))
        || ((value == "~" || value.starts_with("~/") || value.starts_with("~\\"))
            && bases.home.to_string_lossy().starts_with('/'));
    let value = if unix_relative {
        value.replace('\\', "/")
    } else {
        value.to_owned()
    };
    let home = bases.home.to_string_lossy();
    let drive = home
        .get(..2)
        .filter(|prefix| prefix.ends_with(':'))
        .unwrap_or("");
    let expanded = value
        .replace("_ProfileDir_", &home)
        .replace("_AppDataDir_", &bases.app_data.to_string_lossy())
        .replace("_MyDocuments_", &bases.documents.to_string_lossy())
        .replace("_CurrentDrive_", drive);
    expand_home(&expanded, &bases.home)
}

pub(super) fn expand_home(value: &str, home: &Path) -> String {
    if value == "~" {
        home.to_string_lossy().into_owned()
    } else if let Some(rest) = value
        .strip_prefix("~/")
        .or_else(|| value.strip_prefix("~\\"))
    {
        let home_text = home.to_string_lossy();
        if home_text.starts_with('/') {
            // Preserve the imported Unix path syntax even in Windows tests.
            format!("{}/{rest}", home_text.trim_end_matches('/'))
        } else {
            home.join(rest).to_string_lossy().into_owned()
        }
    } else {
        value.to_owned()
    }
}

/// Single-gateway legacy SSH payload: indices include the initial session type 0.
/// Host/port/user are at 8/9/10, hence 7/8/9 in our fields after skip(1).
/// Verified against https://github.com/maferick/cablebag/blob/e97faf7017a2d324d8b9502c080373ab1ab84472/src-tauri/src/importers.rs
fn parse_gateway(fields: &[&str]) -> Result<Option<ImportGateway>, String> {
    let host = fields.get(7).copied().unwrap_or("").trim();
    if host.is_empty() {
        return Ok(None);
    }
    let invalid = || host.to_owned();
    let port = fields
        .get(8)
        .and_then(|p| p.parse::<u16>().ok())
        .filter(|p| *p != 0)
        .ok_or_else(invalid)?;
    let user = fields.get(9).copied().unwrap_or("").trim();
    // Multi-gateway/encoded payloads are deliberately not interpreted as a hostname.
    if user.is_empty()
        || host.chars().any(|c| c.is_whitespace() || c.is_control())
        || host.contains(['|', ';', ',', '@', '>', '<', '/', '\\'])
        || user.chars().any(|c| c.is_whitespace() || c.is_control())
        || user.contains(['|', ';', ',', '@', '>', '<'])
    {
        return Err(invalid());
    }
    Ok(Some(ImportGateway {
        host: host.into(),
        port,
        user: user.into(),
    }))
}

pub fn gateway_matches(gateway: &ImportGateway, sessions: &[SavedSession]) -> Vec<String> {
    sessions
        .iter()
        .filter(|s| {
            s.kind == "ssh"
                && s.host.eq_ignore_ascii_case(&gateway.host)
                && s.port == gateway.port
                && s.user.as_deref() == Some(gateway.user.as_str())
        })
        .map(|s| s.id.clone())
        .collect()
}

pub fn warn_unmapped_gateways(preview: &mut ImportPreview, sessions: &[SavedSession]) {
    for candidate in &preview.candidates {
        if let Some(gateway) = preview.gateways.get(&candidate.key) {
            let existing = gateway_matches(gateway, sessions).len();
            let imported = preview
                .candidates
                .iter()
                .filter(|c| {
                    c.kind == "ssh"
                        && c.key != candidate.key
                        && c.duplicate_of.is_none()
                        && c.host.eq_ignore_ascii_case(&gateway.host)
                        && c.port == gateway.port
                        && c.user.as_deref() == Some(gateway.user.as_str())
                })
                .count();
            if existing + imported != 1 {
                preview.warnings.push(
                    ui_err("IMPORT_GATEWAY_UNMAPPED")
                        .arg("host", &gateway.host)
                        .arg("name", &candidate.name)
                        .into(),
                );
            }
        }
    }
}

pub fn parse(text: &str, bases: &ImportBases) -> Result<ImportPreview, String> {
    let mut result = ImportPreview::default();
    let mut in_bookmarks = false;
    let mut folder = String::new();
    let mut section = String::new();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].to_owned();
            in_bookmarks = section == "Bookmarks"
                || section.strip_prefix("Bookmarks_").is_some_and(|suffix| {
                    !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit())
                });
            folder.clear();
            continue;
        }
        if !in_bookmarks || line.is_empty() || line.starts_with(';') {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        if name == "SubRep" {
            folder = value.replace('\\', "/").trim_matches('/').to_owned();
            continue;
        }
        if name == "ImgNum" {
            continue;
        }
        let payload = value
            .trim()
            .strip_prefix('#')
            .and_then(|value| value.split_once('#'))
            .filter(|(icon, _)| !icon.is_empty() && icon.bytes().all(|c| c.is_ascii_digit()))
            .and_then(|(_, rest)| rest.split('#').next())
            .filter(|payload| !payload.is_empty());
        let Some(payload) = payload else {
            result.skipped += 1;
            result.warnings.push(
                ui_err("MOBAXTERM_FORMAT_SKIPPED")
                    .arg("name", name.trim())
                    .into(),
            );
            continue;
        };
        let mut fields = payload.split('%');
        let kind = match fields.next().unwrap_or_default() {
            "0" => "ssh",
            "1" => "telnet",
            "8" => {
                result.skipped += 1;
                result.warnings.push(
                    ui_err("MOBAXTERM_SERIAL_SKIPPED")
                        .arg("name", name.trim())
                        .into(),
                );
                continue;
            }
            // Browser sessions carry a URL instead of a host in field 1.
            "11" => {
                result.skipped += 1;
                result.warnings.push(
                    ui_err("MOBAXTERM_BROWSER_SKIPPED")
                        .arg("name", name.trim())
                        .into(),
                );
                continue;
            }
            // RDP (type 4) deliberately stays generic until Werkterm supports RDP (#47).
            code => {
                result.skipped += 1;
                result.warnings.push(
                    ui_err("MOBAXTERM_TYPE_SKIPPED")
                        .arg("name", name.trim())
                        .arg("type", code)
                        .into(),
                );
                continue;
            }
        };
        let fields: Vec<_> = fields.collect();
        let host = fields.first().copied().unwrap_or("").trim();
        let raw_port = fields.get(1).map(|p| p.trim()).unwrap_or("");
        // Only an empty Telnet port falls back to 23; an invalid one is never replaced.
        let port = if kind == "telnet" && raw_port.is_empty() {
            Some(23)
        } else {
            raw_port.parse::<u16>().ok().filter(|p| *p > 0)
        };
        if name.trim().is_empty()
            || host.is_empty()
            || host.chars().any(char::is_whitespace)
            || port.is_none()
        {
            result.skipped += 1;
            result
                .warnings
                .push(ui_err("MOBAXTERM_INVALID_ENTRY").into());
            continue;
        }
        let optional = |index: usize| {
            fields
                .get(index)
                .map(|v| v.trim())
                .filter(|v| !v.is_empty())
        };
        let key = format!("mobaxterm:{section}:{name}");
        let key_path = if kind == "ssh" {
            match parse_gateway(&fields) {
                Ok(Some(gateway)) => {
                    result.gateways.insert(key.clone(), gateway);
                }
                Ok(None) => (),
                Err(host) => result.warnings.push(
                    ui_err("IMPORT_GATEWAY_FORMAT")
                        .arg("host", host)
                        .arg("name", name.trim())
                        .into(),
                ),
            }
            optional(13).map(|value| expand_key_path(value, bases))
        } else {
            None
        };
        result.candidates.push(ImportCandidate {
            kind: kind.into(),
            key,
            name: name.trim().into(),
            folder: folder.clone(),
            host: host.into(),
            port: port.unwrap_or(23),
            user: optional(2).map(str::to_owned),
            key_path,
            one_key: None,
            duplicate_of: None,
        });
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bases() -> ImportBases {
        ImportBases {
            home: PathBuf::from("C:\\Users\\alice"),
            app_data: PathBuf::from("C:\\AppData"),
            documents: PathBuf::from("C:\\Documents"),
        }
    }

    fn gateway_fixture(host: &str, port: &str, user: &str) -> String {
        // Payload positions (including type): 8=host, 9=port, 10=user, 14=key.
        let fields = [
            "0",
            "target.test",
            "22",
            "alice",
            "",
            "-1",
            "-1",
            "",
            host,
            port,
            user,
            "0",
            "0",
            "0",
            "",
            "",
            "-1",
        ];
        format!(
            "[Bookmarks]\nTarget=#109#{}#terminal\nGateway=#109#0%gateway.test%2222%bob#terminal\n",
            fields.join("%")
        )
    }

    #[test]
    fn reads_only_explicit_single_gateway_host_port_user() {
        let mut preview = parse(&gateway_fixture("gateway.test", "2222", "bob"), &bases()).unwrap();
        let gateway = preview.gateways.get("mobaxterm:Bookmarks:Target").unwrap();
        assert_eq!(
            (&*gateway.host, gateway.port, &*gateway.user),
            ("gateway.test", 2222, "bob")
        );
        warn_unmapped_gateways(&mut preview, &[]);
        assert!(preview.warnings.is_empty());
        preview.candidates.pop();
        warn_unmapped_gateways(&mut preview, &[]);
        assert_eq!(preview.warnings, [UNMAPPED]);
    }

    const UNMAPPED: &str =
        r#"IMPORT_GATEWAY_UNMAPPED: {"args":{"host":"gateway.test","name":"Target"}}"#;

    #[test]
    fn rejects_uncertain_gateway_formats_without_guessing_defaults() {
        for (host, port, user) in [
            ("gateway.test", "", "bob"),
            ("gateway.test", "0", "bob"),
            ("gateway.test", "invalid", "bob"),
            ("gateway.test", "22", ""),
            ("first|second", "22", "bob"),
            ("first;second", "22", "bob"),
        ] {
            let preview = parse(&gateway_fixture(host, port, user), &bases()).unwrap();
            assert!(preview.gateways.is_empty());
            assert!(
                preview
                    .warnings
                    .iter()
                    .any(|w| w.starts_with("IMPORT_GATEWAY_FORMAT:"))
            );
        }
        let preview = parse(&gateway_fixture("", "22", ""), &bases()).unwrap();
        assert!(preview.gateways.is_empty());
        assert!(preview.warnings.is_empty());
    }

    #[test]
    fn warns_when_multiple_imported_gateway_sessions_match() {
        let text = format!(
            "{}Other=#109#0%gateway.test%2222%bob#terminal\n",
            gateway_fixture("gateway.test", "2222", "bob")
        );
        let mut preview = parse(&text, &bases()).unwrap();
        warn_unmapped_gateways(&mut preview, &[]);
        assert_eq!(preview.warnings, [UNMAPPED]);
    }

    #[test]
    fn unknown_session_types_are_never_guessed_as_ssh_or_telnet() {
        let text =
            "[Bookmarks]\nUnknown=#109#999%unknown.example.test%23%\nRDP=#91#4%192.0.2.5%3389%\n";
        let parsed = parse(text, &bases()).unwrap();
        assert!(parsed.candidates.is_empty());
        assert_eq!(parsed.skipped, 2);
        assert_eq!(
            parsed.warnings,
            [
                r#"MOBAXTERM_TYPE_SKIPPED: {"args":{"name":"Unknown","type":"999"}}"#,
                r#"MOBAXTERM_TYPE_SKIPPED: {"args":{"name":"RDP","type":"4"}}"#,
            ]
        );
    }

    #[test]
    fn imports_telnet_and_reports_serial_from_exported_bookmarks() {
        let text = "[Bookmarks]
192.0.2.1 (admin)= #98#1%192.0.2.1%23%admin%%2%%%%%0%0%%1080%%%0%-1%0#MobaFont%10%0%0%-1%15%236,236,236%30,30,30%180,180,192%0%-1%0%%xterm%-1%0%_Std_Colors_0_%80%24%0%1%-1%<none>%%0%0%-1%0%#0# #-1
COM3  (USB Serial Port (COM3))= #131#8%0%1009600%3%0%0%1%2%COM3  (USB Serial Port (COM3))#MobaFont%10%0%0%-1%15%236,236,236%30,30,30%180,180,192%0%-1%0%%xterm%-1%0%_Std_Colors_0_%80%24%0%1%-1%<none>%%0%0%-1%0%#0# #-1";
        let parsed = parse(text, &bases()).unwrap();
        assert_eq!(parsed.candidates.len(), 1);
        let candidate = &parsed.candidates[0];
        assert_eq!(candidate.kind, "telnet");
        assert_eq!(candidate.host, "192.0.2.1");
        assert_eq!(candidate.port, 23);
        assert_eq!(candidate.user.as_deref(), Some("admin"));
        assert_eq!(candidate.key_path, None);
        assert!(parsed.gateways.is_empty());
        assert_eq!(parsed.skipped, 1);
        assert_eq!(
            parsed.warnings,
            [r#"MOBAXTERM_SERIAL_SKIPPED: {"args":{"name":"COM3  (USB Serial Port (COM3))"}}"#]
        );
    }

    #[test]
    fn skips_browser_sessions_with_a_named_message() {
        let text = "[Bookmarks]\n192.0.2.36= #313#11%https://192.0.2.36/%-1%-1%%%%%%%%#MobaFont%10%0#0# #-1\n";
        let parsed = parse(text, &bases()).unwrap();
        assert!(parsed.candidates.is_empty());
        assert_eq!(parsed.skipped, 1);
        assert_eq!(
            parsed.warnings,
            [r#"MOBAXTERM_BROWSER_SKIPPED: {"args":{"name":"192.0.2.36"}}"#]
        );
    }

    #[test]
    fn imports_ssh_with_a_custom_icon_and_whitespace_before_the_value() {
        let parsed = parse(
            "[Bookmarks]\nSSH= #149#0%ssh.example.org%22%alice%",
            &bases(),
        )
        .unwrap();
        assert!(parsed.warnings.is_empty());
        assert_eq!(parsed.skipped, 0);
        assert_eq!(parsed.candidates.len(), 1);
        let candidate = &parsed.candidates[0];
        assert_eq!(candidate.kind, "ssh");
        assert_eq!(candidate.host, "ssh.example.org");
        assert_eq!(candidate.port, 22);
        assert_eq!(candidate.user.as_deref(), Some("alice"));
    }

    #[test]
    fn defaults_only_missing_telnet_ports() {
        for text in [
            "[Bookmarks]\nTelnet=#109#1%192.0.2.2%%",
            "[Bookmarks]\nTelnet=#109#1%192.0.2.2",
        ] {
            let parsed = parse(text, &bases()).unwrap();
            assert!(parsed.warnings.is_empty());
            assert_eq!(parsed.candidates.len(), 1);
            assert_eq!(parsed.candidates[0].port, 23);
        }
        for port in ["0", "65536", "invalid"] {
            let text = format!("[Bookmarks]\nTelnet=#109#1%192.0.2.2%{port}%");
            let parsed = parse(&text, &bases()).unwrap();
            assert!(parsed.candidates.is_empty());
            assert_eq!(parsed.skipped, 1);
            assert_eq!(parsed.warnings, ["MOBAXTERM_INVALID_ENTRY"]);
        }
    }

    #[test]
    fn telnet_entries_never_carry_gateways_or_keys() {
        let fields = [
            "1",
            "192.0.2.3",
            "23",
            "admin",
            "",
            "-1",
            "-1",
            "",
            "gateway.example.test",
            "2222",
            "bob",
            "0",
            "0",
            "0",
            "_ProfileDir_\\id.ppk",
        ];
        let text = format!("[Bookmarks]\nTelnet=#98#{}#terminal\n", fields.join("%"));
        let parsed = parse(&text, &bases()).unwrap();
        assert!(parsed.gateways.is_empty());
        assert!(parsed.warnings.is_empty());
        assert_eq!(parsed.candidates[0].key_path, None);
    }

    #[test]
    fn skips_invalid_telnet_hosts_and_malformed_bookmarks() {
        let text = "[Bookmarks]\nTelnet=#98#1%%23%\nBad=garbage";
        let parsed = parse(text, &bases()).unwrap();
        assert!(parsed.candidates.is_empty());
        assert_eq!(parsed.skipped, 2);
        assert_eq!(
            parsed.warnings,
            [
                "MOBAXTERM_INVALID_ENTRY",
                r#"MOBAXTERM_FORMAT_SKIPPED: {"args":{"name":"Bad"}}"#,
            ]
        );
    }

    #[test]
    fn imports_sections_crlf_and_skips_invalid_ssh() {
        let text = "[Bookmarks]\r\nSubRep=Work\\Servers\r\nImgNum=42\r\nFirst=#109#0%srv1.example.test%22%alice%%%%%%%%%%%_ProfileDir_\\id.ppk#rest\r\nShell=#105#0%local\r\n[Bookmarks_2]\r\nSubRep=Other\r\nSecond=#109#0%srv2.example.test%2200%#rest\r\n";
        let parsed = parse(text, &bases()).unwrap();
        assert_eq!(parsed.candidates.len(), 2);
        assert_eq!(parsed.skipped, 1);
        assert_eq!(parsed.candidates[0].folder, "Work/Servers");
        assert_eq!(parsed.candidates[0].user.as_deref(), Some("alice"));
        assert_eq!(
            parsed.candidates[0].key_path.as_deref(),
            Some("C:\\Users\\alice\\id.ppk")
        );
        assert_eq!(parsed.candidates[1].user, None);
        assert_eq!(parsed.candidates[1].port, 2200);
    }

    #[test]
    fn expands_injected_directories() {
        let bases = bases();
        assert_eq!(
            expand_key_path("_AppDataDir_\\key", &bases),
            "C:\\AppData\\key"
        );
        assert_eq!(
            expand_key_path("_MyDocuments_\\key", &bases),
            "C:\\Documents\\key"
        );
        assert_eq!(expand_key_path("_CurrentDrive_\\key", &bases), "C:\\key");
        assert_eq!(
            expand_key_path("_ProfileDir_\\key", &bases),
            "C:\\Users\\alice\\key"
        );
    }

    #[test]
    fn windows_relative_separators_follow_the_injected_unix_base() {
        let bases = ImportBases {
            home: PathBuf::from("/home/alice"),
            app_data: PathBuf::from("/home/alice/.config"),
            documents: PathBuf::from("/home/alice/Documents"),
        };
        for (input, expected) in [
            ("_ProfileDir_\\.ssh\\id_rsa", "/home/alice/.ssh/id_rsa"),
            (
                "_AppDataDir_\\keys\\id.ppk",
                "/home/alice/.config/keys/id.ppk",
            ),
            (
                "_MyDocuments_\\keys\\id.ppk",
                "/home/alice/Documents/keys/id.ppk",
            ),
            ("~/.ssh\\id.ppk", "/home/alice/.ssh/id.ppk"),
            ("~\\.ssh\\id.ppk", "/home/alice/.ssh/id.ppk"),
            ("_CurrentDrive_\\keys\\id.ppk", "/keys/id.ppk"),
            (
                "/literal/name\\with-backslash",
                "/literal/name\\with-backslash",
            ),
        ] {
            assert_eq!(expand_key_path(input, &bases), expected);
        }
    }
}
