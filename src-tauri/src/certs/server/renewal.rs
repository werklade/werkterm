pub(super) mod install;
pub(super) mod prepare;
pub(super) mod prepared;

use super::{
    ServerConfig, StoreLayout, SudoStatus,
    discovery::{Discovery, ReadError, child_path, warn_once},
    error,
    exec::PasswordSource,
    parse::{
        DateOrder, SchemeMonth, format_period, parse_period, parse_scheme_dir, valid_path_segment,
        valid_remote_path_text,
    },
    write::{
        FileEntry, FileKind, FileMeta, PERMISSION_BITS, RemoteWrite, WriteError,
        check_parents_with_planned, validate_inspect_path, validate_write_path, write_login_uid,
    },
};
use crate::certs::{
    csr::{MAX_NAMES, dns_valid},
    view::{SubjectOrg, escape_ui, format_sans, parse_certificate, view_store_with_der},
};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::HashSet;
use time::{Date, Duration, OffsetDateTime};
use x509_parser::prelude::X509Name;

const PERIOD_EXISTS: &str = "SERVER_CERTS_RENEWAL_PERIOD_EXISTS";
const INVALID_PERIOD: &str = "SERVER_CERTS_RENEWAL_INVALID_PERIOD";
const CHANGED: &str = "SERVER_CERTS_RENEWAL_CHANGED";
const PREVIOUS_UNRESOLVED: &str = "SERVER_CERTS_RENEWAL_PREVIOUS_UNRESOLVED";
const KEY_TYPE_CHANGED: &str = "SERVER_CERTS_RENEWAL_KEY_TYPE_CHANGED";
const NAMES_DROPPED: &str = "SERVER_CERTS_RENEWAL_NAMES_DROPPED";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenewalTarget {
    certificate_path: String,
    fingerprint_sha256: String,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub struct RenewalMonths {
    from: SchemeMonth,
    to: SchemeMonth,
}

impl RenewalMonths {
    fn validate(self) -> Result<Self, String> {
        let valid = |(year, month)| (1970..=9999).contains(&year) && (1..=12).contains(&month);
        if valid(self.from) && valid(self.to) && self.from <= self.to {
            Ok(self)
        } else {
            Err(error(INVALID_PERIOD))
        }
    }
}

fn default_period(date: Date) -> RenewalMonths {
    let days = if date < Date::from_calendar_date(2027, time::Month::March, 15).unwrap() {
        200
    } else if date < Date::from_calendar_date(2029, time::Month::March, 15).unwrap() {
        100
    } else {
        47
    };
    let end = date.saturating_add(Duration::days(days));
    RenewalMonths {
        from: (date.year() as u16, date.month().into()),
        to: (end.year() as u16, end.month().into()),
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Period {
    name: String,
    from: SchemeMonth,
    to: SchemeMonth,
    order: DateOrder,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
enum Layout {
    None,
    Nested,
    Flat,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum SuggestedKey {
    Rsa { bits: usize },
    Ec { curve: String },
}

/// Short public key descriptor shared by the scan and the renewal plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(super) enum PublicKeyInfo {
    Rsa { bits: usize },
    Ec { curve: String },
    Ed25519,
    Unknown,
}

impl PublicKeyInfo {
    /// Maps the description produced by `view::public_key` ("RSA 3072", "ECDSA P-256", ...).
    pub(super) fn from_description(description: &str) -> Self {
        if let Some(curve) = description.strip_prefix("ECDSA ") {
            Self::Ec {
                curve: curve.to_owned(),
            }
        } else if let Some(bits) = description
            .strip_prefix("RSA ")
            .and_then(|bits| bits.parse::<usize>().ok())
        {
            Self::Rsa { bits }
        } else if description == "Ed25519" {
            Self::Ed25519
        } else {
            Self::Unknown
        }
    }
}

#[derive(Serialize)]
struct PreviousFiles {
    certificate: String,
    key: Option<String>,
    chain: Option<String>,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
enum EntryKind {
    Dir,
    File,
}

#[derive(Serialize)]
struct CreateEntry {
    kind: EntryKind,
    path: String,
    mode: u32,
    uid: Option<u32>,
    gid: Option<u32>,
}

impl CreateEntry {
    fn new(kind: EntryKind, path: String, mode: u32, previous: Option<FileMeta>) -> Self {
        Self {
            path,
            mode: mode
                & match kind {
                    EntryKind::Dir => 0o0755,
                    EntryKind::File => 0o0644,
                },
            kind,
            uid: previous.and_then(|meta| meta.uid),
            gid: previous.and_then(|meta| meta.gid),
        }
    }

    fn dir(path: String, fallback: u32, previous: Option<FileMeta>) -> Self {
        Self::new(EntryKind::Dir, path, mode(previous, fallback), previous)
    }
}

fn mode(previous: Option<FileMeta>, fallback: u32) -> u32 {
    previous.map_or(fallback, |meta| meta.mode & PERMISSION_BITS)
}

#[derive(Default, Serialize)]
struct Openssl {
    available: bool,
    path: Option<&'static str>,
    version: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenewalPlan {
    layout: Layout,
    domain_folder: Option<String>,
    previous_period: Option<String>,
    period: Period,
    names: Vec<String>,
    order_options: Vec<String>,
    dropped_names: Vec<String>,
    subject_org: SubjectOrg,
    public_key: String,
    suggested_key: SuggestedKey,
    key_path: Option<String>,
    csr_path: Option<String>,
    cert_folder: Option<String>,
    previous_files: PreviousFiles,
    create: Vec<CreateEntry>,
    openssl: Openssl,
    sudo_status: SudoStatus,
    warnings: Vec<&'static str>,
    #[serde(skip)]
    login_uid: Option<u32>,
}

fn read_error(err: ReadError) -> String {
    error(err.code())
}

fn segment(name: &str) -> Result<(), String> {
    valid_path_segment(name)
        .then_some(())
        .ok_or_else(|| read_error(ReadError::InvalidPath))
}

fn checked_child(parent: &str, name: &str) -> Result<String, String> {
    segment(name)?;
    let path = child_path(parent, name);
    validate_write_path(&path).map_err(read_error)?;
    Ok(path)
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or(
        "/",
        |(parent, _)| {
            if parent.is_empty() { "/" } else { parent }
        },
    )
}

fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or_default()
}

#[derive(Default)]
struct CertificateNames {
    names: Vec<String>,
    order_options: Vec<String>,
    dropped_names: Vec<String>,
}

fn certificate_names(
    sans: impl IntoIterator<Item = String>,
    subject: Option<&X509Name<'_>>,
) -> CertificateNames {
    let mut result = CertificateNames::default();
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();
    let mut add_dns = |value: &str| {
        let value = value.to_ascii_lowercase();
        if value.parse::<std::net::IpAddr>().is_ok() || !dns_valid(&value, true) {
            return Some(value);
        }
        if seen.insert(value.clone()) {
            candidates.push(value);
        }
        None
    };
    let mut has_dns = false;
    for san in sans {
        if let Some(value) = san.strip_prefix("DNS:") {
            has_dns = true;
            result.dropped_names.extend(add_dns(value));
        } else if let Some(ip) = san.strip_prefix("IP:") {
            result.dropped_names.push(ip.to_owned());
        }
    }
    let cn = subject
        .and_then(|subject| subject.iter_common_name().find_map(|cn| cn.as_str().ok()))
        .map(escape_ui);
    if !has_dns && let Some(cn) = &cn {
        result.dropped_names.extend(add_dns(cn));
    }
    if let Some(cn) = &cn
        && let Some(index) = candidates
            .iter()
            .position(|name| name.eq_ignore_ascii_case(cn))
    {
        candidates[..=index].rotate_right(1);
    }
    result
        .dropped_names
        .extend(candidates.drain(MAX_NAMES.min(candidates.len())..));
    if let Some(primary) = candidates.first() {
        let www = format!("www.{primary}");
        if let Some(index) = candidates.iter().skip(1).position(|name| name == &www) {
            result.order_options.push(candidates.remove(index + 1));
        }
    }
    result.names = candidates;
    result
}

fn describe_key(public_key: String, warnings: &mut Vec<&'static str>) -> (String, SuggestedKey) {
    match PublicKeyInfo::from_description(&public_key) {
        PublicKeyInfo::Ec { curve } => (format!("EC {curve}"), SuggestedKey::Ec { curve }),
        PublicKeyInfo::Rsa { bits } => (
            public_key,
            SuggestedKey::Rsa {
                bits: bits.max(3072),
            },
        ),
        PublicKeyInfo::Ed25519 | PublicKeyInfo::Unknown => {
            warn_once(warnings, KEY_TYPE_CHANGED);
            (public_key, SuggestedKey::Rsa { bits: 3072 })
        }
    }
}

const OPENSSL_PATHS: [&str; 3] = ["/usr/bin/openssl", "/bin/openssl", "/usr/local/bin/openssl"];

async fn openssl(remote: &mut impl RemoteWrite) -> Openssl {
    if let Ok(output) = remote.exec("command -v openssl").await
        && output.exit == Some(0)
        && let Ok(stdout) = std::str::from_utf8(&output.stdout)
        && let Some(path) = OPENSSL_PATHS
            .into_iter()
            .find(|path| *path == stdout.trim_end_matches(['\r', '\n']))
        && let Ok(output) = remote.exec(&format!("{path} version")).await
        && output.exit == Some(0)
        && let Some(line) = String::from_utf8_lossy(&output.stdout).lines().next()
        && !line.trim().is_empty()
    {
        return Openssl {
            available: true,
            path: Some(path),
            version: Some(escape_ui(line).chars().take(200).collect()),
        };
    }
    Openssl::default()
}

impl<R: RemoteWrite> Discovery<'_, R> {
    async fn inspect(&mut self, path: &str) -> Result<Option<FileMeta>, String> {
        self.inspect_path(path, false).await
    }

    async fn inspect_path(
        &mut self,
        path: &str,
        count_reads: bool,
    ) -> Result<Option<FileMeta>, String> {
        validate_inspect_path(path).map_err(read_error)?;
        if count_reads {
            self.count_read().map_err(read_error)?;
        }
        let result = match self.remote.lstat(path, false).await {
            Err(ReadError::Denied) => {
                if count_reads {
                    self.retry_budget().map_err(read_error)?;
                }
                if !self.elevated().await {
                    return Err(read_error(ReadError::Denied));
                }
                if count_reads {
                    self.count_read().map_err(read_error)?;
                }
                self.remote.lstat(path, true).await
            }
            result => result,
        };
        match result {
            Ok(meta) => Ok(Some(meta)),
            Err(ReadError::NotFound) => Ok(None),
            Err(err) => Err(read_error(err)),
        }
    }

    async fn files(&mut self, path: &str) -> Result<Vec<FileEntry>, String> {
        validate_inspect_path(path).map_err(read_error)?;
        match self.remote.list_files(path, false).await {
            Err(ReadError::Denied) if self.elevated().await => {
                self.remote.list_files(path, true).await
            }
            result => result,
        }
        .map_err(read_error)
    }

    async fn alias_parents_are_dirs(&mut self, path: &str) -> Result<bool, String> {
        for (index, _) in path.match_indices('/').skip(1) {
            if !self
                .inspect(&path[..index])
                .await?
                .is_some_and(|meta| meta.kind == FileKind::Dir)
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    async fn previous_dir(
        &mut self,
        original: &str,
        root: &str,
    ) -> Result<Option<(String, Option<FileMeta>)>, String> {
        let prefix = child_path(root, "");
        let mut path = original.to_owned();
        for _ in 0..8 {
            match self.inspect(&path).await? {
                Some(meta) if meta.kind == FileKind::Link => {
                    if path == original && !self.alias_parents_are_dirs(&path).await? {
                        return Ok(None);
                    }
                    let target = match self.read_link(&path, false).await {
                        Ok(target) => target,
                        Err(ReadError::NotFound) => return Ok(None),
                        Err(err) => return Err(read_error(err)),
                    };
                    if !valid_remote_path_text(&target)
                        || target.split('/').any(|part| part == "..")
                    {
                        return Ok(None);
                    }
                    let absolute = if target.starts_with('/') {
                        target
                    } else {
                        child_path(parent(&path), &target)
                    };
                    let parts: Vec<_> = absolute
                        .split('/')
                        .filter(|part| !matches!(*part, "" | "."))
                        .collect();
                    path = format!("/{}", parts.join("/"));
                    if !path.starts_with(&prefix)
                        || validate_write_path(&path).is_err()
                        || !self.alias_parents_are_dirs(&path).await?
                    {
                        return Ok(None);
                    }
                }
                Some(meta) if meta.kind == FileKind::Dir => return Ok(Some((path, Some(meta)))),
                None if path == original => return Ok(Some((path, None))),
                _ => return Ok(None),
            }
        }
        Ok(None)
    }
}

struct Store<'a> {
    layout: Layout,
    domain: &'a str,
    previous: &'a str,
    order: DateOrder,
    cert_root: &'a str,
    key_root: &'a str,
    csr_root: &'a str,
}

impl<'a> Store<'a> {
    async fn certificate_path(
        discovery: &mut Discovery<'_, impl RemoteWrite>,
        cache: &mut install::PathCache,
        config: &'a ServerConfig,
        path: &'a str,
    ) -> Result<Cow<'a, str>, String> {
        if Self::locate(config, path)?.is_none()
            && let Some(root) = &config.scheme_folder
        {
            let prefix = child_path(root, "");
            if path.starts_with(&prefix)
                && let Some(resolved) = cache.certificate_in_store(discovery, path, &prefix).await
                && matches!(Store::locate(config, &resolved), Ok(Some(_)))
            {
                return Ok(Cow::Owned(resolved));
            }
        }
        Ok(Cow::Borrowed(path))
    }

    fn locate(config: &'a ServerConfig, path: &'a str) -> Result<Option<Self>, String> {
        let Some(root) = config.scheme_folder.as_deref() else {
            return Ok(None);
        };
        let root = root.trim_end_matches('/');
        let prefix = child_path(root, "");
        let Some(relative) = path.strip_prefix(&prefix) else {
            return Ok(None);
        };
        let parts: Vec<_> = relative.split('/').collect();
        if !valid_path_segment(basename(path))
            || (!root.is_empty()
                && root
                    .trim_start_matches('/')
                    .split('/')
                    .any(|part| !valid_path_segment(part)))
        {
            return Ok(None);
        }
        let store = match (config.layout, parts.as_slice()) {
            (StoreLayout::Nested, [domain, previous, _]) => {
                segment(domain)?;
                segment(previous)?;
                let (Some(range), Some(key_root), Some(csr_root)) = (
                    parse_period(previous),
                    config.key_folder.as_deref(),
                    config.csr_folder.as_deref(),
                ) else {
                    return Ok(None);
                };
                Self {
                    layout: Layout::Nested,
                    domain,
                    previous,
                    order: range.order,
                    cert_root: root,
                    key_root,
                    csr_root,
                }
            }
            (StoreLayout::Flat, [previous, _]) => {
                segment(previous)?;
                let Some(flat) = parse_scheme_dir(previous) else {
                    return Ok(None);
                };
                Self {
                    layout: Layout::Flat,
                    domain: &previous[..flat.fqdn.len()],
                    previous,
                    order: DateOrder::YearFirst,
                    cert_root: root,
                    key_root: root,
                    csr_root: root,
                }
            }
            _ => return Ok(None),
        };
        Ok(Some(store))
    }

    async fn fill(
        self,
        plan: &mut RenewalPlan,
        discovery: &mut Discovery<'_, impl RemoteWrite>,
    ) -> Result<(), String> {
        let nested = matches!(self.layout, Layout::Nested);
        let roots = if nested {
            &[self.key_root, self.csr_root, self.cert_root][..]
        } else {
            &[self.cert_root][..]
        };
        let new_name = if nested {
            plan.period.name.clone()
        } else {
            format!("{}-{}", self.domain, plan.period.name)
        };
        let mut targets = Vec::new();
        let mut previous_dirs = Vec::new();
        let mut period_dirs = Vec::new();
        for (index, root) in roots.iter().enumerate() {
            let domain_dir = if nested {
                checked_child(root, self.domain)?
            } else {
                (*root).to_owned()
            };
            let previous = checked_child(&domain_dir, self.previous)?;
            let target = checked_child(&domain_dir, &new_name)?;
            if discovery.inspect(&target).await?.is_some() {
                warn_once(&mut plan.warnings, PERIOD_EXISTS);
            }
            let resolved = discovery.previous_dir(&previous, root).await?;
            let meta = resolved.as_ref().and_then(|(_, meta)| *meta);
            if resolved.is_none() || (index < 2 && meta.is_none()) {
                warn_once(&mut plan.warnings, PREVIOUS_UNRESOLVED);
            }
            // Only the key and CSR tree are prepared in stage 2.
            if index < 2 {
                let fallback = if index == 0 { 0o700 } else { 0o755 };
                if nested && discovery.inspect(&domain_dir).await?.is_none() {
                    plan.add_dir(&domain_dir, fallback, meta);
                }
                period_dirs.push((target.clone(), fallback, meta));
            }
            targets.push(target);
            previous_dirs.push((previous, resolved));
        }
        for (dir, fallback, meta) in period_dirs {
            plan.add_dir(&dir, fallback, meta);
        }
        let (old_key, resolved_key) = &previous_dirs[0];
        let (_, resolved_csr) = &previous_dirs[usize::from(nested)];
        let default_key = format!("{}.key", self.domain);
        let default_csr = format!("{}.csr", self.domain);
        let csr_files = if let Some((dir, Some(_))) = resolved_csr {
            discovery.files(dir).await?
        } else {
            Vec::new()
        };
        let key_files;
        let configured_key = plan.previous_files.key.as_deref();
        let key_name = if configured_key == Some(plan.previous_files.certificate.as_str()) {
            warn_once(&mut plan.warnings, PREVIOUS_UNRESOLVED);
            &default_key
        } else {
            match configured_key.filter(|path| {
                resolved_key.as_ref().is_some_and(|(resolved, _)| {
                    parent(path) == old_key || parent(path) == resolved
                })
            }) {
                Some(path) if valid_path_segment(basename(path)) => basename(path),
                Some(_) => &default_key,
                None => {
                    let files = if nested {
                        key_files = if let Some((dir, Some(_))) = resolved_key {
                            discovery.files(dir).await?
                        } else {
                            Vec::new()
                        };
                        &key_files
                    } else {
                        &csr_files
                    };
                    previous_file_name(files, ".key", &default_key)
                }
            }
        };
        let csr_name = previous_file_name(&csr_files, ".csr", &default_csr);
        let key_path = checked_child(&targets[0], key_name)?;
        let csr_path = checked_child(&targets[usize::from(nested)], csr_name)?;
        let key_meta = if let Some((dir, Some(_))) = resolved_key {
            discovery
                .inspect(&checked_child(dir, key_name)?)
                .await?
                .filter(|meta| meta.kind == FileKind::File)
        } else {
            None
        };
        let csr_meta = if let Some((dir, Some(_))) = resolved_csr {
            discovery
                .inspect(&checked_child(dir, csr_name)?)
                .await?
                .filter(|meta| meta.kind == FileKind::File)
        } else {
            None
        };
        if key_path == csr_path {
            return Err(read_error(ReadError::InvalidPath));
        }
        plan.create.push(CreateEntry::new(
            EntryKind::File,
            key_path.clone(),
            0o600,
            key_meta,
        ));
        plan.create.push(CreateEntry::new(
            EntryKind::File,
            csr_path.clone(),
            mode(csr_meta, 0o644),
            csr_meta,
        ));
        plan.layout = self.layout;
        plan.domain_folder = nested.then(|| child_path(self.cert_root, self.domain));
        plan.previous_period = Some(self.previous.to_owned());
        plan.key_path = Some(key_path);
        plan.csr_path = Some(csr_path);
        plan.cert_folder = targets.pop();
        Ok(())
    }
}

fn previous_file_name<'a>(files: &'a [FileEntry], suffix: &str, default: &'a str) -> &'a str {
    files
        .iter()
        .filter(|entry| entry.meta.kind == FileKind::File && entry.name.ends_with(suffix))
        .map(|entry| entry.name.as_str())
        .min_by_key(|name| (*name != default, *name))
        .filter(|name| valid_path_segment(name))
        .unwrap_or(default)
}

async fn check_create_parents(
    discovery: &mut Discovery<'_, impl RemoteWrite>,
    plan: &mut RenewalPlan,
) {
    let login_uid = write_login_uid(discovery.remote).await;
    plan.login_uid = login_uid;
    let allowed_uids = login_uid.as_slice();
    let mut planned_dirs = Vec::new();
    for entry in &plan.create {
        let result = check_parents_with_planned(
            discovery.remote,
            &entry.path,
            false,
            allowed_uids,
            &planned_dirs,
        )
        .await;
        let result = match result {
            Err(WriteError::Denied) if discovery.elevated().await => {
                check_parents_with_planned(
                    discovery.remote,
                    &entry.path,
                    true,
                    allowed_uids,
                    &planned_dirs,
                )
                .await
            }
            result => result,
        };
        if result.is_err() {
            warn_once(&mut plan.warnings, "SERVER_CERTS_WRITE_UNSAFE_PATH");
        } else if matches!(entry.kind, EntryKind::Dir) {
            // Prepare creates directories in order before using them as parents.
            planned_dirs.push((
                entry.path.as_str(),
                FileMeta {
                    kind: FileKind::Dir,
                    mode: entry.mode,
                    uid: Some(entry.uid.or(login_uid).unwrap_or(0)),
                    gid: entry.gid,
                    size: 0,
                },
            ));
        }
    }
}

impl RenewalPlan {
    fn add_dir(&mut self, path: &str, fallback: u32, meta: Option<FileMeta>) {
        if !self.create.iter().any(|entry| entry.path == path) {
            self.create
                .push(CreateEntry::dir(path.to_owned(), fallback, meta));
        }
    }
}

pub(super) async fn plan<'a>(
    remote: &'a mut impl RemoteWrite,
    config: &ServerConfig,
    target: RenewalTarget,
    period: Option<RenewalMonths>,
    now: OffsetDateTime,
    password: &'a PasswordSource<'a>,
    status: &'a mut SudoStatus,
) -> Result<RenewalPlan, String> {
    let mut discovery = Discovery::new(remote, password, status);
    plan_with_discovery(&mut discovery, config, target, period, now).await
}

async fn plan_with_discovery(
    discovery: &mut Discovery<'_, impl RemoteWrite>,
    config: &ServerConfig,
    target: RenewalTarget,
    period: Option<RenewalMonths>,
    now: OffsetDateTime,
) -> Result<RenewalPlan, String> {
    let months = period
        .unwrap_or_else(|| default_period(now.date()))
        .validate()?;
    let certificate = target.certificate_path;
    validate_write_path(&certificate).map_err(read_error)?;
    let store_path = Store::certificate_path(
        discovery,
        &mut install::PathCache::default(),
        config,
        &certificate,
    )
    .await?;
    let store = Store::locate(config, &store_path)?;
    let bytes = discovery.file(&certificate).await.map_err(read_error)?;
    let mut names = None;
    let cert = view_store_with_der(&bytes, now.unix_timestamp(), &mut |der| {
        if names.is_none()
            && let Some(cert) = parse_certificate(der)
        {
            let san = cert.subject_alternative_name().ok().flatten();
            let entries = san
                .iter()
                .flat_map(|san| format_sans(&san.value.general_names));
            names = Some(certificate_names(entries, Some(cert.subject())));
        }
    })
    .ok()
    .and_then(|view| view.certificates.into_iter().next())
    .filter(|cert| !cert.parse_error && cert.sha256 == target.fingerprint_sha256)
    .ok_or_else(|| error(CHANGED))?;
    let CertificateNames {
        names,
        order_options,
        dropped_names,
    } = names.unwrap_or_default();
    let mut warnings = Vec::new();
    if !dropped_names.is_empty() {
        warnings.push(NAMES_DROPPED);
    }
    let (public_key, suggested_key) = describe_key(cert.public_key, &mut warnings);
    let mut key = None;
    let mut chain = None;
    for tls in discovery.renewal_vhosts().await? {
        if let Some(index) = tls
            .certificate_files
            .iter()
            .position(|path| path == &certificate)
        {
            key = tls.certificate_key_files.get(index).cloned();
            chain = tls
                .certificate_chain_files
                .first()
                .or(tls.ca_certificate_files.first())
                .cloned();
            break;
        }
    }
    for path in [&mut key, &mut chain] {
        if path
            .as_deref()
            .is_some_and(|path| validate_write_path(path).is_err())
        {
            *path = None;
            warn_once(&mut warnings, PREVIOUS_UNRESOLVED);
        }
    }
    let order = store
        .as_ref()
        .map_or(DateOrder::YearFirst, |store| store.order);
    let mut plan = RenewalPlan {
        layout: Layout::None,
        domain_folder: None,
        previous_period: None,
        period: Period {
            name: format_period(months.from, months.to, order),
            from: months.from,
            to: months.to,
            order,
        },
        warnings,
        names,
        order_options,
        dropped_names,
        subject_org: cert.subject_org,
        public_key,
        suggested_key,
        key_path: None,
        csr_path: None,
        cert_folder: None,
        previous_files: PreviousFiles {
            certificate: certificate.clone(),
            key,
            chain,
        },
        create: Vec::new(),
        openssl: Openssl::default(),
        sudo_status: SudoStatus::Off,
        login_uid: None,
    };
    if let Some(store) = store {
        store.fill(&mut plan, discovery).await?;
        check_create_parents(discovery, &mut plan).await;
    }
    plan.openssl = openssl(discovery.remote).await;
    plan.sudo_status = discovery.sudo_status();
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::Month;

    #[test]
    fn default_period_follows_cutoffs_and_rolls_over_december() {
        for (year, month, day, to) in [
            (2026, Month::December, 31, (2027, 7)),
            (2027, Month::March, 14, (2027, 9)),
            (2027, Month::March, 15, (2027, 6)),
            (2029, Month::March, 14, (2029, 6)),
            (2029, Month::March, 15, (2029, 5)),
            (2029, Month::December, 31, (2030, 2)),
        ] {
            let period = default_period(Date::from_calendar_date(year, month, day).unwrap());
            assert_eq!(period.from, (year as u16, month.into()));
            assert_eq!(period.to, to);
        }
    }

    #[test]
    fn caps_distinct_dns_names_before_moving_www() {
        let sans = (0..=MAX_NAMES).map(|index| format!("DNS:host-{index}.example.test"));
        let result = certificate_names(sans, None);
        assert_eq!(result.names.len(), MAX_NAMES);
        assert_eq!(result.dropped_names, ["host-100.example.test"]);
        let sans = (0..MAX_NAMES)
            .map(|index| format!("DNS:host-{index}.example.test"))
            .chain(["DNS:www.host-0.example.test".to_owned()]);
        let result = certificate_names(sans, None);
        assert!(result.order_options.is_empty());
        assert_eq!(result.dropped_names, ["www.host-0.example.test"]);
    }

    #[test]
    fn suggests_supported_keys_and_warns_when_the_type_changes() {
        for (description, bits, changed) in [
            ("RSA 2048", 3072, false),
            ("RSA 4096", 4096, false),
            ("Ed25519", 3072, true),
            ("unknown", 3072, true),
        ] {
            let mut warnings = Vec::new();
            let (public_key, suggested) = describe_key(description.into(), &mut warnings);
            assert_eq!(public_key, description);
            assert!(matches!(suggested, SuggestedKey::Rsa { bits: actual } if actual == bits));
            assert_eq!(warnings.contains(&KEY_TYPE_CHANGED), changed);
        }
    }

    #[test]
    fn describes_public_keys_from_view_descriptions() {
        for (description, expected) in [
            ("RSA 3072", PublicKeyInfo::Rsa { bits: 3072 }),
            (
                "ECDSA P-256",
                PublicKeyInfo::Ec {
                    curve: "P-256".into(),
                },
            ),
            ("Ed25519", PublicKeyInfo::Ed25519),
            ("Ed448", PublicKeyInfo::Unknown),
            ("RSA x", PublicKeyInfo::Unknown),
            ("1.2.840.10045.2.1", PublicKeyInfo::Unknown),
        ] {
            assert_eq!(PublicKeyInfo::from_description(description), expected);
        }
        assert_eq!(
            serde_json::to_value(PublicKeyInfo::Rsa { bits: 2048 }).unwrap(),
            serde_json::json!({"kind": "rsa", "bits": 2048})
        );
        assert_eq!(
            serde_json::to_value(PublicKeyInfo::Ed25519).unwrap(),
            serde_json::json!({"kind": "ed25519"})
        );
    }

    #[test]
    fn moves_www_companions_to_order_options() {
        for (input, names, order_options) in [
            (
                &["example.test", "www.example.test"][..],
                &["example.test"][..],
                &["www.example.test"][..],
            ),
            (&["www.example.test"], &["www.example.test"], &[]),
            (
                &["example.test", "www.example.test", "shop.example.test"],
                &["example.test", "shop.example.test"],
                &["www.example.test"],
            ),
            (
                &["*.example.test", "example.test"],
                &["*.example.test", "example.test"],
                &[],
            ),
        ] {
            let result = certificate_names(input.iter().map(|name| format!("DNS:{name}")), None);
            assert_eq!(result.names, names);
            assert_eq!(result.order_options, order_options);
            assert!(result.dropped_names.is_empty());
        }
    }

    #[test]
    fn date_orders_round_trip_and_segments_are_strict() {
        for (text, order) in [
            ("12.2027-01.2028", DateOrder::MonthFirst),
            ("2027.12-2028.01", DateOrder::YearFirst),
        ] {
            let period = parse_period(text).unwrap();
            assert_eq!(period.order, order);
            assert_eq!(period.from, (2027, 12));
            assert_eq!(period.to, (2028, 1));
            assert_eq!(format_period(period.from, period.to, order), text);
        }
        assert!(parse_period("12.2027-2028.01").is_none());
        for name in [
            "",
            ".",
            "..",
            "-host.example.test",
            "host .example.test",
            "${host}",
            "a/b",
        ] {
            assert!(!valid_path_segment(name));
        }
        assert!(valid_path_segment("site+one@host.example.test"));
        assert!(valid_path_segment(&"x".repeat(255)));
        assert!(!valid_path_segment(&"x".repeat(256)));
    }
}
