pub(super) use super::write::RemoteWrite;

use super::{
    ServerConfig, StoreLayout, error,
    exec::{ExecOutput, MAX_BYTES, PasswordSource},
    parse::{
        SchemeDir, SchemePeriodRange, VhostDump, VhostRef, VhostTls, parse_period,
        parse_scheme_dir, parse_vhost_block, parse_vhosts_dump, valid_remote_path_text,
        validate_remote_path,
    },
    renewal::{
        PublicKeyInfo,
        prepared::{PREPARED_UNREADABLE, PreparedLookup, PreparedPeriod},
    },
};
use crate::{
    certs::{
        keys,
        store::same_public_key,
        view::{CertInfo, escape_ui_multiline, view_bytes},
    },
    ui_error::{code_of, ui_err},
};
use der::Document;
use serde::Serialize;
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    net::IpAddr,
};
use x509_parser::prelude::{FromDer, X509Name};
use zeroize::Zeroizing;

const DUMP: &str = r#"LC_ALL=C PATH="$PATH:/usr/sbin:/sbin"; for c in apache2ctl apachectl httpd; do if command -v "$c" >/dev/null 2>&1; then exec "$c" -S 2>&1; fi; done; exit 127"#;
const INSTALL_DUMP_UNAVAILABLE: &str = "SERVER_CERTS_INSTALL_DUMP_UNAVAILABLE";
const MAX_READS: usize = 500;
pub(super) const MAX_ENTRIES: usize = 5000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ReadError {
    NotFound,
    Denied,
    TooLarge,
    Other,
    InvalidReply,
    InvalidPath,
    Limit,
}

impl ReadError {
    pub(super) fn code(self) -> &'static str {
        match self {
            Self::NotFound => "SERVER_CERTS_FILE_MISSING",
            Self::Denied => "SERVER_CERTS_FILE_DENIED",
            Self::TooLarge => "SERVER_CERTS_TOO_LARGE",
            Self::Other | Self::InvalidReply => "SERVER_CERTS_READ_FAILED",
            Self::InvalidPath => "SERVER_CERTS_INVALID_PATH",
            Self::Limit => "SERVER_CERTS_READ_LIMIT",
        }
    }
}

pub(super) struct FolderItem {
    pub name: String,
    pub symlink: bool,
}

pub(super) trait Remote {
    async fn exec(&mut self, command: &str) -> Result<ExecOutput, String>;
    fn exec_with_stdin(
        &mut self,
        command: &str,
        stdin: &[u8],
        password: Option<&PasswordSource<'_>>,
        stdout_limit: usize,
    ) -> impl Future<Output = Result<ExecOutput, String>> + Send;
    async fn elevated_dump(
        &mut self,
        action: &str,
        get_password: &PasswordSource<'_>,
    ) -> Result<(SudoStatus, ExecOutput), SudoStatus>;
    async fn enable_sftp(
        &mut self,
        get_password: &PasswordSource<'_>,
    ) -> Result<SudoStatus, SudoStatus>;
    async fn read_file(
        &mut self,
        path: &str,
        max_bytes: usize,
        elevated: bool,
    ) -> Result<Vec<u8>, ReadError>;
    async fn list_dir(&mut self, path: &str, elevated: bool) -> Result<Vec<FolderItem>, ReadError>;
    async fn read_link(&mut self, path: &str, elevated: bool) -> Result<String, ReadError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum SudoStatus {
    Off,
    NotNeeded,
    Nopasswd,
    Password,
    PasswordMissing,
    WrongPassword,
    Denied,
    Failed,
}

impl SudoStatus {
    pub(super) fn error_code(self) -> &'static str {
        match self {
            Self::PasswordMissing => "SUDO_PASSWORD",
            Self::WrongPassword => "SUDO_WRONG_PASSWORD",
            Self::Denied => "SUDO_DENIED",
            _ => "SUDO_FAILED",
        }
    }

