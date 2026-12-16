mod install;

use super::{
    discovery::{FolderItem, ReadError, Remote, RemoteWrite, SudoStatus, discover},
    exec::{
        ExecChannel, ExecOutput, MAX_BYTES, PasswordSource, SUDO_PROMPT, SUDO_READY, collect,
        exec_capped, negotiate_sudo, sudo_command,
    },
    remote::{entry_path, keeps_sftp_session, link_reply, write_status},
    write::{
        FileEntry, FileKind, FileMeta, MAX_WRITE_BYTES, NewEntry, PERMISSION_BITS, WriteError,
        check_parents, validate_inspect_path, validate_write_file, validate_write_mode,
    },
    *,
};
use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, DnType, IsCa, KeyPair};
use russh::ChannelMsg;
use russh_sftp::{
    client::error::Error as SftpError,
    protocol::{File, Name, Status, StatusCode},
};
use serde_json::{Value, json};
use std::collections::VecDeque;
use time::OffsetDateTime;

const NOW: i64 = 1_800_000_000;
const PASSWORD: &str = "fake secret with spaces";
const FOLDER: &str = "/certs";

fn config() -> ServerConfig {
    serde_json::from_value(json!({
        "id": "test-1", "name": "Apache", "sessionId": "saved", "sudo": false,
        "schemeFolder": FOLDER,
    }))
    .unwrap()
}

#[test]
fn validates_server_config() {
    let valid = config();
    assert_eq!(valid.warn_days, 30);
    assert!(valid.validate().is_ok());
    let nested = ServerConfig {
        layout: StoreLayout::Nested,
        ..valid.clone()
    };
    assert!(nested.validate().is_ok());
    assert_eq!(
        ServerConfig {
            scheme_folder: None,
            ..nested
        }
        .validate()
        .unwrap_err(),
        INVALID_CONFIG
    );
    for id in ["", "has space", "é", "x/y", &"a".repeat(65)] {
        let config = ServerConfig {
            id: id.into(),
            ..valid.clone()
        };
        assert_eq!(config.validate().unwrap_err(), INVALID_CONFIG);
    }
    for days in [0, 366] {
        assert!(
            ServerConfig {
                warn_days: days,
                ..valid.clone()
            }
            .validate()
            .is_err()
        );
    }
    for name in ["", "Invalid\n", &"é".repeat(201)] {
        assert!(
            ServerConfig {
                name: name.into(),
                ..valid.clone()
            }
            .validate()
            .is_err()
        );
    }
    assert!(
        ServerConfig {
            name: "é".repeat(200),
            ..valid.clone()
        }
        .validate()
        .is_ok()
    );
    assert!(
        ServerConfig {
            scheme_folder: Some("relative".into()),
            ..valid
        }
        .validate()
        .is_err()
    );
}

#[derive(Default)]
struct FakeExec {
    messages: VecDeque<ChannelMsg>,
    input: Vec<u8>,
    writes_after_reads: Vec<usize>,
    reads: usize,
    closed: bool,
    stall: bool,
}

impl ExecChannel for FakeExec {
    async fn start(&mut self, _: &str) -> Result<(), String> {
        Ok(())
    }
    async fn write(&mut self, input: &[u8]) -> Result<(), String> {
        self.input.extend_from_slice(input);
        self.writes_after_reads.push(self.reads);
        Ok(())
    }
    async fn eof(&mut self) -> Result<(), String> {
        Ok(())
    }
    async fn receive(&mut self) -> Option<ChannelMsg> {
        self.reads += 1;
        if self.stall {
            std::future::pending().await
        } else {
            self.messages.pop_front()
        }
    }
    async fn close(&mut self) {
        self.closed = true;
    }
}

#[tokio::test]
async fn exec_caps_output_and_closes() {
    let mut channel = FakeExec {
        messages: [
            ChannelMsg::Data {
                data: vec![b'a'; MAX_BYTES].into(),
            },
            ChannelMsg::ExtendedData {
                data: vec![b'b'; 65 * 1024].into(),
                ext: 1,
            },
            ChannelMsg::ExitStatus { exit_status: 127 },
        ]
        .into(),
        ..FakeExec::default()
    };
    let output = exec_capped(&mut channel, "fixed", PHASE).await.unwrap();
    assert_eq!(output.stdout.len(), MAX_BYTES);
    assert_eq!(output.stderr, vec![b'b'; 64 * 1024]);
    assert_eq!(output.exit, Some(127));
    assert!(channel.input.is_empty());
    assert!(channel.closed);

    let mut channel = FakeExec {
        messages: [
            ChannelMsg::Data {
                data: vec![0; MAX_BYTES].into(),
            },
            ChannelMsg::Data {
                data: vec![0].into(),
            },
        ]
        .into(),
        ..FakeExec::default()
    };
    assert_eq!(
        exec_capped(&mut channel, "fixed", PHASE)
            .await
            .err()
            .unwrap(),
        "SERVER_CERTS_TOO_LARGE"
    );
    assert!(channel.closed);
}

#[tokio::test]
async fn exec_timeout_closes() {
    let mut channel = FakeExec {
        stall: true,
        ..FakeExec::default()
    };
    assert_eq!(
        exec_capped(&mut channel, "fixed", Duration::from_millis(5))
            .await
            .err()
            .unwrap(),
        "SERVER_CERTS_TIMEOUT"
    );
    assert!(channel.closed);
}

type InstallExec = dyn FnMut(&str, &[u8]) -> Result<ExecOutput, String> + Send;

#[derive(Default)]
pub(super) struct FakeRemote {
    files: HashMap<String, (Vec<u8>, bool)>,
    reads: Vec<(String, bool)>,
    file_reads: Vec<String>,
    lstats: Vec<(String, bool)>,
    commands: Vec<String>,
    openssl_path: Option<String>,
    login_uid: Option<u32>,
    entries: Vec<String>,
    links: HashMap<String, (Result<String, ReadError>, bool)>,
    dump: String,
    apache_missing: bool,
    protected_dump: bool,
    protected_folder: bool,
    directories: HashMap<String, (Vec<String>, bool)>,
    listings: Vec<(String, bool)>,
    nopasswd: bool,
    wrong_password: bool,
    password_writes: usize,
    elevated: Option<SudoStatus>,
    tree: HashMap<String, FakeNode>,
    write_calls: Vec<(String, bool, WriteCall)>,
    write_errors: HashMap<String, WriteError>,
    key_to_generate: String,
    generated_csr: String,
    openssl_fails: bool,
    require_elevated_writes: bool,
    openssl_stdin: Vec<(bool, Vec<u8>)>,
    failed_removal: Option<String>,
    openssl_stderr: String,
    openssl_error: Option<String>,
    deny_removal_once: Option<String>,
    squat_key: bool,
    install_includes: String,
    install_public_denied: Option<&'static str>,
    install_period_denied: bool,
    install_public: Option<(Vec<u8>, Vec<u8>)>,
    pub(super) install_exec: Option<Box<InstallExec>>,
}

/// Inverse of `crate::ssh::quote` for the fake's `sh -c` commands.
fn unquote(quoted: &str) -> String {
    quoted
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
        .unwrap()
        .replace("'\\''", "'")
}

impl Remote for FakeRemote {
    async fn exec(&mut self, command: &str) -> Result<ExecOutput, String> {
        self.commands.push(command.into());
        let uid = self.login_uid.map(|uid| format!("{uid}\n"));
        let (exit, stdout) = if command == "id -u" {
            uid.as_deref().map_or((1, ""), |uid| (0, uid))
        } else if command == "command -v openssl" {
            self.openssl_path
                .as_deref()
                .map_or((127, ""), |path| (0, path))
        } else if command.ends_with("/openssl version") {
            (0, "OpenSSL 3.5.0\nextra line")
        } else if self.apache_missing {
            (127, "")
        } else if self.protected_dump {
            (1, "")
        } else {
            (0, self.dump.as_str())
        };
        Ok(ExecOutput {
            stdout: stdout.as_bytes().to_vec(),
            exit: Some(exit),
            ..ExecOutput::default()
        })
    }

    async fn exec_with_stdin(
        &mut self,
        command: &str,
        stdin: &[u8],
        password: Option<&PasswordSource<'_>>,
        stdout_limit: usize,
    ) -> Result<ExecOutput, String> {
        if let Some(exec) = &mut self.install_exec {
            assert!(
                password.is_some(),
                "all transaction scripts must be elevated"
            );
            return exec(command, stdin);
        }
        if let Some((certificate, csr)) = &self.install_public {
            assert!(
                stdin.is_empty(),
                "the planner must leave the server unchanged"
            );
            self.commands.push(command.into());
            if command.contains(" && test -w ") {
                return Ok(ExecOutput {
                    exit: Some(u32::from(self.install_period_denied)),
                    ..ExecOutput::default()
                });
            }
            if self
                .install_public_denied
                .is_some_and(|kind| command.contains(kind))
            {
                return Ok(ExecOutput {
                    exit: Some(77),
                    ..ExecOutput::default()
                });
            }
            let bytes = if command.contains("openssl x509 -outform DER") {
                certificate
            } else {
                assert!(command.contains("openssl req -outform DER"), "{command}");
                csr
            };
            return Ok(ExecOutput {
                stdout: bytes.clone(),
                exit: Some(0),
                ..ExecOutput::default()
            });
        }
        assert_eq!(stdout_limit, MAX_WRITE_BYTES);
        self.commands.push(command.into());
        self.openssl_stdin
            .push((password.is_some(), stdin.to_vec()));
        assert!(!self.require_elevated_writes || password.is_some());
        // Plain commands are wrapped in `sh -c`; elevated ones get theirs from sudo_command.
        let inner = match command.strip_prefix("sh -c ") {
            Some(rest) => {
                assert!(password.is_none());
                unquote(rest)
            }
            None => {
                assert!(password.is_some());
                command.to_owned()
            }
        };
        if let Some(error) = &self.openssl_error {
            return Err(error.clone());
        }
        if stdin.is_empty() {
            let path = self.key_to_generate.clone();
            assert!(inner.ends_with(&format!(" -out {}", crate::ssh::quote(&path))));
            self.insert_node(&path, FakeNode::new(FileKind::File, 0o600, b""))
                .unwrap();
            return Ok(ExecOutput {
                stderr: self.openssl_stderr.as_bytes().to_vec(),
                exit: Some(u32::from(self.openssl_fails)),
                ..ExecOutput::default()
            });
        }
        Ok(ExecOutput {
            stdout: self.generated_csr.as_bytes().to_vec(),
            exit: Some(0),
            ..ExecOutput::default()
        })
    }

    async fn elevated_dump(
        &mut self,
        action: &str,
        get_password: &PasswordSource<'_>,
    ) -> Result<(SudoStatus, ExecOutput), SudoStatus> {
        let status = self.sudo(action, get_password).await?;
        Ok((
            status,
            ExecOutput {
                stdout: if action.contains("DUMP_INCLUDES") {
                    self.install_includes.as_bytes().to_vec()
                } else {
                    self.dump.as_bytes().to_vec()
                },
                exit: Some(0),
                ..ExecOutput::default()
            },
        ))
    }

    async fn enable_sftp(
        &mut self,
        get_password: &PasswordSource<'_>,
    ) -> Result<SudoStatus, SudoStatus> {
        if let Some(status) = self.elevated {
            return Ok(status);
        }
        let status = self
            .sudo("exec /usr/lib/openssh/sftp-server", get_password)
            .await?;
        self.elevated = Some(status);
        Ok(status)
    }

    async fn read_file(
        &mut self,
        path: &str,
        max_bytes: usize,
        elevated: bool,
    ) -> Result<Vec<u8>, ReadError> {
        self.file_reads.push(path.into());
        self.reads.push((path.into(), elevated));
        assert!(!path.contains("${"));
        let (bytes, protected) = self.files.get(path).ok_or(ReadError::NotFound)?;
        if *protected && !elevated {
            return Err(ReadError::Denied);
        }
        if bytes.len() > max_bytes {
            return Err(ReadError::TooLarge);
        }
        assert!(!elevated || self.elevated.is_some());
        Ok(bytes.clone())
    }

    async fn list_dir(&mut self, path: &str, elevated: bool) -> Result<Vec<FolderItem>, ReadError> {
        self.listings.push((path.into(), elevated));
        let (entries, protected) = if path == FOLDER {
            (&self.entries, self.protected_folder)
        } else {
            let (entries, protected) = self.directories.get(path).ok_or(ReadError::NotFound)?;
            (entries, *protected)
        };
        if protected && !elevated {
            return Err(ReadError::Denied);
        }
        Ok(entries
            .iter()
            .map(|name| FolderItem {
                name: name.clone(),
                symlink: self.links.contains_key(name),
            })
            .collect())
    }

    async fn read_link(&mut self, path: &str, elevated: bool) -> Result<String, ReadError> {
        self.reads.push((path.into(), elevated));
        assert!(!elevated || self.elevated.is_some());
        let name = path.strip_prefix("/certs/").unwrap_or(path);
        let (target, protected) = &self.links[name];
        if *protected && !elevated {
            return Err(ReadError::Denied);
        }
        let result = target.clone();
        if elevated && !keeps_sftp_session(&result) {
            self.elevated = None;
        }
        result
    }
}

fn certificate(names: &[&str], days: i64, key: &KeyPair) -> String {
    let mut params = CertificateParams::new(
        names
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<Vec<_>>(),
    )
    .unwrap();
    params.distinguished_name.push(DnType::CommonName, names[0]);
    params.not_before = OffsetDateTime::from_unix_timestamp(NOW - 90 * 86400).unwrap();
    params.not_after = OffsetDateTime::from_unix_timestamp(NOW + days * 86400).unwrap();
    params.self_signed(key).unwrap().pem()
}

impl FakeRemote {
    async fn sudo(
        &mut self,
        action: &str,
        get_password: &PasswordSource<'_>,
    ) -> Result<SudoStatus, SudoStatus> {
        let command = sudo_command(action);
        self.commands.push(command.clone());
        let mut channel = FakeExec::default();
        if !self.nopasswd {
            channel.messages.push_back(stderr(SUDO_PROMPT));
        }
        let ready = format!("{SUDO_READY}\n");
        channel.messages.push_back(stderr(if self.wrong_password {
            SUDO_PROMPT
        } else {
            &ready
        }));
        let result = negotiate_sudo(&mut channel, &command, get_password, PHASE).await;
        self.password_writes += channel.writes_after_reads.len();
        result.map(|(status, _)| status)
    }

    fn file(&mut self, path: impl Into<String>, text: String, protected: bool) {
        self.files
            .insert(path.into(), (text.into_bytes(), protected));
    }

    fn test_bed() -> Self {
        let mut remote = Self {
            dump: "VirtualHost configuration:\n".into(),
            ..Self::default()
        };
        let key = KeyPair::generate().unwrap();
        let other_key = KeyPair::generate().unwrap();
        let mut conf = String::new();
        for (host, days) in [
            ("alpha", 60),
            ("beta", 10),
            ("gamma", -1),
            ("delta", 60),
            ("epsilon", 60),
            ("eta", 60),
            ("theta", 60),
            ("iota", 60),
        ] {
            let name = format!("{host}.example.test");
            let cert_host = if host == "epsilon" {
                "delta.example.test"
            } else {
                &name
            };
            let entry = if host == "eta" {
                format!("{cert_host}-current")
            } else {
                format!("{cert_host}-2026.01-2027.11")
            };
            let base = format!("{FOLDER}/{entry}");
            let cert_path = if host == "iota" {
                "${UNRESOLVED}/cert.pem".into()
            } else {
                format!("{base}/cert.pem")
            };
            let key_path = format!("{base}/key.pem");
            let chain_path = format!("{base}/chain.pem");
            if host == "eta" {
                conf.push_str("<IfModule mod_ssl.c>\n");
            }
            let line = conf.lines().count() + 1;
            remote
                .dump
                .push_str(&format!("192.0.2.1:443 {name} (/sites.conf:{line})\n"));
            conf.push_str(&format!("<VirtualHost *:443>\nServerName {name}\nSSLCertificateFile {cert_path}\nSSLCertificateKeyFile {key_path}\n"));
            if host == "alpha" {
                conf.push_str(&format!(
                    "ServerAlias www.alpha.example.test\nSSLCertificateChainFile {chain_path}\n"
                ));
            }
            conf.push_str("</VirtualHost>\n");
            if host == "eta" {
                conf.push_str("</IfModule>\n");
            }
            if host != "epsilon" && host != "iota" {
                remote.entries.push(entry);
                let mut names = vec![name.as_str()];
                if host == "delta" {
                    names.push("epsilon.example.test");
                }
                if host == "alpha" {
                    names.push("*.alpha.example.test");
                }
                remote.file(cert_path, certificate(&names, days, &key), false);
                remote.file(
                    key_path,
                    if host == "gamma" {
                        other_key.serialize_pem()
                    } else {
                        key.serialize_pem()
                    },
                    host == "eta",
                );
            }
            if host == "alpha" {
                remote.file(
                    chain_path,
                    certificate(&["ca.example.test"], 90, &other_key),
                    false,
                );
            }
        }
        remote
            .entries
            .push("orphan.example.test-2026.01-2027.11".into());
        remote.dump.push_str("ServerRoot: \"/etc/apache2\"\n");
        remote.file("/sites.conf", conf, false);
        remote
    }
}

async fn scan(remote: &mut FakeRemote, config: &ServerConfig, password: Option<&str>) -> Value {
    let password = password.map(str::to_owned);
    let manager = ServerCertsManager::default();
    let mut sudo = manager.sudo_scan(config, 0);
    let result = discover(
        remote,
        config,
        NOW,
        &move || {
            let password = password.clone().map(Zeroizing::new);
            Box::pin(async move { Ok(password) })
        },
        &mut sudo.status,
    )
    .await;
    if let Err(error) = &result {
        assert!(!error.contains(PASSWORD));
    }
    let json = serde_json::to_value(result.unwrap()).unwrap();
    assert!(!json.to_string().contains(PASSWORD));
    assert!(!json.to_string().contains("PRIVATE KEY"));
    json
}

