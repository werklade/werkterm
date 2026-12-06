use super::{
    CHANGED, CreateEntry, EntryKind, Layout, PERIOD_EXISTS, Period, RenewalMonths, RenewalPlan,
    RenewalTarget, SuggestedKey, parent, plan_with_discovery,
};
use crate::{
    certs::{
        renewal_record as record,
        request::{request_stem, validate_names},
        server::{
            PHASE, SCAN_BUDGET, ServerConfig, SudoStatus,
            discovery::{Discovery, ReadError},
            error,
            exec::PasswordSource,
            write::{FileKind, MAX_WRITE_BYTES, NewEntry, RemoteWrite, WriteError, check_parents},
        },
        view::verified_csr_dns_names,
    },
    ssh::quote,
    ui_error::{code_of, ui_err},
};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, time::Duration};
use time::OffsetDateTime;
use tokio::time::{Instant, timeout};
use x509_parser::{
    certification_request::X509CertificationRequest, pem::parse_x509_pem, prelude::FromDer,
};

const UNSAFE_PATH: &str = "SERVER_CERTS_WRITE_UNSAFE_PATH";
const OPENSSL_MISSING: &str = "SERVER_CERTS_RENEWAL_OPENSSL_MISSING";
const OPENSSL_FAILED: &str = "SERVER_CERTS_RENEWAL_OPENSSL_FAILED";
const INVALID_KEY: &str = "SERVER_CERTS_RENEWAL_INVALID_KEY";
const INVALID_ORG: &str = "SERVER_CERTS_RENEWAL_INVALID_ORG";
const CSR_INVALID: &str = "CERT_RENEWAL_CSR_INVALID";
const EXEC_FAILED: &str = "SERVER_CERTS_RENEWAL_EXEC_FAILED";
const SUDO_FAILED: &str = "SERVER_CERTS_RENEWAL_SUDO_FAILED";
const TIMEOUT: &str = "SERVER_CERTS_RENEWAL_TIMEOUT";
const ROLLBACK_INCOMPLETE: &str = "SERVER_CERTS_RENEWAL_ROLLBACK_INCOMPLETE";
const WRITE_FAILED: &str = "SERVER_CERTS_WRITE_FAILED";
// Overall rollback deadline; each entry gets at most one phase of it.
const CLEANUP_BUDGET: Duration = Duration::from_secs(60);
const MAX_ORG_CHARS: usize = 64;
const MAX_DETAIL_CHARS: usize = 200;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Expect {
    period_name: String,
    key_path: String,
    csr_path: String,
    names: Vec<String>,
    create: Vec<String>,
}

