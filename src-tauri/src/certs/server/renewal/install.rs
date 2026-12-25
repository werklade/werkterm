use super::{
    Discovery, Layout, ReadError, RenewalMonths, RenewalTarget, Store, basename, checked_child,
    error, format_period, parent, read_error,
};
use crate::{
    certs::{
        server::{
            PHASE, SCAN_BUDGET, ServerConfig, SudoStatus,
            discovery::{child_path, normalize_absolute_path, san_covers},
            exec::{ExecOutput, MAX_BYTES, PasswordSource},
            parse::{
                directive_argument, global_directives, parse_vhost_directives,
                valid_remote_path_text,
            },
            write::{FileKind, FileMeta, RemoteWrite, validate_write_path, write_login_uid},
        },
        store::same_public_key,
        view::{format_sans, parse_certificate},
    },
    ssh::quote,
    ui_error::{code_of, ui_err},
};
use rsa::sha2::{Digest, Sha256};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt::Write,
};
use time::OffsetDateTime;
use x509_parser::{
    certification_request::X509CertificationRequest, pem::parse_x509_pem, prelude::FromDer,
};

mod transaction;

pub(in crate::certs::server) mod reload;

const CHANGED: &str = "SERVER_CERTS_INSTALL_CHANGED";
const CONFIG_UNREADABLE: &str = "SERVER_CERTS_INSTALL_CONFIG_UNREADABLE";
const UNRESOLVED: &str = "SERVER_CERTS_INSTALL_UNRESOLVED";
const UNSAFE: &str = "SERVER_CERTS_WRITE_UNSAFE_PATH";
const EXISTS: &str = "SERVER_CERTS_WRITE_EXISTS";
const INVALID_CERT: &str = "SERVER_CERTS_INSTALL_INVALID_CERTIFICATE";
const INVALID_CSR: &str = "SERVER_CERTS_INSTALL_INVALID_CSR";
const KEY_MISMATCH: &str = "SERVER_CERTS_INSTALL_KEY_MISMATCH";
const NAMES_MISSING: &str = "SERVER_CERTS_INSTALL_NAMES_MISSING";
const NOT_YET_VALID: &str = "SERVER_CERTS_INSTALL_NOT_YET_VALID";
const EXPIRED: &str = "SERVER_CERTS_INSTALL_EXPIRED";
const TIMEOUT: &str = "SERVER_CERTS_INSTALL_TIMEOUT";
const BACKUP_ROOT: &str = "/var/backups/werkterm";
const MAX_LINK_DEPTH: usize = 8;
const MAX_INSPECTIONS: usize = 5000;
const MAX_CONFIG_BYTES: usize = 16 * MAX_BYTES;

pub(in crate::certs::server) struct Options {
    pub target: RenewalTarget,
    pub period: RenewalMonths,
    pub key_path: String,
    pub csr_path: String,
    pub certificate_pem: String,
    pub chain_pem: Option<String>,
    pub bundle: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    path: String,
    mode: u32,
    uid: u32,
    gid: u32,
}