#[tokio::test]
async fn unavailable_apache_dump_exposes_bounded_diagnostics() {
    // Apache stderr is merged into stdout by the command.
    let mut remote = FakeRemote {
        dump: format!(
            "Syntax error\n\tbad directive \x1b\u{202e}{}",
            "x".repeat(9000)
        ),
        ..FakeRemote::default()
    };
    let config = config();
    let scanned = scan(&mut remote, &config, None).await;
    assert_eq!(scanned["status"], "dumpUnavailable");
    assert_eq!(
        scanned["warnings"],
        json!(["SERVER_CERTS_DUMP_UNAVAILABLE"])
    );
    let detail = scanned["dumpDetail"].as_str().unwrap();
    assert_eq!(detail.chars().count(), 8192);
    assert!(detail.starts_with("Syntax error\n\tbad directive \\u{001B}\\u{202E}"));

    let password: &PasswordSource<'_> = &|| Box::pin(async { Ok(None) });
    let mut status = SudoStatus::Off;
    let mut discovery = discovery::Discovery::new(&mut remote, password, &mut status);
    for failure in [
        discovery.install_vhosts().await.err().unwrap(),
        discovery.install_includes().await.unwrap_err(),
    ] {
        let (code, payload) = failure.split_once(": ").unwrap();
        assert_eq!(code, "SERVER_CERTS_INSTALL_DUMP_UNAVAILABLE");
        let payload: Value = serde_json::from_str(payload).unwrap();
        assert_eq!(payload["detail"], detail);
    }
}

#[tokio::test]
async fn discovers_vhosts_and_scheme_folders_with_and_without_sudo() {
    let mut remote = FakeRemote::test_bed();
    let mut config = config();
    let result = scan(&mut remote, &config, None).await;
    assert_eq!(result["status"], "ok");
    assert_eq!(result["sudoStatus"], "off");
    assert_eq!(remote.commands.len(), 1);
    assert!(
        remote
            .commands
            .iter()
            .all(|command| !command.contains("sudo"))
    );
    let hosts = result["vhosts"].as_array().unwrap();
    assert_eq!(hosts.len(), 8);
    assert_eq!(hosts[0]["expiryState"], "ok");
    assert_eq!(hosts[0]["chain"], json!({"status": "present", "count": 1}));
    assert_eq!(hosts[0]["sanCoversName"], true);
    assert_eq!(
        hosts[0]["certificates"][0]["subjectCn"],
        "alpha.example.test"
    );
    assert_eq!(hosts[1]["expiryState"], "warn");
    assert_eq!(hosts[1]["certificates"][0]["daysLeft"], 10);
    assert_eq!(hosts[2]["expiryState"], "expired");
    assert_eq!(hosts[2]["key"]["status"], "mismatch");
    assert_eq!(hosts[3]["certificates"], hosts[4]["certificates"]);
    assert_eq!(hosts[4]["sanCoversName"], true);
    assert_eq!(hosts[5]["tls"]["conditional"], true);
    assert_eq!(
        hosts[5]["key"],
        json!({"status": "notReadable", "sudoNeeded": true})
    );
    assert_eq!(hosts[6]["chain"]["status"], "missing");
    assert_eq!(hosts[7]["warnings"], json!(["SERVER_CERTS_INVALID_PATH"]));
    assert_eq!(
        remote
            .reads
            .iter()
            .filter(|(path, _)| path == "/sites.conf")
            .count(),
        1
    );
    assert_eq!(
        remote
            .reads
            .iter()
            .filter(|(path, _)| path.contains("/delta.") && path.ends_with("cert.pem"))
            .count(),
        1
    );

    let folders = result["folders"].as_array().unwrap();
    assert!(
        folders
            .iter()
            .any(|entry| entry["name"] == "eta.example.test-current"
                && entry["kind"] == "other"
                && entry["used"] == true)
    );
    assert!(
        folders
            .iter()
            .any(|entry| entry["fqdn"] == "orphan.example.test"
                && entry["kind"] == "scheme"
                && entry["used"] == false)
    );

    config.sudo = true;
    remote.nopasswd = true;
    remote.protected_dump = true;
    remote.files.get_mut("/sites.conf").unwrap().1 = true;
    let result = scan(&mut remote, &config, None).await;
    assert_eq!(result["sudoStatus"], "nopasswd");
    assert_eq!(result["vhosts"][5]["key"]["status"], "match");
    assert!(remote.commands.iter().any(|cmd| {
        cmd.starts_with("LC_ALL=C command -p sudo -k -S -p '[werkterm-sudo-prompt]' sh -c '")
    }));
}

#[tokio::test]
async fn apache_missing_and_sudo_password_outcomes() {
    let mut remote = FakeRemote {
        apache_missing: true,
        ..FakeRemote::default()
    };
    let mut config = config();
    let missing = scan(&mut remote, &config, None).await;
    assert_eq!(missing["status"], "apacheNotFound");
    assert_eq!(missing["apacheFound"], false);
    assert!(remote.reads.is_empty());

    let mut remote = FakeRemote::test_bed();
    config.sudo = true;
    let result = scan(&mut remote, &config, None).await;
    assert_eq!(result["sudoStatus"], "passwordMissing");
    assert_eq!(result["vhosts"][5]["key"]["sudoNeeded"], true);

    remote.protected_dump = true;
    let result = scan(&mut remote, &config, Some(PASSWORD)).await;
    assert_eq!(result["sudoStatus"], "password");
    assert_eq!(result["vhosts"][5]["key"]["status"], "match");
    assert!(remote.commands.iter().any(|cmd| {
        cmd.starts_with("LC_ALL=C command -p sudo -k -S -p '[werkterm-sudo-prompt]' sh -c '")
    }));

    remote.wrong_password = true;
    remote.protected_folder = true;
    remote.password_writes = 0;
    remote.commands.clear();
    let result = scan(&mut remote, &config, Some(PASSWORD)).await;
    assert_eq!(result["sudoStatus"], "wrongPassword");
    assert_eq!(result["status"], "dumpUnavailable");
    assert_eq!(remote.password_writes, 1);
    assert_eq!(remote.commands.len(), 2);
    assert!(
        remote
            .commands
            .iter()
            .all(|command| !command.contains(PASSWORD))
    );
}

#[tokio::test]
async fn resolves_scheme_folder_symlinks() {
    const LINK: &str = "eta.example.test-current";
    const TARGET: &str = "eta.example.test-2026.11-2027.03";
    let mut remote = FakeRemote::test_bed();
    remote.entries.push(TARGET.into());
    remote.entries.push("loop.example.test".into());
    remote
        .links
        .insert("loop.example.test".into(), (Ok(LINK.into()), false));
    let mut config = config();
    for (target, expected, used, protected) in [
        (
            Ok(format!("./nested/../{TARGET}")),
            json!(TARGET),
            true,
            false,
        ),
        (
            Ok(format!("{FOLDER}/./{TARGET}")),
            json!(TARGET),
            true,
            true,
        ),
        (
            Ok(format!("../other/{TARGET}")),
            json!(format!("/other/{TARGET}")),
            false,
            false,
        ),
        (Ok(LINK.into()), Value::Null, false, false),
        (Ok("loop.example.test".into()), Value::Null, false, false),
        (Ok("bad\n.example.test".into()), Value::Null, false, false),
        (Ok("a".repeat(4097)), Value::Null, false, false),
        (Err(ReadError::Denied), Value::Null, false, false),
    ] {
        remote.links.insert(LINK.into(), (target, protected));
        remote.reads.clear();
        config.sudo = protected;
        remote.nopasswd = protected;
        let result = scan(&mut remote, &config, None).await;
        let entries = result["folders"].as_array().unwrap();
        let entry = |name| entries.iter().find(|entry| entry["name"] == name).unwrap();
        assert_eq!(entry(LINK)["used"], true);
        assert_eq!(entry(LINK)["linkTarget"], expected);
        assert_eq!(entry(TARGET)["used"], used);
        assert_eq!(entry(TARGET)["linkTarget"], Value::Null);
        let path = format!("{FOLDER}/{LINK}");
        let reads: Vec<_> = remote
            .reads
            .iter()
            .filter(|(read, _)| read == &path)
            .map(|(_, elevated)| *elevated)
            .collect();
        assert_eq!(
            reads,
            if protected {
                vec![false, true]
            } else {
                vec![false]
            }
        );
    }
}

#[tokio::test]
async fn counts_link_reads_against_the_scan_read_limit() {
    let mut remote = FakeRemote {
        dump: "VirtualHost configuration:\n192.0.2.1:443 eta.example.test (/conf/missing:1)\n"
            .into(),
        ..FakeRemote::default()
    };
    for index in 0..500 {
        let name = format!("link-{index:03}.example.test");
        remote.entries.push(name.clone());
        remote
            .links
            .insert(name, (Ok("/other/eta.example.test".into()), false));
    }
    let result = scan(&mut remote, &config(), None).await;
    assert_eq!(remote.reads.len(), 500);
    assert_eq!(result["warnings"], json!(["SERVER_CERTS_READ_LIMIT"]));
    assert_eq!(
        result["folders"][498]["linkTarget"],
        "/other/eta.example.test"
    );
    assert_eq!(result["folders"][499]["linkTarget"], Value::Null);
}

#[tokio::test]
async fn reads_each_link_once_after_elevated_listing() {
    let mut remote = FakeRemote {
        apache_missing: true,
        protected_folder: true,
        nopasswd: true,
        ..FakeRemote::default()
    };
    for name in ["first", "second"] {
        remote.entries.push(name.into());
        remote
            .links
            .insert(name.into(), (Ok("/target".into()), true));
    }
    let config = ServerConfig {
        sudo: true,
        ..config()
    };
    let result = scan(&mut remote, &config, None).await;
    assert_eq!(
        remote.reads,
        [
            ("/certs/first".into(), true),
            ("/certs/second".into(), true)
        ]
    );
    assert_eq!(remote.commands.len(), 2);
    for entry in result["folders"].as_array().unwrap() {
        assert_eq!(entry["linkTarget"], "/target");
    }
}

#[tokio::test]
async fn denied_link_at_read_limit_warns_without_sudo() {
    let mut remote = FakeRemote {
        apache_missing: true,
        nopasswd: true,
        ..FakeRemote::default()
    };
    for index in 0..500 {
        let name = format!("link-{index:03}");
        remote.entries.push(name.clone());
        remote
            .links
            .insert(name, (Ok("/target".into()), index == 499));
    }
    let config = ServerConfig {
        sudo: true,
        ..config()
    };
    let result = scan(&mut remote, &config, None).await;
    assert_eq!(remote.reads.len(), 500);
    assert_eq!(remote.reads[499], ("/certs/link-499".into(), false));
    assert_eq!(remote.commands.len(), 1);
    assert_eq!(result["warnings"], json!(["SERVER_CERTS_READ_LIMIT"]));
    assert_eq!(result["folders"][499]["linkTarget"], Value::Null);
}

#[tokio::test]
async fn invalid_link_replies_keep_elevated_sftp() {
    let mut remote = FakeRemote {
        apache_missing: true,
        ..FakeRemote::default()
    };
    let failure = SftpError::Status(Status {
        id: 1,
        status_code: StatusCode::Failure,
        error_message: String::new(),
        language_tag: String::new(),
    });
    for (name, reply) in [
        (
            "empty",
            Ok(Name {
                id: 1,
                files: vec![],
            }),
        ),
        ("failure", Err(failure)),
        (
            "multiple",
            Ok(Name {
                id: 1,
                files: vec![File::dummy("/one"), File::dummy("/two")],
            }),
        ),
        ("unexpected", Err(SftpError::UnexpectedPacket)),
        (
            "valid",
            Ok(Name {
                id: 1,
                files: vec![File::dummy("/target")],
            }),
        ),
    ] {
        remote.entries.push(name.into());
        let target = link_reply(reply);
        if name != "valid" {
            assert_eq!(target, Err(ReadError::InvalidReply));
        }
        remote.links.insert(name.into(), (target, true));
    }
    let config = ServerConfig {
        sudo: true,
        ..config()
    };
    let result = scan(&mut remote, &config, Some(PASSWORD)).await;
    assert_eq!(remote.reads.len(), 10);
    assert_eq!(remote.password_writes, 1);
    assert_eq!(remote.commands.len(), 2);
    assert_eq!(result["folders"][4]["linkTarget"], "/target");
    for error in [SftpError::Timeout, SftpError::IO("closed".into())] {
        assert!(!keeps_sftp_session(&link_reply(Err(error))));
    }
}

#[tokio::test]
async fn skips_elevated_link_reads_when_sudo_is_off_or_password_is_wrong() {
    for (sudo, status, negotiations) in [(false, "off", 0), (true, "wrongPassword", 1)] {
        let mut remote = FakeRemote {
            apache_missing: true,
            wrong_password: true,
            ..FakeRemote::default()
        };
        for name in ["first", "second"] {
            remote.entries.push(name.into());
            remote
                .links
                .insert(name.into(), (Ok("/target".into()), true));
        }
        let config = ServerConfig { sudo, ..config() };
        let result = scan(&mut remote, &config, Some(PASSWORD)).await;
        assert_eq!(remote.commands.len(), 1 + negotiations);
        assert_eq!(remote.password_writes, negotiations);
        assert_eq!(
            remote.reads,
            [
                ("/certs/first".into(), false),
                ("/certs/second".into(), false)
            ]
        );
        assert_eq!(result["sudoStatus"], status);
        for entry in result["folders"].as_array().unwrap() {
            assert_eq!(entry["linkTarget"], Value::Null);
        }
    }
}

#[tokio::test]
async fn respects_scan_read_limit() {
    let mut remote = FakeRemote {
        dump: "VirtualHost configuration:\n".into(),
        ..FakeRemote::default()
    };
    for index in 0..501 {
        remote
            .dump
            .push_str(&format!("192.0.2.1:443 example.test (/conf/{index}:1)\n"));
    }
    let result = scan(&mut remote, &config(), None).await;
    assert_eq!(remote.reads.len(), 500);
    assert_eq!(result["warnings"], json!(["SERVER_CERTS_READ_LIMIT"]));
    assert_eq!(
        result["vhosts"][500]["warnings"],
        json!(["SERVER_CERTS_READ_LIMIT"])
    );
}

fn stderr(text: &str) -> ChannelMsg {
    ChannelMsg::ExtendedData {
        data: text.as_bytes().to_vec().into(),
        ext: 1,
    }
}

#[tokio::test]
async fn sudo_negotiation_writes_only_once_after_a_prompt() {
    let ready = format!("{SUDO_READY}\n");
    let cases = [
        (
            vec![ready.as_str()],
            Some(PASSWORD),
            Ok(SudoStatus::Nopasswd),
            None,
        ),
        (
            vec!["[werkterm-", "sudo-prompt]", ready.as_str()],
            Some(PASSWORD),
            Ok(SudoStatus::Password),
            Some(2),
        ),
        (
            vec![SUDO_PROMPT, "Sorry, try again.\n", SUDO_PROMPT],
            Some(PASSWORD),
            Err(SudoStatus::WrongPassword),
            Some(1),
        ),
        (
            // passwd_tries=1 or pam_faillock: sudo exits after one wrong password.
            vec![
                SUDO_PROMPT,
                "sudo: 1 incorrect password attempt
",
            ],
            Some(PASSWORD),
            Err(SudoStatus::WrongPassword),
            Some(1),
        ),
        (
            vec![SUDO_PROMPT],
            None,
            Err(SudoStatus::PasswordMissing),
            None,
        ),
        (
            vec!["sample is not in the sudoers file.\n"],
            Some(PASSWORD),
            Err(SudoStatus::Denied),
            None,
        ),
        (
            vec!["sudo: command unavailable\n"],
            Some(PASSWORD),
            Err(SudoStatus::Failed),
            None,
        ),
    ];
    for (messages, password, expected, write_after) in cases {
        let mut channel = FakeExec {
            messages: messages
                .into_iter()
                .map(stderr)
                .chain([ChannelMsg::ExitStatus { exit_status: 1 }])
                .collect(),
            ..FakeExec::default()
        };
        let result = negotiate_sudo(
            &mut channel,
            &sudo_command("true"),
            &move || {
                Box::pin(async move { Ok(password.map(|value| Zeroizing::new(value.to_owned()))) })
            },
            PHASE,
        )
        .await;
        assert_eq!(result.map(|(status, _)| status), expected);
        assert_eq!(
            channel.writes_after_reads,
            write_after.into_iter().collect::<Vec<_>>()
        );
        let expected_input = if write_after.is_some() {
            format!("{PASSWORD}\n")
        } else {
            String::new()
        };
        assert_eq!(channel.input, expected_input.as_bytes());
    }
}

#[tokio::test]
async fn reports_not_needed_when_all_files_are_readable() {
    let mut remote = FakeRemote::test_bed();
    for (_, protected) in remote.files.values_mut() {
        *protected = false;
    }
    let config = ServerConfig {
        sudo: true,
        ..config()
    };
    let mut status = SudoStatus::NotNeeded;
    let result = discover(
        &mut remote,
        &config,
        NOW,
        &|| panic!("no password lookup needed"),
        &mut status,
    )
    .await
    .unwrap();
    assert_eq!(
        serde_json::to_value(result).unwrap()["sudoStatus"],
        "notNeeded"
    );
    assert_eq!(remote.commands.len(), 1);
    assert!(!remote.commands[0].contains("sudo"));
}

