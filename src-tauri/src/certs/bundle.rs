use super::{
    FAILED, absolute_path,
    archive::checked_store_folder,
    base_directory,
    export::{SIGNED_DATA, certificate_pem, request_files},
    file_error, invalid, keys,
    renewal_record::{Mode, read_record},
    store::{extension, pem_labels, read_file, read_file_with_limit, same_public_key},
    view::{
        CertInfo, MAX_CERTS, TOO_MANY, UNRECOGNISED, escape_ui, inspect_chain, now_unix,
        parse_certificate, pem_blocks, view_store_bytes, view_store_with_der,
    },
    watch::CertState,
    write_atomic_inner,
};
use crate::ui_error::{code_of, ui_code};
use base64ct::{Base64, Base64Unpadded, Encoding};
use cms::{cert::CertificateChoices, content_info::ContentInfo, signed_data::SignedData};
use der::{Decode, Encode};
use pkcs8::{EncryptedPrivateKeyInfoRef, der::pem};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::HashSet,
    ffi::OsString,
    fs,
    io::ErrorKind,
    net::IpAddr,
    path::{Path, PathBuf},
};

mod zip;

const MAX_SOURCE_BYTES: u64 = 5 * 1024 * 1024;
const MAX_CHAIN_DEPTH: usize = 10;
const MAX_SEARCH_STEPS: usize = 10_000;
const MAX_IGNORED: usize = 200;
const MAX_NAME_CHARS: usize = 200;
const NO_LEAF: &str = ui_code("CERT_IMPORT_NO_MATCHING_LEAF");
const ENCRYPTED: &str = ui_code("CERT_IMPORT_KEY_ENCRYPTED");
const EXISTS: &str = ui_code("CERT_IMPORT_EXISTS");

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportInput {
    folder: String,
    sources: Vec<String>,
    expected_names: Option<Vec<String>>,
    write: bool,
    overwrite: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    leaf: Leaf,
    chain: Vec<ChainCertificate>,
    excluded_roots: Vec<Root>,
    duplicates: usize,
    ignored: Vec<Ignored>,
    ignored_more: usize,
    written: Option<String>,
    warnings: Vec<&'static str>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Leaf {
    #[serde(flatten)]
    certificate: ChainCertificate,
    sans: Vec<String>,
    not_before: i64,
    not_after: i64,
}

#[derive(Debug, Serialize)]
struct ChainCertificate {
    subject: String,
    issuer: String,
    sha256: String,
}

