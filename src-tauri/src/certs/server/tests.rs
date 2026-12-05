use super::{
    discovery::{FolderItem, ReadError, Remote, SudoStatus, discover},
    exec::{
        ExecChannel, ExecOutput, MAX_BYTES, PasswordSource, SUDO_PROMPT, SUDO_READY, collect,
        exec_capped, negotiate_sudo, sudo_command,
    },
    remote::{keeps_sftp_session, link_reply},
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

#[derive(Default)]
struct FakeRemote {
    files: HashMap<String, (Vec<u8>, bool)>,
    reads: Vec<(String, bool)>,
    commands: Vec<String>,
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
}

impl Remote for FakeRemote {
    async fn exec(&mut self, command: &str) -> Result<ExecOutput, String> {
        self.commands.push(command.into());
        let (exit, stdout) = if self.apache_missing {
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

    async fn elevated_dump(
        &mut self,
        action: &str,
        get_password: &PasswordSource<'_>,
    ) -> Result<(SudoStatus, ExecOutput), SudoStatus> {
        let status = self.sudo(action, get_password).await?;
        Ok((
            status,
            ExecOutput {
                stdout: self.dump.as_bytes().to_vec(),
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
        let name = path.strip_prefix("/certs/").unwrap();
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