#[tokio::test]
async fn scans_each_leaf_and_pairs_keys_by_position_with_embedded_fallback() {
    let names = ["dual.example.test", "alias.example.test"];
    let mut remote = FakeRemote {
        dump: "VirtualHost configuration:\n192.0.2.1:443 dual.example.test (/dual.conf:1)\n".into(),
        ..FakeRemote::default()
    };
    let config_text = "<VirtualHost *:443>\nServerName dual.example.test\nServerAlias alias.example.test\nSSLCertificateFile /first.pem\nSSLCertificateFile /second.pem\n";
    let first = KeyPair::generate().unwrap();
    let second = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P384_SHA384).unwrap();
    remote.file("/first.pem", certificate(&names, 60, &first), false);
    remote.file(
        "/second.pem",
        format!(
            "{}{}",
            certificate(&names[..1], -1, &second),
            second.serialize_pem()
        ),
        false,
    );
    remote.file("/first.key", first.serialize_pem(), false);
    remote.file("/second.key", second.serialize_pem(), false);

    remote.file("/dual.conf", format!("{config_text}SSLCertificateKeyFile /second.key\nSSLCertificateKeyFile /first.key\n</VirtualHost>\n"), false);
    let result = scan(&mut remote, &config(), None).await;
    let host = &result["vhosts"][0];
    assert_eq!(host["certificates"].as_array().unwrap().len(), 2);
    assert_eq!(host["certificates"][0]["daysLeft"], 60);
    assert_eq!(host["certificates"][1]["daysLeft"], -1);
    assert_eq!(host["expiryState"], "expired");
    assert_eq!(host["sanCoversName"], false);
    assert_eq!(
        host["keys"],
        json!([{"status": "mismatch"}, {"status": "mismatch"}])
    );
    assert_eq!(host["key"]["status"], "mismatch");

    remote.file(
        "/dual.conf",
        format!("{config_text}SSLCertificateKeyFile /first.key\n</VirtualHost>\n"),
        false,
    );
    let result = scan(&mut remote, &config(), None).await;
    assert_eq!(
        result["vhosts"][0]["keys"],
        json!([{"status": "match"}, {"status": "match"}])
    );
    assert_eq!(result["vhosts"][0]["key"]["status"], "match");

    remote.file(
        "/dual.conf",
        format!("{config_text}</VirtualHost>\n"),
        false,
    );
    let result = scan(&mut remote, &config(), None).await;
    assert_eq!(
        result["vhosts"][0]["keys"],
        json!([{"status": "missing"}, {"status": "match"}])
    );
    assert_eq!(result["vhosts"][0]["key"]["status"], "missing");
}

#[tokio::test]
async fn sudo_stdout_before_ready_is_collected() {
    let mut channel = FakeExec {
        messages: [
            ChannelMsg::Data {
                data: b"first line\n".to_vec().into(),
            },
            stderr(&format!("{SUDO_READY}\nwarning\n")),
            ChannelMsg::Data {
                data: b"second line\n".to_vec().into(),
            },
            ChannelMsg::ExitStatus { exit_status: 0 },
        ]
        .into(),
        ..FakeExec::default()
    };
    let (status, buffered) = negotiate_sudo(
        &mut channel,
        &sudo_command("true"),
        &|| panic!("unexpected password lookup"),
        PHASE,
    )
    .await
    .unwrap();
    let output = collect(&mut channel, buffered).await.unwrap();
    assert_eq!(status, SudoStatus::Nopasswd);
    assert_eq!(output.stdout, b"first line\nsecond line\n");
    assert_eq!(output.stderr, b"warning\n");
    assert_eq!(output.exit, Some(0));
}

#[tokio::test]
async fn rejected_password_is_suppressed_until_reset_or_fingerprint_change() {
    let manager = ServerCertsManager::default();
    let config = ServerConfig {
        sudo: true,
        ..config()
    };
    let mut remote = FakeRemote::test_bed();
    remote.wrong_password = true;
    for (fingerprint, reset, expected_writes) in
        [(1, false, 1), (1, false, 0), (1, true, 1), (2, false, 1)]
    {
        if reset {
            manager.reset_password_state(&config.id).await;
        }
        remote.commands.clear();
        remote.password_writes = 0;
        let mut sudo = manager.sudo_scan(&config, fingerprint);
        let result = discover(
            &mut remote,
            &config,
            NOW,
            &|| Box::pin(async { Ok(Some(Zeroizing::new(PASSWORD.into()))) }),
            &mut sudo.status,
        )
        .await
        .unwrap();
        let result = serde_json::to_value(result).unwrap();
        assert_eq!(result["sudoStatus"], "wrongPassword");
        assert_eq!(result["vhosts"][5]["key"]["status"], "notReadable");
        assert_eq!(remote.password_writes, expected_writes);
        assert_eq!(remote.commands.len(), 1 + expected_writes);
    }
}

#[tokio::test]
async fn mismatched_or_missing_binding_never_reads_or_sends_password() {
    let manager = ServerCertsManager::default();
    let config = ServerConfig {
        sudo: true,
        ..config()
    };
    let mut remote = FakeRemote::test_bed();
    for stored in [None, Some(session_binding("different session"))] {
        let stored = stored.as_deref();
        let config_ref = &config;
        let password: &PasswordSource<'_> = &move || {
            Box::pin(async move {
                bound_password(&config_ref.id, &config_ref.session_id, |account| {
                    assert_eq!(account, binding_account(&config_ref.id));
                    std::future::ready(Ok(stored.map(|value| Zeroizing::new(value.into()))))
                })
                .await
            })
        };
        let mut sudo = manager.sudo_scan(&config, 1);
        let result = discover(&mut remote, &config, NOW, password, &mut sudo.status)
            .await
            .unwrap();
        assert_eq!(
            serde_json::to_value(result).unwrap()["sudoStatus"],
            "passwordMissing"
        );
        assert_eq!(remote.password_writes, 0);
    }
}

#[test]
fn idle_slot_cleanup_preserves_active_and_replacement_slots() {
    let manager = ServerCertsManager::default();
    let slot = manager.slot("server");
    let scan = Arc::clone(&slot);
    let state = scan.state.try_lock().unwrap();
    remove_idle_slot(&manager.slots, "server", slot);
    assert!(Arc::ptr_eq(&scan, &manager.slot("server")));
    drop(state);

    manager.slots.lock().unwrap().remove("server");
    let replacement = manager.slot("server");
    remove_idle_slot(&manager.slots, "server", scan);
    assert!(Arc::ptr_eq(&replacement, &manager.slot("server")));
    remove_idle_slot(&manager.slots, "server", replacement);
    assert!(manager.slots.lock().unwrap().is_empty());
}

#[tokio::test]
async fn reopens_elevated_session_after_link_transport_error() {
    let mut remote = FakeRemote {
        apache_missing: true,
        protected_folder: true,
        nopasswd: true,
        ..FakeRemote::default()
    };
    remote.entries.push("first".into());
    remote
        .links
        .insert("first".into(), (Err(ReadError::Other), true));
    remote.entries.push("second".into());
    remote
        .links
        .insert("second".into(), (Ok("/target".into()), true));
    let config = ServerConfig {
        sudo: true,
        ..config()
    };
    let result = scan(&mut remote, &config, None).await;
    assert_eq!(result["folders"][0]["linkTarget"], Value::Null);
    assert_eq!(result["folders"][1]["linkTarget"], "/target");
    assert_eq!(
        remote.reads,
        [
            ("/certs/first".into(), true),
            ("/certs/second".into(), true)
        ]
    );
}

#[test]
fn legacy_config_serializes_as_flat() {
    assert_eq!(
        serde_json::to_value(config()).unwrap(),
        json!({
            "id": "test-1", "name": "Apache", "sessionId": "saved", "sudo": false,
            "schemeFolder": FOLDER, "layout": "flat", "keyFolder": null, "csrFolder": null,
            "warnDays": 30
        })
    );
    for field in ["keyFolder", "csrFolder"] {
        let mut value = serde_json::to_value(config()).unwrap();
        value[field] = json!("relative");
        assert!(
            serde_json::from_value::<ServerConfig>(value)
                .unwrap()
                .validate()
                .is_err()
        );
    }
}

#[test]
fn nested_period_formats_and_bounds() {
    use super::parse::parse_period;

    for name in ["08.2026-08.2027", "2026.08-2027.08"] {
        assert_eq!(
            serde_json::to_value(parse_period(name).unwrap()).unwrap(),
            json!({
                "from": [2026, 8], "to": [2027, 8]
            })
        );
    }
    assert!(parse_period("01.1970-12.9999").is_some());
    assert!(parse_period("01.1970-01.1970").is_some());
    for name in [
        "08.2026-2027.08",
        "2026.08-08.2027",
        "00.2026-08.2027",
        "2026.08-2027.13",
        "08.2027-07.2027",
        "1969.12-1970.01",
        "08.2026-08.10000",
        "08.2026-08.2027x",
        "08.2026-08.2027-",
        "8.2026-08.2027",
        " 08.2026-08.2027",
        "08.2026-08.2027\n",
    ] {
        assert_eq!(parse_period(name), None, "{name:?}");
    }
}

#[tokio::test]
async fn nested_store_inventory() {
    let mut remote = FakeRemote {
        dump: "VirtualHost configuration:\n*:443 alpha.example.test (/sites.conf:1)\n".into(),
        entries: vec!["beta.example.test".into(), "alpha.example.test".into()],
        ..FakeRemote::default()
    };
    remote.file("/sites.conf", "<VirtualHost *:443>\nSSLCertificateFile /certs//alpha.example.test/./08.2026-08.2027/leaf.crt\nSSLCertificateKeyFile /keys/beta.example.test/2026.08-2027.08/leaf.key\n</VirtualHost>".into(), false);
    for (path, names, denied) in [
        (
            "/certs/alpha.example.test",
            vec!["notes.txt", "2025.08-2026.08", "CA", "08.2026-08.2027"],
            false,
        ),
        ("/certs/beta.example.test", vec!["2026.08-2027.08"], false),
        ("/keys", vec![], false),
        ("/csrs", vec![], false),
        ("/keys/alpha.example.test", vec!["08.2026-08.2027"], false),
        ("/keys/beta.example.test", vec!["2026.08-2027.08"], true),
        ("/csrs/alpha.example.test", vec!["08.2026-08.2027"], false),
    ] {
        remote.directories.insert(
            path.into(),
            (names.into_iter().map(str::to_owned).collect(), denied),
        );
    }
    let nested = ServerConfig {
        layout: StoreLayout::Nested,
        key_folder: Some("/keys".into()),
        csr_folder: Some("/csrs".into()),
        ..config()
    };
    let result = scan(&mut remote, &nested, None).await;
    assert_eq!(result["folders"], json!([]));
    assert_eq!(
        result["warnings"],
        json!(["SERVER_CERTS_KEY_FOLDER_UNREADABLE"])
    );
    assert_eq!(
        result["domains"],
        json!([
            {"name": "alpha.example.test", "used": true, "listed": true, "other": ["CA", "notes.txt"],
             "periods": [
                {"name": "08.2026-08.2027", "from": [2026,8], "to": [2027,8], "used": true, "key": "present", "csr": "present"},
                {"name": "2025.08-2026.08", "from": [2025,8], "to": [2026,8], "used": false, "key": "missing", "csr": "missing"}
             ]},
            {"name": "beta.example.test", "used": true, "listed": true, "other": [],
             "periods": [
                {"name": "2026.08-2027.08", "from": [2026,8], "to": [2027,8], "used": true, "key": "unknown", "csr": "missing"}
             ]}
        ])
    );
    assert_eq!(
        remote.listings,
        [
            (FOLDER.into(), false),
            ("/keys".into(), false),
            ("/csrs".into(), false),
            ("/certs/alpha.example.test".into(), false),
            ("/keys/alpha.example.test".into(), false),
            ("/csrs/alpha.example.test".into(), false),
            ("/certs/beta.example.test".into(), false),
            ("/keys/beta.example.test".into(), false),
            ("/csrs/beta.example.test".into(), false),
        ]
    );
    remote.listings.clear();
    let flat = ServerConfig {
        layout: StoreLayout::Flat,
        ..nested
    };
    let result = scan(&mut remote, &flat, None).await;
    assert_eq!(result["domains"], json!([]));
    assert_eq!(result["folders"].as_array().unwrap().len(), 2);
    assert_eq!(remote.listings, [(FOLDER.into(), false)]);
}

#[tokio::test]
async fn nested_listing_errors_and_elevated_retry() {
    let mut remote = FakeRemote {
        dump: "VirtualHost configuration:\n*:443 beta.example.test (/sites.conf:1)\n".into(),
        entries: vec!["alpha.example.test".into(), "beta.example.test".into()],
        protected_folder: true,
        nopasswd: true,
        directories: HashMap::from([(
            "/certs/beta.example.test".into(),
            (vec!["CA".into(); super::discovery::MAX_ENTRIES + 1], false),
        )]),
        ..FakeRemote::default()
    };
    remote.file("/sites.conf", "<VirtualHost *:443>\nSSLCertificateFile /certs/beta.example.test/08.2026-08.2027/leaf.crt\n</VirtualHost>".into(), false);
    let mut nested = ServerConfig {
        layout: StoreLayout::Nested,
        ..config()
    };
    let result = scan(&mut remote, &nested, None).await;
    assert_eq!(result["domains"], json!([]));
    assert_eq!(result["warnings"], json!(["SERVER_CERTS_FILE_DENIED"]));

    nested.sudo = true;
    remote.listings.clear();
    let result = scan(&mut remote, &nested, None).await;
    assert_eq!(result["sudoStatus"], "nopasswd");
    assert_eq!(result["warnings"], json!(["SERVER_CERTS_TOO_LARGE"]));
    assert_eq!(
        result["domains"],
        json!([
            {"name": "alpha.example.test", "used": false, "listed": false, "other": [], "periods": []},
            {"name": "beta.example.test", "used": true, "listed": false, "other": [], "periods": []}
        ])
    );
    assert_eq!(
        remote.listings,
        [
            (FOLDER.into(), false),
            (FOLDER.into(), true),
            ("/certs/alpha.example.test".into(), true),
            ("/certs/beta.example.test".into(), true),
        ]
    );
}

#[tokio::test]
async fn nested_parts_roots_are_checked_once() {
    let domains = ["alpha.example.test", "beta.example.test"];
    let period = "08.2026-08.2027";
    let mut remote = FakeRemote {
        dump: "VirtualHost configuration:\n".into(),
        entries: domains.map(str::to_owned).to_vec(),
        nopasswd: true,
        ..FakeRemote::default()
    };
    for domain in domains {
        for (root, protected) in [("/certs", false), ("/keys", true), ("/csrs", true)] {
            remote
                .directories
                .insert(format!("{root}/{domain}"), (vec![period.into()], protected));
        }
    }
    let mut nested = ServerConfig {
        layout: StoreLayout::Nested,
        key_folder: Some("/keys".into()),
        csr_folder: Some("/csrs".into()),
        ..config()
    };
    for (root_exists, sudo, warnings, status) in [
        (
            false,
            false,
            json!([
                "SERVER_CERTS_KEY_FOLDER_MISSING",
                "SERVER_CERTS_CSR_FOLDER_MISSING"
            ]),
            "unknown",
        ),
        (
            true,
            false,
            json!([
                "SERVER_CERTS_KEY_FOLDER_UNREADABLE",
                "SERVER_CERTS_CSR_FOLDER_UNREADABLE"
            ]),
            "unknown",
        ),
        (true, true, json!([]), "present"),
    ] {
        if root_exists {
            for root in ["/keys", "/csrs"] {
                remote.directories.insert(root.into(), (vec![], true));
            }
        }
        nested.sudo = sudo;
        remote.listings.clear();
        let result = scan(&mut remote, &nested, None).await;
        assert_eq!(result["warnings"], warnings);
        for (index, domain) in domains.iter().enumerate() {
            assert_eq!(result["domains"][index]["periods"][0]["key"], status);
            assert_eq!(result["domains"][index]["periods"][0]["csr"], status);
            for root in ["/keys", "/csrs"] {
                let child = format!("{root}/{domain}");
                let listings: Vec<_> = remote
                    .listings
                    .iter()
                    .filter(|(path, _)| path == &child)
                    .collect();
                if sudo {
                    assert_eq!(listings, [&(child, true)]);
                } else {
                    assert!(listings.is_empty());
                }
            }
        }
        for root in ["/keys", "/csrs"] {
            let modes: Vec<_> = remote
                .listings
                .iter()
                .filter_map(|(path, elevated)| (path == root).then_some(*elevated))
                .collect();
            assert_eq!(modes, if sudo { vec![false, true] } else { vec![false] });
        }
    }
}

#[tokio::test]
async fn nested_store_respects_read_limit() {
    let mut remote = FakeRemote {
        dump: "VirtualHost configuration:\n".into(),
        entries: vec!["beta.example.test".into(), "alpha.example.test".into()],
        directories: HashMap::from([
            (
                "/certs/alpha.example.test".into(),
                (vec!["08.2026-08.2027".into()], false),
            ),
            (
                "/certs/beta.example.test".into(),
                (vec!["08.2026-08.2027".into()], false),
            ),
        ]),
        ..FakeRemote::default()
    };
    for index in 0..498 {
        remote
            .dump
            .push_str(&format!("*:443 alpha.example.test (/conf/{index}:1)\n"));
    }
    let nested = ServerConfig {
        layout: StoreLayout::Nested,
        ..config()
    };
    let result = scan(&mut remote, &nested, None).await;
    assert_eq!(remote.reads.len() + remote.listings.len(), 500);
    assert_eq!(result["warnings"], json!(["SERVER_CERTS_READ_LIMIT"]));
    assert_eq!(result["domains"][0]["listed"], true);
    assert_eq!(result["domains"][0]["periods"][0]["key"], "unknown");
    assert_eq!(result["domains"][1]["listed"], false);
    assert_eq!(result["domains"][1]["periods"], json!([]));
}