impl From<&CertInfo> for ChainCertificate {
    fn from(info: &CertInfo) -> Self {
        Self {
            subject: info.subject.clone(),
            issuer: info.issuer.clone(),
            sha256: info.sha256.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
struct Root {
    subject: String,
    sha256: String,
}

#[derive(Debug, Serialize)]
struct Ignored {
    name: String,
    reason: &'static str,
}

struct Certificate {
    info: CertInfo,
    der: Vec<u8>,
}

struct Bundle {
    now: i64,
    certificates: Vec<Certificate>,
    duplicates: usize,
    certificate_count: usize,
    ignored: Vec<Ignored>,
    ignored_more: usize,
    zip_budget: zip::Budget,
}

impl Bundle {
    fn ignore(&mut self, name: &str, reason: &'static str) {
        if self.ignored.len() >= MAX_IGNORED {
            self.ignored_more += 1;
            return;
        }
        self.ignored.push(Ignored {
            name: display_name(name),
            reason,
        });
    }

    fn decode(&mut self, name: &str, data: &[u8]) -> Result<(), String> {
        let mut ders = Vec::new();
        let mut infos =
            match view_store_with_der(data, self.now, &mut |der| ders.push(der.to_vec())) {
                Ok(view) => view.certificates,
                Err(error) if error != UNRECOGNISED => return Err(error),
                Err(_) => {
                    ders.clear();
                    Vec::new()
                }
            };
        for block in pem_blocks(data) {
            if !block.starts_with(b"-----BEGIN PKCS7-----") {
                continue;
            }
            let Some(end) = block
                .split_inclusive(|byte| *byte == b'\n')
                .scan(0, |offset, line| {
                    *offset += line.len();
                    Some((*offset, line))
                })
                .find_map(|(end, line)| {
                    (line.trim_ascii_end() == b"-----END PKCS7-----").then_some(end)
                })
            else {
                continue;
            };
            if let Ok(("PKCS7", der)) = pem::decode_vec(block[..end].trim_ascii_end()) {
                append_cms(&der, &mut ders, MAX_CERTS - self.certificate_count)?;
            }
        }
        if ders.is_empty() {
            append_cms_source(data, &mut ders, MAX_CERTS - self.certificate_count)?;
        }
        infos.extend(inspect_chain(
            ders[infos.len()..].iter().map(Vec::as_slice),
            self.now,
        )?);
        self.certificate_count += infos.len();
        if self.certificate_count > MAX_CERTS {
            return Err(TOO_MANY.into());
        }
        let mut recognized = false;
        for (info, der) in infos.into_iter().zip(ders) {
            if info.parse_error {
                continue;
            }
            recognized = true;
            if self
                .certificates
                .iter()
                .any(|cert| cert.info.sha256 == info.sha256)
            {
                self.duplicates += 1;
            } else {
                self.certificates.push(Certificate { info, der });
            }
        }
        if !recognized {
            self.ignore(name, "not_certificate");
        }
        Ok(())
    }
}

fn display_name(name: &str) -> String {
    let end = name
        .char_indices()
        .nth(MAX_NAME_CHARS)
        .map_or(name.len(), |(end, _)| end);
    escape_ui(&name[..end])
}

fn append_cms_source(data: &[u8], ders: &mut Vec<Vec<u8>>, limit: usize) -> Result<(), String> {
    if data.starts_with(b"\x30") {
        return append_cms(data, ders, limit);
    }
    if !data
        .iter()
        .all(|b| b.is_ascii_whitespace() || b.is_ascii_alphanumeric() || b"+/=".contains(b))
    {
        return Ok(());
    }
    let compact: String = data
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace())
        .map(char::from)
        .collect();
    if let Ok(der) = Base64::decode_vec(&compact).or_else(|_| Base64Unpadded::decode_vec(&compact))
    {
        append_cms(&der, ders, limit)?;
    }
    Ok(())
}

fn append_cms(der: &[u8], ders: &mut Vec<Vec<u8>>, limit: usize) -> Result<(), String> {
    let Ok(content) = ContentInfo::from_der(der) else {
        return Ok(());
    };
    if content.content_type != SIGNED_DATA {
        return Ok(());
    }
    let Ok(signed) = content.content.decode_as::<SignedData>() else {
        return Ok(());
    };
    if let Some(certificates) = signed.certificates {
        for choice in certificates.0.iter() {
            if let CertificateChoices::Certificate(cert) = choice {
                if ders.len() >= limit {
                    return Err(TOO_MANY.into());
                }
                ders.push(cert.to_der().map_err(|_| UNRECOGNISED)?);
            }
        }
    }
    Ok(())
}

fn request_source(files: &[PathBuf]) -> Result<&Path, ()> {
    for ext in ["csr", "key"] {
        let mut candidates = files.iter().filter(|file| extension(file) == ext);
        if let Some(path) = candidates.next() {
            return if candidates.next().is_none() {
                Ok(path)
            } else {
                Err(())
            };
        }
    }
    Err(())
}

fn imported_filename(request: &Path) -> Option<OsString> {
    let mut filename = request.file_stem()?.to_owned();
    filename.push(".crt");
    Some(filename)
}

fn request_public_key(folder: &Path, now: i64) -> Result<(OsString, Vec<u8>), String> {
    let files = request_files(folder)?;
    let path = request_source(&files).map_err(|()| invalid("folder"))?;
    let filename = imported_filename(path).ok_or_else(|| invalid("folder"))?;
    let data = read_file(path)?;
    if extension(path) == "csr" {
        let csr = view_store_bytes(&data, now)?.csr.ok_or(UNRECOGNISED)?;
        return Ok((filename, csr.spki));
    }
    if pem_labels(&data).encrypted || EncryptedPrivateKeyInfoRef::from_der(&data).is_ok() {
        return Err(ENCRYPTED.into());
    }
    let (_, description) = keys::decode(&data, None)?;
    let (_, spki) = pem::decode_vec(description.public_key_pem.as_bytes()).map_err(|_| FAILED)?;
    Ok((filename, spki))
}

fn chain_from(leaf: usize, certificates: &[Certificate], now: i64) -> (Vec<usize>, bool) {
    struct Issuer {
        index: usize,
        path_len: Option<u32>,
        root: bool,
    }

    fn search(
        current: usize,
        issuers: &[Vec<Issuer>],
        certificates: &[Certificate],
        path: &mut Vec<usize>,
        best: &mut Vec<usize>,
        intermediates: usize,
        remaining_steps: &mut usize,
    ) -> bool {
        if path.len() > best.len() {
            best.clone_from(path);
        }
        for issuer in &issuers[current] {
            if *remaining_steps == 0 {
                return false;
            }
            *remaining_steps -= 1;
            if path.contains(&issuer.index)
                || issuer
                    .path_len
                    .is_some_and(|len| (len as usize) < intermediates)
            {
                continue;
            }
            if issuer.root {
                best.clone_from(path);
                return true;
            }
            if path.len() > MAX_CHAIN_DEPTH {
                continue;
            }
            let info = &certificates[issuer.index].info;
            // RFC 5280 excludes self-issued intermediates from path length.
            let intermediates = intermediates + usize::from(info.subject_der != info.issuer_der);
            path.push(issuer.index);
            if search(
                issuer.index,
                issuers,
                certificates,
                path,
                best,
                intermediates,
                remaining_steps,
            ) {
                return true;
            }
            path.pop();
        }
        false
    }

    if certificates[leaf].info.self_signed == "verified" {
        return (Vec::new(), true);
    }
    let parsed: Vec<_> = certificates
        .iter()
        .map(|cert| parse_certificate(&cert.der).expect("parsed certificate"))
        .collect();
    let mut candidates: Vec<_> = certificates
        .iter()
        .zip(&parsed)
        .enumerate()
        .filter_map(|(index, (cert, x509))| {
            let constraints = x509.basic_constraints().ok()??.value;
            if index == leaf
                || !constraints.ca
                || !x509
                    .key_usage()
                    .is_ok_and(|usage| usage.is_none_or(|usage| usage.value.key_cert_sign()))
            {
                return None;
            }
            Some((index, cert, constraints.path_len_constraint))
        })
        .collect();
    candidates.sort_by_key(|(_, cert, _)| {
        (
            cert.info.not_after < now,
            cert.info.self_signed == "verified",
            Reverse(cert.info.not_after),
        )
    });
    let issuers: Vec<Vec<_>> = certificates
        .iter()
        .zip(&parsed)
        .map(|(child, x509)| {
            let mut issuers = Vec::new();
            for &(index, issuer, path_len) in &candidates {
                if issuer.info.subject_der != child.info.issuer_der {
                    continue;
                }
                let key_ids = child
                    .info
                    .authority_key_id
                    .as_ref()
                    .zip(issuer.info.subject_key_id.as_ref());
                if key_ids.is_some_and(|(aki, ski)| aki != ski)
                    || x509
                        .verify_signature(Some(parsed[index].public_key()))
                        .is_err()
                {
                    continue;
                }
                issuers.push(Issuer {
                    index,
                    path_len,
                    root: issuer.info.self_signed == "verified",
                });
            }
            issuers
        })
        .collect();
    let mut best = Vec::new();
    let mut remaining_steps = MAX_SEARCH_STEPS;
    let complete = search(
        leaf,
        &issuers,
        certificates,
        &mut vec![leaf],
        &mut best,
        0,
        &mut remaining_steps,
    );
    best.remove(0);
    (best, complete)
}

fn check_folder(folder: &Path) -> Result<(), String> {
    if !fs::symlink_metadata(folder).map_err(file_error)?.is_dir()
        || folder.canonicalize().map_err(file_error)? != folder
    {
        return Err(invalid("folder").into());
    }
    Ok(())
}

fn names_missing(sans: &[String], expected: &[String]) -> bool {
    fn dns(name: &str) -> String {
        format!("DNS:{}", name.trim_end_matches('.').to_ascii_lowercase())
    }
    let actual: HashSet<_> = sans
        .iter()
        .map(|san| san.strip_prefix("DNS:").map_or_else(|| san.clone(), dns))
        .collect();
    expected
        .iter()
        .map(|name| {
            let name = name.trim();
            if let Some(name) = name.strip_prefix("DNS:") {
                dns(name)
            } else if let Ok(ip) = name.strip_prefix("IP:").unwrap_or(name).parse::<IpAddr>() {
                format!("IP:{ip}")
            } else if name.starts_with("URI:") || name.starts_with("email:") {
                name.to_owned()
            } else {
                dns(name)
            }
        })
        .any(|name| !actual.contains(&name))
}

fn import(input: ImportInput) -> Result<ImportResult, String> {
    let now = now_unix();
    let folder = base_directory(&input.folder)?
        .canonicalize()
        .map_err(file_error)?;
    let (filename, spki) = request_public_key(&folder, now)?;
    let mut bundle = Bundle {
        now,
        certificates: Vec::new(),
        duplicates: 0,
        certificate_count: 0,
        ignored: Vec::new(),
        ignored_more: 0,
        zip_budget: zip::Budget::default(),
    };
    for source in input.sources {
        let path = absolute_path(source)?;
        let data = read_file_with_limit(&path, MAX_SOURCE_BYTES, "5 MiB")?;
        if extension(&path) == "zip"
            || data.starts_with(b"PK\x03\x04")
            || data.starts_with(b"PK\x05\x06")
        {
            zip::decode(&data, &mut bundle)?;
        } else {
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy();
            bundle.decode(&name, &data)?;
        }
    }
    let matching = bundle
        .certificates
        .iter()
        .enumerate()
        .filter(|(_, cert)| same_public_key(&spki, &cert.info.spki));
    let mut matching_count = 0;
    let leaf_index = matching
        .max_by_key(|(_, cert)| {
            matching_count += 1;
            let info = &cert.info;
            (
                (info.not_before..=info.not_after).contains(&now),
                !info.is_ca,
                info.not_after,
                info.not_before,
            )
        })
        .map(|(index, _)| index)
        .ok_or(NO_LEAF)?;
    let (chain, complete) = chain_from(leaf_index, &bundle.certificates, now);
    let info = &bundle.certificates[leaf_index].info;
    let mut warnings = Vec::new();
    if matching_count > 1 {
        warnings.push("older_leaf_ignored");
    }
    if !complete {
        warnings.push("chain_incomplete");
    }
    let is_current = |info: &CertInfo| (info.not_before..=info.not_after).contains(&now);
    if !is_current(info) {
        warnings.push("leaf_not_current");
    }
    if chain
        .iter()
        .any(|&index| !is_current(&bundle.certificates[index].info))
    {
        warnings.push("chain_expired");
    }
    if input
        .expected_names
        .is_some_and(|expected| names_missing(&info.sans, &expected))
    {
        warnings.push("names_missing");
    }

    let written = if input.write {
        let target = folder.join(&filename);
        let mut pem = String::new();
        for index in std::iter::once(&leaf_index).chain(&chain) {
            pem.push_str(&certificate_pem(&bundle.certificates[*index].der)?);
        }
        check_folder(&folder)?;
        write_atomic_inner(
            &target,
            pem.as_bytes(),
            false,
            input.overwrite,
            Some(&folder),
        )
        .map_err(|error| {
            if code_of(&error) == Some("EXISTS") {
                EXISTS.into()
            } else {
                error
            }
        })?;
        Some(display_name(&filename.to_string_lossy()))
    } else {
        None
    };

    Ok(ImportResult {
        leaf: Leaf {
            certificate: info.into(),
            sans: info.sans.clone(),
            not_before: info.not_before,
            not_after: info.not_after,
        },
        chain: chain
            .iter()
            .map(|index| (&bundle.certificates[*index].info).into())
            .collect(),
        excluded_roots: bundle
            .certificates
            .iter()
            .enumerate()
            .filter(|(index, cert)| *index != leaf_index && cert.info.self_signed == "verified")
            .map(|(_, cert)| Root {
                subject: cert.info.subject.clone(),
                sha256: cert.info.sha256.clone(),
            })
            .collect(),
        duplicates: bundle.duplicates,
        ignored: bundle.ignored,
        ignored_more: bundle.ignored_more,
        written,
        warnings,
    })
}

#[tauri::command]
pub async fn cert_renewal_import(input: ImportInput) -> Result<ImportResult, String> {
    tauri::async_runtime::spawn_blocking(move || import(input))
        .await
        .map_err(|_| FAILED)?
}

const MATERIAL_NOT_SERVER: &str = ui_code("CERT_INSTALL_MATERIAL_NOT_SERVER");
const MATERIAL_MISSING: &str = ui_code("CERT_INSTALL_MATERIAL_MISSING");
const MATERIAL_INVALID: &str = ui_code("CERT_INSTALL_MATERIAL_INVALID");

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallMaterial {
    certificate_pem: String,
    chain_pem: Option<String>,
    certificate_file: String,
}

fn install_material(base: &str, folder: &Path) -> Result<InstallMaterial, String> {
    let folder = checked_store_folder(base, folder)?;
    if !read_record(&folder)?.is_some_and(|record| record.mode == Mode::Server) {
        return Err(MATERIAL_NOT_SERVER.into());
    }
    let files = request_files(&folder)?;
    // Import prefers the CSR name and falls back to the key name. Neither file needs to be opened here.
    let request = request_source(&files).map_err(|()| MATERIAL_MISSING)?;
    let filename = imported_filename(request).ok_or(MATERIAL_MISSING)?;
    let path = folder.join(&filename);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Err(MATERIAL_INVALID.into()),
        Err(error) if error.kind() == ErrorKind::NotFound => return Err(MATERIAL_MISSING.into()),
        Err(error) => return Err(file_error(error)),
    }
    let data = read_file(&path)?;
    let data = data.trim_ascii();
    if !data.starts_with(b"-----BEGIN CERTIFICATE-----") {
        return Err(MATERIAL_INVALID.into());
    }
    let mut certificates = pem_blocks(data).map(|block| {
        if !block.starts_with(b"-----BEGIN CERTIFICATE-----") {
            return Err(MATERIAL_INVALID.into());
        }
        let mut decoder =
            pem::Decoder::new_detect_wrap(block.trim_ascii_end()).map_err(|_| MATERIAL_INVALID)?;
        let mut der = Vec::new();
        decoder
            .decode_to_end(&mut der)
            .map_err(|_| MATERIAL_INVALID)?;
        if parse_certificate(&der).is_none() {
            return Err(MATERIAL_INVALID.into());
        }
        certificate_pem(&der)
    });
    let certificate_pem = certificates.next().ok_or(MATERIAL_INVALID)??;
    let mut chain = String::new();
    // Same bound as the import: the leaf plus at most MAX_CERTS - 1 chain certificates.
    for (index, certificate) in certificates.enumerate() {
        if index + 1 >= MAX_CERTS {
            return Err(MATERIAL_INVALID.into());
        }
        chain.push_str(&certificate?);
    }
    Ok(InstallMaterial {
        certificate_pem,
        chain_pem: (!chain.is_empty()).then_some(chain),
        certificate_file: filename.to_string_lossy().into_owned(),
    })
}

#[tauri::command]
pub async fn cert_renewal_install_material(
    folder: String,
    state: tauri::State<'_, CertState>,
    window: tauri::WebviewWindow,
) -> Result<InstallMaterial, String> {
    let base = state.store_base(&window)?;
    tauri::async_runtime::spawn_blocking(move || install_material(&base, Path::new(&folder)))
        .await
        .map_err(|_| FAILED)?
}

#[cfg(test)]
mod tests;
