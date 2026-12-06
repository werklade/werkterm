use super::{
    FAILED, base_directory, file_error, file_too_large, project,
    renewal_record::{self, Mode},
    view::{self, CertInfo, MAX_FILE_BYTES, UNRECOGNISED, escape_ui},
};
use crate::ui_error::{code_of, ui_err};
use serde::Serialize;
use std::{
    fs::{self, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
};
use tauri::async_runtime::spawn_blocking;
use time::{Date, Month};
use zeroize::Zeroizing;

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreList {
    entries: Vec<StoreEntry>,
    truncated: bool,
    /// Names of all project folders, sorted, including empty ones.
    projects: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StoreEntry {
    folder_name: String,
    path: String,
    /// Project folder the request folder sits in; None directly in the base folder.
    project: Option<String>,
    domain: String,
    created: Option<String>,
    csr: Option<StoreCsr>,
    key: Option<StoreKey>,
    certificate: Option<StoreCertificate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    renewal: Option<StoreRenewal>,
    errors: Vec<StoreError>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StoreRenewal {
    mode: Mode,
    /// Stable id of the server connection; the name is only for display.
    server_id: String,
    server_name: String,
    /// Server path of the certificate the renewal replaces.
    certificate_path: String,
    period: Option<String>,
    key_on_server: bool,
    /// Server paths of the prepared key and CSR, shown so the user can remove them by hand.
    key_path: Option<String>,
    csr_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    installed: Option<renewal_record::Installed>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StoreCsr {
    file: String,
    names: Vec<String>,
    key_description: String,
    subject_org: view::SubjectOrg,
}

#[derive(Debug, Serialize)]
struct StoreKey {
    file: String,
    encrypted: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StoreCertificate {
    sha256: String,
    file: String,
    subject: String,
    subject_org: view::SubjectOrg,
    issuer: String,
    not_after: i64,
    not_before: i64,
    names: Vec<String>,
    self_signed: &'static str,
    matches_request: Option<bool>,
}

#[derive(Debug, Serialize)]
struct StoreError {
    file: String,
    code: String,
}

fn filename(path: &Path) -> String {
    escape_ui(&path.file_name().unwrap_or_default().to_string_lossy())
}

fn dated_folder(name: &str) -> Option<(&str, &str)> {
    let mut end = name.len();
    if let Some((stem, suffix)) = name.rsplit_once('-')
        && (1..=2).contains(&suffix.len())
        && suffix.bytes().all(|byte| byte.is_ascii_digit())
        && suffix.parse::<u8>().is_ok_and(|number| number >= 2)
        && folder_date(stem).is_some()
    {
        end = stem.len();
    }
    folder_date(&name[..end])
}

fn folder_date(name: &str) -> Option<(&str, &str)> {
    let split = name.len().checked_sub(11)?;
    let (stem, suffix) = name.split_at_checked(split)?;
    let date = suffix.strip_prefix('-')?;
    let (year, rest) = date.split_once('-')?;
    let (month, day) = rest.split_once('-')?;
    if stem.is_empty()
        || [year, month, day].map(str::len) != [4, 2, 2]
        || ![year, month, day]
            .into_iter()
            .flat_map(str::bytes)
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    Date::from_calendar_date(
        year.parse().ok()?,
        Month::try_from(month.parse::<u8>().ok()?).ok()?,
        day.parse().ok()?,
    )
    .ok()?;
    Some((stem, date))
}

pub(super) fn read_file(path: &Path) -> Result<Zeroizing<Vec<u8>>, String> {
    read_file_with_limit(path, MAX_FILE_BYTES, "4 MiB")
}

pub(super) fn read_file_with_limit(
    path: &Path,
    max_bytes: u64,
    limit: &str,
) -> Result<Zeroizing<Vec<u8>>, String> {
    let check = |metadata: fs::Metadata| {
        if !metadata.is_file() {
            return Err(file_error(io::ErrorKind::InvalidInput.into()));
        }
        if metadata.len() > max_bytes {
            return Err(file_too_large(limit));
        }
        Ok(())
    };
    check(fs::symlink_metadata(path).map_err(file_error)?)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let mut file = options.open(path).map_err(file_error)?;
    let metadata = file.metadata().map_err(file_error)?;
    let capacity = metadata.len();
    check(metadata)?;
    // Read up to the open file's observed size without reallocating secret bytes.
    // Retry on a subsequent store refresh if the file grows during the read.
    let mut data = Zeroizing::new(vec![0; capacity as usize + 1]);
    let mut length = 0;
    while length < data.len() {
        match file.read(&mut data[length..]) {
            Ok(0) => break,
            Ok(count) => length += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(file_error(error)),
        }
    }
    data.truncate(length);
    if data.len() as u64 > max_bytes {
        return Err(file_too_large(limit));
    }
    if data.len() as u64 > capacity {
        return Err(file_error(io::ErrorKind::InvalidData.into()));
    }
    Ok(data)
}

#[derive(Default)]
pub(super) struct PemLabels {
    key: bool,
    pub(super) encrypted: bool,
    public: bool,
}

impl PemLabels {
    /// A `.key` file, or a file with a private key block and no public block.
    pub(super) fn is_key_file(&self, extension: &str) -> bool {
        extension == "key" || (self.key && !self.public)
    }
}

pub(super) fn pem_labels(data: &[u8]) -> PemLabels {
    let mut result = PemLabels::default();
    let mut in_key = false;
    for line in data.split(|byte| *byte == b'\n') {
        let line = line.trim_ascii();
        if let Some(label) = line
            .strip_prefix(b"-----BEGIN ")
            .and_then(|line| line.strip_suffix(b"-----"))
        {
            in_key = label.ends_with(b"PRIVATE KEY");
            result.key |= in_key;
            result.encrypted |= label == b"ENCRYPTED PRIVATE KEY";
            result.public |= matches!(
                label,
                b"CERTIFICATE"
                    | b"TRUSTED CERTIFICATE"
                    | b"CERTIFICATE REQUEST"
                    | b"NEW CERTIFICATE REQUEST"
                    | b"PUBLIC KEY"
            );
        } else if line.starts_with(b"-----END ") {
            in_key = false;
        } else if in_key && let Some(colon) = line.iter().position(|&byte| byte == b':') {
            result.encrypted |= line[..colon].eq_ignore_ascii_case(b"Proc-Type")
                && line[colon + 1..]
                    .split(|&byte| byte == b',')
                    .any(|value| value.trim_ascii().eq_ignore_ascii_case(b"ENCRYPTED"));
        }
    }
    result
}

fn dns_names(sans: Vec<String>) -> impl Iterator<Item = String> {
    sans.into_iter()
        .filter_map(|san| san.strip_prefix("DNS:").map(str::to_owned))
}

impl StoreEntry {
    fn error(&mut self, file: String, error: &str) {
        self.errors.push(StoreError {
            file,
            code: code_of(error).unwrap_or(FAILED).to_owned(),
        });
    }

    fn set_csr(&mut self, file: String, csr: view::CsrView) -> Vec<u8> {
        let mut names = Vec::new();
        if let Some(cn) = csr.common_name {
            self.domain.clone_from(&cn);
            names.push(cn);
        }
        for name in dns_names(csr.sans) {
            if !names.iter().any(|other| other.eq_ignore_ascii_case(&name)) {
                names.push(name);
            }
        }
        self.csr = Some(StoreCsr {
            file,
            names,
            key_description: csr.public_key,
            subject_org: csr.subject_org,
        });
        csr.spki
    }
}

/// Entries read from the base folder before the overview is cut off.
pub(super) const MAX_BASE_ENTRIES: usize = 2000;
/// Entries read from one request folder before the rest is skipped.
pub(super) const MAX_FOLDER_ENTRIES: usize = 200;
/// Files of one request folder that are inspected.
const MAX_FOLDER_FILES: usize = 50;

pub(super) fn too_many_files() -> String {
    ui_err("CERT_FAILED").detail("too_many_files").into()
}

fn file_paths(entry: &mut StoreEntry, path: &Path) -> Vec<PathBuf> {
    let files = match fs::read_dir(path) {
        Ok(files) => files,
        Err(error) => {
            entry.error(entry.folder_name.clone(), &file_error(error));
            return Vec::new();
        }
    };
    let mut paths = Vec::new();
    let files = files
        .filter(|file| !matches!(file, Ok(file) if file.file_name().eq_ignore_ascii_case(renewal_record::FILE_NAME)));
    for (index, file) in files.enumerate() {
        if index == MAX_FOLDER_ENTRIES {
            entry.error(entry.folder_name.clone(), &too_many_files());
            break;
        }
        match file {
            Ok(file) => {
                let path = file.path();
                match fs::symlink_metadata(&path) {
                    Ok(metadata) if metadata.is_file() => {
                        if let Some(renewal) = &mut entry.renewal
                            && extension(&path) == "key"
                        {
                            renewal.key_on_server = false;
                        }
                        paths.push(path);
                    }
                    Ok(_) => {}
                    Err(error) => entry.error(filename(&path), &file_error(error)),
                }
            }
            Err(error) => entry.error(entry.folder_name.clone(), &file_error(error)),
        }
    }
    paths.sort_unstable();
    paths.truncate(MAX_FOLDER_FILES);
    paths
}

pub(super) fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn inspect_folder(path: &Path, project: Option<&str>, now: i64) -> StoreEntry {
    let raw_name = path.file_name().unwrap_or_default().to_string_lossy();
    let (domain, created) = dated_folder(&raw_name)
        .map_or((raw_name.as_ref(), None), |(stem, date)| {
            (stem, Some(date.to_owned()))
        });
    let mut entry = StoreEntry {
        folder_name: escape_ui(&raw_name),
        path: path.to_string_lossy().into_owned(),
        project: project.map(escape_ui),
        domain: escape_ui(domain),
        created,
        csr: None,
        key: None,
        certificate: None,
        renewal: None,
        errors: Vec::new(),
    };
    match renewal_record::read_record(path) {
        Ok(Some(record)) => {
            entry.renewal = Some(StoreRenewal {
                mode: record.mode,
                server_id: record.details.server_id,
                server_name: record.details.server_name,
                certificate_path: record.details.certificate_path,
                period: record.details.period.map(|period| period.name),
                key_on_server: record.mode == Mode::Server,
                key_path: record.details.remote.key_path,
                csr_path: record.details.remote.csr_path,
                installed: record.details.installed,
            });
        }
        Ok(None) => {}
        Err(error) => entry.error(renewal_record::FILE_NAME.into(), &error),
    }
    let mut spki = None;
    let mut best_certificate = None;
    let mut paths = file_paths(&mut entry, path);
    // Find a CSR first, then compare certificate keys. Within each group, retain name order.
    paths.sort_by_key(|path| extension(path) != "csr");
    for path in paths {
        let file = filename(&path);
        let extension = extension(&path);
        if !matches!(extension.as_str(), "csr" | "key" | "crt" | "cer" | "pem") {
            match fs::symlink_metadata(&path) {
                Ok(metadata) if metadata.len() > MAX_FILE_BYTES => {
                    entry.error(file, &file_too_large("4 MiB"));
                }
                Ok(_) => {}
                Err(error) => entry.error(file, &file_error(error)),
            }
            continue;
        }
        let data = match read_file(&path) {
            Ok(data) => data,
            Err(error) => {
                entry.error(file, &error);
                continue;
            }
        };
        if matches!(extension.as_str(), "key" | "pem") {
            let labels = pem_labels(&data);
            if labels.is_key_file(&extension) {
                entry.key.get_or_insert(StoreKey {
                    file,
                    encrypted: labels.encrypted,
                });
                continue;
            }
        }
        let parsed = match view::view_store_bytes(&data, now) {
            Ok(parsed) => parsed,
            Err(error) => {
                entry.error(file, &error);
                continue;
            }
        };
        if parsed.skipped_blocks > 0 {
            entry.error(file.clone(), UNRECOGNISED);
        }
        if extension == "csr" {
            if let Some(csr) = parsed.csr {
                if spki.is_none() {
                    spki = Some(entry.set_csr(file, csr));
                }
            } else if parsed.skipped_blocks == 0 {
                entry.error(file, UNRECOGNISED);
            }
        } else if parsed.certificates.is_empty() {
            if parsed.skipped_blocks == 0 {
                entry.error(file, UNRECOGNISED);
            }
        } else {
            for cert in parsed.certificates {
                let matches_request = spki
                    .as_ref()
                    .map(|request| same_public_key(request, &cert.spki));
                let rank = (matches_request == Some(true), !cert.is_ca);
                if best_certificate
                    .as_ref()
                    .is_none_or(|(best, _)| rank > *best)
                {
                    best_certificate = Some((
                        rank,
                        certificate_summary(file.clone(), cert, matches_request),
                    ));
                }
            }
        }
    }
    if let Some(renewal) = &mut entry.renewal {
        renewal.key_on_server &= entry.key.is_none();
    }
    entry.certificate = best_certificate.map(|(_, certificate)| certificate);
    entry
        .errors
        .sort_by(|left, right| left.file.cmp(&right.file));
    entry
}

/// Compares two DER SubjectPublicKeyInfos by key, not by encoding: RSA by modulus and
/// exponent (NULL or absent parameters), EC by named curve and point, Ed25519 by key
/// bytes. Other algorithms compare the full encoding.
pub(super) fn same_public_key(left: &[u8], right: &[u8]) -> bool {
    use x509_parser::{
        der_parser::asn1_rs::Tag,
        prelude::{FromDer, SubjectPublicKeyInfo},
        public_key::PublicKey,
    };
    const RSA: &str = "1.2.840.113549.1.1.1";
    const EC: &str = "1.2.840.10045.2.1";
    const ED25519: &str = "1.3.101.112";
    const P256: &str = "1.2.840.10045.3.1.7";
    const P384: &str = "1.3.132.0.34";

    fn uncompressed<C>(point: &[u8]) -> Option<Box<[u8]>>
    where
        C: p256::elliptic_curve::CurveArithmetic,
        p256::elliptic_curve::FieldBytesSize<C>: p256::elliptic_curve::sec1::ModulusSize,
        p256::elliptic_curve::AffinePoint<C>: p256::elliptic_curve::sec1::FromSec1Point<C>
            + p256::elliptic_curve::sec1::ToSec1Point<C>,
    {
        use p256::elliptic_curve::sec1::ToSec1Point;
        let key = p256::elliptic_curve::PublicKey::<C>::from_sec1_bytes(point).ok()?;
        Some(key.to_sec1_point(false).as_bytes().into())
    }

    fn parse(der: &[u8]) -> Option<SubjectPublicKeyInfo<'_>> {
        SubjectPublicKeyInfo::from_der(der)
            .ok()
            .filter(|(rest, _)| rest.is_empty())
            .map(|(_, spki)| spki)
    }
    fn unsigned(bytes: &[u8]) -> &[u8] {
        let start = bytes
            .iter()
            .position(|&byte| byte != 0)
            .unwrap_or(bytes.len());
        &bytes[start..]
    }
    let (Some(left_key), Some(right_key)) = (parse(left), parse(right)) else {
        return false;
    };
    let algorithm = &left_key.algorithm.algorithm;
    if *algorithm != right_key.algorithm.algorithm {
        return false;
    }
    match algorithm.to_id_string().as_str() {
        RSA => {
            let null_or_absent = |spki: &SubjectPublicKeyInfo<'_>| {
                spki.algorithm
                    .parameters
                    .as_ref()
                    .is_none_or(|params| params.tag() == Tag::Null && params.data.is_empty())
            };
            if !null_or_absent(&left_key) || !null_or_absent(&right_key) {
                return false;
            }
            match (left_key.parsed(), right_key.parsed()) {
                (Ok(PublicKey::RSA(a)), Ok(PublicKey::RSA(b))) => {
                    unsigned(a.modulus) == unsigned(b.modulus)
                        && unsigned(a.exponent) == unsigned(b.exponent)
                }
                _ => false,
            }
        }
        EC => {
            let curve = |spki: &SubjectPublicKeyInfo<'_>| {
                spki.algorithm
                    .parameters
                    .as_ref()
                    .and_then(|params| params.as_oid().ok())
                    .map(|oid| oid.to_id_string())
            };
            let Some(curve_left) = curve(&left_key) else {
                return false;
            };
            if Some(&curve_left) != curve(&right_key).as_ref() {
                return false;
            }
            let (left_point, right_point) = (
                &left_key.subject_public_key.data,
                &right_key.subject_public_key.data,
            );
            // Compare compressed and uncompressed encodings of the same point as equal.
            match curve_left.as_str() {
                P256 => uncompressed::<p256::NistP256>(left_point)
                    .is_some_and(|left| Some(left) == uncompressed::<p256::NistP256>(right_point)),
                P384 => uncompressed::<p384::NistP384>(left_point)
                    .is_some_and(|left| Some(left) == uncompressed::<p384::NistP384>(right_point)),
                _ => left_point == right_point,
            }
        }
        ED25519 => {
            left_key.algorithm.parameters.is_none()
                && right_key.algorithm.parameters.is_none()
                && left_key.subject_public_key.data == right_key.subject_public_key.data
        }
        _ => left == right,
    }
}

fn certificate_summary(
    file: String,
    cert: CertInfo,
    matches_request: Option<bool>,
) -> StoreCertificate {
    StoreCertificate {
        sha256: cert.sha256,
        file,
        subject: cert.subject,
        subject_org: cert.subject_org,
        issuer: cert.issuer,
        not_after: cert.not_after,
        not_before: cert.not_before,
        names: dns_names(cert.sans).collect(),
        self_signed: cert.self_signed,
        matches_request,
    }
}

/// Read budgets of the overview; tests use smaller ones.
#[derive(Clone, Copy)]
pub(super) struct Limits {
    /// Entries read from the base folder.
    pub(super) base_entries: usize,
    /// Entries read from one subfolder while classifying it (also a project folder).
    pub(super) project_entries: usize,
    /// Request folders listed in total.
    pub(super) requests: usize,
    /// Project folders listed.
    pub(super) projects: usize,
    /// Folder entries read (each one inspected) for one listing in total.
    pub(super) total_entries: usize,
}

pub(super) const LIMITS: Limits = Limits {
    base_entries: MAX_BASE_ENTRIES,
    project_entries: MAX_FOLDER_ENTRIES,
    requests: 500,
    projects: 200,
    total_entries: 20_000,
};

/// Extensions that mark request files.
const REQUEST_EXTENSIONS: [&str; 8] = ["csr", "key", "crt", "cer", "pem", "p7b", "p12", "pfx"];

/// Folder entries left to read in one listing.
struct Budget(usize);

impl Budget {
    fn take(&mut self) -> bool {
        let available = self.0 > 0;
        self.0 = self.0.saturating_sub(1);
        available
    }
}

#[derive(Default)]
struct Listing {
    /// Real subfolders (no symlinks or junctions), sorted.
    folders: Vec<PathBuf>,
    /// A regular file with a request extension lies directly in the folder.
    request_files: bool,
    /// More than `limit` entries: the rest was not read.
    unread: bool,
    /// The listing budget ran out.
    exhausted: bool,
}

/// Reads at most `limit` entries of `dir`; stops at the first request file if asked.
fn read_folder(
    dir: &Path,
    limit: usize,
    budget: &mut Budget,
    stop_at_request_file: bool,
    skip_archive: bool,
) -> io::Result<Listing> {
    let mut listing = Listing::default();
    let entries = fs::read_dir(dir)?.filter(|entry| {
        !skip_archive
            || !entry
                .as_ref()
                .is_ok_and(|entry| super::archive::is_archive_name(&entry.file_name()))
    });
    for (index, entry) in entries.enumerate() {
        if index == limit {
            listing.unread = true;
            break;
        }
        if !budget.take() {
            listing.exhausted = true;
            break;
        }
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.is_file() && REQUEST_EXTENSIONS.contains(&extension(&path).as_str()) {
            listing.request_files = true;
            if stop_at_request_file {
                break;
            }
        } else if super::archive::real_dir(&path, &metadata).unwrap_or(false) {
            listing.folders.push(path);
        }
    }
    listing.folders.sort_unstable();
    Ok(listing)
}

enum Kind {
    Request,
    /// Sorted subfolders (the project's request folders) and whether entries were left unread.
    Project(Vec<PathBuf>, bool),
}

/// A direct subfolder of the base folder is a project folder if one of its subfolders holds
/// request files (loose files such as a CA chain may lie next to them); otherwise a request
/// folder if it holds request files itself; otherwise a project folder (also when empty).
/// An unreadable folder counts as a request folder, so the overview shows its error.
/// None: the listing budget ran out.
fn classify(path: &Path, limits: Limits, budget: &mut Budget) -> Option<Kind> {
    let Ok(listing) = read_folder(path, limits.project_entries, budget, false, false) else {
        return Some(Kind::Request);
    };
    if listing.exhausted {
        return None;
    }
    if listing.request_files {
        for folder in &listing.folders {
            match read_folder(folder, limits.project_entries, budget, true, false) {
                Ok(sub) if sub.exhausted => return None,
                Ok(sub) if sub.request_files => {
                    return Some(Kind::Project(listing.folders, listing.unread));
                }
                _ => {}
            }
        }
        return Some(Kind::Request);
    }
    Some(Kind::Project(listing.folders, listing.unread))
}

/// True if `path`, a direct subfolder of the base folder, classifies as a request folder.
pub(super) fn is_request_folder(path: &Path) -> bool {
    matches!(
        classify(path, LIMITS, &mut Budget(LIMITS.total_entries)),
        Some(Kind::Request)
    )
}

/// True if request files lie directly in `path`.
pub(super) fn has_request_files(path: &Path) -> bool {
    read_folder(
        path,
        LIMITS.project_entries,
        &mut Budget(LIMITS.total_entries),
        true,
        false,
    )
    .is_ok_and(|listing| listing.request_files)
}

/// Request and project folders of a base folder.
#[derive(Default)]
pub(super) struct Layout {
    /// Request folders with the name of the project folder they sit in.
    pub(super) requests: Vec<(PathBuf, Option<String>)>,
    /// Project folders (name, path), sorted.
    pub(super) projects: Vec<(String, PathBuf)>,
    /// A budget was hit; folders are missing.
    pub(super) truncated: bool,
}

/// Classifies the direct subfolders of `base_dir`; request folders inside project folders
/// are their direct subfolders (deeper levels and symlinks are ignored). Reads no
/// certificate files.
pub(super) fn layout(base_dir: &Path, limits: Limits) -> io::Result<Layout> {
    let mut budget = Budget(limits.total_entries);
    let base = read_folder(base_dir, limits.base_entries, &mut budget, false, true)?;
    let mut layout = Layout {
        truncated: base.unread || base.exhausted,
        ..Layout::default()
    };
    let count = base.folders.len();
    for (index, child) in base.folders.into_iter().enumerate() {
        if layout.requests.len() >= limits.requests && layout.projects.len() >= limits.projects {
            layout.truncated |= index < count;
            break;
        }
        let Some(kind) = classify(&child, limits, &mut budget) else {
            layout.truncated = true;
            break;
        };
        match kind {
            Kind::Request => {
                if layout.requests.len() < limits.requests {
                    layout.requests.push((child, None));
                } else {
                    layout.truncated = true;
                }
            }
            Kind::Project(folders, unread) => {
                if layout.projects.len() == limits.projects {
                    layout.truncated = true;
                    continue;
                }
                layout.truncated |= unread;
                let name = child
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                for folder in folders {
                    if layout.requests.len() == limits.requests {
                        layout.truncated = true;
                        break;
                    }
                    layout.requests.push((folder, Some(name.clone())));
                }
                layout.projects.push((name, child));
            }
        }
    }
    Ok(layout)
}

fn list(base_dir: &str, limits: Limits) -> Result<StoreList, String> {
    let base_dir = base_directory(base_dir)?;
    list_root(&base_dir, limits)
}

pub(super) fn list_root(base_dir: &Path, limits: Limits) -> Result<StoreList, String> {
    let layout = layout(base_dir, limits).map_err(file_error)?;
    let now = view::now_unix();
    let entries = layout
        .requests
        .iter()
        .map(|(path, project)| inspect_folder(path, project.as_deref(), now))
        .collect();
    Ok(StoreList {
        entries,
        truncated: layout.truncated,
        // Only names the project commands accept; entries keep their project either way.
        projects: layout
            .projects
            .into_iter()
            .map(|(name, _)| name)
            .filter(|name| project::is_listable_project_name(name))
            .collect(),
    })
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveInfo {
    requests: u32,
    keys: u32,
    certificates: u32,
    unknown: u32,
    valid_certificates: Vec<ValidCertificate>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ValidCertificate {
    folder: String,
    not_after: i64,
    sha256: String,
}

impl RemoveInfo {
    pub(super) fn inspect(&mut self, path: &Path, folder: &str, now: i64) {
        let extension = extension(path);
        if !matches!(extension.as_str(), "csr" | "key" | "pem" | "crt" | "cer") {
            self.unknown += 1;
            return;
        }
        let Ok(data) = read_file(path) else {
            self.unknown += 1;
            return;
        };
        if extension == "csr" {
            self.requests += 1;
        }
        let labels = pem_labels(&data);
        let key = extension == "key" || (extension == "pem" && labels.key);
        let mut unknown = false;
        if key {
            self.keys += 1;
            unknown = super::keys::decode(&data, None)
                .is_err_and(|error| code_of(&error) != Some("CERT_KEY_PASSPHRASE_REQUIRED"));
            if extension == "key" || !labels.public {
                self.unknown += u32::from(unknown);
                return;
            }
        }
        let Ok(parsed) = view::view_store_bytes(&data, now) else {
            self.unknown += 1;
            return;
        };
        if extension == "csr" {
            self.unknown +=
                u32::from(parsed.csr.is_none() || parsed.skipped_blocks > 0 || labels.key);
            return;
        }
        self.unknown += u32::from(
            unknown
                || parsed.certificates.is_empty()
                || parsed.skipped_blocks > 0
                || (!key && labels.key),
        );
        for cert in parsed.certificates.into_iter().filter(|cert| !cert.is_ca) {
            self.certificates += 1;
            if cert.not_before <= now && cert.not_after > now {
                self.valid_certificates.push(ValidCertificate {
                    folder: escape_ui(folder),
                    not_after: cert.not_after,
                    sha256: cert.sha256,
                });
            }
        }
    }

    pub(super) fn unclassified(&mut self) {
        self.unknown += 1;
    }
}

pub(crate) fn listed_fingerprints(
    base_dir: &str,
) -> impl Iterator<Item = (String, String, Option<String>)> {
    list(base_dir, LIMITS)
        .into_iter()
        .flat_map(|list| list.entries)
        .filter_map(|entry| {
            let certificate = entry.certificate?;
            Some((
                certificate.sha256.replace(':', "").to_ascii_lowercase(),
                entry.folder_name,
                entry.project,
            ))
        })
}

#[tauri::command]
pub async fn cert_store_list(base_dir: String) -> Result<StoreList, String> {
    spawn_blocking(move || list(&base_dir, LIMITS))
        .await
        .map_err(|_| FAILED)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{BasicConstraints, CertificateParams, IsCa, KeyPair, PublicKeyData};
    use serde_json::json;

    fn requests(requests: usize) -> Limits {
        Limits { requests, ..LIMITS }
    }

    fn fixture(base: &Path) -> PathBuf {
        let folder = base.join("example.com-2026-12-03-2");
        fs::create_dir(&folder).unwrap();
        folder
    }

    #[test]
    fn lists_pending_requests_and_picks_the_certificate_matching_the_csr() {
        let temp = tempfile::tempdir().unwrap();
        let folder = fixture(temp.path());
        let mut params =
            CertificateParams::new(vec!["example.com".into(), "www.example.com".into()]).unwrap();
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "example.com");
        let key = Zeroizing::new(KeyPair::generate().unwrap());
        params
            .distinguished_name
            .push(rcgen::DnType::OrganizationName, "Muster GmbH");
        let csr = params.serialize_request(&*key).unwrap();
        fs::write(folder.join("example.com.csr"), csr.der()).unwrap();
        let key_pem = Zeroizing::new(key.serialize_pem());
        fs::write(folder.join("example.com.key"), key_pem.as_bytes()).unwrap();
        let base = temp.path().to_str().unwrap();
        let pending = serde_json::to_value(list(base, LIMITS).unwrap()).unwrap();
        assert_eq!(
            pending,
            json!({
                "truncated": false,
                "projects": [],
                "entries": [{
                    "folderName": "example.com-2026-12-03-2",
                    "path": folder,
                    "project": null,
                    "domain": "example.com",
                    "created": "2026-12-03",
                    "csr": {
                        "file": "example.com.csr",
                        "names": ["example.com", "www.example.com"],
                        "keyDescription": "ECDSA P-256",
                        "subjectOrg": {
                            "organization": "Muster GmbH",
                            "locality": "",
                            "state": "",
                            "country": ""
                        }
                    },
                    "key": {"file": "example.com.key", "encrypted": false},
                    "certificate": null,
                    "errors": []
                }]
            })
        );

        let other_key = Zeroizing::new(KeyPair::generate().unwrap());
        let wrong = params.self_signed(&*other_key).unwrap();
        fs::write(folder.join("a.crt"), wrong.pem()).unwrap();
        let mut entry = list(base, LIMITS).unwrap().entries.remove(0);
        assert_eq!(
            entry.certificate.take().unwrap().matches_request,
            Some(false)
        );

        let matching = params.self_signed(&*key).unwrap();
        fs::write(
            folder.join("b.crt"),
            format!("{}{}", wrong.pem(), matching.pem()),
        )
        .unwrap();
        let issued = serde_json::to_value(list(base, LIMITS).unwrap()).unwrap();
        let cert = &issued["entries"][0]["certificate"];
        assert_eq!(cert["file"], "b.crt");
        assert_eq!(cert["subjectOrg"]["organization"], "Muster GmbH");
        assert_eq!(cert["matchesRequest"], true);
        assert_eq!(cert["selfSigned"], "verified");
        assert_eq!(cert["names"], json!(["example.com", "www.example.com"]));
        assert_eq!(cert["notAfter"], params.not_after.unix_timestamp());
        assert_eq!(cert["notBefore"], params.not_before.unix_timestamp());
        assert!(cert["subject"].as_str().unwrap().contains("example.com"));
        assert_eq!(cert["issuer"], cert["subject"]);
        assert_eq!(issued["entries"][0]["errors"], json!([]));
    }

    #[test]
    fn renewal_record_does_not_count_toward_folder_file_cap() {
        let temp = tempfile::tempdir().unwrap();
        let folder = fixture(temp.path());
        let params = CertificateParams::new(vec!["example.com".into()]).unwrap();
        let key = Zeroizing::new(KeyPair::generate().unwrap());
        let csr = params.serialize_request(&*key).unwrap();
        fs::write(folder.join("z.csr"), csr.der()).unwrap();
        let key_pem = Zeroizing::new(key.serialize_pem());
        fs::write(folder.join("z.key"), key_pem.as_bytes()).unwrap();
        fs::write(
            folder.join("z.crt"),
            params.self_signed(&*key).unwrap().pem(),
        )
        .unwrap();
        for index in 0..MAX_FOLDER_FILES - 3 {
            fs::write(folder.join(format!("extra-{index}.txt")), b"").unwrap();
        }
        let record = json!({
            "version": 1, "mode": "local", "createdAt": 0,
            "serverId": "server", "serverName": "server", "certificatePath": "/etc/ssl/z.crt",
            "previousFingerprintSha256": "ab".repeat(32), "layout": "none",
            "remote": { "previousFiles": {} }, "names": ["example.com"]
        });
        fs::write(folder.join("WERKTERM-RENEWAL.JSON"), record.to_string()).unwrap();

        let entry = list(temp.path().to_str().unwrap(), LIMITS)
            .unwrap()
            .entries
            .remove(0);
        assert_eq!(entry.csr.unwrap().file, "z.csr");
        assert_eq!(entry.key.unwrap().file, "z.key");
        assert_eq!(entry.certificate.unwrap().file, "z.crt");
        assert!(entry.renewal.is_some());
        assert!(entry.errors.is_empty());
    }

    #[test]
    fn lists_a_der_chain_without_a_csr_and_prefers_the_first_non_ca() {
        let temp = tempfile::tempdir().unwrap();
        let folder = fixture(temp.path());
        let key = Zeroizing::new(KeyPair::generate().unwrap());
        let mut params = CertificateParams::new(vec!["ca.example.com".into()]).unwrap();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let ca = params.self_signed(&*key).unwrap();
        let params = CertificateParams::new(vec!["leaf.example.com".into()]).unwrap();
        let leaf = params.self_signed(&*key).unwrap();
        fs::write(
            folder.join("chain.cer"),
            [ca.der().as_ref(), leaf.der().as_ref()].concat(),
        )
        .unwrap();
        let entry = list(temp.path().to_str().unwrap(), LIMITS)
            .unwrap()
            .entries
            .remove(0);
        assert_eq!(entry.domain, "example.com");
        let cert = entry.certificate.unwrap();
        assert_eq!(cert.names, ["leaf.example.com"]);
        assert_eq!(cert.matches_request, None);
    }

    #[test]
    fn reports_bad_files_and_recognizes_private_pem_headers_only() {
        let temp = tempfile::tempdir().unwrap();
        let folder = fixture(temp.path());
        let oversized = fs::File::create(folder.join("big.crt")).unwrap();
        oversized.set_len(MAX_FILE_BYTES + 1).unwrap();
        fs::write(folder.join("bad.csr"), b"invalid").unwrap();

        for pem in [
            b"-----BEGIN ENCRYPTED PRIVATE KEY-----\nopaque\n-----END ENCRYPTED PRIVATE KEY-----".as_slice(),
            b"-----BEGIN RSA PRIVATE KEY-----\r\nProc-Type: 4, ENCRYPTED\r\nopaque\r\n-----END RSA PRIVATE KEY-----",
        ] {
            fs::write(folder.join("encrypted.pem"), pem).unwrap();
            let entry = list(temp.path().to_str().unwrap(), LIMITS).unwrap().entries.remove(0);
            let key = entry.key.unwrap();
            assert!(key.encrypted);
            assert_eq!(key.file, "encrypted.pem");
            assert!(entry.certificate.is_none());
            assert_eq!(
                serde_json::to_value(entry.errors).unwrap(),
                json!([{"file": "bad.csr", "code": "CERT_UNRECOGNISED"}, {"file": "big.crt", "code": "CERT_FILE_TOO_LARGE"}])
            );
        }
    }

    #[test]
    fn sorts_before_truncating_and_ignores_symlinks() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().to_str().unwrap();
        for folder in ["z", "b", "a"] {
            fs::create_dir(temp.path().join(folder)).unwrap();
            fs::write(temp.path().join(folder).join("request.csr"), b"").unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(temp.path().join("b"), temp.path().join("0")).unwrap();
            let key = temp.path().join("direct.key");
            fs::write(&key, b"-----BEGIN PRIVATE KEY-----").unwrap();
            symlink(key, temp.path().join("a/symlink.key")).unwrap();
        }
        let truncated = list(base, requests(2)).unwrap();
        assert!(truncated.truncated);
        assert_eq!(
            truncated
                .entries
                .iter()
                .map(|entry| entry.folder_name.as_str())
                .collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert!(truncated.entries[0].key.is_none());
        let full = list(base, requests(3)).unwrap();
        assert!(!full.truncated);
        assert_eq!(full.entries.len(), 3);
        assert!(full.entries[0].created.is_none());
        assert!(
            list(temp.path().join("missing").to_str().unwrap(), LIMITS)
                .unwrap_err()
                .contains("base_dir")
        );
    }

    #[test]
    fn parses_only_valid_calendar_dates_from_folder_suffixes() {
        for name in [
            "domain-2024-02-29",
            "domain-2024-02-29-2",
            "domain-2024-02-29-99",
        ] {
            assert_eq!(dated_folder(name), Some(("domain", "2024-02-29")));
        }
        for name in [
            "domain-2026-02-29",
            "domain-2024-02-29-1",
            "domain-2024-02-29-100",
            "❤️",
        ] {
            assert_eq!(dated_folder(name), None);
        }
    }

    fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        match content.len() {
            len @ 0..=127 => out.push(len as u8),
            len @ 128..=255 => out.extend([0x81, len as u8]),
            len => out.extend([0x82, (len >> 8) as u8, len as u8]),
        }
        out.extend_from_slice(content);
        out
    }

    fn rsa_spki(null_params: bool, exponent: &[u8]) -> Vec<u8> {
        let mut algorithm = tlv(
            0x06,
            &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01],
        );
        if null_params {
            algorithm.extend([0x05, 0x00]);
        }
        let mut modulus = vec![0x00, 0xc3];
        modulus.extend([0x55; 255]);
        let key = tlv(0x30, &[tlv(0x02, &modulus), tlv(0x02, exponent)].concat());
        let bits = tlv(0x03, &[[0x00].as_slice(), &key].concat());
        tlv(0x30, &[tlv(0x30, &algorithm), bits].concat())
    }

    #[test]
    fn compares_public_keys_semantically() {
        let with_null = rsa_spki(true, &[1, 0, 1]);
        let without = rsa_spki(false, &[1, 0, 1]);
        assert_ne!(with_null, without);
        assert!(same_public_key(&with_null, &without));
        assert!(same_public_key(&without, &with_null));
        assert!(!same_public_key(&with_null, &rsa_spki(true, &[3])));
        assert!(!same_public_key(&with_null, b"not der"));

        let key = Zeroizing::new(KeyPair::generate().unwrap());
        let other = Zeroizing::new(KeyPair::generate().unwrap());
        let (ec, ec_other) = (
            key.subject_public_key_info(),
            other.subject_public_key_info(),
        );
        assert!(same_public_key(&ec, &ec));
        assert!(!same_public_key(&ec, &ec_other));
        assert!(!same_public_key(&ec, &with_null));
        // The same P-256 point, compressed.
        use p256::elliptic_curve::sec1::ToSec1Point;
        let point = &ec[ec.len() - 65..];
        let compressed = p256::PublicKey::from_sec1_bytes(point)
            .unwrap()
            .to_sec1_point(true);
        let algorithm = &ec[2..ec.len() - 68];
        let compressed = tlv(
            0x30,
            &[
                algorithm,
                &tlv(0x03, &[[0x00].as_slice(), compressed.as_bytes()].concat()),
            ]
            .concat(),
        );
        assert_ne!(compressed, ec);
        assert!(same_public_key(&ec, &compressed));
        assert!(same_public_key(&compressed, &ec));
        assert!(!same_public_key(&compressed, &ec_other));
        let mut trailing = ec.clone();
        trailing.push(0);
        assert!(!same_public_key(&ec, &trailing));
    }

    #[test]
    fn stops_reading_large_folders() {
        let temp = tempfile::tempdir().unwrap();
        // Inside a project, so the folder is listed whatever order the entries are read in.
        let project = temp.path().join("project");
        fs::create_dir(&project).unwrap();
        let folder = fixture(&project);
        for index in 0..=MAX_FOLDER_ENTRIES {
            fs::write(folder.join(format!("{index:03}.txt")), b"").unwrap();
        }
        let entry = list(temp.path().to_str().unwrap(), LIMITS)
            .unwrap()
            .entries
            .remove(0);
        assert_eq!(
            serde_json::to_value(entry.errors).unwrap(),
            json!([{"file": "example.com-2026-12-03-2", "code": "CERT_FAILED"}])
        );

        for index in 0..MAX_BASE_ENTRIES {
            fs::write(temp.path().join(format!("{index:04}.txt")), b"").unwrap();
        }
        let listed = list(temp.path().to_str().unwrap(), LIMITS).unwrap();
        assert!(listed.truncated);
        assert!(listed.entries.len() <= 1);
    }

    fn names(list: &StoreList) -> Vec<(&str, Option<&str>)> {
        list.entries
            .iter()
            .map(|entry| (entry.folder_name.as_str(), entry.project.as_deref()))
            .collect()
    }

    #[test]
    fn classifies_request_and_project_folders() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        for (folder, file) in [
            ("direct.example-2026-12-03", Some("x.CSR")),
            ("pfx-only", Some("bundle.PfX")),
            ("p7b-only", Some("chain.p7b")),
            ("customer", None),
            ("customer/a.example-2026-12-03", Some("a.key")),
            ("customer/b.example-2026-12-03", None),
            ("customer/b.example-2026-12-03/deeper", None),
            ("empty-project", None),
            ("notes", Some("readme.txt")),
            // Loose certificate files next to a request folder: still a project.
            ("mixed", Some("ca-chain.pem")),
            ("mixed/r", Some("x.csr")),
            // Request files and a subfolder without any: a request folder.
            ("req-with-sub", Some("x.csr")),
            ("req-with-sub/misc", Some("notes.txt")),
            // A real project folder, but no name the project commands accept.
            ("zz\u{202e}bad", None),
            ("zz\u{202e}bad/inner", None),
        ] {
            fs::create_dir(base.join(folder)).unwrap();
            if let Some(file) = file {
                fs::write(base.join(folder).join(file), b"").unwrap();
            }
        }
        // A folder named like a certificate file stays a subfolder, not a request file.
        fs::create_dir(base.join("notes").join("sub.crt")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            // Symlinks count at no level: neither as folders nor as request files.
            symlink(base.join("customer"), base.join("linked-project")).unwrap();
            symlink(
                base.join("customer/a.example-2026-12-03"),
                base.join("customer/linked-request"),
            )
            .unwrap();
            fs::create_dir(base.join("symlinked-file")).unwrap();
            symlink(
                base.join("customer/a.example-2026-12-03/a.key"),
                base.join("symlinked-file/a.key"),
            )
            .unwrap();
        }
        let listed = list(base.to_str().unwrap(), LIMITS).unwrap();
        assert!(!listed.truncated);
        assert_eq!(
            names(&listed),
            [
                ("a.example-2026-12-03", Some("customer")),
                ("b.example-2026-12-03", Some("customer")),
                ("direct.example-2026-12-03", None),
                ("r", Some("mixed")),
                ("sub.crt", Some("notes")),
                ("p7b-only", None),
                ("pfx-only", None),
                ("req-with-sub", None),
                ("inner", Some(r"zz\u{202E}bad")),
            ]
        );
        let projects: &[&str] = if cfg!(unix) {
            &[
                "customer",
                "empty-project",
                "mixed",
                "notes",
                "symlinked-file",
            ]
        } else {
            &["customer", "empty-project", "mixed", "notes"]
        };
        assert_eq!(listed.projects, projects);
        let wire = serde_json::to_value(&listed).unwrap();
        assert_eq!(wire["entries"][0]["project"], "customer");
        assert_eq!(wire["entries"][2]["project"], json!(null));
        assert_eq!(
            Path::new(wire["entries"][0]["path"].as_str().unwrap()),
            base.join("customer").join("a.example-2026-12-03")
        );
        assert_eq!(wire["entries"][0]["domain"], "a.example");
        assert!(is_request_folder(&base.join("pfx-only")));
        assert!(!is_request_folder(&base.join("empty-project")));
        assert!(!is_request_folder(&base.join("mixed")));
        assert!(is_request_folder(&base.join("req-with-sub")));
        assert!(has_request_files(&base.join("mixed")));
        assert!(!has_request_files(&base.join("empty-project")));
    }

    #[test]
    fn truncates_at_each_budget() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        for project in ["p1", "p2", "p3"] {
            for request in ["r1", "r2"] {
                fs::create_dir_all(base.join(project).join(request)).unwrap();
            }
        }
        let path = base.to_str().unwrap();
        let full = list(path, LIMITS).unwrap();
        assert!(!full.truncated);
        assert_eq!(full.entries.len(), 6);
        assert_eq!(full.projects, ["p1", "p2", "p3"]);

        let few_requests = list(path, requests(3)).unwrap();
        assert!(few_requests.truncated);
        assert_eq!(
            names(&few_requests),
            [("r1", Some("p1")), ("r2", Some("p1")), ("r1", Some("p2"))]
        );
        assert_eq!(few_requests.projects, ["p1", "p2", "p3"]);

        let few_projects = list(
            path,
            Limits {
                projects: 2,
                ..LIMITS
            },
        )
        .unwrap();
        assert!(few_projects.truncated);
        assert_eq!(few_projects.projects, ["p1", "p2"]);
        assert_eq!(few_projects.entries.len(), 4);

        let few_project_entries = list(
            path,
            Limits {
                project_entries: 1,
                ..LIMITS
            },
        )
        .unwrap();
        assert!(few_project_entries.truncated);
        assert_eq!(few_project_entries.entries.len(), 3);

        // 3 base entries, then 2 per project: p3 no longer fits into 8.
        let few_total_entries = list(
            path,
            Limits {
                total_entries: 8,
                ..LIMITS
            },
        )
        .unwrap();
        assert!(few_total_entries.truncated);
        assert_eq!(few_total_entries.projects, ["p1", "p2"]);
        assert_eq!(few_total_entries.entries.len(), 4);
        let exact = list(
            path,
            Limits {
                total_entries: 9,
                ..LIMITS
            },
        )
        .unwrap();
        assert!(!exact.truncated);
        assert_eq!(exact.entries.len(), 6);

        let few_base_entries = list(
            path,
            Limits {
                base_entries: 1,
                ..LIMITS
            },
        )
        .unwrap();
        assert!(few_base_entries.truncated);
        assert_eq!(few_base_entries.projects.len(), 1);
    }
}