#[tokio::test]
async fn chain_via_ca_file() {
    fn params(name: &str, ca: bool) -> CertificateParams {
        let mut params = CertificateParams::new(vec![name.into()]).unwrap();
        params.distinguished_name.push(DnType::CommonName, name);
        if ca {
            params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        }
        params
    }
    let root = CertifiedIssuer::self_signed(
        params("root.example.test", true),
        KeyPair::generate().unwrap(),
    )
    .unwrap();
    let intermediate = CertifiedIssuer::signed_by(
        params("intermediate.example.test", true),
        KeyPair::generate().unwrap(),
        &root,
    )
    .unwrap();
    let wrong_key = CertifiedIssuer::self_signed(
        params("intermediate.example.test", true),
        KeyPair::generate().unwrap(),
    )
    .unwrap()
    .pem();
    let mut leaf_params = params("alpha.example.test", false);
    leaf_params.use_authority_key_identifier_extension = true;
    let leaf = leaf_params
        .signed_by(&KeyPair::generate().unwrap(), &intermediate)
        .unwrap()
        .pem();
    let intermediate = intermediate.pem();
    let root = root.pem();
    for (leaf, explicit, ca, expected) in [
        (
            leaf.clone(),
            false,
            Some(intermediate.clone()),
            json!({"status":"viaCaFile","count":1}),
        ),
        (
            leaf.clone(),
            false,
            Some(format!("{wrong_key}{root}{intermediate}")),
            json!({"status":"viaCaFile","count":2}),
        ),
        (leaf.clone(), false, Some(root), json!({"status":"missing"})),
        (
            leaf.clone(),
            false,
            Some(wrong_key),
            json!({"status":"missing"}),
        ),
        (
            leaf.clone(),
            false,
            Some("oversized".into()),
            json!({"status":"missing"}),
        ),
        (
            leaf.clone(),
            false,
            Some("protected".into()),
            json!({"status":"missing"}),
        ),
        (
            leaf.clone(),
            false,
            Some("invalid certificate".into()),
            json!({"status":"missing"}),
        ),
        (leaf.clone(), false, None, json!({"status":"missing"})),
        (
            leaf.clone(),
            true,
            None,
            json!({"status":"present","count":1}),
        ),
        (
            format!("{leaf}{intermediate}"),
            false,
            None,
            json!({"status":"present","count":1}),
        ),
    ] {
        let bundle = leaf.matches("-----BEGIN CERTIFICATE-----").count() > 1;
        let mut remote = FakeRemote {
            dump: "VirtualHost configuration:\n*:443 alpha.example.test (/sites.conf:1)\n".into(),
            ..FakeRemote::default()
        };
        let chain = if explicit {
            "SSLCertificateChainFile /chain.pem\n"
        } else {
            ""
        };
        remote.file("/sites.conf", format!("<VirtualHost *:443>\nSSLCertificateFile /leaf.pem\nSSLCACertificateFile /denied.pem\nSSLCACertificateFile /large.pem\nSSLCACertificateFile /ca.pem\n{chain}</VirtualHost>\n"), false);
        remote.file("/denied.pem", intermediate.clone(), true);
        remote.file("/large.pem", "x".repeat(MAX_BYTES + 1), false);
        remote.file("/leaf.pem", leaf, false);
        remote.file("/chain.pem", intermediate.clone(), false);
        if let Some(ca) = ca {
            let protected = ca == "protected";
            let ca = if ca == "oversized" {
                "x".repeat(MAX_BYTES + 1)
            } else {
                ca
            };
            remote.file("/ca.pem", ca, protected);
        }
        let result = scan(&mut remote, &config(), None).await;
        assert_eq!(result["vhosts"][0]["chain"], expected);
        assert_eq!(
            remote.reads.iter().any(|(path, _)| path == "/ca.pem"),
            !explicit && !bundle
        );
    }
}

fn detection_vhost(certificates: &[&str], keys: &[&str]) -> parse::VhostTls {
    parse::VhostTls {
        certificate_files: certificates.iter().map(|path| (*path).into()).collect(),
        certificate_key_files: keys.iter().map(|path| (*path).into()).collect(),
        ..Default::default()
    }
}

#[test]
fn infers_the_store_with_the_most_distinct_vhosts_and_both_period_formats() {
    let tls: Vec<_> = (0..10)
        .map(|index| {
            let domain = format!("site{index}.example.test");
            let cert = if index < 8 {
                let period = if index % 2 == 0 {
                    "01.2026-02.2027"
                } else {
                    "2026.01-2027.02"
                };
                format!("/srv/a.example.test-store/./certs/{domain}/{period}/leaf.crt")
            } else {
                format!("/flat/{domain}-2026.01-2027.02/leaf.crt")
            };
            let key = format!("/keys/{domain}/2026.01-2027.02/leaf.key");
            detection_vhost(&[&cert, &cert], &[&key])
        })
        .collect();
    let result = serde_json::to_value(discovery::infer_store(&tls)).unwrap();
    assert_eq!(
        result,
        json!({
            "layout": "nested", "schemeFolder": "/srv/a.example.test-store/certs",
            "keyFolder": "/keys", "matched": 8, "total": 10, "reason": null,
        })
    );
}

#[test]
fn detection_ties_prefer_nested_then_the_smallest_root() {
    let flat = "/a/a.example.test-2026.01-2027.01/leaf.crt";
    let tls = [
        detection_vhost(
            &[flat, flat],
            &["/a/a.example.test/2026.01-2027.01/leaf.key"],
        ),
        detection_vhost(&["/z/b.example.test/2026.01-2027.01/leaf.crt"], &[]),
        detection_vhost(
            &["/b/c.example.test/2026.01-2027.01/leaf.crt"],
            &[
                "/z/c.example.test/2026.01-2027.01/leaf.key",
                "/z/c.example.test/2026.01-2027.01/duplicate.key",
                "/b/c.example.test/2026.01-2027.01/leaf.key",
            ],
        ),
    ];
    let result = serde_json::to_value(discovery::infer_store(&tls)).unwrap();
    assert_eq!(result["layout"], "nested");
    assert_eq!(result["schemeFolder"], "/b");
    assert_eq!(result["keyFolder"], "/b");
    assert_eq!(result["matched"], 1);
    let result = serde_json::to_value(discovery::infer_store(&tls[..1])).unwrap();
    assert_eq!(result["layout"], "flat");
    assert_eq!(result["schemeFolder"], "/a");
    assert_eq!(result["keyFolder"], Value::Null);
}

fn detection_remote() -> FakeRemote {
    FakeRemote {
        dump: "VirtualHost configuration:\nServerRoot: \"/etc/apache2\"\n".into(),
        ..Default::default()
    }
}

fn add_detection_vhost(remote: &mut FakeRemote, index: usize, directives: &str, protected: bool) {
    let domain = format!("site{index}.example.test");
    let file = format!("/sites/{domain}.conf");
    let vhosts = format!("192.0.2.1:443 {domain} ({file}:1)\n");
    let position = remote.dump.find("ServerRoot:").unwrap();
    remote.dump.insert_str(position, &vhosts);
    remote.file(
        file,
        format!("<VirtualHost *:443>\n{directives}\n</VirtualHost>\n"),
        protected,
    );
}

const NESTED_DIRECTIVES: &str = "SSLCertificateFile /ssl.crt/a.example.test/01.2026-02.2027/leaf.crt\nSSLCertificateKeyFile /ssl.key/a.example.test/01.2026-02.2027/leaf.key";

async fn detect(remote: &mut FakeRemote, sudo: bool) -> Value {
    let config = ServerConfig { sudo, ..config() };
    let mut status = if sudo {
        SudoStatus::NotNeeded
    } else {
        SudoStatus::Off
    };
    let password: &PasswordSource<'_> = &|| Box::pin(async { Ok(None) });
    let suggestion = discovery::detect_store(remote, &config, password, &mut status)
        .await
        .unwrap();
    assert!(
        remote
            .reads
            .iter()
            .all(|(path, _)| !path.ends_with(".crt") && !path.ends_with(".key"))
    );
    serde_json::to_value(suggestion).unwrap()
}

#[tokio::test]
async fn detection_probes_only_the_nested_csr_sibling_and_accepts_denied() {
    let mut remote = detection_remote();
    add_detection_vhost(&mut remote, 0, NESTED_DIRECTIVES, false);
    assert_eq!(detect(&mut remote, false).await["csrFolder"], Value::Null);
    for protected in [false, true] {
        remote
            .directories
            .insert("/ssl.csr".into(), (vec![], protected));
        assert_eq!(
            detect(&mut remote, false).await,
            json!({
                "status": "ok", "sudoStatus": "off", "layout": "nested", "matched": 1, "total": 1,
                "schemeFolder": "/ssl.crt", "keyFolder": "/ssl.key", "csrFolder": "/ssl.csr", "reason": null, "warnings": [],
            })
        );
    }
    assert_eq!(remote.listings, vec![("/ssl.csr".into(), false); 3]);
    assert_eq!(
        remote.reads,
        vec![("/sites/site0.example.test.conf".into(), false); 3]
    );
}

#[tokio::test]
async fn detection_reuses_elevated_dump_config_and_listing() {
    let mut remote = detection_remote();
    remote.protected_dump = true;
    remote.nopasswd = true;
    add_detection_vhost(&mut remote, 0, NESTED_DIRECTIVES, true);
    remote.directories.insert("/ssl.csr".into(), (vec![], true));
    let result = detect(&mut remote, true).await;
    assert_eq!(result["status"], "ok");
    assert_eq!(result["sudoStatus"], "nopasswd");
    assert_eq!(result["csrFolder"], "/ssl.csr");
    assert_eq!(
        remote.reads,
        [
            ("/sites/site0.example.test.conf".into(), false),
            ("/sites/site0.example.test.conf".into(), true)
        ]
    );
    assert_eq!(
        remote.listings,
        [("/ssl.csr".into(), false), ("/ssl.csr".into(), true)]
    );
}

#[tokio::test]
async fn detection_ignores_relative_and_variable_paths_and_reports_denied_config() {
    let mut remote = detection_remote();
    add_detection_vhost(&mut remote, 0, NESTED_DIRECTIVES, true);
    add_detection_vhost(&mut remote, 1, "SSLEngine on", false);
    let result = detect(&mut remote, false).await;
    assert_eq!(result["layout"], "none");
    assert_eq!(result["reason"], "noTlsVhosts");
    assert_eq!(result["warnings"], json!(["SERVER_CERTS_FILE_DENIED"]));

    add_detection_vhost(
        &mut remote,
        2,
        "SSLCertificateFile certs/a.example.test/2026.01-2027.01/leaf.crt\nSSLCertificateFile /${VAR}/a.example.test/2026.01-2027.01/leaf.crt",
        false,
    );
    let result = detect(&mut remote, false).await;
    assert_eq!(result["layout"], "none");
    assert_eq!(result["reason"], "noPattern");
    assert_eq!(result["total"], 1);
    assert!(remote.listings.is_empty());
}

#[tokio::test]
async fn detection_counts_csr_probes_against_the_config_read_limit() {
    let mut remote = detection_remote();
    add_detection_vhost(&mut remote, 0, NESTED_DIRECTIVES, false);
    for index in 1..500 {
        add_detection_vhost(&mut remote, index, "", false);
    }
    remote
        .directories
        .insert("/ssl.csr".into(), (vec![], false));
    let result = detect(&mut remote, false).await;
    assert_eq!(result["layout"], "nested");
    assert_eq!(result["csrFolder"], Value::Null);
    assert_eq!(result["warnings"], json!(["SERVER_CERTS_READ_LIMIT"]));
    assert_eq!(remote.reads.len(), 500);
    assert!(remote.listings.is_empty());
}

#[tokio::test]
async fn detection_checks_csr_candidates_in_order() {
    let mut remote = detection_remote();
    add_detection_vhost(
        &mut remote,
        0,
        &NESTED_DIRECTIVES.replace("ssl.crt", "certs"),
        false,
    );
    remote.directories.insert("/csrs".into(), (vec![], false));
    assert_eq!(detect(&mut remote, false).await["csrFolder"], "/csrs");
    assert_eq!(
        remote.listings,
        [("/csr".into(), false), ("/csrs".into(), false)]
    );
}

#[test]
fn detection_cancellation_matches_the_run_and_leaves_the_slot_connected() {
    let manager = ServerCertsManager::default();
    let id = "test-1";
    let slot = manager.slot(id);
    let cancel = manager.start_detection(id, 1).unwrap();
    let other = manager.start_detection(id, 2).unwrap();

    manager.cancel_detection(id, 3);
    assert!(!*cancel.borrow());
    assert!(!*other.borrow());
    assert!(!*slot.cancel.borrow());

    manager.cancel_detection(id, 1);
    assert!(*cancel.borrow());
    assert!(!*other.borrow());
    assert!(!*slot.cancel.borrow());
    assert!(Arc::ptr_eq(&slot, &manager.slot(id)));

    // A cancel that arrives before its run registers stops that run from starting.
    let early = manager.start_detection(id, 3).unwrap_err();
    assert!(early.contains("SERVER_CERTS_CANCELLED"));
    assert!(manager.start_detection(id, 3).is_ok());
}

#[test]
fn detection_rejects_filesystem_root_as_a_store() {
    for path in [
        "/a.example.test/2026.01-2027.01/cert.pem",
        "/a.example.test-2026.01-2027.01/cert.pem",
    ] {
        let tls = [detection_vhost(&[path], &[])];
        let result = serde_json::to_value(discovery::infer_store(&tls)).unwrap();
        assert_eq!(result["layout"], "none");
        assert_eq!(result["schemeFolder"], Value::Null);
        assert_eq!(result["matched"], 0);
        assert_eq!(result["reason"], "noPattern");
    }
}

struct FakeNode {
    meta: FileMeta,
    // File contents or the literal target of a link.
    bytes: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
enum WriteCall {
    Mkdir(u32),
    SetOwnerMode {
        uid: Option<u32>,
        gid: Option<u32>,
        mode: u32,
    },
    RemoveFile,
    RemoveDir,
    WriteFile(Vec<u8>, u32),
}

impl FakeNode {
    fn new(kind: FileKind, mode: u32, bytes: &[u8]) -> Self {
        Self {
            meta: FileMeta {
                kind,
                mode,
                uid: Some(0),
                gid: None,
                size: bytes.len() as u64,
            },
            bytes: bytes.to_vec(),
        }
    }
}

impl FakeRemote {
    fn write_call(
        &mut self,
        path: &str,
        elevated: bool,
        call: WriteCall,
    ) -> Result<(), WriteError> {
        let removing = matches!(call, WriteCall::RemoveFile | WriteCall::RemoveDir);
        self.write_calls.push((path.into(), elevated, call));
        if self.require_elevated_writes && !elevated {
            return Err(WriteError::Denied);
        }
        if removing && self.failed_removal.as_deref() == Some(path) {
            return Err(WriteError::failed());
        }
        if removing && self.deny_removal_once.as_deref() == Some(path) {
            self.deny_removal_once = None;
            return Err(WriteError::Denied);
        }
        self.write_errors.get(path).cloned().map_or(Ok(()), Err)
    }

    fn insert_node(&mut self, path: &str, node: FakeNode) -> Result<(), WriteError> {
        if self.tree.contains_key(path) {
            return Err(WriteError::Exists);
        }
        let (parent, _) = path.rsplit_once('/').ok_or_else(WriteError::failed)?;
        if !parent.is_empty() && parent != "/" {
            let parent = self.tree.get(parent).ok_or(WriteError::NotFound)?;
            if parent.meta.kind != FileKind::Dir {
                return Err(WriteError::NotFound);
            }
        }
        self.tree.insert(path.into(), node);
        Ok(())
    }

    fn record_write_read(&mut self, path: &str, elevated: bool) -> Result<(), ReadError> {
        validate_inspect_path(path)?;
        self.reads.push((path.into(), elevated));
        match self.write_errors.get(path) {
            Some(WriteError::Denied) => Err(ReadError::Denied),
            Some(_) => Err(ReadError::Other),
            None => Ok(()),
        }
    }
}

impl RemoteWrite for FakeRemote {
    async fn lstat(&mut self, path: &str, elevated: bool) -> Result<FileMeta, ReadError> {
        self.lstats.push((path.into(), elevated));
        self.record_write_read(path, elevated)?;
        if path == "/" && !self.tree.contains_key(path) {
            return Ok(FakeNode::new(FileKind::Dir, 0o755, b"").meta);
        }
        Ok(self.tree.get(path).ok_or(ReadError::NotFound)?.meta)
    }

    async fn list_files(
        &mut self,
        path: &str,
        elevated: bool,
    ) -> Result<Vec<FileEntry>, ReadError> {
        self.record_write_read(path, elevated)?;
        if path != "/" && self.tree.get(path).ok_or(ReadError::NotFound)?.meta.kind != FileKind::Dir
        {
            return Err(ReadError::NotFound);
        }
        let prefix = format!("{}/", path.trim_end_matches('/'));
        let children = self.tree.iter().filter_map(|(child, node)| {
            let name = child.strip_prefix(&prefix)?;
            (!name.contains('/') && !matches!(name, "." | "..")).then_some((name, node))
        });
        let mut entries = Vec::new();
        for (index, (name, node)) in children.enumerate() {
            if index >= discovery::MAX_ENTRIES {
                return Err(ReadError::TooLarge);
            }
            if entry_path(path, name).is_some()
                && !name.contains("${")
                && node.meta.kind != FileKind::Other
            {
                entries.push(FileEntry {
                    name: name.into(),
                    meta: node.meta,
                });
            }
        }
        entries.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(entries)
    }

    async fn mkdir_exclusive(
        &mut self,
        path: &str,
        entry: NewEntry,
        elevated: bool,
        allowed_uids: &[u32],
    ) -> Result<(), WriteError> {
        validate_write_mode(entry.mode)?;
        check_parents(self, path, elevated, allowed_uids).await?;
        self.write_call(path, elevated, WriteCall::Mkdir(0o700))?;
        self.insert_node(path, FakeNode::new(FileKind::Dir, 0o700, b""))?;
        let result = self
            .set_owner_mode(
                path,
                entry.uid,
                entry.gid,
                entry.mode,
                elevated,
                allowed_uids,
            )
            .await;
        // Someone else places a file at the key path inside our fresh directory.
        let key = self.key_to_generate.clone();
        if self.squat_key && key.rsplit_once('/').map(|(parent, _)| parent) == Some(path) {
            self.insert_node(&key, FakeNode::new(FileKind::File, 0o644, b""))?;
        }
        result
    }

    async fn set_owner_mode(
        &mut self,
        path: &str,
        uid: Option<u32>,
        gid: Option<u32>,
        mode: u32,
        elevated: bool,
        allowed_uids: &[u32],
    ) -> Result<(), WriteError> {
        validate_write_mode(mode)?;
        check_parents(self, path, elevated, allowed_uids).await?;
        let mode = mode & PERMISSION_BITS;
        self.write_call(path, elevated, WriteCall::SetOwnerMode { uid, gid, mode })?;
        let meta = &mut self.tree.get_mut(path).ok_or(WriteError::NotFound)?.meta;
        meta.uid = uid.or(meta.uid);
        meta.gid = gid.or(meta.gid);
        meta.mode = mode;
        Ok(())
    }

    async fn remove_file(
        &mut self,
        path: &str,
        elevated: bool,
        allowed_uids: &[u32],
    ) -> Result<(), WriteError> {
        check_parents(self, path, elevated, allowed_uids).await?;
        self.write_call(path, elevated, WriteCall::RemoveFile)?;
        if self.tree.get(path).ok_or(WriteError::NotFound)?.meta.kind == FileKind::Dir {
            return Err(WriteError::failed());
        }
        self.tree.remove(path);
        Ok(())
    }