impl Expect {
    fn matches(&self, plan: &RenewalPlan) -> bool {
        self.period_name == plan.period.name
            && plan.key_path.as_ref() == Some(&self.key_path)
            && plan.csr_path.as_ref() == Some(&self.csr_path)
            && self.names == plan.names
            && self.create.iter().collect::<HashSet<_>>()
                == plan.create.iter().map(|entry| &entry.path).collect()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Store {
    base: String,
    project: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Prepared {
    record_folder: String,
    period: Period,
    key_path: String,
    csr_path: String,
    csr_pem: String,
    created: Vec<String>,
    warnings: Vec<&'static str>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Key {
    Rsa { bits: usize },
    Ec { curve: String },
}

impl Key {
    fn suggested(plan: &RenewalPlan) -> Self {
        match &plan.suggested_key {
            SuggestedKey::Rsa { bits } => Self::Rsa {
                bits: if matches!(bits, 2048 | 3072 | 4096) {
                    *bits
                } else {
                    3072
                },
            },
            SuggestedKey::Ec { curve } if matches!(curve.as_str(), "P-256" | "P-384") => Self::Ec {
                curve: curve.clone(),
            },
            SuggestedKey::Ec { .. } => Self::Rsa { bits: 3072 },
        }
    }

    fn command(&self, openssl: &str, path: &str) -> Result<String, String> {
        let options = match self {
            Self::Rsa { bits } if matches!(bits, 2048 | 3072 | 4096) => {
                format!("RSA -pkeyopt rsa_keygen_bits:{bits}")
            }
            Self::Ec { curve } if curve == "P-256" => {
                "EC -pkeyopt ec_paramgen_curve:prime256v1 -pkeyopt ec_param_enc:named_curve".into()
            }
            Self::Ec { curve } if curve == "P-384" => {
                "EC -pkeyopt ec_paramgen_curve:secp384r1 -pkeyopt ec_param_enc:named_curve".into()
            }
            _ => return Err(error(INVALID_KEY)),
        };
        // `set -C` only guards shell redirections, not `openssl -out`. The real guard is the
        // absent-key check right before this command, inside a parent directory this run
        // created exclusively.
        Ok(format!(
            "umask 077; set -C; {openssl} genpkey -algorithm {options} -out {}",
            quote(path)
        ))
    }
}

fn req_config(names: &[String], org: Option<&str>) -> Result<String, String> {
    validate_names(names)?;
    if names[0].len() > 64 {
        return Err(error("CERT_RENEWAL_COMMON_NAME_TOO_LONG"));
    }
    let mut config = format!(
        "[req]\ndistinguished_name = dn\nreq_extensions = extensions\nprompt = no\nutf8 = yes\ndefault_md = sha256\n[dn]\nCN = {}\n",
        names[0]
    );
    if let Some(org) = org {
        let org = org.trim();
        if !valid_org(org) {
            return Err(error(INVALID_ORG));
        }
        config.push_str(&format!("O = \"{}\"\n", org.replace('$', "\\$")));
    }
    config.push_str("[extensions]\nsubjectAltName = DNS:");
    config.push_str(&names.join(",DNS:"));
    config.push('\n');
    Ok(config)
}

/// Unicode format characters (category Cf) that can hide or reorder text.
fn is_format_char(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
    )
}

/// Organization for the CSR subject, already trimmed. Apostrophes are allowed (O'Reilly);
/// quotes and backslashes would break out of the quoted OpenSSL config value.
fn valid_org(org: &str) -> bool {
    !org.is_empty()
        && org.chars().count() <= MAX_ORG_CHARS
        && !org
            .chars()
            .any(|c| c.is_control() || is_format_char(c) || c == '"' || c == '\\')
}

/// First non-empty stderr line of an OpenSSL failure, with control and format characters
/// escaped and capped. Only genpkey/req stderr is passed in, which never holds key material.
fn stderr_detail(stderr: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(stderr);
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    let mut detail = String::new();
    for c in line.chars() {
        if c.is_control() || is_format_char(c) {
            detail.extend(c.escape_unicode());
        } else {
            detail.push(c);
        }
    }
    Some(detail.chars().take(MAX_DETAIL_CHARS).collect())
}

/// Single subject CN of a CSR whose signature and SANs were already verified.
fn csr_common_name(pem: &str) -> Option<String> {
    let (_, block) = parse_x509_pem(pem.trim().as_bytes()).ok()?;
    let (rest, csr) = X509CertificationRequest::from_der(&block.contents).ok()?;
    if !rest.is_empty() {
        return None;
    }
    let mut names = csr.certification_request_info.subject.iter_common_name();
    let name = names.next()?.as_str().ok()?.to_owned();
    names.next().is_none().then_some(name)
}

impl CreateEntry {
    fn attributes(&self) -> NewEntry {
        NewEntry {
            uid: self.uid,
            gid: self.gid,
            mode: self.mode,
        }
    }
}

struct Created<'a> {
    entry: &'a CreateEntry,
    elevated: bool,
}

#[derive(Clone, Copy)]
enum WriteAction<'a> {
    CreateDirectory(&'a CreateEntry),
    WriteCsr(&'a CreateEntry, &'a [u8]),
    CheckKeyTarget(&'a str),
    ProtectKey(&'a CreateEntry),
    Remove(&'a CreateEntry),
}

impl WriteAction<'_> {
    async fn run(
        self,
        remote: &mut impl RemoteWrite,
        elevated: bool,
        allowed_uids: &[u32],
    ) -> Result<(), WriteError> {
        match self {
            Self::CreateDirectory(entry) => {
                remote
                    .mkdir_exclusive(&entry.path, entry.attributes(), elevated, allowed_uids)
                    .await
            }
            Self::WriteCsr(entry, bytes) => {
                remote
                    .write_new_file(
                        &entry.path,
                        bytes,
                        entry.attributes(),
                        elevated,
                        allowed_uids,
                    )
                    .await
            }
            Self::CheckKeyTarget(path) => timeout(PHASE, async {
                check_parents(remote, path, elevated, allowed_uids).await?;
                match remote.lstat(path, elevated).await {
                    Err(ReadError::NotFound) => Ok(()),
                    Ok(_) => Err(WriteError::Exists),
                    Err(err) => Err(err.into()),
                }
            })
            .await
            .unwrap_or_else(|_| Err(WriteError::failed())),
            Self::ProtectKey(entry) => {
                if remote.lstat(&entry.path, elevated).await?.kind != FileKind::File {
                    return Err(WriteError::UnsafePath);
                }
                remote
                    .set_owner_mode(
                        &entry.path,
                        entry.uid,
                        entry.gid,
                        0o600,
                        elevated,
                        allowed_uids,
                    )
                    .await
            }
            Self::Remove(entry) => match entry.kind {
                EntryKind::File => {
                    if remote.lstat(&entry.path, elevated).await?.kind != FileKind::File {
                        return Err(WriteError::UnsafePath);
                    }
                    remote
                        .remove_file(&entry.path, elevated, allowed_uids)
                        .await
                }
                EntryKind::Dir => remote.remove_dir(&entry.path, elevated, allowed_uids).await,
            },
        }
    }
}

struct Writer<'a, 'b, R> {
    discovery: Discovery<'a, R>,
    password: &'a PasswordSource<'a>,
    allowed_uids: &'b [u32],
    created: Vec<Created<'b>>,
    uncertain: Option<&'b str>,
}

impl<'b, R: RemoteWrite> Writer<'_, 'b, R> {
    async fn write(&mut self, elevated: bool, action: WriteAction<'_>) -> Result<bool, WriteError> {
        let result = action
            .run(self.discovery.remote, elevated, self.allowed_uids)
            .await;
        if !elevated && result == Err(WriteError::Denied) && self.discovery.elevated().await {
            action
                .run(self.discovery.remote, true, self.allowed_uids)
                .await?;
            return Ok(true);
        }
        result.map(|()| elevated)
    }

    async fn create(&mut self, entry: &'b CreateEntry, csr: Option<&[u8]>) -> Result<(), String> {
        let action = match csr {
            Some(bytes) => WriteAction::WriteCsr(entry, bytes),
            None => WriteAction::CreateDirectory(entry),
        };
        let result = self.write(false, action).await;
        match result {
            Ok(elevated) => self.created.push(Created { entry, elevated }),
            Err(err) => {
                if err.code() == "SERVER_CERTS_WRITE_INCOMPLETE" {
                    // The writer cannot safely identify this entry as ours.
                    self.uncertain = Some(&entry.path);
                }
                return Err(err.into());
            }
        }
        Ok(())
    }

    async fn generate(
        &mut self,
        entry: &'b CreateEntry,
        key_command: &str,
        csr_command: &str,
        config: &str,
        names: &[String],
    ) -> Result<String, String> {
        let key_parent = self
            .created
            .iter()
            .find(|created| created.entry.path == parent(&entry.path))
            .ok_or_else(|| error(UNSAFE_PATH))?;
        let elevated = self
            .write(
                key_parent.elevated,
                WriteAction::CheckKeyTarget(&entry.path),
            )
            .await?;

        // OpenSSL may create the output before returning a failure. The target
        // was absent in our exclusively created directory.
        self.created.push(Created { entry, elevated });
        self.openssl(key_command, &[], elevated).await?;

        let elevated = self.write(elevated, WriteAction::ProtectKey(entry)).await?;
        let stdout = self
            .openssl(csr_command, config.as_bytes(), elevated)
            .await?;
        let pem = String::from_utf8(stdout).map_err(|_| error(CSR_INVALID))?;
        let expected = names
            .iter()
            .map(|name| name.to_ascii_lowercase())
            .collect::<HashSet<_>>();
        if pem.len() > MAX_WRITE_BYTES
            || verified_csr_dns_names(&pem).as_ref() != Some(&expected)
            || !csr_common_name(&pem).is_some_and(|cn| cn.eq_ignore_ascii_case(&names[0]))
        {
            return Err(error(CSR_INVALID));
        }
        Ok(pem)
    }

    async fn openssl(
        &mut self,
        command: &str,
        input: &[u8],
        elevated: bool,
    ) -> Result<Vec<u8>, String> {
        // Elevated commands already run through `sh -c` (see `sudo_command`); the plain one
        // gets the same so login shells without POSIX syntax still work.
        let command = if elevated {
            command.to_owned()
        } else {
            format!("sh -c {}", quote(command))
        };
        let output = self
            .discovery
            .remote
            .exec_with_stdin(
                &command,
                input,
                elevated.then_some(self.password),
                MAX_WRITE_BYTES,
            )
            .await;
        let output = output.inspect_err(|err| {
            let status = match code_of(err) {
                Some("SUDO_WRONG_PASSWORD") => SudoStatus::WrongPassword,
                Some("SUDO_PASSWORD") => SudoStatus::PasswordMissing,
                Some("SUDO_DENIED") => SudoStatus::Denied,
                _ => return,
            };
            self.discovery.record_sudo(status);
        });
        // The scan's codes name the Apache query and sudo SFTP; these name OpenSSL.
        let output = output.map_err(|err| match code_of(&err) {
            Some("SERVER_CERTS_EXEC_FAILED") => error(EXEC_FAILED),
            Some("SUDO_FAILED") => error(SUDO_FAILED),
            Some("SERVER_CERTS_TIMEOUT") => error(TIMEOUT),
            _ => err,
        })?;
        if output.exit != Some(0) {
            let failed = ui_err(OPENSSL_FAILED);
            return Err(match stderr_detail(&output.stderr) {
                Some(detail) => failed.detail(detail),
                None => failed,
            }
            .into());
        }
        Ok(output.stdout)
    }

    async fn rollback(&mut self, cause: String) -> String {
        let mut remaining: Vec<&str> = self.uncertain.into_iter().collect();
        let created = std::mem::take(&mut self.created);
        let deadline = Instant::now() + CLEANUP_BUDGET;
        for Created { entry, elevated } in created.into_iter().rev() {
            // After a failure or timeout the remaining entries still get their attempt.
            let budget = PHASE.min(deadline.saturating_duration_since(Instant::now()));
            let result = timeout(budget, async {
                let action = WriteAction::Remove(entry);
                let result = self.write(elevated, action).await;
                if elevated
                    && result.as_ref().is_err_and(|err| {
                        matches!(err.code(), "SERVER_CERTS_WRITE_DENIED" | "SUDO_FAILED")
                    })
                    && self.discovery.elevated().await
                {
                    return self.write(true, action).await;
                }
                result
            })
            .await;
            if !matches!(result, Ok(Ok(_) | Err(WriteError::NotFound))) {
                remaining.push(&entry.path);
            }
        }
        if remaining.is_empty() {
            return cause;
        }
        ui_err(ROLLBACK_INCOMPLETE)
            .arg("cause", code_of(&cause).unwrap_or(WRITE_FAILED))
            .arg("paths", remaining.join(", "))
            .into()
    }
}

pub(in crate::certs::server) struct Options {
    pub(in crate::certs::server) target: RenewalTarget,
    pub(in crate::certs::server) period: Option<RenewalMonths>,
    pub(in crate::certs::server) expect: Expect,
    pub(in crate::certs::server) key: Option<Key>,
    pub(in crate::certs::server) subject_org: Option<String>,
    pub(in crate::certs::server) store: Store,
}

pub(in crate::certs::server) async fn prepare<'a>(
    remote: &'a mut impl RemoteWrite,
    server: &ServerConfig,
    password: &'a PasswordSource<'a>,
    status: &'a mut SudoStatus,
    options: Options,
    now: OffsetDateTime,
) -> Result<Prepared, String> {
    let Options {
        target,
        period,
        expect,
        key,
        subject_org,
        store,
    } = options;
    let fingerprint = target.fingerprint_sha256.clone();
    let mut discovery = Discovery::new(remote, password, status);
    let plan = timeout(
        SCAN_BUDGET,
        plan_with_discovery(&mut discovery, server, target, period, now),
    )
    .await
    .map_err(|_| error("SERVER_CERTS_TIMEOUT"))??;
    if !expect.matches(&plan) {
        return Err(error(CHANGED));
    }
    for code in [UNSAFE_PATH, PERIOD_EXISTS] {
        if plan.warnings.contains(&code) {
            return Err(error(code));
        }
    }
    let openssl = plan
        .openssl
        .path
        .filter(|_| plan.openssl.available)
        .ok_or_else(|| error(OPENSSL_MISSING))?;
    let key_path = expect.key_path;
    let csr_path = expect.csr_path;
    let key = plan
        .create
        .iter()
        .find(|entry| entry.path == key_path)
        .ok_or_else(|| error(CHANGED))
        .and_then(|entry| {
            let command = key
                .unwrap_or_else(|| Key::suggested(&plan))
                .command(openssl, &key_path)?;
            Ok((entry, command))
        })?;
    let csr_entry = plan
        .create
        .iter()
        .find(|entry| entry.path == csr_path)
        .ok_or_else(|| error(CHANGED))?;
    let config = req_config(&plan.names, subject_org.as_deref())?;
    let csr_command = format!(
        "{openssl} req -new -key {} -config /dev/stdin -batch",
        quote(&key_path)
    );
    let mut writer = Writer {
        discovery,
        password,
        allowed_uids: plan.login_uid.as_slice(),
        created: Vec::new(),
        uncertain: None,
    };
    let result = async {
        for entry in &plan.create {
            if matches!(entry.kind, EntryKind::Dir) {
                writer.create(entry, None).await?;
            }
        }
        let csr_pem = writer
            .generate(key.0, &key.1, &csr_command, &config, &plan.names)
            .await?;
        writer.create(csr_entry, Some(csr_pem.as_bytes())).await?;
        let record = record::Record {
            version: 1,
            mode: record::Mode::Server,
            created_at: now.unix_timestamp(),
            details: record::RecordDetails {
                server_id: server.id.clone(),
                server_name: server.name.clone(),
                certificate_path: plan.previous_files.certificate.clone(),
                previous_fingerprint_sha256: fingerprint,
                layout: match plan.layout {
                    Layout::Flat => record::Layout::Flat,
                    Layout::Nested => record::Layout::Nested,
                    Layout::None => record::Layout::None,
                },
                domain_folder: plan.domain_folder,
                period: Some(record::Period {
                    name: plan.period.name.clone(),
                    from: plan.period.from,
                    to: plan.period.to,
                }),
                remote: record::Remote {
                    key_path: Some(key_path.clone()),
                    csr_path: Some(csr_path.clone()),
                    cert_folder: plan.cert_folder,
                    previous_files: record::PreviousFiles {
                        certificate: Some(plan.previous_files.certificate),
                        key: plan.previous_files.key,
                        chain: plan.previous_files.chain,
                    },
                },
                names: plan.names,
                order_options: plan.order_options,
                key_on_server: Some(true),
                installed: None,
            },
        };
        let stem = request_stem(&record.details.names[0]);
        tauri::async_runtime::spawn_blocking(move || {
            let folder = record::create_server_record_folder(
                &store.base,
                store.project.as_deref(),
                &stem,
                &csr_pem,
                &record,
            )?;
            Ok::<_, String>((folder.to_string_lossy().into_owned(), csr_pem))
        })
        .await
        .map_err(|_| error("CERT_RENEWAL_RECORD_INVALID"))?
    }
    .await;
    match result {
        Ok((record_folder, csr_pem)) => Ok(Prepared {
            record_folder,
            period: plan.period,
            key_path,
            csr_path,
            csr_pem,
            created: writer
                .created
                .into_iter()
                .map(|item| item.entry.path.clone())
                .collect(),
            warnings: plan.warnings,
        }),
        Err(err) => Err(writer.rollback(err).await),
    }
}
