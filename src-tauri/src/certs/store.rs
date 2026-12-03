use super::{
    FAILED, base_directory, file_error, file_too_large,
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

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreList {
    entries: Vec<StoreEntry>,
    truncated: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StoreEntry {
    folder_name: String,
    path: String,
    domain: String,
    created: Option<String>,
    csr: Option<StoreCsr>,
    key: Option<StoreKey>,
    certificate: Option<StoreCertificate>,
    errors: Vec<StoreError>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StoreCsr {
    file: String,
    names: Vec<String>,
    key_description: String,
}

#[derive(Debug, Serialize)]
struct StoreKey {
    file: String,
    encrypted: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StoreCertificate {
    file: String,
    subject: String,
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
    let check = |metadata: fs::Metadata| {
        if !metadata.is_file() {
            return Err(file_error(io::ErrorKind::InvalidInput.into()));
        }
        if metadata.len() > MAX_FILE_BYTES {
            return Err(file_too_large("4 MiB"));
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
    if data.len() as u64 > MAX_FILE_BYTES {
        return Err(file_too_large("4 MiB"));
    }
    if data.len() as u64 > capacity {
        return Err(file_error(io::ErrorKind::InvalidData.into()));
    }
    Ok(data)
}

#[derive(Default)]
pub(super) struct PemLabels {
    key: bool,
    encrypted: bool,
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
    for (index, file) in files.enumerate() {
        if index == MAX_FOLDER_ENTRIES {
            entry.error(entry.folder_name.clone(), &too_many_files());
            break;
        }
        match file {
            Ok(file) => {
                let path = file.path();
                match fs::symlink_metadata(&path) {
                    Ok(metadata) if metadata.is_file() => paths.push(path),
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

fn inspect_folder(path: &Path, now: i64) -> StoreEntry {
    let raw_name = path.file_name().unwrap_or_default().to_string_lossy();
    let (domain, created) = dated_folder(&raw_name)
        .map_or((raw_name.as_ref(), None), |(stem, date)| {
            (stem, Some(date.to_owned()))
        });
    let mut entry = StoreEntry {
        folder_name: escape_ui(&raw_name),
        path: escape_ui(&path.to_string_lossy()),
        domain: escape_ui(domain),
        created,
        csr: None,
        key: None,
        certificate: None,
        errors: Vec::new(),
    };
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
        file,
        subject: cert.subject,
        issuer: cert.issuer,
        not_after: cert.not_after,
        not_before: cert.not_before,
        names: dns_names(cert.sans).collect(),
        self_signed: cert.self_signed,
        matches_request,
    }
}

/// Direct subfolders of `base_dir` (no symlinks), sorted; reads at most
/// [`MAX_BASE_ENTRIES`] entries. The flag reports that entries were left unread.
pub(super) fn subfolders(base_dir: &Path) -> io::Result<(Vec<PathBuf>, bool)> {
    let mut folders = Vec::new();
    let mut truncated = false;
    for (index, entry) in fs::read_dir(base_dir)?.enumerate() {
        if index == MAX_BASE_ENTRIES {
            truncated = true;
            break;
        }
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_dir()) {
            folders.push(path);
        }
    }
    folders.sort_unstable();
    Ok((folders, truncated))
}

fn list(base_dir: &str, limit: usize) -> Result<StoreList, String> {
    let base_dir = base_directory(base_dir)?;
    let (folders, unread) = subfolders(&base_dir).map_err(file_error)?;
    let truncated = unread || folders.len() > limit;
    let now = view::now_unix();
    let entries = folders
        .iter()
        .take(limit)
        .map(|path| inspect_folder(path, now))
        .collect();
    Ok(StoreList { entries, truncated })
}

#[tauri::command]
pub async fn cert_store_list(base_dir: String) -> Result<StoreList, String> {
    spawn_blocking(move || list(&base_dir, 500))
        .await
        .map_err(|_| FAILED)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{BasicConstraints, CertificateParams, IsCa, KeyPair, PublicKeyData};
    use serde_json::json;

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
        let csr = params.serialize_request(&*key).unwrap();
        fs::write(folder.join("example.com.csr"), csr.der()).unwrap();
        let key_pem = Zeroizing::new(key.serialize_pem());
        fs::write(folder.join("example.com.key"), key_pem.as_bytes()).unwrap();
        let base = temp.path().to_str().unwrap();
        let pending = serde_json::to_value(list(base, 500).unwrap()).unwrap();
        assert_eq!(
            pending,
            json!({
                "truncated": false,
                "entries": [{
                    "folderName": "example.com-2026-12-03-2",
                    "path": folder,
                    "domain": "example.com",
                    "created": "2026-12-03",
                    "csr": {
                        "file": "example.com.csr",
                        "names": ["example.com", "www.example.com"],
                        "keyDescription": "ECDSA P-256"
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
        let mut entry = list(base, 500).unwrap().entries.remove(0);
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
        let issued = serde_json::to_value(list(base, 500).unwrap()).unwrap();
        let cert = &issued["entries"][0]["certificate"];
        assert_eq!(cert["file"], "b.crt");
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
        let entry = list(temp.path().to_str().unwrap(), 500)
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
            let entry = list(temp.path().to_str().unwrap(), 500).unwrap().entries.remove(0);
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
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(temp.path().join("b"), temp.path().join("0")).unwrap();
            let key = temp.path().join("direct.key");
            fs::write(&key, b"-----BEGIN PRIVATE KEY-----").unwrap();
            symlink(key, temp.path().join("a/symlink.key")).unwrap();
        }
        let truncated = list(base, 2).unwrap();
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
        let full = list(base, 3).unwrap();
        assert!(!full.truncated);
        assert_eq!(full.entries.len(), 3);
        assert!(full.entries[0].created.is_none());
        assert!(
            list(temp.path().join("missing").to_str().unwrap(), 500)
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
        let folder = fixture(temp.path());
        for index in 0..=MAX_FOLDER_ENTRIES {
            fs::write(folder.join(format!("{index:03}.txt")), b"").unwrap();
        }
        let entry = list(temp.path().to_str().unwrap(), 500)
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
        let listed = list(temp.path().to_str().unwrap(), 500).unwrap();
        assert!(listed.truncated);
        assert!(listed.entries.len() <= 1);
    }
}