    async fn remove_dir(
        &mut self,
        path: &str,
        elevated: bool,
        allowed_uids: &[u32],
    ) -> Result<(), WriteError> {
        check_parents(self, path, elevated, allowed_uids).await?;
        self.write_call(path, elevated, WriteCall::RemoveDir)?;
        let kind = self.tree.get(path).ok_or(WriteError::NotFound)?.meta.kind;
        let prefix = format!("{}/", path.trim_end_matches('/'));
        if kind != FileKind::Dir || self.tree.keys().any(|child| child.starts_with(&prefix)) {
            return Err(WriteError::failed());
        }
        self.tree.remove(path);
        Ok(())
    }

    async fn write_new_file(
        &mut self,
        path: &str,
        bytes: &[u8],
        entry: NewEntry,
        elevated: bool,
        allowed_uids: &[u32],
    ) -> Result<(), WriteError> {
        validate_write_file(path, bytes)?;
        validate_write_mode(entry.mode)?;
        check_parents(self, path, elevated, allowed_uids).await?;
        self.write_call(path, elevated, WriteCall::WriteFile(bytes.to_vec(), 0o600))?;
        self.insert_node(path, FakeNode::new(FileKind::File, 0o600, bytes))?;
        self.set_owner_mode(
            path,
            entry.uid,
            entry.gid,
            entry.mode,
            elevated,
            allowed_uids,
        )
        .await
    }
}

fn new_entry(mode: u32) -> NewEntry {
    NewEntry {
        uid: None,
        gid: None,
        mode,
    }
}

const WRITE_DIR: &str = "/store.example.test";
const WRITE_FILE: &str = "/store.example.test/leaf.example.test";
const WRITE_LINK: &str = "/store.example.test/link.example.test";

#[tokio::test]
async fn exclusive_directories_apply_the_mode_after_creation() {
    let mut remote = FakeRemote::default();
    remote
        .mkdir_exclusive(WRITE_DIR, new_entry(0o750), true, &[1000])
        .await
        .unwrap();
    assert_eq!(
        remote.write_calls,
        [
            (WRITE_DIR.into(), true, WriteCall::Mkdir(0o700)),
            (
                WRITE_DIR.into(),
                true,
                WriteCall::SetOwnerMode {
                    uid: None,
                    gid: None,
                    mode: 0o750
                }
            ),
        ],
    );
    assert_eq!(remote.lstat(WRITE_DIR, true).await.unwrap().mode, 0o750);
    for kind in [
        FileKind::Dir,
        FileKind::File,
        FileKind::Link,
        FileKind::Other,
    ] {
        remote
            .tree
            .insert(WRITE_DIR.into(), FakeNode::new(kind, 0o750, b""));
        assert_eq!(
            remote
                .mkdir_exclusive(WRITE_DIR, new_entry(0o700), false, &[1000])
                .await,
            Err(WriteError::Exists)
        );
        assert_eq!(remote.lstat(WRITE_DIR, false).await.unwrap().mode, 0o750);
    }
}

#[tokio::test]
async fn owner_mode_changes_only_requested_metadata() {
    let mut remote = FakeRemote::default();
    let mut node = FakeNode::new(FileKind::File, 0o600, b"leaf");
    node.meta.gid = Some(42);
    remote
        .tree
        .insert(WRITE_DIR.into(), FakeNode::new(FileKind::Dir, 0o750, b""));
    remote.tree.insert(WRITE_FILE.into(), node);
    remote
        .set_owner_mode(WRITE_FILE, Some(21), None, 0o100640, true, &[1000])
        .await
        .unwrap();
    assert_eq!(
        remote.write_calls,
        [(
            WRITE_FILE.into(),
            true,
            WriteCall::SetOwnerMode {
                uid: Some(21),
                gid: None,
                mode: 0o640
            }
        )],
    );
    assert_eq!(
        remote.lstat(WRITE_FILE, true).await.unwrap(),
        FileMeta {
            kind: FileKind::File,
            uid: Some(21),
            gid: Some(42),
            mode: 0o640,
            size: 4
        },
    );
    assert_eq!(remote.tree[WRITE_FILE].bytes, b"leaf");
}

#[tokio::test]
async fn removal_propagates_errors_and_removes_only_the_selected_entry() {
    let mut remote = FakeRemote::default();
    for error in [WriteError::Denied, WriteError::failed()] {
        remote.write_errors.insert(WRITE_FILE.into(), error.clone());
        remote
            .tree
            .insert(WRITE_DIR.into(), FakeNode::new(FileKind::Dir, 0o750, b""));
        remote.write_errors.remove(WRITE_DIR);
        assert_eq!(
            remote.remove_file(WRITE_FILE, true, &[1000]).await,
            Err(error.clone())
        );
        remote.write_errors.insert(WRITE_DIR.into(), error.clone());
        assert_eq!(
            remote.remove_dir(WRITE_DIR, true, &[1000]).await,
            Err(error)
        );
    }
    remote.write_errors.clear();
    remote.tree.remove(WRITE_DIR);
    assert_eq!(
        remote.remove_file(WRITE_FILE, false, &[1000]).await,
        Err(WriteError::NotFound)
    );
    assert_eq!(
        remote.remove_dir(WRITE_DIR, false, &[1000]).await,
        Err(WriteError::NotFound)
    );

    remote
        .mkdir_exclusive(WRITE_DIR, new_entry(0o750), false, &[1000])
        .await
        .unwrap();
    remote
        .write_new_file(WRITE_FILE, b"leaf", new_entry(0o600), false, &[1000])
        .await
        .unwrap();
    assert_eq!(
        remote.remove_dir(WRITE_DIR, false, &[1000]).await,
        Err(WriteError::failed())
    );
    remote
        .remove_file(WRITE_FILE, false, &[1000])
        .await
        .unwrap();
    remote.remove_dir(WRITE_DIR, false, &[1000]).await.unwrap();
    assert!(remote.tree.is_empty());
}

#[tokio::test]
async fn write_operations_reject_unsafe_parents_and_privileged_modes() {
    let mut remote = FakeRemote::default();
    remote
        .tree
        .insert(WRITE_DIR.into(), FakeNode::new(FileKind::Dir, 0o777, b""));
    assert_eq!(
        remote
            .set_owner_mode(WRITE_FILE, None, None, 0o600, false, &[1000])
            .await,
        Err(WriteError::UnsafePath)
    );
    assert_eq!(
        remote.remove_file(WRITE_FILE, false, &[1000]).await,
        Err(WriteError::UnsafePath)
    );
    assert_eq!(
        remote.remove_dir(WRITE_FILE, false, &[1000]).await,
        Err(WriteError::UnsafePath)
    );

    for mode in [0o4600, 0o2600, 0o6750] {
        assert_eq!(
            remote
                .mkdir_exclusive(WRITE_DIR, new_entry(mode), false, &[1000])
                .await,
            Err(WriteError::InvalidMode)
        );
        assert_eq!(
            remote
                .write_new_file(WRITE_FILE, b"leaf", new_entry(mode), false, &[1000])
                .await,
            Err(WriteError::InvalidMode)
        );
        assert_eq!(
            remote
                .set_owner_mode(WRITE_FILE, None, None, mode, false, &[1000])
                .await,
            Err(WriteError::InvalidMode)
        );
    }
    assert!(remote.write_calls.is_empty());
}

#[tokio::test]
async fn new_file_is_exclusive_and_enforces_the_write_limit() {
    let mut remote = FakeRemote::default();
    remote
        .mkdir_exclusive(WRITE_DIR, new_entry(0o750), false, &[1000])
        .await
        .unwrap();
    remote.write_calls.clear();
    let bytes = vec![b'x'; MAX_WRITE_BYTES];
    assert_eq!(
        remote
            .write_new_file(
                WRITE_FILE,
                &vec![0; MAX_WRITE_BYTES + 1],
                new_entry(0o600),
                false,
                &[1000]
            )
            .await,
        Err(WriteError::TooLarge),
    );
    assert!(remote.write_calls.is_empty());
    remote
        .write_new_file(WRITE_FILE, &bytes, new_entry(0o640), false, &[1000])
        .await
        .unwrap();
    assert_eq!(
        remote.write_calls,
        [
            (
                WRITE_FILE.into(),
                false,
                WriteCall::WriteFile(bytes.clone(), 0o600)
            ),
            (
                WRITE_FILE.into(),
                false,
                WriteCall::SetOwnerMode {
                    uid: None,
                    gid: None,
                    mode: 0o640
                }
            ),
        ],
    );
    assert_eq!(
        remote
            .write_new_file(WRITE_FILE, b"second", new_entry(0o777), false, &[1000])
            .await,
        Err(WriteError::Exists)
    );
    assert_eq!(remote.tree[WRITE_FILE].bytes, bytes);
    assert_eq!(remote.tree[WRITE_FILE].meta.mode, 0o640);
}

#[tokio::test]
async fn write_primitives_reject_invalid_paths_before_io() {
    let mut remote = FakeRemote::default();
    for path in [
        "relative.example.test",
        "/invalid\n.example.test",
        "/${invalid}.example.test",
        "/invalid/./name",
        "/invalid/../name",
        "/invalid//name",
        "//invalid",
        "/invalid/",
    ] {
        assert_eq!(remote.lstat(path, true).await, Err(ReadError::InvalidPath));
        assert_eq!(
            remote.list_files(path, true).await,
            Err(ReadError::InvalidPath)
        );
        for result in [
            remote
                .mkdir_exclusive(path, new_entry(0o700), true, &[1000])
                .await,
            remote
                .set_owner_mode(path, None, None, 0o600, true, &[1000])
                .await,
            remote.remove_dir(path, true, &[1000]).await,
            remote.remove_file(path, true, &[1000]).await,
            remote
                .write_new_file(path, b"", new_entry(0o600), true, &[1000])
                .await,
        ] {
            assert_eq!(result.unwrap_err().code(), "SERVER_CERTS_INVALID_PATH");
        }
    }
    assert!(remote.write_calls.is_empty());
    assert!(remote.reads.is_empty());
}

#[tokio::test]
async fn lstat_and_listing_report_links_without_following_them() {
    let mut remote = FakeRemote::default();
    remote
        .mkdir_exclusive(WRITE_DIR, new_entry(0o750), false, &[1000])
        .await
        .unwrap();
    remote
        .write_new_file(WRITE_FILE, b"leaf", new_entry(0o600), false, &[1000])
        .await
        .unwrap();
    remote.tree.insert(
        WRITE_LINK.into(),
        FakeNode::new(FileKind::Link, 0o777, WRITE_FILE.as_bytes()),
    );
    remote
        .mkdir_exclusive(
            "/store.example.test/subdir.example.test",
            new_entry(0o750),
            false,
            &[1000],
        )
        .await
        .unwrap();
    remote.tree.insert(
        "/store.example.test/invalid\n.example.test".into(),
        FakeNode::new(FileKind::File, 0o600, b""),
    );
    assert_eq!(
        remote.lstat(WRITE_LINK, false).await.unwrap().kind,
        FileKind::Link
    );
    assert_eq!(
        remote
            .list_files(WRITE_DIR, false)
            .await
            .unwrap()
            .into_iter()
            .map(|entry| (entry.name, entry.meta.kind))
            .collect::<Vec<_>>(),
        [
            ("leaf.example.test".into(), FileKind::File),
            ("link.example.test".into(), FileKind::Link),
            ("subdir.example.test".into(), FileKind::Dir),
        ],
    );
    for index in 0..discovery::MAX_ENTRIES {
        remote.tree.insert(
            format!("{WRITE_DIR}/leaf{index}.example.test"),
            FakeNode::new(FileKind::File, 0o600, b""),
        );
    }
    assert_eq!(
        remote.list_files(WRITE_DIR, false).await,
        Err(ReadError::TooLarge)
    );
}

#[test]
fn maps_sftp_write_status_codes() {
    assert_eq!(
        write_status(StatusCode::PermissionDenied),
        WriteError::Denied
    );
    assert_eq!(write_status(StatusCode::NoSuchFile), WriteError::NotFound);
    for status in [
        StatusCode::Failure,
        StatusCode::ConnectionLost,
        StatusCode::NoConnection,
        StatusCode::BadMessage,
        StatusCode::OpUnsupported,
        StatusCode::Eof,
    ] {
        assert_eq!(write_status(status), WriteError::failed());
    }
    assert_eq!(WriteError::Exists.code(), "SERVER_CERTS_WRITE_EXISTS");
    assert_eq!(WriteError::Denied.code(), "SERVER_CERTS_WRITE_DENIED");
    assert_eq!(WriteError::NotFound.code(), "SERVER_CERTS_FILE_MISSING");
    assert_eq!(WriteError::failed().code(), "SERVER_CERTS_WRITE_FAILED");
}

#[tokio::test]
async fn exclusive_creates_check_ancestors_in_order() {
    let path = "/tmp/store/leaf";
    let mut remote = FakeRemote::default();
    let mut tmp = FakeNode::new(FileKind::Dir, 0o1777, b"");
    tmp.meta.uid = Some(1000);
    remote.tree.insert("/tmp".into(), tmp);
    remote.tree.insert(
        "/tmp/store".into(),
        FakeNode::new(FileKind::Dir, 0o755, b""),
    );

    check_parents(&mut remote, path, true, &[1000])
        .await
        .unwrap();
    assert_eq!(
        remote.reads,
        [
            ("/".into(), true),
            ("/tmp".into(), true),
            ("/tmp/store".into(), true),
        ]
    );
    for (kind, mode, uid) in [
        (FileKind::Link, 0o1777, Some(0)),
        (FileKind::Dir, 0o777, Some(0)),
        (FileKind::Dir, 0o775, Some(0)),
        (FileKind::Dir, 0o1777, Some(1001)),
        (FileKind::Dir, 0o755, None),
    ] {
        let mut node = FakeNode::new(kind, mode, b"");
        node.meta.uid = uid;
        remote.tree.insert("/tmp".into(), node);
        remote.reads.clear();
        for result in [
            remote
                .mkdir_exclusive(path, new_entry(0o755), true, &[1000])
                .await,
            remote
                .write_new_file(path, b"", new_entry(0o644), true, &[1000])
                .await,
        ] {
            assert_eq!(result.unwrap_err().code(), "SERVER_CERTS_WRITE_UNSAFE_PATH");
        }
        assert!(remote.write_calls.is_empty());
        assert_eq!(
            remote.reads,
            [
                ("/".into(), true),
                ("/tmp".into(), true),
                ("/".into(), true),
                ("/tmp".into(), true),
            ]
        );
    }
}

fn renewal_fixture(certificate_path: &str, key_path: &str) -> (FakeRemote, Value) {
    let host = "renewal.example.test";
    let key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::new(vec![
        host.to_ascii_uppercase(),
        format!("www.{host}"),
        "192.0.2.3".into(),
        "-invalid.example.test".into(),
    ])
    .unwrap();
    params.distinguished_name.push(DnType::CommonName, host);
    params
        .distinguished_name
        .push(DnType::OrganizationName, "Example Test");
    let pem = params.self_signed(&key).unwrap().pem();
    let fingerprint = crate::certs::view::view_bytes(pem.as_bytes(), None, NOW)
        .unwrap()
        .certificates
        .remove(0)
        .sha256;
    let mut remote = FakeRemote {
        dump: format!("VirtualHost configuration:\n192.0.2.1:443 {host} (/renewal.conf:1)\n"),
        openssl_path: Some("/usr/bin/openssl\n".into()),
        ..FakeRemote::default()
    };
    remote
        .tree
        .insert(FOLDER.into(), FakeNode::new(FileKind::Dir, 0o755, b""));
    remote.file(certificate_path.to_owned(), pem, false);
    remote.file("/renewal.conf", format!(
        "<VirtualHost *:443>\nServerName {host}\nSSLCertificateFile \"{certificate_path}\"\nSSLCertificateKeyFile \"{key_path}\"\nSSLCACertificateFile /chain.pem\n</VirtualHost>\n"
    ), false);
    let target = json!({ "certificatePath": certificate_path, "fingerprintSha256": fingerprint });
    (remote, target)
}

async fn renewal_plan(
    remote: &mut FakeRemote,
    config: &ServerConfig,
    target: Value,
) -> Result<Value, String> {
    renewal_plan_with_period(remote, config, target, None).await
}

async fn renewal_plan_with_period(
    remote: &mut FakeRemote,
    config: &ServerConfig,
    target: Value,
    period: Option<Value>,
) -> Result<Value, String> {
    let target = serde_json::from_value(target).unwrap();
    let mut status = if config.sudo {
        SudoStatus::NotNeeded
    } else {
        SudoStatus::Off
    };
    let result = renewal::plan(
        remote,
        config,
        target,
        period.map(|period| serde_json::from_value(period).unwrap()),
        time::PrimitiveDateTime::new(
            time::Date::from_calendar_date(2027, time::Month::December, 5).unwrap(),
            time::Time::MIDNIGHT,
        )
        .assume_utc(),
        &|| Box::pin(async { Ok(None) }),
        &mut status,
    )
    .await;
    assert!(remote.write_calls.is_empty());
    assert!(!remote.file_reads.iter().any(|path| path.ends_with(".key")));
    result.map(|plan| serde_json::to_value(plan).unwrap())
}

#[tokio::test]
async fn renewal_plans_flat_names_and_checks_fingerprint_and_openssl() {
    let previous = "/certs/renewal.example.test-2027.08-2027.11";
    let leaf = format!("{previous}/leaf.crt");
    let key = format!("{previous}/previous.key");
    let (mut remote, mut target) = renewal_fixture(&leaf, &key);
    remote
        .tree
        .insert(previous.into(), FakeNode::new(FileKind::Dir, 0o7750, b""));
    remote
        .tree
        .insert(key.clone(), FakeNode::new(FileKind::File, 0o644, b""));
    remote.tree.insert(
        format!("{previous}/previous.csr"),
        FakeNode::new(FileKind::File, 0o7640, b""),
    );
    let folder = "/certs/renewal.example.test-2027.12-2028.03";
    let plan = renewal_plan(&mut remote, &config(), target.clone())
        .await
        .unwrap();
    assert_eq!(plan["layout"], "flat");
    assert_eq!(
        plan["previousPeriod"],
        "renewal.example.test-2027.08-2027.11"
    );
    assert_eq!(
        plan["period"],
        json!({ "name": "2027.12-2028.03", "from":[2027,12], "to":[2028,3], "order": "yearFirst" })
    );
    assert_eq!(plan["certFolder"], folder);
    assert_eq!(plan["keyPath"], format!("{folder}/previous.key"));
    assert_eq!(plan["csrPath"], format!("{folder}/previous.csr"));
    assert_eq!(
        plan["previousFiles"],
        json!({"certificate": leaf, "key": key, "chain": "/chain.pem"})
    );
    assert_eq!(plan["names"], json!(["renewal.example.test"]));
    assert_eq!(plan["orderOptions"], json!(["www.renewal.example.test"]));
    assert_eq!(
        plan["droppedNames"],
        json!(["192.0.2.3", "-invalid.example.test"])
    );
    assert_eq!(
        plan["warnings"],
        json!(["SERVER_CERTS_RENEWAL_NAMES_DROPPED"])
    );
    assert_eq!(plan["subjectOrg"]["organization"], "Example Test");
    assert_eq!(plan["publicKey"], "EC P-256");
    assert_eq!(plan["suggestedKey"], json!({"kind":"ec", "curve":"P-256"}));
    assert_eq!(
        plan["openssl"],
        json!({"available":true, "path":"/usr/bin/openssl", "version":"OpenSSL 3.5.0"})
    );
    assert_eq!(plan["create"].as_array().unwrap().len(), 3);
    assert_eq!(plan["create"][0]["mode"], 0o750);
    assert_eq!(plan["create"][1]["mode"], 0o600);
    assert_eq!(plan["create"][2]["mode"], 0o640);

    remote
        .tree
        .insert(folder.into(), FakeNode::new(FileKind::Link, 0o777, b""));
    remote.openssl_path = Some("/opt/openssl\n".into());
    remote.commands.clear();
    let plan = renewal_plan(&mut remote, &config(), target.clone())
        .await
        .unwrap();
    assert_eq!(
        plan["openssl"],
        json!({"available": false, "path": null, "version": null})
    );
    assert!(
        plan["warnings"]
            .as_array()
            .unwrap()
            .contains(&json!("SERVER_CERTS_RENEWAL_PERIOD_EXISTS"))
    );
    assert!(
        !remote
            .commands
            .iter()
            .any(|command| command.ends_with(" version"))
    );

    target["fingerprintSha256"] = json!("wrong");
    assert_eq!(
        renewal_plan(&mut remote, &config(), target)
            .await
            .unwrap_err(),
        "SERVER_CERTS_RENEWAL_CHANGED"
    );
}

#[tokio::test]
async fn renewal_plan_uses_default_key_name_for_combined_pem() {
    let previous = "/certs/renewal.example.test-2027.08-2027.11";
    let leaf = format!("{previous}/combined.pem");
    let (mut remote, target) = renewal_fixture(&leaf, &leaf);
    tree_dirs(&mut remote, &[previous]);
    tree_files(&mut remote, &[&leaf, &format!("{previous}/unrelated.key")]);

    let plan = renewal_plan(&mut remote, &config(), target).await.unwrap();
    assert_eq!(plan["previousFiles"]["key"], leaf);
    assert_eq!(
        plan["keyPath"],
        "/certs/renewal.example.test-2027.12-2028.03/renewal.example.test.key"
    );
    assert!(
        plan["warnings"]
            .as_array()
            .unwrap()
            .contains(&json!("SERVER_CERTS_RENEWAL_PREVIOUS_UNRESOLVED"))
    );
}

#[tokio::test]
async fn renewal_nested_uses_period_order_and_reads_previous_symlink_with_sudo() {
    let host = "renewal.example.test";
    let old = "08.2027-11.2027";
    let leaf = format!("/certs/{host}/{old}/leaf.crt");
    let key = format!("/keys/{host}/{old}/keep.key");
    let (mut remote, target) = renewal_fixture(&leaf, &key);
    let mut config = config();
    config.layout = StoreLayout::Nested;
    config.key_folder = Some("/keys".into());
    config.csr_folder = Some("/requests".into());
    config.sudo = true;
    remote.nopasswd = true;
    remote.files.get_mut(&leaf).unwrap().1 = true;
    let alias = format!("/certs/{host}/{old}");
    remote
        .tree
        .insert(alias, FakeNode::new(FileKind::Link, 0o777, b""));
    remote.tree.insert(
        format!("/certs/{host}"),
        FakeNode::new(FileKind::Dir, 0o755, b""),
    );
    remote
        .links
        .insert(format!("{host}/{old}"), (Ok("/certs/archive".into()), true));
    remote.tree.insert(
        "/certs/archive".into(),
        FakeNode::new(FileKind::Dir, 0o755, b""),
    );
    remote.tree.insert(
        format!("/keys/{host}"),
        FakeNode::new(FileKind::Dir, 0o755, b""),
    );
    remote.tree.insert(
        format!("/keys/{host}/{old}"),
        FakeNode::new(FileKind::Dir, 0o750, b""),
    );
    let mut key_meta = FakeNode::new(FileKind::File, 0o640, b"");
    key_meta.meta.uid = Some(42);
    key_meta.meta.gid = Some(43);
    remote.tree.insert(key, key_meta);
    let plan = renewal_plan(&mut remote, &config, target).await.unwrap();
    let new = "12.2027-03.2028";
    assert_eq!(plan["layout"], "nested");
    assert_eq!(plan["domainFolder"], format!("/certs/{host}"));
    assert_eq!(plan["previousPeriod"], old);
    assert_eq!(plan["period"]["order"], "monthFirst");
    assert_eq!(plan["certFolder"], format!("/certs/{host}/{new}"));
    assert_eq!(plan["keyPath"], format!("/keys/{host}/{new}/keep.key"));
    assert_eq!(
        plan["csrPath"],
        format!("/requests/{host}/{new}/{host}.csr")
    );
    assert_eq!(plan["sudoStatus"], "nopasswd");
    assert!(
        plan["warnings"]
            .as_array()
            .unwrap()
            .contains(&json!("SERVER_CERTS_RENEWAL_PREVIOUS_UNRESOLVED"))
    );
    assert!(
        remote
            .reads
            .contains(&(format!("/certs/{host}/{old}"), true))
    );
    let create = plan["create"].as_array().unwrap();
    assert_eq!(create.len(), 5);
    assert!(
        create
            .iter()
            .all(|entry| !entry["path"].as_str().unwrap().starts_with("/certs"))
    );
    assert_eq!(
        create[3],
        json!({"kind":"file", "path": plan["keyPath"], "mode":0o600, "uid":42, "gid":43})
    );
}

#[tokio::test]
async fn renewal_targets_outside_store_and_hostile_segments() {
    let leaf = "/elsewhere/renewal.example.test/leaf.crt";
    let (mut remote, target) = renewal_fixture(leaf, "/elsewhere/keep.key");
    let plan = renewal_plan(&mut remote, &config(), target).await.unwrap();
    assert_eq!(plan["layout"], "none");
    for field in [
        "domainFolder",
        "previousPeriod",
        "certFolder",
        "keyPath",
        "csrPath",
    ] {
        assert!(plan[field].is_null());
    }
    assert_eq!(plan["create"], json!([]));
    let nested = ServerConfig {
        layout: StoreLayout::Nested,
        ..config()
    };
    for name in [
        "-renewal.example.test",
        "..",
        "renewal site.example.test",
        "${FOLDER}",
    ] {
        let path = format!("/certs/{name}/2027.08-2027.11/leaf.crt");
        let (mut remote, target) = renewal_fixture(&path, "/elsewhere/keep.key");
        assert_eq!(
            renewal_plan(&mut remote, &nested, target)
                .await
                .unwrap_err(),
            "SERVER_CERTS_INVALID_PATH"
        );
        assert!(remote.reads.is_empty());
    }
}

#[tokio::test]
async fn renewal_rejects_escaping_previous_aliases_and_maps_readlink_errors() {
    let host = "renewal.example.test";
    let old_name = format!("{host}-2027.08-2027.11");
    let previous = format!("/certs/{old_name}");
    let leaf = format!("{previous}/leaf.crt");
    let key = format!("{previous}/custom.key");
    let (mut remote, target) = renewal_fixture(&leaf, &key);
    remote
        .tree
        .insert(previous, FakeNode::new(FileKind::Link, 0o777, b""));
    remote.tree.insert(
        "/certs/archive".into(),
        FakeNode::new(FileKind::Dir, 0o750, b""),
    );
    remote.tree.insert(
        "/certs/archive/custom.csr".into(),
        FakeNode::new(FileKind::File, 0o640, b""),
    );
    remote.tree.insert(
        "/certs/redirect".into(),
        FakeNode::new(FileKind::Link, 0o777, b""),
    );
    for alias in ["archive", "./archive", "/certs/archive"] {
        remote
            .links
            .insert(old_name.clone(), (Ok(alias.into()), false));
        let plan = renewal_plan(&mut remote, &config(), target.clone())
            .await
            .unwrap();
        assert!(plan["keyPath"].as_str().unwrap().ends_with("/custom.key"));
        assert!(plan["csrPath"].as_str().unwrap().ends_with("/custom.csr"));
    }
    for alias in [
        "redirect/../archive",
        "/certs/redirect/../archive",
        "/certs-other/archive",
        "redirect/archive",
        "missing",
    ] {
        remote
            .links
            .insert(old_name.clone(), (Ok(alias.into()), false));
        let plan = renewal_plan(&mut remote, &config(), target.clone())
            .await
            .unwrap();
        assert!(
            plan["warnings"]
                .as_array()
                .unwrap()
                .contains(&json!("SERVER_CERTS_RENEWAL_PREVIOUS_UNRESOLVED"))
        );
        assert!(
            plan["keyPath"]
                .as_str()
                .unwrap()
                .ends_with(&format!("/{host}.key"))
        );
        assert!(
            plan["csrPath"]
                .as_str()
                .unwrap()
                .ends_with(&format!("/{host}.csr"))
        );
        assert_eq!(plan["create"][0]["mode"], 0o700);
        assert_eq!(plan["create"][2]["mode"], 0o644);
    }
    for error in [ReadError::Denied, ReadError::Other, ReadError::Limit] {
        remote.links.insert(old_name.clone(), (Err(error), false));
        assert_eq!(
            renewal_plan(&mut remote, &config(), target.clone())
                .await
                .unwrap_err(),
            error.code()
        );
    }
}

#[tokio::test]
async fn renewal_checks_target_parents_and_detects_non_directory_periods() {
    let old = "/certs/renewal.example.test-2027.08-2027.11";
    let folder = "/certs/renewal.example.test-2027.12-2028.03";
    let (mut remote, target) =
        renewal_fixture(&format!("{old}/leaf.crt"), &format!("{old}/old.key"));
    remote.login_uid = Some(1000);
    remote
        .tree
        .insert(folder.into(), FakeNode::new(FileKind::Dir, 0o755, b""));
    for (kind, mode, owner, safe) in [
        (FileKind::Dir, 0o755, 1000, true),
        (FileKind::Dir, 0o755, 1001, false),
        (FileKind::Dir, 0o775, 0, false),
        (FileKind::Link, 0o755, 0, false),
    ] {
        let mut node = FakeNode::new(kind, mode, b"");
        node.meta.uid = Some(owner);
        remote.tree.insert(FOLDER.into(), node);
        remote.reads.clear();
        let plan = renewal_plan(&mut remote, &config(), target.clone())
            .await
            .unwrap();
        assert_eq!(
            plan["warnings"]
                .as_array()
                .unwrap()
                .contains(&json!("SERVER_CERTS_WRITE_UNSAFE_PATH")),
            !safe,
        );
        assert_eq!(
            remote.reads.iter().filter(|(path, _)| path == "/").count(),
            3
        );
    }
    for kind in [FileKind::Link, FileKind::File, FileKind::Other] {
        remote
            .tree
            .insert(folder.into(), FakeNode::new(kind, 0o755, b""));
        let plan = renewal_plan(&mut remote, &config(), target.clone())
            .await
            .unwrap();
        assert!(
            plan["warnings"]
                .as_array()
                .unwrap()
                .contains(&json!("SERVER_CERTS_RENEWAL_PERIOD_EXISTS"))
        );
    }
    remote.tree.remove(folder);
    remote
        .tree
        .insert(FOLDER.into(), FakeNode::new(FileKind::Dir, 0o755, b""));
    remote
        .tree
        .insert(old.into(), FakeNode::new(FileKind::Dir, 0o775, b""));
    let plan = renewal_plan(&mut remote, &config(), target).await.unwrap();
    assert!(
        !plan["warnings"]
            .as_array()
            .unwrap()
            .contains(&json!("SERVER_CERTS_WRITE_UNSAFE_PATH"))
    );
}

#[tokio::test]
async fn renewal_skips_apache_variables_and_falls_back_for_names_with_spaces() {
    let host = "renewal.example.test";
    let previous = format!("/certs/{host}-2027.08-2027.11");
    let leaf = format!("{previous}/leaf.crt");
    for key in [
        "${KEY_DIR}/old.key".into(),
        format!("{previous}/old key.key"),
    ] {
        let (mut remote, target) = renewal_fixture(&leaf, &key);
        let (apache, _) = remote.files.get_mut("/renewal.conf").unwrap();
        let config_text = String::from_utf8(std::mem::take(apache)).unwrap();
        *apache = config_text
            .replace("/chain.pem", "${CHAIN_DIR}/chain.pem")
            .into_bytes();
        for (path, kind) in [
            (previous.clone(), FileKind::Dir),
            (format!("{previous}/old key.key"), FileKind::File),
            (format!("{previous}/old request.csr"), FileKind::File),
        ] {
            remote.tree.insert(path, FakeNode::new(kind, 0o1777, b""));
        }
        let plan = renewal_plan(&mut remote, &config(), target).await.unwrap();
        assert_eq!(plan["layout"], "flat");
        assert!(
            plan["keyPath"]
                .as_str()
                .unwrap()
                .ends_with(&format!("/{host}.key"))
        );
        assert!(
            plan["csrPath"]
                .as_str()
                .unwrap()
                .ends_with(&format!("/{host}.csr"))
        );
        assert_eq!(plan["previousFiles"]["key"].is_null(), key.contains("${"));
        assert!(plan["previousFiles"]["chain"].is_null());
        assert!(
            plan["warnings"]
                .as_array()
                .unwrap()
                .contains(&json!("SERVER_CERTS_RENEWAL_PREVIOUS_UNRESOLVED"))
        );
        assert_eq!(plan["create"][0]["mode"], 0o755);
    }

    for leaf in [
        format!("{previous}/leaf certificate.crt"),
        format!("/cert store/{host}-2027.08-2027.11/leaf.crt"),
        format!("{previous}/extra folder/leaf.crt"),
    ] {
        let (mut remote, target) = renewal_fixture(&leaf, "/elsewhere/keep.key");
        let mut config = config();
        if leaf.starts_with("/cert store/") {
            config.scheme_folder = Some("/cert store".into());
        }
        let plan = renewal_plan(&mut remote, &config, target).await.unwrap();
        assert_eq!(plan["layout"], "none");
        assert_eq!(plan["create"], json!([]));
    }
}

#[tokio::test]
async fn renewal_uses_deterministic_previous_file_names() {
    let host = "renewal.example.test";
    let previous = format!("/certs/{host}-2027.08-2027.11");
    let (mut remote, target) =
        renewal_fixture(&format!("{previous}/leaf.crt"), "/elsewhere/key.key");
    remote
        .tree
        .insert(previous.clone(), FakeNode::new(FileKind::Dir, 0o755, b""));
    for stem in ["z", "a", host] {
        for ext in ["csr", "key"] {
            remote.tree.insert(
                format!("{previous}/{stem}.{ext}"),
                FakeNode::new(FileKind::File, 0o777, b""),
            );
        }
    }
    for stem in [host, "a"] {
        let plan = renewal_plan(&mut remote, &config(), target.clone())
            .await
            .unwrap();
        for (field, ext) in [("csrPath", "csr"), ("keyPath", "key")] {
            assert!(
                plan[field]
                    .as_str()
                    .unwrap()
                    .ends_with(&format!("/{stem}.{ext}"))
            );
            remote.tree.remove(&format!("{previous}/{stem}.{ext}"));
        }
        assert_eq!(plan["create"][1]["mode"], 0o600);
        assert_eq!(plan["create"][2]["mode"], 0o644);
    }
}

#[tokio::test]
async fn renewal_uses_supplied_period_and_detects_conflict_only_in_key_tree() {
    let host = "renewal.example.test";
    let old = "2027.08-2027.11";
    let leaf = format!("/certs/{host}/{old}/leaf.crt");
    let key = format!("/keys/{host}/{old}/old.key");
    let (mut remote, target) = renewal_fixture(&leaf, &key);
    let config = ServerConfig {
        layout: StoreLayout::Nested,
        key_folder: Some("/keys".into()),
        csr_folder: Some("/requests".into()),
        ..config()
    };
    for root in ["/certs", "/keys", "/requests"] {
        for path in [
            root.to_owned(),
            format!("{root}/{host}"),
            format!("{root}/{host}/{old}"),
        ] {
            remote
                .tree
                .insert(path, FakeNode::new(FileKind::Dir, 0o755, b""));
        }
    }
    let period = json!({"from":[2028,2], "to":[2028,4]});
    let key_period = format!("/keys/{host}/2028.02-2028.04");
    for (conflict, missing) in [
        (false, None),
        (true, None),
        (true, Some("/keys")),
        (true, Some("/requests")),
    ] {
        if conflict {
            remote
                .tree
                .insert(key_period.clone(), FakeNode::new(FileKind::Dir, 0o700, b""));
        }
        if let Some(root) = missing {
            remote.tree.remove(&format!("{root}/{host}/{old}"));
        }
        let plan =
            renewal_plan_with_period(&mut remote, &config, target.clone(), Some(period.clone()))
                .await
                .unwrap();
        assert_eq!(
            plan["period"],
            json!({"from":[2028,2], "to":[2028,4], "name":"2028.02-2028.04", "order":"yearFirst"})
        );
        assert_eq!(
            plan["warnings"]
                .as_array()
                .unwrap()
                .contains(&json!("SERVER_CERTS_RENEWAL_PERIOD_EXISTS")),
            conflict
        );
        assert_eq!(
            plan["warnings"]
                .as_array()
                .unwrap()
                .contains(&json!("SERVER_CERTS_RENEWAL_PREVIOUS_UNRESOLVED")),
            missing.is_some()
        );
        assert_eq!(plan["keyPath"], format!("{key_period}/old.key"));
        if let Some(root) = missing {
            remote.tree.insert(
                format!("{root}/{host}/{old}"),
                FakeNode::new(FileKind::Dir, 0o755, b""),
            );
        }
    }

    let invalid = json!({"from":[2028,4], "to":[2028,2]});
    assert_eq!(
        renewal_plan_with_period(&mut remote, &config, target, Some(invalid))
            .await
            .unwrap_err(),
        "SERVER_CERTS_RENEWAL_INVALID_PERIOD"
    );
}

#[tokio::test]
async fn renewal_moves_only_the_primary_www_name_and_warns_for_ed25519() {
    let leaf = "/elsewhere/leaf.crt";
    let (mut remote, mut target) = renewal_fixture(leaf, "/elsewhere/keep.key");
    let key = KeyPair::generate_for(&rcgen::PKCS_ED25519).unwrap();
    let mut params = CertificateParams::new(
        ["a.test", "www.a.test", "b.test", "www.b.test"]
            .map(str::to_owned)
            .to_vec(),
    )
    .unwrap();
    params.distinguished_name.push(DnType::CommonName, "a.test");
    let pem = params.self_signed(&key).unwrap().pem();
    target["fingerprintSha256"] = json!(
        crate::certs::view::view_bytes(pem.as_bytes(), None, NOW)
            .unwrap()
            .certificates
            .remove(0)
            .sha256
    );
    remote.file(leaf, pem, false);

    let plan = renewal_plan(&mut remote, &config(), target).await.unwrap();
    assert_eq!(plan["names"], json!(["a.test", "b.test", "www.b.test"]));
    assert_eq!(plan["orderOptions"], json!(["www.a.test"]));
    assert_eq!(plan["suggestedKey"], json!({"kind":"rsa", "bits":3072}));
    assert_eq!(
        plan["warnings"],
        json!(["SERVER_CERTS_RENEWAL_KEY_TYPE_CHANGED"])
    );
}

fn signed_renewal_csr(name: &str) -> String {
    signed_renewal_csr_with_cn(name, name)
}

fn signed_renewal_csr_with_cn(name: &str, common_name: &str) -> String {
    let mut params = CertificateParams::new(vec![name.into()]).unwrap();
    params
        .distinguished_name
        .push(DnType::CommonName, common_name);
    params
        .serialize_request(&KeyPair::generate().unwrap())
        .unwrap()
        .pem()
        .unwrap()
}

async fn prepare_fixture(nested: bool) -> (FakeRemote, ServerConfig, Value, Value) {
    let host = "renewal.example.test";
    let mut config = config();
    let (leaf, key) = if nested {
        config.layout = StoreLayout::Nested;
        config.key_folder = Some("/keys".into());
        config.csr_folder = Some("/requests".into());
        (
            format!("/certs/{host}/08.2027-11.2027/leaf.crt"),
            format!("/keys/{host}/08.2027-11.2027/site.key"),
        )
    } else {
        (
            format!("/certs/{host}-2027.08-2027.11/leaf.crt"),
            format!("/certs/{host}-2027.08-2027.11/site.key"),
        )
    };
    let (mut remote, target) = renewal_fixture(&leaf, &key);
    for root in ["/keys", "/requests", &format!("/certs/{host}")] {
        remote
            .tree
            .insert(root.into(), FakeNode::new(FileKind::Dir, 0o755, b""));
    }
    let period = json!({"from":[2027,12], "to":[2028,3]});
    let plan = renewal_plan_with_period(&mut remote, &config, target.clone(), Some(period))
        .await
        .unwrap();
    let expect = json!({
        "periodName": plan["period"]["name"],
        "keyPath": plan["keyPath"],
        "csrPath": plan["csrPath"],
        "names": plan["names"],
        "create": plan["create"].as_array().unwrap().iter().map(|entry| &entry["path"]).collect::<Vec<_>>(),
    });
    remote.key_to_generate = expect["keyPath"].as_str().unwrap().into();
    remote.generated_csr = signed_renewal_csr(host);
    (remote, config, target, expect)
}

async fn prepare_renewal(
    remote: &mut FakeRemote,
    config: &ServerConfig,
    target: Value,
    expect: Value,
    overrides: Value,
) -> Result<Value, String> {
    let mut status = if config.sudo {
        SudoStatus::NotNeeded
    } else {
        SudoStatus::Off
    };
    let result = renewal::prepare::prepare(
        remote,
        config,
        &|| Box::pin(async { Ok(Some(Zeroizing::new(PASSWORD.into()))) }),
        &mut status,
        renewal::prepare::Options {
            target: serde_json::from_value(target).unwrap(),
            expect: serde_json::from_value(expect).unwrap(),
            period: Some(serde_json::from_value(json!({"from":[2027,12], "to":[2028,3]})).unwrap()),
            key: serde_json::from_value(overrides["key"].clone()).unwrap(),
            subject_org: serde_json::from_value(overrides["subjectOrg"].clone()).unwrap(),
            store: serde_json::from_value(overrides["store"].clone()).unwrap(),
        },
        OffsetDateTime::now_utc(),
    )
    .await;
    assert!(!remote.file_reads.iter().any(|path| path.ends_with(".key")));
    result.map(|value| serde_json::to_value(value).unwrap())
}

#[tokio::test]
async fn prepares_flat_and_nested_renewals_and_keeps_keys_remote() {
    for nested in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let (mut remote, mut config, target, expect) = prepare_fixture(nested).await;
        config.sudo = nested;
        remote.require_elevated_writes = nested;
        let key = if nested {
            json!({"kind":"ec", "curve":"P-256"})
        } else {
            json!({"kind":"rsa", "bits":3072})
        };
        let mut reordered = expect.clone();
        reordered["create"].as_array_mut().unwrap().reverse();
        let result = prepare_renewal(
            &mut remote,
            &config,
            target,
            reordered,
            json!({
                "store":{"base":temp.path()}, "key":key, "subjectOrg":"Example #1 $literal",
            }),
        )
        .await
        .unwrap();
        assert_eq!(result["created"], expect["create"]);
        assert_eq!(result["period"]["name"], expect["periodName"]);
        let key_path = result["keyPath"].as_str().unwrap();
        let csr_path = result["csrPath"].as_str().unwrap();
        assert_eq!(remote.tree[key_path].meta.mode, 0o600);
        assert!(remote.tree[csr_path].meta.mode <= 0o644);
        let folder = std::path::Path::new(result["recordFolder"].as_str().unwrap());
        assert_eq!(std::fs::read_dir(folder).unwrap().count(), 2);
        let record = crate::certs::renewal_record::read_record(folder)
            .unwrap()
            .unwrap();
        assert_eq!(record.details.key_on_server, Some(true));
        assert_eq!(record.details.order_options, ["www.renewal.example.test"]);
        assert_eq!(record.details.remote.key_path.as_deref(), Some(key_path));
        assert_eq!(
            std::fs::read_to_string(folder.join("renewal.example.test.csr")).unwrap(),
            result["csrPem"].as_str().unwrap()
        );
        let commands = remote
            .commands
            .iter()
            .filter(|command| command.contains(" genpkey ") || command.contains(" req -new "))
            .collect::<Vec<_>>();
        let (key_command, csr_command) = if nested {
            (
                "umask 077; set -C; /usr/bin/openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:prime256v1 -pkeyopt ec_param_enc:named_curve -out '/keys/renewal.example.test/12.2027-03.2028/site.key'".to_owned(),
                format!("/usr/bin/openssl req -new -key '{key_path}' -config /dev/stdin -batch"),
            )
        } else {
            (
                r"sh -c 'umask 077; set -C; /usr/bin/openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:3072 -out '\''/certs/renewal.example.test-2027.12-2028.03/site.key'\'''".to_owned(),
                format!(r"sh -c '/usr/bin/openssl req -new -key '\''{key_path}'\'' -config /dev/stdin -batch'"),
            )
        };
        assert_eq!(commands, [&key_command, &csr_command]);
        assert!(
            remote
                .write_calls
                .iter()
                .any(|(path, _, call)| path == key_path
                    && matches!(call, WriteCall::SetOwnerMode { mode: 0o600, .. }))
        );
        assert_eq!(remote.openssl_stdin, [
            (nested, vec![]),
            (nested, b"[req]\ndistinguished_name = dn\nreq_extensions = extensions\nprompt = no\nutf8 = yes\ndefault_md = sha256\n[dn]\nCN = renewal.example.test\nO = \"Example #1 \\$literal\"\n[extensions]\nsubjectAltName = DNS:renewal.example.test\n".to_vec()),
        ]);
    }
}