    fn blocks_elevation(self) -> bool {
        matches!(
            self,
            Self::Off | Self::WrongPassword | Self::PasswordMissing | Self::Denied
        )
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerScan {
    server_id: String,
    scanned_at: i64,
    status: ScanStatus,
    apache_found: bool,
    server_root: Option<String>,
    sudo_status: SudoStatus,
    vhosts: Vec<ScannedVhost>,
    folders: Vec<SchemeFolderEntry>,
    domains: Vec<SchemeDomainEntry>,
    warnings: Vec<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dump_detail: Option<String>,
    skipped: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
enum ScanStatus {
    Ok,
    ApacheNotFound,
    DumpUnavailable,
}

struct ApacheDump {
    status: ScanStatus,
    dump: VhostDump,
    warnings: Vec<&'static str>,
    detail: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ScannedVhost {
    #[serde(flatten)]
    reference: VhostRef,
    tls: VhostTls,
    certificates: Vec<CertificateSummary>,
    certificate_error: Option<&'static str>,
    chain: ChainStatus,
    key: KeyStatus,
    keys: Vec<KeyStatus>,
    san_covers_name: bool,
    expiry_state: Option<ExpiryState>,
    warnings: Vec<&'static str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CertificateSummary {
    /// The `SSLCertificateFile` path as configured.
    path: String,
    subject_cn: Option<String>,
    subject_org: Option<String>,
    public_key: PublicKeyInfo,
    sans: Vec<String>,
    issuer: String,
    not_before: i64,
    not_after: i64,
    fingerprint_sha256: String,
    days_left: i64,
    prepared_periods: Vec<PreparedPeriod>,
}

impl CertificateSummary {
    fn new(path: &str, info: &CertInfo, remaining: i64) -> Self {
        let subject_cn = X509Name::from_der(&info.subject_der)
            .ok()
            .and_then(|(_, subject)| {
                subject
                    .iter_common_name()
                    .find_map(|cn| cn.as_str().ok())
                    .map(crate::certs::view::escape_ui)
            });
        let organization = &info.subject_org.organization;
        Self {
            path: path.to_owned(),
            subject_cn,
            subject_org: (!organization.is_empty()).then(|| organization.clone()),
            public_key: PublicKeyInfo::from_description(&info.public_key),
            sans: info.sans.clone(),
            issuer: info.issuer.clone(),
            not_before: info.not_before,
            not_after: info.not_after,
            fingerprint_sha256: info.sha256.clone(),
            days_left: remaining.div_euclid(86400),
            prepared_periods: Vec::new(),
        }
    }
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
enum ExpiryState {
    Ok,
    Warn,
    Expired,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase", tag = "status")]
enum ChainStatus {
    Present { count: usize },
    ViaCaFile { count: usize },
    Missing,
    Unreadable,
    Invalid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase", tag = "status")]
enum KeyStatus {
    Match,
    Missing,
    Mismatch,
    Encrypted,
    Invalid,
    NotReadable {
        #[serde(rename = "sudoNeeded")]
        sudo_needed: bool,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SchemeFolderEntry {
    name: String,
    used: bool,
    link_target: Option<String>,
    #[serde(flatten)]
    kind: FolderKind,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
enum FolderKind {
    Scheme {
        #[serde(flatten)]
        scheme: SchemeDir,
    },
    Other,
}

#[derive(Serialize)]
struct SchemeDomainEntry {
    name: String,
    used: bool,
    listed: bool,
    periods: Vec<SchemePeriodEntry>,
    other: Vec<String>,
}

#[derive(Serialize)]
struct SchemePeriodEntry {
    name: String,
    #[serde(flatten)]
    range: SchemePeriodRange,
    used: bool,
    key: PartStatus,
    csr: PartStatus,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
enum PartStatus {
    Present,
    Missing,
    Unknown,
}

impl PartStatus {
    fn from_listing(listing: Option<&HashSet<String>>, name: &str) -> Self {
        match listing {
            Some(entries) if entries.contains(name) => Self::Present,
            Some(_) => Self::Missing,
            None => Self::Unknown,
        }
    }
}

pub(super) struct Discovery<'a, R> {
    pub(super) remote: &'a mut R,
    sudo_status: &'a mut SudoStatus,
    get_password: &'a PasswordSource<'a>,
    sftp_failed: bool,
    file_reads: usize,
    hit_read_limit: bool,
    certs: HashMap<String, Result<Vec<CertInfo>, &'static str>>,
    keys: HashMap<String, Result<Document, KeyStatus>>,
    embedded_keys: HashMap<String, Result<Document, KeyStatus>>,
}

impl<R: Remote> Discovery<'_, R> {
    pub(super) fn sudo_status(&self) -> SudoStatus {
        *self.sudo_status
    }

    pub(super) fn record_sudo(&mut self, status: SudoStatus) {
        if *self.sudo_status == SudoStatus::NotNeeded || status.blocks_elevation() {
            *self.sudo_status = status;
        }
    }

    pub(super) async fn elevated(&mut self) -> bool {
        if self.sudo_status.blocks_elevation() || self.sftp_failed {
            return false;
        }
        let result = self.remote.enable_sftp(self.get_password).await;
        self.record_sudo(match result {
            Ok(status) | Err(status) => status,
        });
        self.sftp_failed = result.is_err();
        !self.sftp_failed
    }

    /// Fails with `Limit` (and records it) when no read is left for a sudo retry.
    pub(in crate::certs::server) fn retry_budget(&mut self) -> Result<(), ReadError> {
        if self.file_reads >= MAX_READS {
            self.hit_read_limit = true;
            return Err(ReadError::Limit);
        }
        Ok(())
    }

    pub(super) fn count_read(&mut self) -> Result<(), ReadError> {
        if self.file_reads >= MAX_READS {
            self.hit_read_limit = true;
            return Err(ReadError::Limit);
        }
        self.file_reads += 1;
        Ok(())
    }

    async fn read(&mut self, path: &str, elevated: bool) -> Result<Zeroizing<Vec<u8>>, ReadError> {
        self.count_read()?;
        let bytes = Zeroizing::new(self.remote.read_file(path, MAX_BYTES, elevated).await?);
        if bytes.len() > MAX_BYTES {
            return Err(ReadError::TooLarge);
        }
        Ok(bytes)
    }

    pub(super) async fn file(&mut self, path: &str) -> Result<Zeroizing<Vec<u8>>, ReadError> {
        validate_remote_path(path).map_err(|_| ReadError::InvalidPath)?;
        // Variables in Apache directives need Apache's expansion context.
        if path.contains("${") {
            return Err(ReadError::InvalidPath);
        }
        match self.read(path, false).await {
            Err(ReadError::Denied) if self.file_reads < MAX_READS && self.elevated().await => {
                self.read(path, true).await
            }
            result => result,
        }
    }

    async fn load_cert(&mut self, path: &str, now: i64) {
        if !self.certs.contains_key(path) {
            let result = match self.file(path).await {
                Ok(bytes) => {
                    if has_private_key(&bytes) {
                        self.embedded_keys
                            .insert(path.to_owned(), decode_key(&bytes));
                    }
                    view_bytes(&bytes, None, now)
                        .ok()
                        .map(|view| view.certificates)
                        .filter(|certs| {
                            !certs.is_empty() && certs.iter().all(|cert| !cert.parse_error)
                        })
                        .ok_or("SERVER_CERTS_INVALID_CERTIFICATE")
                }
                Err(error) => {
                    self.embedded_keys
                        .insert(path.to_owned(), Err(key_read_error(error)));
                    Err(error.code())
                }
            };
            self.certs.insert(path.to_owned(), result);
        }
    }

    async fn load_key(&mut self, path: &str) {
        if !self.keys.contains_key(path) {
            let result = match self.file(path).await {
                Ok(bytes) => decode_key(&bytes),
                Err(error) => Err(key_read_error(error)),
            };
            self.keys.insert(path.to_owned(), result);
        }
    }

    async fn scan_vhost(&mut self, vhost: &mut ScannedVhost, now: i64, warn_days: u16) {
        let tls = &vhost.tls;
        for path in tls
            .certificate_files
            .iter()
            .chain(&tls.certificate_chain_files)
        {
            self.load_cert(path, now).await;
        }
        for path in tls
            .certificate_key_files
            .iter()
            .take(tls.certificate_files.len())
        {
            self.load_key(path).await;
        }

        for path in tls_paths(tls) {
            if validate_remote_path(path).is_err() || path.contains("${") {
                warn_once(&mut vhost.warnings, ReadError::InvalidPath.code());
            }
        }
        let name = tls
            .server_name
            .as_deref()
            .unwrap_or(&vhost.reference.server_name);
        let names = std::iter::once(name).chain(
            tls.aliases
                .iter()
                .chain(&vhost.reference.aliases)
                .map(String::as_str),
        );
        vhost.san_covers_name = !tls.certificate_files.is_empty();
        for (index, path) in tls.certificate_files.iter().enumerate() {
            let leaf = self.leaf(path);
            if let Some(leaf) = leaf {
                let remaining = leaf.not_after.saturating_sub(now);
                vhost
                    .certificates
                    .push(CertificateSummary::new(path, leaf, remaining));
                let expiry = if remaining < 0 {
                    ExpiryState::Expired
                } else if remaining <= i64::from(warn_days) * 86400 {
                    ExpiryState::Warn
                } else {
                    ExpiryState::Ok
                };
                vhost.expiry_state = std::cmp::max(vhost.expiry_state.take(), Some(expiry));
                vhost.san_covers_name &= names
                    .clone()
                    .all(|name| leaf.sans.iter().any(|san| san_covers(san, name)));
            } else {
                vhost.san_covers_name = false;
                if let Err(code) = self.certs[path] {
                    vhost.certificate_error.get_or_insert(code);
                }
            }
            let key = match tls.certificate_key_files.get(index) {
                Some(path) => self.keys.get(path),
                None => self.embedded_keys.get(path),
            };
            vhost.keys.push(match key {
                Some(Ok(public)) => match leaf {
                    Some(cert) if same_public_key(public.as_bytes(), &cert.spki) => {
                        KeyStatus::Match
                    }
                    Some(_) => KeyStatus::Mismatch,
                    None => KeyStatus::Invalid,
                },
                Some(Err(status)) => *status,
                None => KeyStatus::Missing,
            });
        }
        vhost.chain = if tls.certificate_chain_files.is_empty() {
            match tls
                .certificate_files
                .first()
                .and_then(|path| self.certs[path].as_ref().ok())
            {
                Some(certs) if certs.len() > 1 => ChainStatus::Present {
                    count: certs.len() - 1,
                },
                Some(_) => self.ca_chain(tls, now).await,
                None => ChainStatus::Missing,
            }
        } else {
            match self.chain_certificates(&tls.certificate_chain_files) {
                Ok(certs) if !certs.is_empty() => ChainStatus::Present { count: certs.len() },
                Ok(_) => ChainStatus::Missing,
                Err(status) => status,
            }
        };
        vhost.key = vhost
            .keys
            .iter()
            .copied()
            .max()
            .unwrap_or(KeyStatus::Missing);
    }

    fn chain_certificates(&self, paths: &[String]) -> Result<Vec<&CertInfo>, ChainStatus> {
        let mut distinct = HashSet::new();
        let mut certificates = Vec::new();
        for path in paths.iter().filter(|path| distinct.insert(*path)) {
            match &self.certs[path] {
                Ok(certs) => certificates.extend(certs),
                Err("SERVER_CERTS_FILE_MISSING") => return Err(ChainStatus::Missing),
                Err("SERVER_CERTS_INVALID_CERTIFICATE" | "SERVER_CERTS_INVALID_PATH") => {
                    return Err(ChainStatus::Invalid);
                }
                Err(_) => return Err(ChainStatus::Unreadable),
            }
        }
        Ok(certificates)
    }

    async fn ca_chain(&mut self, tls: &VhostTls, now: i64) -> ChainStatus {
        for path in &tls.ca_certificate_files {
            self.load_cert(path, now).await;
        }
        let candidates: Vec<_> = tls
            .ca_certificate_files
            .iter()
            .filter_map(|path| self.certs[path].as_ref().ok())
            .flatten()
            .collect();
        let mut current = &self.certs[&tls.certificate_files[0]]
            .as_ref()
            .expect("loaded leaf")[0];
        let mut seen = HashSet::from([current.sha256.as_str()]);
        let mut count = 0;
        while count < 10 && current.self_signed == "no" {
            let Some(issuer) = candidates.iter().copied().find(|candidate| {
                candidate.subject_der == current.issuer_der
                    && current
                        .authority_key_id
                        .as_ref()
                        .zip(candidate.subject_key_id.as_ref())
                        .is_none_or(|(authority, subject)| authority == subject)
                    && !seen.contains(candidate.sha256.as_str())
            }) else {
                break;
            };
            seen.insert(issuer.sha256.as_str());
            current = issuer;
            count += 1;
        }
        if count == 0 {
            ChainStatus::Missing
        } else {
            ChainStatus::ViaCaFile { count }
        }
    }

    fn leaf(&self, path: &str) -> Option<&CertInfo> {
        self.certs[path].as_ref().ok()?.first()
    }

    async fn folders(
        &mut self,
        folder: &str,
        vhosts: &[ScannedVhost],
    ) -> Result<Vec<SchemeFolderEntry>, ReadError> {
        let (names, elevated) = match self.remote.list_dir(folder, false).await {
            Err(ReadError::Denied) if self.elevated().await => {
                (self.remote.list_dir(folder, true).await?, true)
            }
            result => (result?, false),
        };
        if names.len() > MAX_ENTRIES {
            return Err(ReadError::TooLarge);
        }
        let prefix = format!("{}/", folder.trim_end_matches('/'));
        let used: HashSet<_> = vhosts
            .iter()
            .flat_map(|vhost| tls_paths(&vhost.tls))
            .filter_map(|path| {
                path.strip_prefix(&prefix)?
                    .split_once('/')
                    .map(|(entry, _)| entry)
            })
            .collect();
        let normalized_folder = normalize_absolute_path(folder);
        let normalized_prefix = format!("{}/", normalized_folder.trim_end_matches('/'));
        let mut entries = Vec::with_capacity(names.len());
        let mut targets = Vec::with_capacity(names.len());
        for FolderItem { name, symlink } in names {
            let path = format!("{prefix}{name}");
            let target = if symlink && validate_remote_path(&path).is_ok() {
                self.link_target(&path, &normalized_prefix, elevated).await
            } else {
                None
            };
            targets.push(target);
            entries.push(SchemeFolderEntry {
                used: used.contains(name.as_str()),
                kind: parse_scheme_dir(&name)
                    .map_or(FolderKind::Other, |scheme| FolderKind::Scheme { scheme }),
                name,
                link_target: None,
            });
        }
        let by_name: HashMap<_, _> = entries
            .iter()
            .enumerate()
            .map(|(index, entry)| (entry.name.as_str(), index))
            .collect();
        let children: Vec<_> = targets
            .iter()
            .map(|target| {
                let child = direct_child(target.as_deref()?, &normalized_prefix)?;
                by_name.get(child).copied()
            })
            .collect();

        // Follow only links between listed siblings. This detects cycles without resolving remote paths.
        'targets: for (index, target) in targets.into_iter().enumerate() {
            let Some(target) = target else { continue };
            let mut visited = HashSet::from([index]);
            let mut next = children[index];
            while let Some(child) = next {
                if !visited.insert(child) {
                    continue 'targets;
                }
                next = children[child];
            }
            if entries[index].used {
                for child in visited {
                    entries[child].used = true;
                }
            }
            entries[index].link_target = Some(
                direct_child(&target, &normalized_prefix)
                    .map(str::to_owned)
                    .unwrap_or(target),
            );
        }
        entries.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        Ok(entries)
    }

    async fn nested_listing(
        &mut self,
        path: &str,
        mut elevated: bool,
    ) -> Result<(Vec<FolderItem>, bool), ReadError> {
        validate_remote_path(path).map_err(|_| ReadError::InvalidPath)?;
        self.count_read()?;
        if elevated && !self.elevated().await {
            return Err(ReadError::Denied);
        }
        let result = match self.remote.list_dir(path, elevated).await {
            Err(ReadError::Denied) if !elevated => {
                if self.file_reads >= MAX_READS {
                    self.count_read()?;
                }
                if !self.elevated().await {
                    return Err(ReadError::Denied);
                }
                self.count_read()?;
                elevated = true;
                self.remote.list_dir(path, true).await
            }
            result => result,
        }?;
        if result.len() > MAX_ENTRIES {
            return Err(ReadError::TooLarge);
        }
        Ok((result, elevated))
    }

    async fn parts_root<'a>(
        &mut self,
        root: Option<&'a str>,
        missing: &'static str,
        unreadable: &'static str,
        warnings: &mut Vec<&'static str>,
    ) -> Option<(&'a str, bool)> {
        let path = root?;
        match self.nested_listing(path, false).await {
            Ok((_, elevated)) => Some((path, elevated)),
            Err(error) => {
                match error {
                    ReadError::NotFound => warn_once(warnings, missing),
                    ReadError::Limit => {}
                    _ => {
                        warn_once(warnings, unreadable);
                        if error == ReadError::TooLarge {
                            warn_once(warnings, error.code());
                        }
                    }
                }
                None
            }
        }
    }

    async fn domain_parts(
        &mut self,
        root: Option<(&str, bool)>,
        domain: &str,
        unreadable: &'static str,
        warnings: &mut Vec<&'static str>,
    ) -> Option<HashSet<String>> {
        let (root, elevated) = root?;
        let path = child_path(root, domain);
        match self.nested_listing(&path, elevated).await {
            Ok((entries, _)) => Some(entries.into_iter().map(|entry| entry.name).collect()),
            // No folder for this domain: every period lacks its key or request.
            Err(ReadError::NotFound) => Some(HashSet::new()),
            Err(error) => {
                warn_once(warnings, unreadable);
                if error == ReadError::TooLarge {
                    warn_once(warnings, error.code());
                }
                None
            }
        }
    }

    async fn domains(
        &mut self,
        root: &str,
        config: &ServerConfig,
        vhosts: &[ScannedVhost],
        warnings: &mut Vec<&'static str>,
    ) -> Result<Vec<SchemeDomainEntry>, ReadError> {
        const KEY_UNREADABLE: &str = "SERVER_CERTS_KEY_FOLDER_UNREADABLE";
        const CSR_UNREADABLE: &str = "SERVER_CERTS_CSR_FOLDER_UNREADABLE";
        let (mut entries, elevated) = self.nested_listing(root, false).await?;
        let keys_root = self
            .parts_root(
                config.key_folder.as_deref(),
                "SERVER_CERTS_KEY_FOLDER_MISSING",
                KEY_UNREADABLE,
                warnings,
            )
            .await;
        let csrs_root = self
            .parts_root(
                config.csr_folder.as_deref(),
                "SERVER_CERTS_CSR_FOLDER_MISSING",
                CSR_UNREADABLE,
                warnings,
            )
            .await;
        entries.sort_unstable_by(|a, b| a.name.cmp(&b.name));

        let prefix = child_path(&normalize_absolute_path(root), "");
        let key_prefix = config
            .key_folder
            .as_deref()
            .map(|root| child_path(&normalize_absolute_path(root), ""));
        let mut used = HashSet::new();
        for vhost in vhosts {
            let tls = &vhost.tls;
            used.extend(
                tls_paths(tls)
                    .chain(&tls.ca_certificate_files)
                    .filter_map(|path| used_period(path, &prefix)),
            );
            if let Some(prefix) = &key_prefix {
                used.extend(
                    tls.certificate_key_files
                        .iter()
                        .filter_map(|path| used_period(path, prefix)),
                );
            }
        }

        let used_domains: HashSet<_> = used
            .iter()
            .filter_map(|entry| entry.split_once('/').map(|(domain, _)| domain))
            .collect();
        let mut domains = Vec::with_capacity(entries.len());
        for entry in entries {
            let mut domain = SchemeDomainEntry {
                used: used_domains.contains(entry.name.as_str()),
                name: entry.name,
                listed: false,
                periods: Vec::new(),
                other: Vec::new(),
            };
            match self
                .nested_listing(&child_path(root, &domain.name), elevated)
                .await
            {
                Ok((children, _)) => {
                    domain.listed = true;
                    for child in children {
                        let name = child.name;
                        if let Some(range) = parse_period(&name) {
                            let used = used.contains(&format!("{}/{name}", domain.name));
                            domain.periods.push(SchemePeriodEntry {
                                name,
                                range,
                                used,
                                key: PartStatus::Unknown,
                                csr: PartStatus::Unknown,
                            });
                        } else {
                            domain.other.push(name);
                        }
                    }
                    domain.periods.sort_unstable_by(|a, b| {
                        b.range
                            .to
                            .cmp(&a.range.to)
                            .then_with(|| a.name.cmp(&b.name))
                    });
                    domain.other.sort_unstable();
                    if !domain.periods.is_empty() {
                        let keys = self
                            .domain_parts(keys_root, &domain.name, KEY_UNREADABLE, warnings)
                            .await;
                        let csrs = self
                            .domain_parts(csrs_root, &domain.name, CSR_UNREADABLE, warnings)
                            .await;
                        for period in &mut domain.periods {
                            period.key = PartStatus::from_listing(keys.as_ref(), &period.name);
                            period.csr = PartStatus::from_listing(csrs.as_ref(), &period.name);
                        }
                    }
                }
                Err(ReadError::TooLarge) => warn_once(warnings, ReadError::TooLarge.code()),
                Err(_) => {}
            }
            domains.push(domain);
        }
        Ok(domains)
    }

    async fn link_target(&mut self, path: &str, prefix: &str, elevated: bool) -> Option<String> {
        let target = self.read_link(path, elevated).await.ok()?;
        if !valid_remote_path_text(&target) {
            return None;
        }
        // Resolve the link text lexically without following further symlinks.
        let absolute = if target.starts_with('/') {
            target
        } else {
            format!("{prefix}{target}")
        };
        validate_remote_path(&normalize_absolute_path(&absolute)).ok()
    }

    pub(super) async fn read_link(
        &mut self,
        path: &str,
        elevated: bool,
    ) -> Result<String, ReadError> {
        self.count_read()?;
        // Re-establishes the elevated SFTP session if a transport error dropped it.
        if elevated && !self.elevated().await {
            return Err(ReadError::Denied);
        }
        match self.remote.read_link(path, elevated).await {
            Err(ReadError::Denied) if !elevated => {
                if self.file_reads >= MAX_READS {
                    self.hit_read_limit = true;
                    return Err(ReadError::Limit);
                }
                if !self.elevated().await {
                    return Err(ReadError::Denied);
                }
                self.count_read()?;
                self.remote.read_link(path, true).await
            }
            result => result,
        }
    }
}

pub(super) fn child_path(parent: &str, child: &str) -> String {
    format!("{}/{child}", parent.trim_end_matches('/'))
}

fn used_period(path: &str, prefix: &str) -> Option<String> {
    if path.contains("${") || validate_remote_path(path).is_err() {
        return None;
    }
    let path = normalize_absolute_path(path);
    let relative = path.strip_prefix(prefix)?;
    let (domain, rest) = relative.split_once('/')?;
    let (period, _) = rest.split_once('/')?;
    Some(format!("{domain}/{period}"))
}

pub(super) fn normalize_absolute_path(path: &str) -> String {
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    format!("/{}", parts.join("/"))
}

fn direct_child<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    path.strip_prefix(prefix)
        .filter(|child| !child.is_empty() && !child.contains('/'))
}

fn tls_paths(tls: &VhostTls) -> impl Iterator<Item = &String> {
    tls.certificate_files
        .iter()
        .chain(&tls.certificate_key_files)
        .chain(&tls.certificate_chain_files)
}

pub(super) fn warn_once(warnings: &mut Vec<&'static str>, code: &'static str) {
    if !warnings.contains(&code) {
        warnings.push(code);
    }
}

fn key_read_error(error: ReadError) -> KeyStatus {
    match error {
        ReadError::NotFound => KeyStatus::Missing,
        ReadError::InvalidPath | ReadError::TooLarge => KeyStatus::Invalid,
        error => KeyStatus::NotReadable {
            sudo_needed: error == ReadError::Denied,
        },
    }
}

fn has_private_key(bytes: &[u8]) -> bool {
    bytes.split(|&byte| byte == b'\n').any(|line| {
        line.strip_suffix(b"\r")
            .unwrap_or(line)
            .strip_prefix(b"-----BEGIN ")
            .is_some_and(|label| label.ends_with(b"PRIVATE KEY-----"))
    })
}

fn decode_key(bytes: &[u8]) -> Result<Document, KeyStatus> {
    match keys::decode(bytes, None) {
        Ok((_, info)) => Document::from_pem(&info.public_key_pem)
            .map(|(_, document)| document)
            .map_err(|_| KeyStatus::Invalid),
        Err(error) => Err(match code_of(&error) {
            Some("CERT_KEY_PASSPHRASE_REQUIRED" | "CERT_KEY_LEGACY_ENCRYPTED") => {
                KeyStatus::Encrypted
            }
            _ => KeyStatus::Invalid,
        }),
    }
}

fn apache_hostname(name: &str) -> &str {
    let name = name.split_once("://").map_or(name, |(_, host)| host);
    if let Some((ip, _)) = name.strip_prefix('[').and_then(|host| host.split_once(']')) {
        return ip;
    }
    if let Some((host, port)) = name.split_once(':')
        && port.parse::<u16>().is_ok()
    {
        return host;
    }
    name
}

pub(super) fn san_covers(san: &str, name: &str) -> bool {
    let name = apache_hostname(name);
    if let Ok(ip) = name.parse::<IpAddr>() {
        return san.strip_prefix("IP:").and_then(|san| san.parse().ok()) == Some(ip);
    }
    let Some(san) = san.strip_prefix("DNS:") else {
        return false;
    };
    if name.contains(['*', '?'])
        && !name
            .trim_end_matches('.')
            .eq_ignore_ascii_case(san.trim_end_matches('.'))
    {
        return false;
    }
    crate::certs::fetch::dns_matches(san, name)
}

fn dump_detail(output: &ExecOutput) -> Option<String> {
    let stderr = String::from_utf8_lossy(&output.stderr);
    // The Apache command redirects stderr to stdout so the dump parser sees both streams.
    let text = if stderr.trim().is_empty() {
        String::from_utf8_lossy(&output.stdout)
    } else {
        stderr
    };
    let text = text.trim();
    (!text.is_empty()).then(|| escape_ui_multiline(text).chars().take(8192).collect())
}

fn install_dump_error(detail: Option<String>) -> String {
    let error = ui_err(INSTALL_DUMP_UNAVAILABLE);
    match detail {
        Some(detail) => error.detail(detail).into(),
        None => error.into(),
    }
}

fn has_vhosts(output: &ExecOutput) -> bool {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .any(|line| line.trim() == "VirtualHost configuration:")
}

impl<'a, R: Remote> Discovery<'a, R> {
    pub(super) fn new(
        remote: &'a mut R,
        get_password: &'a PasswordSource<'a>,
        sudo_status: &'a mut SudoStatus,
    ) -> Self {
        Self {
            remote,
            sudo_status,
            get_password,
            sftp_failed: false,
            file_reads: 0,
            hit_read_limit: false,
            certs: HashMap::new(),
            keys: HashMap::new(),
            embedded_keys: HashMap::new(),
        }
    }

    async fn apache_dump(&mut self) -> Result<ApacheDump, String> {
        let mut output = self.remote.exec(DUMP).await?;
        if !self.sudo_status.blocks_elevation() && output.exit != Some(127) && !has_vhosts(&output)
        {
            match self.remote.elevated_dump(DUMP, self.get_password).await {
                Ok((status, elevated)) => {
                    self.record_sudo(status);
                    output = elevated;
                }
                Err(status) => self.record_sudo(status),
            }
        }
        let apache_found = output.exit != Some(127);
        let status = if !apache_found {
            ScanStatus::ApacheNotFound
        } else if !has_vhosts(&output) {
            ScanStatus::DumpUnavailable
        } else {
            ScanStatus::Ok
        };
        let mut warnings = Vec::new();
        if matches!(status, ScanStatus::DumpUnavailable) {
            warnings.push("SERVER_CERTS_DUMP_UNAVAILABLE");
        }
        if apache_found && output.exit.is_some_and(|code| code != 0) {
            warnings.push("SERVER_CERTS_DUMP_FAILED");
        }
        let dump = if apache_found {
            parse_vhosts_dump(&String::from_utf8_lossy(&output.stdout))
                .map_err(|e| error(e.code()))?
        } else {
            Default::default()
        };
        let detail =
            (!matches!(status, ScanStatus::Ok) || !warnings.is_empty() || dump.skipped != 0)
                .then(|| dump_detail(&output))
                .flatten();
        Ok(ApacheDump {
            status,
            dump,
            warnings,
            detail,
        })
    }

    pub(super) fn into_connection(self) -> (&'a mut R, &'a mut SudoStatus) {
        (self.remote, self.sudo_status)
    }

    pub(super) async fn install_vhosts(&mut self) -> Result<VhostDump, String> {
        let ApacheDump {
            status,
            dump,
            warnings,
            detail,
        } = self.apache_dump().await?;
        if !matches!(status, ScanStatus::Ok) || !warnings.is_empty() || dump.skipped != 0 {
            return Err(install_dump_error(detail));
        }
        Ok(dump)
    }

    pub(super) async fn install_includes(&mut self) -> Result<Vec<String>, String> {
        let action = DUMP.replace("-S 2>&1", "-t -D DUMP_INCLUDES 2>&1");
        let output = if self.sudo_status.blocks_elevation() {
            if *self.sudo_status != SudoStatus::Off {
                return Err(error(self.sudo_status.error_code()));
            }
            self.remote.exec(&action).await?
        } else {
            match self.remote.elevated_dump(&action, self.get_password).await {
                Ok((status, output)) => {
                    self.record_sudo(status);
                    output
                }
                Err(status) => {
                    self.record_sudo(status);
                    return Err(error(status.error_code()));
                }
            }
        };
        let unavailable = || install_dump_error(dump_detail(&output));
        if output.exit != Some(0) {
            return Err(unavailable());
        }
        let text = std::str::from_utf8(&output.stdout).map_err(|_| unavailable())?;
        let (_, lines) = text
            .split_once("Included configuration files:\n")
            .ok_or_else(unavailable)?;
        let mut files = Vec::new();
        for line in lines.lines().filter(|line| *line != "Syntax OK") {
            let (location, path) = line.trim_start().split_once(") ").ok_or_else(unavailable)?;
            let location = location.strip_prefix('(').ok_or_else(unavailable)?;
            if location != "*" && location.parse::<usize>().is_err() {
                return Err(unavailable());
            }
            files.push(validate_remote_path(path).map_err(|_| unavailable())?);
            if files.len() > MAX_ENTRIES {
                return Err(unavailable());
            }
        }
        if files.is_empty() {
            return Err(unavailable());
        }
        Ok(files)
    }

    pub(super) async fn renewal_vhosts(&mut self) -> Result<Vec<VhostTls>, String> {
        let dump = self.apache_dump().await?.dump;
        Ok(self
            .vhost_blocks(
                dump.vhosts,
                Some(dump.server_root.as_deref().unwrap_or_default()),
            )
            .await
            .into_iter()
            .map(|vhost| vhost.tls)
            .collect())
    }

    async fn vhost_blocks(
        &mut self,
        references: Vec<VhostRef>,
        server_root: Option<&str>,
    ) -> Vec<ScannedVhost> {
        let mut groups = Vec::<Vec<usize>>::new();
        let mut config_indices = HashMap::new();
        let mut vhosts: Vec<_> = references
            .into_iter()
            .enumerate()
            .map(|(index, reference)| {
                let group = *config_indices
                    .entry(reference.file.clone())
                    .or_insert_with(|| {
                        groups.push(Vec::new());
                        groups.len() - 1
                    });
                groups[group].push(index);
                ScannedVhost {
                    reference,
                    tls: VhostTls::default(),
                    certificates: Vec::new(),
                    certificate_error: None,
                    chain: ChainStatus::Missing,
                    key: KeyStatus::Missing,
                    keys: Vec::new(),
                    san_covers_name: false,
                    expiry_state: None,
                    warnings: Vec::new(),
                }
            })
            .collect();
        for indices in groups {
            let path = &vhosts[indices[0]].reference.file;
            let bytes = self.file(path).await;
            for index in indices {
                tokio::task::yield_now().await;
                let vhost = &mut vhosts[index];
                match &bytes {
                    Ok(bytes) => match parse_vhost_block(
                        &String::from_utf8_lossy(bytes),
                        vhost.reference.line,
                        server_root,
                    ) {
                        Ok(tls) => vhost.tls = tls,
                        Err(error) => vhost.warnings.push(error.code()),
                    },
                    Err(error) => {
                        vhost.warnings.push(error.code());
                        vhost.certificate_error = Some(error.code());
                        vhost.chain = ChainStatus::Unreadable;
                        vhost.key = KeyStatus::NotReadable {
                            sudo_needed: *error == ReadError::Denied,
                        };
                    }
                }
            }
        }
        vhosts
    }
}

pub(super) async fn discover<'a>(
    remote: &'a mut impl RemoteWrite,
    config: &ServerConfig,
    now: i64,
    get_password: &'a PasswordSource<'a>,
    sudo_status: &'a mut SudoStatus,
) -> Result<ServerScan, String> {
    let mut discovery = Discovery::new(remote, get_password, sudo_status);
    let ApacheDump {
        status,
        dump,
        mut warnings,
        detail: dump_detail,
    } = discovery.apache_dump().await?;
    let apache_found = !matches!(status, ScanStatus::ApacheNotFound);
    // The scan resolves relative directives against Apache's ServerRoot.
    let mut vhosts = discovery
        .vhost_blocks(
            dump.vhosts,
            Some(dump.server_root.as_deref().unwrap_or_default()),
        )
        .await;
    for vhost in &mut vhosts {
        tokio::task::yield_now().await;
        if vhost.certificate_error.is_none() {
            discovery.scan_vhost(vhost, now, config.warn_days).await;
        }
    }
    let mut folders = Vec::new();
    let mut domains = Vec::new();
    if let Some(folder) = &config.scheme_folder {
        let result = match config.layout {
            StoreLayout::Flat => discovery
                .folders(folder, &vhosts)
                .await
                .map(|entries| folders = entries),
            StoreLayout::Nested => discovery
                .domains(folder, config, &vhosts, &mut warnings)
                .await
                .map(|entries| domains = entries),
        };
        if let Err(error) = result {
            warn_once(&mut warnings, error.code());
        }
        let mut lookup = PreparedLookup::default();
        for vhost in &mut vhosts {
            let tls = &vhost.tls;
            for summary in &mut vhost.certificates {
                let key = tls
                    .certificate_files
                    .iter()
                    .position(|path| path == &summary.path)
                    .and_then(|index| tls.certificate_key_files.get(index))
                    .map(String::as_str);
                match discovery
                    .prepared_periods(&mut lookup, config, &summary.path, key)
                    .await
                {
                    Ok(prepared) => {
                        summary.prepared_periods = prepared.periods;
                        if prepared.had_error {
                            warn_once(&mut vhost.warnings, PREPARED_UNREADABLE);
                        }
                    }
                    // The scan reports the read limit once.
                    Err(ReadError::Limit) => {}
                    Err(_) => warn_once(&mut vhost.warnings, PREPARED_UNREADABLE),
                }
            }
        }
    }
    if discovery.hit_read_limit {
        warn_once(&mut warnings, ReadError::Limit.code());
    }
    Ok(ServerScan {
        server_id: config.id.clone(),
        scanned_at: now,
        status,
        apache_found,
        server_root: dump.server_root,
        sudo_status: *discovery.sudo_status,
        vhosts,
        folders,
        domains,
        warnings,
        dump_detail,
        skipped: dump.skipped,
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreSuggestion {
    status: ScanStatus,
    sudo_status: SudoStatus,
    #[serde(flatten)]
    inference: Inference,
    csr_folder: Option<String>,
    warnings: Vec<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dump_detail: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
enum SuggestedLayout {
    Nested,
    Flat,
    None,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
enum NoStoreReason {
    NoTlsVhosts,
    NoPattern,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Inference {
    layout: SuggestedLayout,
    scheme_folder: Option<String>,
    key_folder: Option<String>,
    matched: usize,
    total: usize,
    reason: Option<NoStoreReason>,
}

fn parent_and_name(path: &str) -> Option<(&str, &str)> {
    let (parent, name) = path.rsplit_once('/')?;
    Some((if parent.is_empty() { "/" } else { parent }, name))
}

fn store_candidate(path: &str) -> Option<(SuggestedLayout, String)> {
    validate_remote_path(path).ok()?;
    if path.contains("${") {
        return None;
    }
    let path = normalize_absolute_path(path);
    let (folder, _) = parent_and_name(&path)?;
    let (parent, name) = parent_and_name(folder)?;
    let (layout, root) = if parse_period(name).is_some() && parent != "/" {
        (SuggestedLayout::Nested, parent_and_name(parent)?.0)
    } else if parse_scheme_dir(name).is_some() {
        (SuggestedLayout::Flat, parent)
    } else {
        return None;
    };
    if root == "/" {
        return None;
    }
    Some((layout, validate_remote_path(root).ok()?.to_owned()))
}

pub(super) fn infer_store(tls: &[VhostTls]) -> Inference {
    let mut total = 0;
    let mut votes: HashMap<_, Vec<_>> = HashMap::new();
    for vhost in tls
        .iter()
        .filter(|vhost| !vhost.certificate_files.is_empty())
    {
        total += 1;
        let candidates: HashSet<_> = vhost
            .certificate_files
            .iter()
            .filter_map(|path| store_candidate(path))
            .collect();
        for candidate in candidates {
            votes.entry(candidate).or_default().push(vhost);
        }
    }
    let Some(((layout, root), vhosts)) = votes
        .into_iter()
        .min_by(|(a, av), (b, bv)| (Reverse(av.len()), a).cmp(&(Reverse(bv.len()), b)))
    else {
        return Inference {
            layout: SuggestedLayout::None,
            scheme_folder: None,
            key_folder: None,
            matched: 0,
            total,
            reason: Some(if total == 0 {
                NoStoreReason::NoTlsVhosts
            } else {
                NoStoreReason::NoPattern
            }),
        };
    };
    let key_folder = if layout == SuggestedLayout::Nested {
        let mut keys = HashMap::new();
        for vhost in &vhosts {
            let roots: HashSet<_> = vhost
                .certificate_key_files
                .iter()
                .filter_map(|path| match store_candidate(path) {
                    Some((SuggestedLayout::Nested, root)) => Some(root),
                    _ => None,
                })
                .collect();
            for root in roots {
                *keys.entry(root).or_insert(0) += 1;
            }
        }
        keys.into_iter()
            .min_by(|(a, av), (b, bv)| (Reverse(av), a).cmp(&(Reverse(bv), b)))
            .map(|(root, _)| root)
    } else {
        None
    };
    Inference {
        layout,
        scheme_folder: Some(root),
        key_folder,
        matched: vhosts.len(),
        total,
        reason: None,
    }
}

fn csr_candidates(root: &str) -> impl Iterator<Item = String> {
    let (parent, name) = parent_and_name(root).expect("absolute store root");
    let patterns: &[_] = if name.contains("crt") {
        &["crt"]
    } else {
        &["certs", "cert"]
    };
    let mut seen = HashSet::new();
    patterns.iter().filter_map(move |pattern| {
        let candidate = child_path(parent, &name.replace(pattern, "csr"));
        (candidate != root
            && validate_remote_path(&candidate).is_ok()
            && seen.insert(candidate.clone()))
        .then_some(candidate)
    })
}

pub(super) async fn detect_store<'a>(
    remote: &'a mut impl Remote,
    _config: &ServerConfig,
    get_password: &'a PasswordSource<'a>,
    sudo_status: &'a mut SudoStatus,
) -> Result<StoreSuggestion, String> {
    let mut discovery = Discovery::new(remote, get_password, sudo_status);
    let ApacheDump {
        status,
        dump,
        mut warnings,
        detail: dump_detail,
    } = discovery.apache_dump().await?;
    let mut tls = Vec::new();
    if matches!(status, ScanStatus::Ok) {
        // Evaluate absolute directives as written, without assuming a root for relative paths.
        for vhost in discovery.vhost_blocks(dump.vhosts, None).await {
            for code in vhost.warnings {
                warn_once(&mut warnings, code);
            }
            tls.push(vhost.tls);
        }
    }
    let mut inference = infer_store(&tls);
    if !matches!(status, ScanStatus::Ok) {
        inference.reason = None;
    }
    let mut csr_folder = None;
    if inference.layout == SuggestedLayout::Nested
        && let Some(root) = &inference.scheme_folder
    {
        for candidate in csr_candidates(root) {
            match discovery.nested_listing(&candidate, false).await {
                Ok(_) | Err(ReadError::Denied) => {
                    csr_folder = Some(candidate);
                    break;
                }
                Err(ReadError::NotFound) => {}
                Err(error) => warn_once(&mut warnings, error.code()),
            }
        }
    }
    if discovery.hit_read_limit {
        warn_once(&mut warnings, ReadError::Limit.code());
    }
    Ok(StoreSuggestion {
        status,
        sudo_status: *discovery.sudo_status,
        inference,
        csr_folder,
        warnings,
        dump_detail,
    })
}