impl Entry {
    fn new(path: String, meta: Option<FileMeta>, mode: u32) -> Self {
        Self {
            path,
            mode: meta.map_or(mode, |meta| {
                meta.mode
                    & if meta.kind == FileKind::Dir {
                        0o3777
                    } else {
                        0o777
                    }
            }),
            uid: meta.and_then(|meta| meta.uid).unwrap_or(0),
            gid: meta.and_then(|meta| meta.gid).unwrap_or(0),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Edit {
    line: usize,
    vhost: String,
    directive: String,
    before: String,
    after: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct ConfigChange {
    file: String,
    sha256: String,
    edits: Vec<Edit>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct SymlinkChange {
    link: String,
    current_target: String,
    new_target: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Checks {
    key_matches_certificate: bool,
    names_missing: Vec<String>,
    not_yet_valid: bool,
    expired: bool,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct CheckTarget {
    server_name: String,
    port: u16,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallPlan {
    certificate: Entry,
    chain: Option<Entry>,
    create_folders: Vec<Entry>,
    config_changes: Vec<ConfigChange>,
    symlink_changes: Vec<SymlinkChange>,
    backup_dir: String,
    checks: Checks,
    #[serde(default)]
    check_targets: Vec<CheckTarget>,
    warnings: Vec<String>,
    // Bind the confirmation to both the supplied material and the Apache inventory.
    sha256: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallResult {
    backup_dir: String,
    certificate_path: String,
    chain_path: Option<String>,
    changed_files: Vec<String>,
    changed_links: Vec<String>,
    configtest: Configtest,
    key_check: KeyCheck,
    revert_commands: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct KeyCheck {
    ok: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Configtest {
    syntax_ok: bool,
    output: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    warning: Option<String>,
}

fn path_ok(path: &str) -> Result<(), String> {
    validate_write_path(path).map_err(read_error)
}

fn digest(bytes: impl AsRef<[u8]>) -> String {
    hex(&Sha256::digest(bytes.as_ref()))
}

fn hex(bytes: &[u8]) -> String {
    let mut result = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(result, "{byte:02x}").expect("writing to a String");
    }
    result
}

pub(in crate::certs::server) fn public_pem(input: &str, single: bool) -> Result<String, String> {
    let invalid = || error(INVALID_CERT);
    if input.len() > MAX_BYTES {
        return Err(read_error(ReadError::TooLarge));
    }
    let mut remaining = input.trim().as_bytes();
    let mut out = String::new();
    while !remaining.is_empty() {
        if !remaining.starts_with(b"-----BEGIN CERTIFICATE-----") || (single && !out.is_empty()) {
            return Err(invalid());
        }
        let (rest, pem) = parse_x509_pem(remaining).map_err(|_| invalid())?;
        if pem.label != "CERTIFICATE" || parse_certificate(&pem.contents).is_none() {
            return Err(invalid());
        }
        let block = std::str::from_utf8(&remaining[..remaining.len() - rest.len()])
            .map_err(|_| invalid())?;
        // Require only certificate blocks and whitespace, including after the last block.
        let (body, _) = block
            .split_once("-----END CERTIFICATE-----")
            .ok_or_else(invalid)?;
        let base64 = body
            .strip_prefix("-----BEGIN CERTIFICATE-----")
            .ok_or_else(invalid)?;
        if !base64.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(byte, b'+' | b'/' | b'=')
                || byte.is_ascii_whitespace()
        }) {
            return Err(invalid());
        }
        out.push_str(body);
        out.push_str("-----END CERTIFICATE-----\n");
        remaining = rest.trim_ascii_start();
    }
    if single && out.is_empty() {
        return Err(invalid());
    }
    Ok(out)
}

fn certificate_names(cert: &x509_parser::certificate::X509Certificate<'_>) -> Vec<String> {
    let san = cert.subject_alternative_name().ok().flatten();
    let mut names: Vec<_> = san
        .iter()
        .flat_map(|san| format_sans(&san.value.general_names))
        .filter(|name| name.starts_with("DNS:") || name.starts_with("IP:"))
        .collect();
    if !names.iter().any(|name| name.starts_with("DNS:")) {
        names.extend(
            cert.subject()
                .iter_common_name()
                .filter_map(|cn| cn.as_str().ok().map(|name| format!("DNS:{name}"))),
        );
    }
    names
}

fn checks(
    live_der: &[u8],
    leaf: &str,
    csr_der: &[u8],
    now: OffsetDateTime,
) -> Result<Checks, String> {
    let (_, pem) = parse_x509_pem(leaf.as_bytes()).map_err(|_| error(INVALID_CERT))?;
    let new = parse_certificate(&pem.contents).ok_or_else(|| error(INVALID_CERT))?;
    let old = parse_certificate(live_der).ok_or_else(|| error(INVALID_CERT))?;
    let (rest, csr) =
        X509CertificationRequest::from_der(csr_der).map_err(|_| error(INVALID_CSR))?;
    if !rest.is_empty() || csr.verify_signature().is_err() {
        return Err(error(INVALID_CSR));
    }
    let covers = certificate_names(&new);
    let mut names_missing = Vec::new();
    for name in certificate_names(&old) {
        let (_, value) = name.split_once(':').expect("typed certificate name");
        if !covers.iter().any(|san| san_covers(san, value))
            && !names_missing
                .iter()
                .any(|name: &String| name.eq_ignore_ascii_case(value))
        {
            names_missing.push(value.to_owned());
        }
    }
    Ok(Checks {
        key_matches_certificate: same_public_key(
            new.public_key().raw,
            csr.certification_request_info.subject_pki.raw,
        ),
        names_missing,
        not_yet_valid: new.validity().not_before.timestamp() > now.unix_timestamp(),
        expired: new.validity().not_after.timestamp() < now.unix_timestamp(),
    })
}

async fn exec(
    remote: &mut impl RemoteWrite,
    password: Option<&PasswordSource<'_>>,
    status: &mut SudoStatus,
    script: &str,
    input: &[u8],
    limit: usize,
) -> Result<ExecOutput, String> {
    let command = if password.is_some() {
        script.to_owned()
    } else {
        format!("sh -c {}", quote(script))
    };
    remote
        .exec_with_stdin(&command, input, password, limit)
        .await
        .inspect_err(|err| match code_of(err) {
            Some("SUDO_WRONG_PASSWORD") => *status = SudoStatus::WrongPassword,
            Some("SUDO_PASSWORD") => *status = SudoStatus::PasswordMissing,
            Some("SUDO_DENIED") => *status = SudoStatus::Denied,
            _ => {}
        })
}

#[derive(Clone, Debug)]
struct Alias {
    path: String,
    target: String,
    suffix: String,
}

#[derive(Clone)]
struct Resolved {
    path: String,
    aliases: Vec<Alias>,
    meta: Option<FileMeta>,
}

#[derive(Default)]
pub(super) struct PathCache {
    meta: HashMap<String, Option<FileMeta>>,
    targets: HashMap<String, String>,
    inspections: usize,
    count_reads: bool,
}

impl PathCache {
    pub(super) fn for_scan() -> Self {
        Self {
            count_reads: true,
            ..Self::default()
        }
    }

    pub(super) async fn certificate_in_store(
        &mut self,
        discovery: &mut Discovery<'_, impl RemoteWrite>,
        path: &str,
        prefix: &str,
    ) -> Option<String> {
        let resolved = self.resolve(discovery, path, Some(prefix)).await.ok()?;
        (resolved.path.starts_with(prefix)
            && resolved
                .meta
                .is_some_and(|meta| meta.kind == FileKind::File))
        .then_some(resolved.path)
    }

    async fn meta(
        &mut self,
        remote: &mut Discovery<'_, impl RemoteWrite>,
        path: &str,
    ) -> Result<Option<FileMeta>, String> {
        if let Some(meta) = self.meta.get(path) {
            return Ok(*meta);
        }
        if self.inspections >= MAX_INSPECTIONS {
            return Err(read_error(ReadError::Limit));
        }
        self.inspections += 1;
        let meta = remote.inspect_path(path, self.count_reads).await?;
        self.meta.insert(path.to_owned(), meta);
        Ok(meta)
    }

    async fn target(
        &mut self,
        remote: &mut Discovery<'_, impl RemoteWrite>,
        path: &str,
    ) -> Result<String, String> {
        if let Some(target) = self.targets.get(path) {
            return Ok(target.clone());
        }
        let target = remote.read_link(path, false).await.map_err(read_error)?;
        if !valid_remote_path_text(&target) || target.contains("${") {
            return Err(error(UNSAFE));
        }
        self.targets.insert(path.to_owned(), target.clone());
        Ok(target)
    }

    async fn resolve(
        &mut self,
        remote: &mut Discovery<'_, impl RemoteWrite>,
        input: &str,
        store_prefix: Option<&str>,
    ) -> Result<Resolved, String> {
        // Resolve '..' after following any preceding symlink, as the remote filesystem does.
        let input = validate_resolution_path(input)?;
        let mut path = String::new();
        let mut pending =
            std::collections::VecDeque::from_iter(input.split('/').map(str::to_owned));
        let mut aliases = Vec::new();
        let mut meta = None;
        while let Some(part) = pending.pop_front() {
            match part.as_str() {
                "" | "." => continue,
                ".." => {
                    if store_prefix.is_some_and(|prefix| !path.starts_with(prefix)) {
                        return Err(error(UNSAFE));
                    }
                    path.truncate(path.rfind('/').unwrap_or_default());
                    meta = None;
                    continue;
                }
                _ => {}
            }
            path.push('/');
            path.push_str(&part);
            path_ok(&path).map_err(|_| error(UNSAFE))?;
            // A scoped walk may inspect the store's ancestors, but may only follow links below it.
            if store_prefix.is_some_and(|prefix| {
                !path.starts_with(prefix) && !prefix.starts_with(&child_path(&path, ""))
            }) {
                return Err(error(UNSAFE));
            }
            meta = self.meta(remote, &path).await?;
            match meta.map(|meta| meta.kind) {
                Some(FileKind::Link) => {
                    if store_prefix.is_some_and(|prefix| !path.starts_with(prefix)) {
                        return Err(error(UNSAFE));
                    }
                    if aliases.len() >= MAX_LINK_DEPTH {
                        return Err(error(UNRESOLVED));
                    }
                    let target = self.target(remote, &path).await?;
                    aliases.push(Alias {
                        path: path.clone(),
                        target: target.clone(),
                        suffix: pending
                            .iter()
                            .filter(|part| !matches!(part.as_str(), "" | "."))
                            .map(|part| format!("/{part}"))
                            .collect(),
                    });
                    path.truncate(if target.starts_with('/') {
                        0
                    } else {
                        path.rfind('/').unwrap_or_default()
                    });
                    for part in target.rsplit('/') {
                        pending.push_front(part.to_owned());
                    }
                }
                Some(FileKind::Dir) => {}
                _ if pending.is_empty() => {}
                None => {
                    let remainder = pending.into_iter().collect::<Vec<_>>().join("/");
                    path = normalize_absolute_path(&child_path(&path, &remainder));
                    path_ok(&path).map_err(|_| error(UNSAFE))?;
                    return Ok(Resolved {
                        path,
                        aliases,
                        meta: None,
                    });
                }
                _ => return Err(error(UNRESOLVED)),
            }
        }
        path_ok(&path).map_err(|_| error(UNSAFE))?;
        Ok(Resolved {
            path,
            aliases,
            meta,
        })
    }
}

fn validate_resolution_path(path: &str) -> Result<&str, String> {
    if path.starts_with('/') && valid_remote_path_text(path) && !path.contains("${") {
        Ok(path)
    } else {
        Err(error(UNRESOLVED))
    }
}

fn relative(from: &str, to: &str) -> String {
    let from: Vec<_> = from.split('/').filter(|part| !part.is_empty()).collect();
    let to: Vec<_> = to.split('/').filter(|part| !part.is_empty()).collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let parts: Vec<_> = std::iter::repeat_n("..", from.len() - common)
        .chain(to[common..].iter().copied())
        .collect();
    if parts.is_empty() {
        ".".into()
    } else {
        parts.join("/")
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DirectiveKind {
    Certificate,
    Key,
    Chain,
    Ca,
}

fn directive_kind(name: &str) -> Option<DirectiveKind> {
    match name.to_ascii_lowercase().as_str() {
        "sslcertificatefile" => Some(DirectiveKind::Certificate),
        "sslcertificatekeyfile" => Some(DirectiveKind::Key),
        "sslcertificatechainfile" => Some(DirectiveKind::Chain),
        "sslcacertificatefile" => Some(DirectiveKind::Ca),
        _ => None,
    }
}

struct Directive {
    kind: DirectiveKind,
    line: usize,
    joined: bool,
    path: Resolved,
}

fn edit_line(before: &str, path: &str) -> Result<String, String> {
    let start = before.len() - before.trim_start().len();
    let rest = &before[start..];
    let word = rest
        .find(char::is_whitespace)
        .ok_or_else(|| error(UNRESOLVED))?;
    let argument = rest[word..].trim_start();
    let offset = before.len() - argument.len();
    let (_, end, quote) = directive_argument(argument);
    let quote = quote.or_else(|| {
        path.contains(|ch: char| ch.is_whitespace() || matches!(ch, '#' | '\\' | '"' | '\''))
            .then_some('"')
    });
    let quoted = quote.map_or_else(
        || path.to_owned(),
        |quote| {
            let escaped = path
                .replace('\\', "\\\\")
                .replace(quote, &format!("\\{quote}"));
            format!("{quote}{escaped}{quote}")
        },
    );
    Ok(format!("{}{quoted}{}", &before[..offset], &argument[end..]))
}

fn apply_edits(content: &str, edits: &[Edit]) -> String {
    let mut result = String::with_capacity(content.len());
    let mut edits = edits.iter().peekable();
    for (index, line) in content.split_inclusive('\n').enumerate() {
        if edits.peek().is_some_and(|edit| edit.line == index + 1) {
            if let Some(after) = &edits.next().expect("matching line").after {
                result.push_str(after);
                let ending = if line.ends_with("\r\n") {
                    "\r\n"
                } else if line.ends_with('\n') {
                    "\n"
                } else {
                    ""
                };
                result.push_str(ending);
            }
        } else {
            result.push_str(line);
        }
    }
    result
}

struct ConfigSource {
    content: String,
    sha256: String,
    edits: BTreeMap<usize, Edit>,
}

#[derive(Default)]
struct Apache {
    sources: BTreeMap<String, ConfigSource>,
    links: BTreeMap<String, SymlinkChange>,
    link_users: HashSet<String>,
    inherits_certificate: bool,
    client_ca_kept: bool,
    old_period_still_referenced: bool,
    affected: bool,
    check_targets: Vec<CheckTarget>,
}

impl Apache {
    fn edit(
        &mut self,
        file: &str,
        before: &str,
        vhost: &str,
        directive: &Directive,
        output: Option<&str>,
    ) -> Result<(), String> {
        let name = before
            .split_ascii_whitespace()
            .next()
            .ok_or_else(|| error(UNRESOLVED))?;
        let edit = Edit {
            line: directive.line,
            vhost: vhost.to_owned(),
            directive: name.to_owned(),
            before: before.to_owned(),
            after: output.map(|path| edit_line(before, path)).transpose()?,
        };
        let existing = self
            .sources
            .get_mut(file)
            .expect("loaded config")
            .edits
            .insert(edit.line, edit.clone());
        if existing.is_some_and(|existing| existing != edit) {
            return Err(error(UNRESOLVED));
        }
        Ok(())
    }

    fn retarget(
        links: &mut BTreeMap<String, SymlinkChange>,
        link_users: &mut HashSet<String>,
        resolved: &Resolved,
        output: &str,
    ) -> Result<bool, String> {
        let Some((index, destination)) =
            resolved
                .aliases
                .iter()
                .enumerate()
                .find_map(|(index, alias)| {
                    output
                        .strip_suffix(&alias.suffix)
                        .filter(|path| !path.is_empty())
                        .map(|path| (index, path))
                })
        else {
            return Ok(false);
        };
        let alias = &resolved.aliases[index];
        // The directive still reaches this link through any preceding aliases.
        link_users.extend(
            resolved.aliases[..index]
                .iter()
                .map(|alias| alias.path.clone()),
        );
        path_ok(destination)?;
        let new_target = if alias.target.starts_with('/') {
            destination.to_owned()
        } else {
            relative(parent(&alias.path), destination)
        };
        if !valid_remote_path_text(&new_target) {
            return Err(error(UNSAFE));
        }
        let change = SymlinkChange {
            link: alias.path.clone(),
            current_target: alias.target.clone(),
            new_target,
        };
        let existing = links.insert(alias.path.clone(), change.clone());
        if existing.is_some_and(|existing| existing != change) {
            return Err(error(UNRESOLVED));
        }
        Ok(true)
    }
}

struct PreparedPlan {
    plan: InstallPlan,
    leaf: String,
    chain: String,
    apache: Apache,
    observed_links: BTreeMap<String, String>,
    key_path: String,
    login_uid: u32,
}

struct Planner<'a, R> {
    discovery: Discovery<'a, R>,
    cache: PathCache,
    password: &'a PasswordSource<'a>,
    sudo: bool,
}

struct Destinations<'a> {
    old: &'a str,
    certificate: &'a str,
    key: &'a str,
    period_folder: &'a str,
    bundle: bool,
    chain: Option<Entry>,
}

impl<R: RemoteWrite> Planner<'_, R> {
    async fn resolve(&mut self, path: &str) -> Result<Resolved, String> {
        self.cache.resolve(&mut self.discovery, path, None).await
    }

    async fn require_file(&mut self, path: &str) -> Result<FileMeta, String> {
        let resolved = self.resolve(path).await?;
        if !resolved.aliases.is_empty() {
            return Err(error(UNSAFE));
        }
        resolved
            .meta
            .filter(|meta| meta.kind == FileKind::File)
            .ok_or_else(|| read_error(ReadError::NotFound))
    }

    async fn public_der(
        &mut self,
        path: &str,
        meta: FileMeta,
        csr: bool,
    ) -> Result<Vec<u8>, String> {
        if meta.size > MAX_BYTES as u64 {
            return Err(read_error(ReadError::TooLarge));
        }
        // Filter on the remote side so even a combined certificate/key PEM cannot
        // send a private key back to the client.
        let kind = if csr { "req" } else { "x509" };
        let path = quote(path);
        let script = format!(
            "PATH=/usr/bin:/bin:/usr/local/bin; export PATH; \
             test -r {path} || exit 77; \
             test -f {path} && test ! -L {path} || exit 1; \
             openssl {kind} -outform DER -inform PEM < {path} 2>/dev/null || \
             exec openssl {kind} -outform DER -inform DER < {path}"
        );
        let mut status = self.discovery.sudo_status();
        let mut output = exec(
            self.discovery.remote,
            None,
            &mut status,
            &script,
            &[],
            MAX_BYTES,
        )
        .await?;
        if output.exit != Some(0)
            && self.sudo
            && matches!(
                status,
                SudoStatus::NotNeeded
                    | SudoStatus::Nopasswd
                    | SudoStatus::Password
                    | SudoStatus::Failed
            )
        {
            let result = exec(
                self.discovery.remote,
                Some(self.password),
                &mut status,
                &script,
                &[],
                MAX_BYTES,
            )
            .await;
            self.discovery.record_sudo(status);
            output = result?;
        }
        if output.exit == Some(0) {
            Ok(output.stdout)
        } else if output.exit == Some(77) {
            Err(read_error(ReadError::Denied))
        } else {
            Err(error(if csr { INVALID_CSR } else { INVALID_CERT }))
        }
    }

    async fn check_period_parent(&mut self, folder: &str, login_uid: u32) -> Result<(), String> {
        for ancestor in folder
            .match_indices('/')
            .skip(1)
            .map(|(index, _)| &folder[..index])
        {
            let meta = self
                .cache
                .meta(&mut self.discovery, ancestor)
                .await?
                .filter(|meta| meta.kind == FileKind::Dir)
                .ok_or_else(|| error(UNSAFE))?;
            if !meta
                .uid
                .is_some_and(|owner| owner == 0 || owner == login_uid)
                || (meta.mode & 0o022 != 0 && meta.mode & 0o1000 == 0)
            {
                return Err(error(UNSAFE));
            }
        }
        let parent = quote(parent(folder));
        let script = format!("test -d {parent} && test -w {parent} && test -x {parent}");
        let mut status = self.discovery.sudo_status();
        let output = exec(
            self.discovery.remote,
            self.sudo.then_some(self.password),
            &mut status,
            &script,
            &[],
            MAX_BYTES,
        )
        .await;
        self.discovery.record_sudo(status);
        match output?.exit {
            Some(0) => Ok(()),
            Some(1) => Err(read_error(ReadError::Denied)),
            _ => Err(error(TIMEOUT)),
        }
    }

    async fn read_config(
        &mut self,
        apache: &mut Apache,
        path: &str,
        total_bytes: &mut usize,
    ) -> Result<String, String> {
        let config_error = |cause: &str| {
            String::from(
                ui_err(CONFIG_UNREADABLE)
                    .arg("path", path)
                    .arg("cause", cause),
            )
        };
        let resolved = self
            .resolve(path)
            .await
            .map_err(|cause| config_error(code_of(&cause).unwrap_or(&cause)))?;
        apache
            .link_users
            .extend(resolved.aliases.into_iter().map(|alias| alias.path));
        let file = resolved.path;
        if !apache.sources.contains_key(&file) {
            let bytes = self
                .discovery
                .file(&file)
                .await
                .map_err(|cause| config_error(cause.code()))?;
            *total_bytes += bytes.len();
            if *total_bytes > MAX_CONFIG_BYTES {
                return Err(read_error(ReadError::Limit));
            }
            let sha256 = digest(&*bytes);
            let content =
                String::from_utf8(bytes.to_vec()).map_err(|_| config_error("invalid UTF-8"))?;
            apache.sources.insert(
                file.clone(),
                ConfigSource {
                    content,
                    sha256,
                    edits: BTreeMap::new(),
                },
            );
        }
        Ok(file)
    }

    async fn resolve_argument(
        &mut self,
        root: &str,
        path: String,
    ) -> Result<Option<Resolved>, String> {
        if path.contains("${") || path.is_empty() {
            return Ok(None);
        }
        let path = if path.starts_with('/') {
            path
        } else {
            child_path(root, &path)
        };
        self.resolve(&path).await.map(Some)
    }

    async fn check_global_links(
        &mut self,
        root: &str,
        apache: &mut Apache,
        total_bytes: &mut usize,
    ) -> Result<(), String> {
        let mut files = HashSet::new();
        for path in self.discovery.install_includes().await? {
            files.insert(self.read_config(apache, &path, total_bytes).await?);
        }
        files.extend(apache.sources.keys().cloned());
        for file in files {
            let mut paths = Vec::new();
            global_directives(&apache.sources[&file].content, |text| {
                if let Some((name, rest)) = text.split_once(char::is_whitespace)
                    && directive_kind(name).is_some()
                {
                    paths.push(directive_argument(rest.trim_start()).0);
                }
            })
            .map_err(|_| error(UNRESOLVED))?;
            for path in paths {
                let resolved = self
                    .resolve_argument(root, path)
                    .await?
                    .ok_or_else(|| error(UNRESOLVED))?;
                if resolved
                    .aliases
                    .iter()
                    .any(|alias| apache.links.contains_key(&alias.path))
                {
                    return Err(ui_err(UNRESOLVED)
                        .detail(format!(
                            "Global TLS directive in {file} uses a link selected for retargeting"
                        ))
                        .into());
                }
            }
        }
        Ok(())
    }

    async fn apache(
        &mut self,
        destinations: &mut Destinations<'_>,
        expect: Option<&InstallPlan>,
    ) -> Result<Apache, String> {
        let dump = self.discovery.install_vhosts().await.map_err(|cause| {
            if expect.is_some() && code_of(&cause) == Some("SERVER_CERTS_INSTALL_DUMP_UNAVAILABLE")
            {
                error(CHANGED)
            } else {
                cause
            }
        })?;
        let root = dump
            .server_root
            .as_deref()
            .filter(|root| !root.is_empty())
            .unwrap_or("/etc/apache2");
        let mut apache = Apache::default();
        let mut references = BTreeMap::new();
        let mut total_bytes = 0;
        for reference in dump.vhosts {
            let file = self
                .read_config(&mut apache, &reference.file, &mut total_bytes)
                .await?;
            references
                .entry((file, reference.line))
                .or_insert_with(Vec::new)
                .push(reference);
        }
        if let Some(expect) = expect {
            verify_expected(&apache.sources, &expect.config_changes)?;
        }
        let mut unresolved_elsewhere = false;
        let mut check_targets = HashSet::new();
        for ((file, line), references) in references {
            let reference = references
                .iter()
                .find(|reference| reference.port == 443)
                .unwrap_or(&references[0]);
            tokio::task::yield_now().await;
            let content = &apache.sources[&file].content;
            let mut arguments = Vec::new();
            let mut includes = Vec::new();
            let mut engine_on = false;
            let tls = parse_vhost_directives(content, line, Some(root), |start, end, _, text| {
                if let Some((name, rest)) = text.split_once(char::is_whitespace) {
                    let argument = directive_argument(rest.trim_start()).0;
                    if let Some(kind) = directive_kind(name) {
                        arguments.push((kind, start, end != start, argument));
                    } else if name.eq_ignore_ascii_case("SSLEngine") {
                        engine_on |= argument.eq_ignore_ascii_case("on");
                    } else if name.eq_ignore_ascii_case("Include")
                        || name.eq_ignore_ascii_case("IncludeOptional")
                    {
                        includes.push(argument);
                    }
                }
            })
            .map_err(|_| error(UNRESOLVED))?;
            let lines = content.lines().collect::<Vec<_>>();
            let name = tls.server_name.as_deref().unwrap_or(&reference.server_name);
            let vhost = format!("{name}:{}", reference.port);
            let is_tls = reference.port == 443 || engine_on;
            apache.inherits_certificate |= is_tls && tls.certificate_files.is_empty();
            let mut directives = Vec::new();
            let mut resolution_error = None;
            for (kind, line, joined, path) in arguments {
                match self.resolve_argument(root, path).await {
                    Ok(Some(path)) => directives.push(Directive {
                        kind,
                        line,
                        joined,
                        path,
                    }),
                    Ok(None) => {}
                    Err(cause) if matches!(code_of(&cause), Some(UNRESOLVED | UNSAFE)) => {
                        resolution_error.get_or_insert(cause);
                    }
                    Err(cause) => return Err(cause),
                }
            }
            let certs = directives
                .iter()
                .filter(|item| item.kind == DirectiveKind::Certificate)
                .collect::<Vec<_>>();
            let keys = directives
                .iter()
                .filter(|item| item.kind == DirectiveKind::Key)
                .collect::<Vec<_>>();
            let selected = certs
                .iter()
                .map(|cert| cert.path.path == destinations.old)
                .collect::<Vec<_>>();
            let affected = is_tls && selected.contains(&true);
            if let Some(cause) = resolution_error {
                if affected {
                    return Err(cause);
                }
                unresolved_elsewhere = true;
            }
            if affected && tls.unresolved {
                let detail = if includes.is_empty() {
                    format!("Unresolved TLS directives in {vhost}")
                } else {
                    format!("{vhost} uses Include {}", includes.join(", "))
                };
                return Err(ui_err(UNRESOLVED).detail(detail).into());
            }

            let mut selected_lines = HashMap::new();
            if affected {
                apache.affected = true;
                for reference in references.iter().filter(|r| r.port == 443 || engine_on) {
                    for server_name in std::iter::once(name)
                        .chain(std::iter::once(reference.server_name.as_str()))
                        .chain(
                            tls.aliases
                                .iter()
                                .chain(&reference.aliases)
                                .map(String::as_str),
                        )
                    {
                        let port = reference.port;
                        if crate::certs::fetch::validate("localhost", port, Some(server_name))
                            .is_ok()
                            && check_targets.insert((
                                port,
                                server_name.trim_end_matches('.').to_ascii_lowercase(),
                            ))
                        {
                            apache.check_targets.push(CheckTarget {
                                server_name: server_name.to_owned(),
                                port,
                            });
                        }
                    }
                }
                if certs.len() != keys.len() {
                    return Err(error(UNRESOLVED));
                }
                for ((cert, key), selected) in certs.iter().zip(keys).zip(&selected) {
                    if *selected {
                        selected_lines.insert(cert.line, Some(destinations.certificate.to_owned()));
                        selected_lines.insert(key.line, Some(destinations.key.to_owned()));
                    }
                }
                for chain in directives
                    .iter()
                    .filter(|item| matches!(item.kind, DirectiveKind::Chain | DirectiveKind::Ca))
                {
                    if chain.kind == DirectiveKind::Ca {
                        apache.client_ca_kept = true;
                        apache.old_period_still_referenced |= chain
                            .path
                            .path
                            .strip_prefix(parent(destinations.old))
                            .is_some_and(|suffix| suffix.starts_with('/'));
                        continue;
                    }
                    if selected.contains(&false) {
                        return Err(error(UNRESOLVED));
                    }
                    let output = if destinations.bundle {
                        None
                    } else {
                        let name = basename(&chain.path.path);
                        let path = output_path(destinations.period_folder, name)?;
                        let mut entry = Entry::new(
                            path,
                            chain.path.meta.filter(|meta| meta.kind == FileKind::File),
                            0o644,
                        );
                        entry.mode &= !0o022;
                        let current = destinations.chain.get_or_insert(entry.clone());
                        if current != &entry || current.path == destinations.certificate {
                            return Err(error(UNRESOLVED));
                        }
                        Some(entry.path)
                    };
                    selected_lines.insert(chain.line, output);
                }
            }
            // Hold the source lines only while staging edits for this vhost.
            let mut edits = Vec::new();
            for directive in &directives {
                match selected_lines.remove(&directive.line) {
                    Some(_) if directive.joined => return Err(error(UNRESOLVED)),
                    Some(Some(ref output))
                        if Apache::retarget(
                            &mut apache.links,
                            &mut apache.link_users,
                            &directive.path,
                            output,
                        )? => {}
                    Some(output) => {
                        // This edits only the selected directive in a checksum-guarded
                        // config file. Its aliases stay in place for other users.
                        // The shared-link checks below cover actual retargets.
                        edits.push((directive, output, lines[directive.line - 1].to_owned()))
                    }
                    None => apache.link_users.extend(
                        directive
                            .path
                            .aliases
                            .iter()
                            .map(|alias| alias.path.clone()),
                    ),
                }
            }
            for (directive, output, before) in edits {
                apache.edit(&file, &before, &vhost, directive, output.as_deref())?;
            }
        }
        if !apache.affected {
            return Err(error("SERVER_CERTS_INSTALL_NO_VHOST"));
        }
        if !apache.links.is_empty()
            && (unresolved_elsewhere
                || apache.inherits_certificate
                || apache
                    .links
                    .keys()
                    .any(|link| apache.link_users.contains(link)))
        {
            return Err(error(UNRESOLVED));
        }
        if !apache.links.is_empty() {
            self.check_global_links(root, &mut apache, &mut total_bytes)
                .await?;
            if apache
                .links
                .keys()
                .any(|link| apache.link_users.contains(link))
            {
                return Err(error(UNRESOLVED));
            }
        }
        for source in apache.sources.values() {
            let removed: usize = source.edits.values().map(|edit| edit.before.len()).sum();
            let added: usize = source
                .edits
                .values()
                .filter_map(|edit| edit.after.as_ref())
                .map(String::len)
                .sum();
            if source.content.len() - removed + added > MAX_BYTES {
                return Err(read_error(ReadError::TooLarge));
            }
        }
        Ok(apache)
    }

    async fn build(
        &mut self,
        config: &ServerConfig,
        options: &Options,
        expect: Option<&InstallPlan>,
        now: OffsetDateTime,
    ) -> Result<PreparedPlan, String> {
        path_ok(&options.target.certificate_path)?;
        path_ok(&options.key_path)?;
        path_ok(&options.csr_path)?;
        if let Some(expect) = expect {
            if expect.symlink_changes.len() > MAX_INSPECTIONS {
                return Err(error(CHANGED));
            }
            for link in &expect.symlink_changes {
                path_ok(&link.link)?;
                if !self
                    .cache
                    .meta(&mut self.discovery, &link.link)
                    .await?
                    .is_some_and(|meta| meta.kind == FileKind::Link)
                    || self.cache.target(&mut self.discovery, &link.link).await?
                        != link.current_target
                {
                    return Err(error(CHANGED));
                }
            }
        }
        let leaf = public_pem(&options.certificate_pem, true)?;
        let chain = public_pem(options.chain_pem.as_deref().unwrap_or_default(), false)?;
        if leaf.len() + chain.len() > MAX_BYTES {
            return Err(read_error(ReadError::TooLarge));
        }
        let live = self.resolve(&options.target.certificate_path).await?;
        let store = Store::locate(config, &live.path)?.ok_or_else(|| error(UNSAFE))?;
        let months = options.period.validate()?;
        let period = format_period(months.from, months.to, store.order);
        let nested = matches!(store.layout, Layout::Nested);
        let period_folder = |root: &str| {
            if nested {
                checked_child(&checked_child(root, store.domain)?, &period)
            } else {
                checked_child(root, &format!("{}-{period}", store.domain))
            }
        };
        let folder = period_folder(store.cert_root)?;
        if parent(&options.key_path) != period_folder(store.key_root)?
            || parent(&options.csr_path) != period_folder(store.csr_root)?
            || options.key_path == options.csr_path
            || options.key_path == live.path
            || options.csr_path == live.path
        {
            return Err(error(UNSAFE));
        }
        let live_meta = live
            .meta
            .filter(|meta| meta.kind == FileKind::File)
            .ok_or_else(|| read_error(ReadError::NotFound))?;
        self.require_file(&options.key_path).await?;
        let csr_meta = self.require_file(&options.csr_path).await?;
        let mut certificate = Entry::new(
            output_path(&folder, basename(&live.path))?,
            Some(live_meta),
            0o644,
        );
        certificate.mode &= !0o022;
        let mut destinations = Destinations {
            old: &live.path,
            certificate: &certificate.path,
            key: &options.key_path,
            period_folder: &folder,
            bundle: options.bundle,
            chain: None,
        };
        let mut apache = self.apache(&mut destinations, expect).await?;
        let chain_entry = destinations.chain;
        if chain_entry.is_some() && chain.is_empty() {
            return Err(error("SERVER_CERTS_INSTALL_CHAIN_REQUIRED"));
        }

        let resolved_folder = self.resolve(&folder).await?;
        if !resolved_folder.aliases.is_empty() {
            return Err(error(UNSAFE));
        }
        let login_uid = match write_login_uid(self.discovery.remote).await {
            Some(uid) => uid,
            None if self.sudo => 0,
            None => return Err(read_error(ReadError::Denied)),
        };
        let create_folders = match resolved_folder.meta {
            Some(meta) if meta.kind == FileKind::Dir => Vec::new(),
            None if nested => {
                let uid = if self.sudo { 0 } else { login_uid };
                self.check_period_parent(&folder, login_uid).await?;
                let previous = self
                    .cache
                    .meta(&mut self.discovery, parent(&live.path))
                    .await?;
                let mut entry = Entry::new(folder, previous, 0o755);
                entry.uid = uid;
                entry.mode &= 0o2755;
                vec![entry]
            }
            _ => return Err(error(UNSAFE)),
        };
        for entry in std::iter::once(&certificate).chain(&chain_entry) {
            if self
                .cache
                .meta(&mut self.discovery, &entry.path)
                .await?
                .is_some()
            {
                return Err(error(EXISTS));
            }
        }
        let live_der = self.public_der(&live.path, live_meta, false).await?;
        let fingerprint = options.target.fingerprint_sha256.replace(':', "");
        if !digest(&live_der).eq_ignore_ascii_case(&fingerprint) {
            return Err(error(CHANGED));
        }
        let csr_der = self.public_der(&options.csr_path, csr_meta, true).await?;
        let checks = checks(&live_der, &leaf, &csr_der, now)?;
        let observed_links = self
            .cache
            .targets
            .clone()
            .into_iter()
            .collect::<BTreeMap<_, _>>();
        let mut hasher = Sha256::new();
        let fields = [
            leaf.as_str(),
            chain.as_str(),
            &options.key_path,
            &options.csr_path,
            &live.path,
        ];
        for field in fields
            .into_iter()
            .chain(
                apache
                    .sources
                    .iter()
                    .flat_map(|(path, source)| [path.as_str(), &source.sha256]),
            )
            .chain(
                observed_links
                    .iter()
                    .flat_map(|(path, target)| [path.as_str(), target.as_str()]),
            )
        {
            hasher.update((field.len() as u64).to_be_bytes());
            hasher.update(field.as_bytes());
        }
        hasher.update(Sha256::digest(&csr_der));
        hasher.update([u8::from(options.bundle)]);
        let sha256 = hex(&hasher.finalize());
        let warnings = [
            (!checks.key_matches_certificate, KEY_MISMATCH),
            (!checks.names_missing.is_empty(), NAMES_MISSING),
            (checks.not_yet_valid, NOT_YET_VALID),
            (checks.expired, EXPIRED),
            (apache.client_ca_kept, "CLIENT_CA_KEPT"),
            // Keep the old period folder because Apache still reads a client CA from it.
            (
                apache.old_period_still_referenced,
                "OLD_PERIOD_STILL_REFERENCED",
            ),
            (!apache.links.is_empty(), "LINK_SHARED_OUTSIDE_APACHE"),
        ]
        .into_iter()
        .filter(|(warn, _)| *warn)
        .map(|(_, code)| code.to_owned())
        .collect();
        let plan = InstallPlan {
            certificate,
            chain: chain_entry,
            create_folders,
            config_changes: apache
                .sources
                .iter()
                .filter(|(_, file)| !file.edits.is_empty())
                .map(|(file, source)| ConfigChange {
                    file: file.clone(),
                    sha256: source.sha256.clone(),
                    edits: source.edits.values().cloned().collect(),
                })
                .collect(),
            symlink_changes: apache.links.values().cloned().collect(),
            backup_dir: backup_dir(now)?,
            checks,
            check_targets: std::mem::take(&mut apache.check_targets),
            warnings,
            sha256,
        };
        Ok(PreparedPlan {
            plan,
            leaf,
            chain,
            apache,
            observed_links,
            key_path: options.key_path.clone(),
            login_uid,
        })
    }
}

fn output_path(folder: &str, name: &str) -> Result<String, String> {
    let path = child_path(folder, name);
    path_ok(&path)?;
    Ok(path)
}

fn verify_expected(
    sources: &BTreeMap<String, ConfigSource>,
    changes: &[ConfigChange],
) -> Result<(), String> {
    if changes.iter().any(|change| {
        sources
            .get(&change.file)
            .is_none_or(|source| source.sha256 != change.sha256)
    }) {
        return Err(error(CHANGED));
    }
    Ok(())
}

fn parse_backup_dir(path: &str) -> Option<String> {
    let timestamp = path.strip_prefix(BACKUP_ROOT)?.strip_prefix('/')?;
    let time = time::PrimitiveDateTime::parse(timestamp, &backup_timestamp_format()).ok()?;
    let canonical = backup_dir(time.assume_utc()).ok()?;
    (path == canonical).then_some(canonical)
}

fn backup_timestamp_format() -> Vec<time::format_description::BorrowedFormatItem<'static>> {
    time::format_description::parse_borrowed::<2>("[year][month][day]-[hour][minute][second]")
        .expect("static timestamp format")
}

fn backup_dir(now: OffsetDateTime) -> Result<String, String> {
    let timestamp = now
        .to_offset(time::UtcOffset::UTC)
        .format(&backup_timestamp_format())
        .map_err(|_| error(TIMEOUT))?;
    Ok(child_path(BACKUP_ROOT, &timestamp))
}

pub(in crate::certs::server) async fn plan<'a>(
    remote: &'a mut impl RemoteWrite,
    config: &ServerConfig,
    password: &'a PasswordSource<'a>,
    status: &'a mut SudoStatus,
    options: Options,
    now: OffsetDateTime,
) -> Result<InstallPlan, String> {
    let mut planner = Planner {
        discovery: Discovery::new(remote, password, status),
        cache: PathCache::default(),
        password,
        sudo: config.sudo,
    };
    Ok(planner.build(config, &options, None, now).await?.plan)
}

#[allow(clippy::too_many_arguments)]
pub(in crate::certs::server) async fn install<'a>(
    remote: &'a mut impl RemoteWrite,
    config: &ServerConfig,
    password: &'a PasswordSource<'a>,
    status: &'a mut SudoStatus,
    options: Options,
    expect: InstallPlan,
    now: OffsetDateTime,
) -> Result<InstallResult, String> {
    if !config.sudo {
        return Err(error("SERVER_CERTS_INSTALL_SUDO_REQUIRED"));
    }
    let mut planner = Planner {
        discovery: Discovery::new(remote, password, status),
        cache: PathCache::default(),
        password,
        sudo: config.sudo,
    };
    let prepared = tokio::time::timeout(
        SCAN_BUDGET,
        planner.build(config, &options, Some(&expect), now),
    )
    .await
    .map_err(|_| error(TIMEOUT))??;
    let (remote, status) = planner.discovery.into_connection();
    let plan = &prepared.plan;
    if plan.sha256 != expect.sha256
        || plan.certificate != expect.certificate
        || plan.chain != expect.chain
        || plan.create_folders != expect.create_folders
        || plan.config_changes != expect.config_changes
        || plan.symlink_changes != expect.symlink_changes
    {
        return Err(error(CHANGED));
    }
    if !plan.checks.key_matches_certificate {
        return Err(error(KEY_MISMATCH));
    }
    transaction::install(remote, password, status, prepared, &expect.backup_dir).await
}