#[tokio::test]
async fn renewal_rejects_stale_expectations_and_config_injection_without_writes() {
    let temp = tempfile::tempdir().unwrap();
    let (mut remote, config, target, expect) = prepare_fixture(false).await;
    for (field, wrong) in [
        ("periodName", json!("wrong")),
        ("keyPath", json!("/wrong.key")),
        ("csrPath", json!("/wrong.csr")),
        ("names", json!(["different.example.test"])),
        ("create", json!([])),
    ] {
        let mut stale = expect.clone();
        stale[field] = wrong;
        assert_eq!(
            prepare_renewal(
                &mut remote,
                &config,
                target.clone(),
                stale,
                json!({"store":{"base":temp.path()}})
            )
            .await
            .unwrap_err(),
            "SERVER_CERTS_RENEWAL_CHANGED",
        );
    }
    assert_eq!(
        prepare_renewal(
            &mut remote,
            &config,
            target,
            expect,
            json!({
                "store":{"base":temp.path()}, "subjectOrg":"Example\nCN = injected.example.test",
            })
        )
        .await
        .unwrap_err(),
        "SERVER_CERTS_RENEWAL_INVALID_ORG",
    );
    assert!(remote.write_calls.is_empty());
    assert!(remote.openssl_stdin.is_empty());
    assert_eq!(temp.path().read_dir().unwrap().count(), 0);
}

#[tokio::test]
async fn renewal_rolls_back_on_openssl_csr_and_record_failures() {
    for failure in ["openssl", "SAN", "CN", "record", "cleanup"] {
        let temp = tempfile::tempdir().unwrap();
        let (mut remote, config, target, expect) = prepare_fixture(true).await;
        let base = if failure == "record" {
            temp.path().join("missing")
        } else {
            temp.path().to_owned()
        };
        let key = expect["keyPath"].as_str().unwrap();
        let csr = expect["csrPath"].as_str().unwrap();
        if failure == "openssl" {
            remote.openssl_fails = true;
            remote.openssl_stderr =
                "\n  \r\nunable to write \u{1b}[31m'key'\u{202E}\nsecond line\n".into();
        }
        if failure == "SAN" || failure == "cleanup" {
            remote.generated_csr = signed_renewal_csr("wrong.example.test");
        }
        if failure == "CN" {
            remote.generated_csr =
                signed_renewal_csr_with_cn("renewal.example.test", "other.example.test");
        }
        if failure == "cleanup" {
            remote.failed_removal = Some(key.into());
        }
        let error = prepare_renewal(
            &mut remote,
            &config,
            target,
            expect.clone(),
            json!({"store":{"base":base}}),
        )
        .await
        .unwrap_err();
        match failure {
            "openssl" => assert_eq!(
                error,
                ui_err("SERVER_CERTS_RENEWAL_OPENSSL_FAILED")
                    .detail(r"unable to write \u{1b}[31m'key'\u{202e}")
                    .to_string()
            ),
            "SAN" | "CN" => assert_eq!(error, "CERT_RENEWAL_CSR_INVALID"),
            "cleanup" => {
                assert_eq!(
                    error,
                    ui_err("SERVER_CERTS_RENEWAL_ROLLBACK_INCOMPLETE")
                        .arg("cause", "CERT_RENEWAL_CSR_INVALID")
                        // The key stays, so its non-empty parents stay as well.
                        .arg(
                            "paths",
                            "/keys/renewal.example.test/12.2027-03.2028/site.key, /keys/renewal.example.test/12.2027-03.2028, /keys/renewal.example.test"
                        )
                        .to_string()
                );
            }
            _ => assert!(
                remote
                    .write_calls
                    .iter()
                    .any(|(path, _, call)| path == csr && *call == WriteCall::RemoveFile)
            ),
        }
        let removed = remote
            .write_calls
            .iter()
            .filter_map(|(path, _, call)| {
                matches!(call, WriteCall::RemoveDir | WriteCall::RemoveFile)
                    .then_some(path.as_str())
            })
            .collect::<Vec<_>>();
        let expected = expect["create"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .map(|path| path.as_str().unwrap())
            .filter(|path| *path != csr || failure == "record")
            .collect::<Vec<_>>();
        assert_eq!(removed, expected);
        if failure != "cleanup" {
            assert!(expected.iter().all(|path| !remote.tree.contains_key(*path)));
        }
        assert_eq!(temp.path().read_dir().unwrap().count(), 0);
    }
}

#[tokio::test]
async fn csr_config_is_sent_only_after_sudo_ready() {
    let config = b"[req]\nprompt = no\n";
    for ready in [true, false] {
        let mut channel = FakeExec {
            messages: [
                stderr(SUDO_PROMPT),
                stderr("[werkterm-sudo-"),
                stderr("ready]\n"),
                ChannelMsg::ExitStatus { exit_status: 0 },
            ]
            .into(),
            ..FakeExec::default()
        };
        if !ready {
            channel.messages.truncate(1);
        }
        let result = exec::exec_with_stdin(
            &mut channel,
            "openssl req",
            config,
            Some(&|| Box::pin(async { Ok(Some(Zeroizing::new(PASSWORD.into()))) })),
            MAX_WRITE_BYTES,
            PHASE,
        )
        .await;
        if ready {
            assert_eq!(result.unwrap().exit, Some(0));
            assert_eq!(channel.writes_after_reads, [1, 3]);
            assert_eq!(
                channel.input,
                [format!("{PASSWORD}\n").as_bytes(), config].concat()
            );
        } else {
            assert!(result.is_err());
            assert_eq!(channel.writes_after_reads, [1]);
        }
    }
}

#[tokio::test]
async fn renewal_refuses_unsafe_existing_and_missing_openssl_plans() {
    let temp = tempfile::tempdir().unwrap();
    for code in [
        "SERVER_CERTS_WRITE_UNSAFE_PATH",
        "SERVER_CERTS_RENEWAL_PERIOD_EXISTS",
        "SERVER_CERTS_RENEWAL_OPENSSL_MISSING",
    ] {
        let (mut remote, config, target, expect) = prepare_fixture(false).await;
        match code {
            "SERVER_CERTS_WRITE_UNSAFE_PATH" => {
                remote.tree.get_mut(FOLDER).unwrap().meta.mode = 0o777
            }
            "SERVER_CERTS_RENEWAL_PERIOD_EXISTS" => {
                let (folder, _) = expect["keyPath"]
                    .as_str()
                    .unwrap()
                    .rsplit_once('/')
                    .unwrap();
                remote
                    .tree
                    .insert(folder.into(), FakeNode::new(FileKind::Dir, 0o755, b""));
            }
            _ => remote.openssl_path = None,
        }
        let err = prepare_renewal(
            &mut remote,
            &config,
            target,
            expect,
            json!({"store":{"base":temp.path()}}),
        )
        .await
        .unwrap_err();
        assert_eq!(err, code);
        assert!(remote.write_calls.is_empty());
        assert!(remote.openssl_stdin.is_empty());
    }
}

#[tokio::test]
async fn csr_exec_rejects_stdout_over_64_kib() {
    let mut channel = FakeExec {
        messages: [ChannelMsg::Data {
            data: vec![b'x'; MAX_WRITE_BYTES + 1].into(),
        }]
        .into(),
        ..FakeExec::default()
    };
    let err = exec::exec_with_stdin(
        &mut channel,
        "openssl req",
        b"config",
        None,
        MAX_WRITE_BYTES,
        PHASE,
    )
    .await
    .err()
    .unwrap();
    assert_eq!(err, "SERVER_CERTS_TOO_LARGE");
    assert!(channel.closed);
}

#[tokio::test]
async fn renewal_org_accepts_apostrophes_and_rejects_breakouts() {
    for (org, valid) in [
        ("O'Reilly & Söhne", true),
        ("Quote \" Inc", false),
        ("Back \\ Slash", false),
        ("Tab\tInc", false),
        ("Evil \u{202E}cnI", false),
        ("Zero\u{200B}Width", false),
        ("Bom\u{FEFF}", false),
        ("   ", false),
        (&"x".repeat(65), false),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let (mut remote, config, target, expect) = prepare_fixture(false).await;
        let result = prepare_renewal(
            &mut remote,
            &config,
            target,
            expect,
            json!({"store":{"base":temp.path()}, "subjectOrg":org}),
        )
        .await;
        if valid {
            result.unwrap();
            let (_, config) = &remote.openssl_stdin[1];
            let config = String::from_utf8(config.clone()).unwrap();
            assert!(config.contains(&format!("O = \"{org}\"\n")), "{config}");
        } else {
            assert_eq!(
                result.unwrap_err(),
                "SERVER_CERTS_RENEWAL_INVALID_ORG",
                "{org:?}"
            );
            assert!(remote.write_calls.is_empty());
            assert!(remote.openssl_stdin.is_empty());
        }
    }
}

#[tokio::test]
async fn renewal_runs_with_nopasswd_sudo_without_sending_a_password() {
    let temp = tempfile::tempdir().unwrap();
    let (mut remote, mut config, target, expect) = prepare_fixture(true).await;
    config.sudo = true;
    remote.require_elevated_writes = true;
    remote.nopasswd = true;
    let result = prepare_renewal(
        &mut remote,
        &config,
        target,
        expect.clone(),
        json!({"store":{"base":temp.path()}}),
    )
    .await
    .unwrap();
    assert_eq!(result["created"], expect["create"]);
    assert_eq!(remote.elevated, Some(SudoStatus::Nopasswd));
    assert_eq!(remote.password_writes, 0);
    assert!(remote.openssl_stdin.iter().all(|(elevated, _)| *elevated));
}

#[tokio::test]
async fn renewal_rollback_retries_denied_elevated_removals() {
    let temp = tempfile::tempdir().unwrap();
    let (mut remote, mut config, target, expect) = prepare_fixture(true).await;
    config.sudo = true;
    remote.require_elevated_writes = true;
    remote.generated_csr = signed_renewal_csr("wrong.example.test");
    let key = expect["keyPath"].as_str().unwrap().to_owned();
    remote.deny_removal_once = Some(key.clone());
    let error = prepare_renewal(
        &mut remote,
        &config,
        target,
        expect.clone(),
        json!({"store":{"base":temp.path()}}),
    )
    .await
    .unwrap_err();
    assert_eq!(error, "CERT_RENEWAL_CSR_INVALID");
    let key_removals = remote
        .write_calls
        .iter()
        .filter(|(path, _, call)| *path == key && *call == WriteCall::RemoveFile)
        .map(|(_, elevated, _)| *elevated)
        .collect::<Vec<_>>();
    assert_eq!(key_removals, [true, true]);
    assert!(!remote.tree.contains_key(&key));
}

#[tokio::test]
async fn renewal_refuses_an_existing_key_and_keeps_the_foreign_file() {
    let temp = tempfile::tempdir().unwrap();
    let (mut remote, config, target, expect) = prepare_fixture(false).await;
    remote.squat_key = true;
    let key = expect["keyPath"].as_str().unwrap();
    let (folder, _) = key.rsplit_once('/').unwrap();
    let error = prepare_renewal(
        &mut remote,
        &config,
        target,
        expect.clone(),
        json!({"store":{"base":temp.path()}}),
    )
    .await
    .unwrap_err();
    // The foreign file blocks removing our folder, so both stay for manual cleanup.
    assert_eq!(
        error,
        ui_err("SERVER_CERTS_RENEWAL_ROLLBACK_INCOMPLETE")
            .arg("cause", "SERVER_CERTS_WRITE_EXISTS")
            .arg("paths", folder)
            .to_string()
    );
    assert!(remote.openssl_stdin.is_empty());
    assert!(remote.tree.contains_key(key));
    let changes = remote
        .write_calls
        .iter()
        .filter(|(_, _, call)| !matches!(call, WriteCall::SetOwnerMode { .. }))
        .map(|(path, _, call)| (path.as_str(), call))
        .collect::<Vec<_>>();
    assert_eq!(
        changes,
        [
            (folder, &WriteCall::Mkdir(0o700)),
            (folder, &WriteCall::RemoveDir)
        ]
    );
    assert_eq!(temp.path().read_dir().unwrap().count(), 0);
}

#[tokio::test]
async fn renewal_names_openssl_exec_failures_separately_from_the_scan() {
    for (raised, expected) in [
        (
            "SERVER_CERTS_EXEC_FAILED",
            "SERVER_CERTS_RENEWAL_EXEC_FAILED",
        ),
        ("SUDO_FAILED", "SERVER_CERTS_RENEWAL_SUDO_FAILED"),
        ("SERVER_CERTS_TIMEOUT", "SERVER_CERTS_RENEWAL_TIMEOUT"),
        ("SERVER_CERTS_TOO_LARGE", "SERVER_CERTS_TOO_LARGE"),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let (mut remote, config, target, expect) = prepare_fixture(false).await;
        remote.openssl_error = Some(raised.into());
        let error = prepare_renewal(
            &mut remote,
            &config,
            target,
            expect,
            json!({"store":{"base":temp.path()}}),
        )
        .await
        .unwrap_err();
        assert_eq!(error, expected);
    }
}

fn prepared_remote(hosts: &[(&str, &str, &str, String)]) -> FakeRemote {
    let mut remote = FakeRemote {
        dump: "VirtualHost configuration:\n".into(),
        ..FakeRemote::default()
    };
    let mut conf = String::new();
    for (name, certificate, key, pem) in hosts {
        let line = conf.lines().count() + 1;
        remote
            .dump
            .push_str(&format!("192.0.2.1:443 {name} (/sites.conf:{line})\n"));
        conf.push_str(&format!("<VirtualHost *:443>\nServerName {name}\nSSLCertificateFile {certificate}\nSSLCertificateKeyFile {key}\n</VirtualHost>\n"));
        remote.file(*certificate, pem.clone(), false);
    }
    remote.file("/sites.conf", conf, false);
    remote
}

fn leaf_pem(name: &str, organization: Option<&str>, key: &KeyPair) -> String {
    let mut params = CertificateParams::new(vec![name.to_owned()]).unwrap();
    params.distinguished_name.push(DnType::CommonName, name);
    if let Some(organization) = organization {
        params
            .distinguished_name
            .push(DnType::OrganizationName, organization);
    }
    params.self_signed(key).unwrap().pem()
}

fn tree_dirs(remote: &mut FakeRemote, paths: &[&str]) {
    for path in paths {
        remote
            .tree
            .insert((*path).into(), FakeNode::new(FileKind::Dir, 0o755, b""));
    }
}

fn tree_files(remote: &mut FakeRemote, paths: &[&str]) {
    for path in paths {
        remote.tree.insert(
            (*path).into(),
            FakeNode::new(FileKind::File, 0o600, b"-----BEGIN PRIVATE KEY-----"),
        );
    }
}

#[tokio::test]
async fn scan_describes_public_keys_and_subject_organization() {
    let (rsa, _) = crate::certs::keys::generate("rsa", Some(2048)).unwrap();
    let rsa =
        KeyPair::from_pkcs8_der_and_sign_algo(&rsa.der.as_slice().into(), &rcgen::PKCS_RSA_SHA256)
            .unwrap();
    let ec = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P384_SHA384).unwrap();
    let ed = KeyPair::generate_for(&rcgen::PKCS_ED25519).unwrap();
    let mut remote = prepared_remote(&[
        (
            "rsa.example.test",
            "/elsewhere/rsa.crt",
            "/elsewhere/rsa.key",
            leaf_pem("rsa.example.test", Some("Example Org"), &rsa),
        ),
        (
            "ec.example.test",
            "/elsewhere/ec.crt",
            "/elsewhere/ec.key",
            leaf_pem("ec.example.test", None, &ec),
        ),
        (
            "ed.example.test",
            "/elsewhere/ed.crt",
            "/elsewhere/ed.key",
            leaf_pem("ed.example.test", None, &ed),
        ),
    ]);
    let result = scan(&mut remote, &config(), None).await;
    let certificate = |index: usize| result["vhosts"][index]["certificates"][0].clone();
    assert_eq!(certificate(0)["path"], "/elsewhere/rsa.crt");
    assert_eq!(
        certificate(0)["publicKey"],
        json!({"kind":"rsa", "bits":2048})
    );
    assert_eq!(certificate(0)["subjectOrg"], "Example Org");
    assert_eq!(certificate(1)["path"], "/elsewhere/ec.crt");
    assert_eq!(
        certificate(1)["publicKey"],
        json!({"kind":"ec", "curve":"P-384"})
    );
    assert_eq!(certificate(1)["subjectOrg"], Value::Null);
    assert_eq!(certificate(2)["publicKey"], json!({"kind":"ed25519"}));
    for index in 0..3 {
        assert_eq!(certificate(index)["preparedPeriods"], json!([]));
    }
    // Certificates outside the store layout cost no listing or lstat calls.
    assert_eq!(remote.reads.len(), remote.file_reads.len());
}

#[tokio::test]
async fn scan_lists_renewals_prepared_in_the_nested_layout() {
    let key = KeyPair::generate().unwrap();
    let host = "a.example.test";
    let current = "2026.01-2026.12";
    let certificate = format!("/certs/{host}/{current}/leaf.crt");
    let current_key = format!("/keys/{host}/{current}/site.key");
    let mut remote =
        prepared_remote(&[(host, &certificate, &current_key, leaf_pem(host, None, &key))]);
    tree_dirs(
        &mut remote,
        &[
            "/certs",
            "/keys",
            "/csrs",
            "/certs/a.example.test",
            "/certs/a.example.test/2026.01-2026.12",
            "/certs/a.example.test/2027.01-2027.12",
            "/keys/a.example.test",
            "/keys/a.example.test/2025.01-2025.12",
            "/keys/a.example.test/2026.01-2026.12",
            "/keys/a.example.test/2026.12-2027.06",
            "/keys/a.example.test/2027.01-2027.12",
            "/csrs/a.example.test",
            "/csrs/a.example.test/2025.01-2025.12",
            "/csrs/a.example.test/2026.12-2027.06",
            "/csrs/a.example.test/2027.01-2027.12",
            "/csrs/a.example.test/05.2027-11.2027",
        ],
    );
    tree_files(
        &mut remote,
        &[
            "/certs/a.example.test/2027.01-2027.12/leaf.crt",
            "/keys/a.example.test/2025.01-2025.12/site.key",
            "/keys/a.example.test/2026.12-2027.06/other.key",
            "/keys/a.example.test/2026.12-2027.06/site.key",
            "/keys/a.example.test/2027.01-2027.12/site.key",
            "/csrs/a.example.test/2025.01-2025.12/a.example.test.csr",
            "/csrs/a.example.test/2026.12-2027.06/a.example.test.csr",
            "/csrs/a.example.test/2027.01-2027.12/a.example.test.csr",
            "/csrs/a.example.test/05.2027-11.2027/manual.csr",
        ],
    );
    let nested = ServerConfig {
        layout: StoreLayout::Nested,
        key_folder: Some("/keys".into()),
        csr_folder: Some("/csrs".into()),
        ..config()
    };
    let result = scan(&mut remote, &nested, None).await;
    let vhost = &result["vhosts"][0];
    assert_eq!(vhost["certificates"][0]["path"], certificate);
    // Newest first; the period with a certificate and the older period are skipped.
    assert_eq!(
        vhost["certificates"][0]["preparedPeriods"],
        json!([
            {"period": "05.2027-11.2027", "keyPath": null,
             "csrPath": "/csrs/a.example.test/05.2027-11.2027/manual.csr"},
            {"period": "2026.12-2027.06",
             "keyPath": "/keys/a.example.test/2026.12-2027.06/site.key",
             "csrPath": "/csrs/a.example.test/2026.12-2027.06/a.example.test.csr"},
        ])
    );
    assert!(
        !vhost["warnings"]
            .as_array()
            .unwrap()
            .contains(&json!("SERVER_CERTS_PREPARED_UNREADABLE"))
    );
    assert!(remote.write_calls.is_empty());
    // Only the configuration, the certificate and its configured key are read; never a prepared key.
    assert!(
        remote.file_reads.iter().all(|path| [
            &"/sites.conf".to_owned(),
            &certificate,
            &current_key
        ]
        .contains(&path))
    );
    // The period with the certificate is listed in the certificate tree, the older one never.
    assert!(
        remote
            .reads
            .contains(&("/certs/a.example.test/2027.01-2027.12".into(), false))
    );
    assert!(
        !remote
            .reads
            .iter()
            .any(|(path, _)| path.contains("2025.01-2025.12"))
    );

    remote.write_errors.insert(
        "/keys/a.example.test/2026.12-2027.06".into(),
        WriteError::Denied,
    );
    let result = scan(&mut remote, &nested, None).await;
    let vhost = &result["vhosts"][0];
    assert_eq!(result["sudoStatus"], "off");
    assert_eq!(
        vhost["certificates"][0]["preparedPeriods"],
        json!([{"period": "05.2027-11.2027", "keyPath": null,
                "csrPath": "/csrs/a.example.test/05.2027-11.2027/manual.csr"}])
    );
    assert_eq!(
        vhost["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|warning| warning.as_str() == Some("SERVER_CERTS_PREPARED_UNREADABLE"))
            .count(),
        1
    );
    remote.write_errors.clear();

    // A denied listing without sudo skips the lookup with a warning; the scan still succeeds.
    remote
        .write_errors
        .insert("/keys/a.example.test".into(), WriteError::Denied);
    let result = scan(&mut remote, &nested, None).await;
    let vhost = &result["vhosts"][0];
    assert_eq!(vhost["certificates"][0]["preparedPeriods"], json!([]));
    assert!(
        vhost["warnings"]
            .as_array()
            .unwrap()
            .contains(&json!("SERVER_CERTS_PREPARED_UNREADABLE"))
    );
    assert!(remote.write_calls.is_empty());
}

#[tokio::test]
async fn scan_searches_past_newer_issued_periods_for_prepared_renewals() {
    let key = KeyPair::generate().unwrap();
    let host = "b.example.test";
    let current = format!("/certs/{host}-2026.01-2026.12");
    let certificate = format!("{current}/cert.pem");
    let current_key = format!("{current}/key.pem");
    let mut remote =
        prepared_remote(&[(host, &certificate, &current_key, leaf_pem(host, None, &key))]);
    let prepared = format!("/certs/{host}-2027.01-2027.12");
    let prepared_key = format!("{prepared}/key.pem");
    tree_dirs(&mut remote, &["/certs", &current, &prepared]);
    tree_files(&mut remote, &[&prepared_key]);
    for year in 2028..=2036 {
        let issued = format!("/certs/{host}-{year}.01-{year}.12");
        tree_dirs(&mut remote, &[&issued]);
        tree_files(&mut remote, &[&format!("{issued}/cert.pem")]);
    }

    let result = scan(&mut remote, &config(), None).await;
    assert_eq!(
        result["vhosts"][0]["certificates"][0]["preparedPeriods"],
        json!([{"period": "2027.01-2027.12", "keyPath": prepared_key, "csrPath": null}])
    );
}

#[tokio::test]
async fn scan_bounds_alias_inspections_and_returns_certificates() {
    let host = "alias.example.test";
    let pem = leaf_pem(host, None, &KeyPair::generate().unwrap());
    let aliases: Vec<_> = (0..120)
        .map(|index| format!("/certs/alias-{index}/a/b/c/d/cert.pem"))
        .collect();
    let hosts: Vec<_> = aliases
        .iter()
        .map(|path| (host, path.as_str(), "/key.pem", pem.clone()))
        .collect();
    let mut remote = prepared_remote(&hosts);
    let current = "/certs/alias.example.test-2026.01-2026.12";
    let target = format!("{current}/cert.pem");
    let next = "/certs/alias.example.test-2027.01-2027.12";
    tree_dirs(&mut remote, &[FOLDER, current, next]);
    tree_files(&mut remote, &[&target, &format!("{next}/key.pem")]);
    for path in &aliases {
        for (index, _) in path.match_indices('/').skip(2) {
            tree_dirs(&mut remote, &[&path[..index]]);
        }
        remote
            .tree
            .insert(path.clone(), FakeNode::new(FileKind::Link, 0o777, b""));
        remote.links.insert(
            path.strip_prefix("/certs/").unwrap().into(),
            (Ok(target.clone()), false),
        );
    }

    let result = scan(&mut remote, &config(), None).await;

    let vhosts = result["vhosts"].as_array().unwrap();
    assert_eq!(vhosts.len(), aliases.len());
    assert!(!remote.lstats.is_empty());
    assert!(remote.lstats.len() + remote.file_reads.len() <= 500);
    assert_eq!(result["warnings"], json!(["SERVER_CERTS_READ_LIMIT"]));
    let prepared = |index: usize| &vhosts[index]["certificates"][0]["preparedPeriods"];
    assert_eq!(prepared(0)[0]["keyPath"], format!("{next}/key.pem"));
    assert_eq!(prepared(vhosts.len() - 1), &json!([]));
}

#[tokio::test]
async fn scan_alias_inspection_skips_sudo_when_no_read_remains() {
    let mut remote = FakeRemote {
        nopasswd: true,
        write_errors: HashMap::from([(FOLDER.into(), WriteError::Denied)]),
        ..FakeRemote::default()
    };
    let mut status = SudoStatus::NotNeeded;
    let mut discovery =
        discovery::Discovery::new(&mut remote, &|| Box::pin(async { Ok(None) }), &mut status);
    for _ in 0..499 {
        discovery.count_read().unwrap();
    }

    let prepared = discovery
        .prepared_periods(
            &mut renewal::prepared::PreparedLookup::default(),
            &config(),
            "/certs/alias/cert.pem",
            None,
        )
        .await
        .unwrap();

    assert!(prepared.periods.is_empty());
    assert_eq!(remote.lstats, [(FOLDER.into(), false)]);
    assert!(remote.commands.is_empty());
    assert_eq!(status, SudoStatus::NotNeeded);
}

#[tokio::test]
async fn scan_lists_renewals_prepared_in_the_flat_layout() {
    let key = KeyPair::generate().unwrap();
    let host = "b.example.test";
    let current = format!("/certs/{host}-2026.01-2026.12");
    let certificate = format!("{current}/cert.pem");
    let current_key = format!("{current}/key.pem");
    let mut remote =
        prepared_remote(&[(host, &certificate, &current_key, leaf_pem(host, None, &key))]);
    tree_dirs(
        &mut remote,
        &[
            "/certs",
            &current,
            "/certs/b.example.test-2025.01-2025.12",
            "/certs/b.example.test-2026.12-2027.06",
            "/certs/b.example.test-2027.01-2027.12",
            "/certs/other.example.test-2027.01-2027.12",
        ],
    );
    remote.tree.insert(
        "/certs/b.example.test-2027.02-2027.12".into(),
        FakeNode::new(FileKind::Link, 0o777, b""),
    );
    tree_files(
        &mut remote,
        &[
            "/certs/b.example.test-2025.01-2025.12/key.pem",
            "/certs/b.example.test-2026.12-2027.06/key.pem",
            "/certs/b.example.test-2026.12-2027.06/b.example.test.csr",
            "/certs/b.example.test-2027.01-2027.12/key.pem",
            "/certs/b.example.test-2027.01-2027.12/cert.pem",
            "/certs/other.example.test-2027.01-2027.12/key.pem",
        ],
    );
    let result = scan(&mut remote, &config(), None).await;
    let summary = &result["vhosts"][0]["certificates"][0];
    assert_eq!(
        summary["preparedPeriods"],
        json!([{
            "period": "2026.12-2027.06",
            "keyPath": "/certs/b.example.test-2026.12-2027.06/key.pem",
            "csrPath": "/certs/b.example.test-2026.12-2027.06/b.example.test.csr",
        }])
    );
    assert!(remote.write_calls.is_empty());
    assert!(
        remote.file_reads.iter().all(|path| [
            &"/sites.conf".to_owned(),
            &certificate,
            &current_key
        ]
        .contains(&path))
    );
    for skipped in [
        "/certs/b.example.test-2025.01-2025.12",
        "/certs/other.example.test-2027.01-2027.12",
        "/certs/b.example.test-2027.02-2027.12",
    ] {
        assert!(!remote.reads.iter().any(|(path, _)| path == skipped));
    }
}
