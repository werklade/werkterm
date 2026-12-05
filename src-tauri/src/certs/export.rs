use super::{
    FAILED, absolute_path, base_directory, file_error, invalid, keys,
    request::deserialize_passphrase,
    store::{
        MAX_FOLDER_ENTRIES, extension, pem_labels, read_file, same_public_key, too_many_files,
    },
    view::{
        UNRECOGNISED, escape_ui, now_unix, parse_certificate, view_store_bytes, view_store_with_der,
    },
    write_atomic,
};
use crate::ui_error::code_of;
use cms::{
    cert::{CertificateChoices, x509::Certificate},
    content_info::{CmsVersion, ContentInfo},
    signed_data::{EncapsulatedContentInfo, SignedData, SignerInfos},
};
use der::{Any, Decode, Encode, asn1::ObjectIdentifier};
use p12_keystore::{
    Certificate as P12Certificate, EncryptionAlgorithm, KeyStore, KeyStoreEntry, MacAlgorithm,
    PrivateKey, PrivateKeyChain,
};
use pkcs8::{LineEnding, der::pem};
use rsa::sha2::{Digest, Sha256};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};
use zeroize::Zeroizing;

const DATA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.1");
pub(super) const SIGNED_DATA: ObjectIdentifier =
    ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.2");

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Format {
    Pem,
    PemChain,
    Der,
    P7bPem,
    P7bDer,
    Pfx,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportInput {
    folder: String,
    cert_file: String,
    format: Format,
    target: String,
    overwrite: bool,
    #[serde(default, deserialize_with = "deserialize_passphrase")]
    key_passphrase: Option<Zeroizing<String>>,
    #[serde(default, deserialize_with = "deserialize_passphrase")]
    pfx_password: Option<Zeroizing<String>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResult {
    path: String,
    format: Format,
    certificates: u32,
}

/// CSR files parsed to find the request key; more are ignored.
const MAX_CSR_CANDIDATES: usize = 4;

pub(super) fn request_files(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let mut paths = Vec::new();
    for (index, entry) in fs::read_dir(folder).map_err(file_error)?.enumerate() {
        if index == MAX_FOLDER_ENTRIES {
            return Err(too_many_files());
        }
        let entry = entry.map_err(file_error)?;
        if entry.file_type().map_err(file_error)?.is_file() {
            paths.push(entry.path());
        }
    }
    paths.sort_unstable();
    Ok(paths)
}

fn export_chain(data: &[u8], files: &[PathBuf]) -> Result<Vec<Vec<u8>>, String> {
    let now = now_unix();
    let mut chain = Vec::new();
    let view = view_store_with_der(data, now, &mut |der| chain.push(der.to_vec()))?;
    let request = files
        .iter()
        .filter(|path| extension(path) == "csr")
        .take(MAX_CSR_CANDIDATES)
        .find_map(|path| {
            let bytes = read_file(path).ok()?;
            view_store_bytes(&bytes, now).ok()?.csr
        });
    let mut ranks = view.certificates.iter().map(|cert| {
        (
            request
                .as_ref()
                .is_some_and(|csr| same_public_key(&csr.spki, &cert.spki)),
            !cert.is_ca,
        )
    });
    let mut best = ranks.next().ok_or(UNRECOGNISED)?;
    let mut leaf = 0;
    for (index, rank) in ranks.enumerate() {
        if rank > best {
            best = rank;
            leaf = index + 1;
        }
    }
    chain[..=leaf].rotate_right(1);
    Ok(chain)
}

pub(super) fn pkcs7(chain: &[Vec<u8>]) -> der::Result<Vec<u8>> {
    let certificates = chain
        .iter()
        .map(|bytes| Certificate::from_der(bytes).map(CertificateChoices::Certificate))
        .collect::<der::Result<Vec<_>>>()?;
    let signed = SignedData {
        version: CmsVersion::V1,
        digest_algorithms: Default::default(),
        encap_content_info: EncapsulatedContentInfo {
            econtent_type: DATA,
            econtent: None,
        },
        // DER sorts the certificate SET OF by encoding.
        certificates: Some(certificates.try_into()?),
        crls: None,
        signer_infos: SignerInfos(Default::default()),
    };
    ContentInfo {
        content_type: SIGNED_DATA,
        content: Any::encode_from(&signed)?,
    }
    .to_der()
}

/// Key files decoded when several candidates are present.
const MAX_KEY_CANDIDATES: usize = 4;

/// Finds the private key of the folder with the same rule as the overview (a `.key` file,
/// or a `.pem` file with a private key block and no public block). With several
/// candidates, the one matching the leaf certificate wins.
fn private_key(
    files: &[PathBuf],
    passphrase: Option<&str>,
    leaf_spki: &[u8],
) -> Result<keys::StoredKey, String> {
    let mut candidates = Vec::new();
    for path in files {
        let ext = extension(path);
        if !matches!(ext.as_str(), "key" | "pem") {
            continue;
        }
        let bytes = read_file(path)?;
        if pem_labels(&bytes).is_key_file(&ext) {
            if candidates.len() == MAX_KEY_CANDIDATES {
                return Err(invalid("key_ambiguous").into());
            }
            candidates.push(bytes);
        }
    }
    let single = match candidates.len() {
        0 => return Err(invalid("no_key").into()),
        count => count == 1,
    };
    let mut passphrase_error = None;
    for bytes in candidates {
        let (key, info) = match keys::decode(&bytes, passphrase) {
            Ok(decoded) => decoded,
            Err(error) if single => return Err(error),
            Err(error) => {
                if matches!(
                    code_of(&error),
                    Some("CERT_KEY_PASSPHRASE_REQUIRED" | "CERT_KEY_PASSPHRASE_WRONG")
                ) {
                    passphrase_error.get_or_insert(error);
                }
                continue;
            }
        };
        let (_, key_spki) = pem::decode_vec(info.public_key_pem.as_bytes()).map_err(|_| FAILED)?;
        if same_public_key(&key_spki, leaf_spki) {
            return Ok(key);
        }
        if single {
            return Err(invalid("key_mismatch").into());
        }
    }
    // An encrypted candidate may be the right one: ask for its passphrase first.
    Err(passphrase_error.unwrap_or_else(|| invalid("key_ambiguous").into()))
}

/// PKCS#12 stores the friendlyName as a BMPString: the leaf CN if it is non-empty and
/// within the BMP, else the first such DNS name, else "certificate".
fn friendly_name(leaf: &x509_parser::certificate::X509Certificate<'_>) -> String {
    let usable = |name: &&str| !name.is_empty() && name.chars().all(|c| u32::from(c) <= 0xFFFF);
    let common_name = leaf
        .subject()
        .iter_common_name()
        .next()
        .and_then(|name| name.as_str().ok())
        .filter(usable);
    let dns_name = || {
        leaf.subject_alternative_name()
            .ok()
            .flatten()
            .and_then(|names| {
                names
                    .value
                    .general_names
                    .iter()
                    .find_map(|name| match name {
                        x509_parser::extensions::GeneralName::DNSName(dns) => {
                            Some(*dns).filter(usable)
                        }
                        _ => None,
                    })
            })
    };
    common_name
        .or_else(dns_name)
        .unwrap_or("certificate")
        .to_owned()
}

fn pkcs12(
    chain: &[Vec<u8>],
    files: &[PathBuf],
    passphrase: Option<&str>,
    password: &str,
) -> Result<Vec<u8>, String> {
    let leaf = parse_certificate(&chain[0]).ok_or(UNRECOGNISED)?;
    let key = private_key(files, passphrase, leaf.public_key().raw)?;
    let friendly_name = friendly_name(&leaf);
    let local_key_id = Sha256::digest(&chain[0]).to_vec();
    let certificates = chain
        .iter()
        .map(|cert| P12Certificate::from_der(cert))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| FAILED)?;

    // p12-keystore owns a plaintext copy and uses internal key and password buffers
    // that it does not zeroize. Our original key bytes and passwords are zeroized.
    let key = PrivateKey::from_der(&key.der).map_err(|_| FAILED)?;
    let entry = PrivateKeyChain::new(local_key_id, key, certificates);
    let mut store = KeyStore::new();
    store.add_entry(&friendly_name, KeyStoreEntry::PrivateKeyChain(entry));

    // 10,000 rounds exceed OpenSSL 3's 2,048 default and avoid the import cost
    // of the 600,000 rounds used for standalone Werkterm keys.
    store
        .writer(password)
        .encryption_algorithm(EncryptionAlgorithm::PbeWithHmacSha256AndAes256)
        .encryption_iterations(10_000)
        .mac_algorithm(MacAlgorithm::HmacSha256)
        .mac_iterations(10_000)
        .write()
        .map_err(|_| FAILED.into())
}

type ExportSource = (Vec<Vec<u8>>, Vec<PathBuf>);

fn certificate_path(folder: &Path, cert_file: &str) -> Result<PathBuf, String> {
    if cert_file.contains(['/', '\\', '\0', ':'])
        || cert_file.contains("..")
        || !matches!(
            Path::new(cert_file).components().next(),
            Some(Component::Normal(_))
        )
    {
        return Err(invalid("cert_file").into());
    }
    Ok(folder.join(cert_file))
}

fn export_source(folder: &Path, certificate_path: &Path) -> Result<ExportSource, String> {
    let data = read_file(certificate_path)?;
    let files = request_files(folder)?;
    Ok((export_chain(&data, &files)?, files))
}

pub(crate) struct UploadMaterial {
    pub(crate) certificate: String,
    pub(crate) intermediates: String,
    pub(crate) key: Zeroizing<Vec<u8>>,
}

/// Resolves the local request folder under the certificate store for upload.
/// As with archive commands, the store is writable only by the user. We accept
/// that another process running as that user can swap folders for symlinks
/// between these path checks and the reads.
pub(crate) fn upload_material(
    base: &str,
    folder: &str,
    cert_file: &str,
    passphrase: Option<&str>,
) -> Result<UploadMaterial, String> {
    let base = base_directory(base)?.canonicalize().map_err(file_error)?;
    let folder = base_directory(folder)?.canonicalize().map_err(file_error)?;
    if folder == base || !folder.starts_with(&base) {
        return Err(invalid("folder").into());
    }
    let (chain, files) = export_source(&folder, &certificate_path(&folder, cert_file)?)?;
    let leaf = parse_certificate(&chain[0]).ok_or(UNRECOGNISED)?;
    if leaf.validity().not_after.timestamp() <= now_unix() {
        return Err(crate::ui_error::ui_err("NPM_LOCAL_EXPIRED").into());
    }
    let key = private_key(&files, passphrase, leaf.public_key().raw)?;
    let mut intermediates = String::new();
    for cert in &chain[1..] {
        intermediates.push_str(&certificate_pem(cert)?);
    }
    Ok(UploadMaterial {
        certificate: certificate_pem(&chain[0])?,
        intermediates,
        key: keys::private_key_pem(&key)?,
    })
}

pub(super) fn certificate_pem(der: &[u8]) -> Result<String, String> {
    pem::encode_string("CERTIFICATE", LineEnding::LF, der).map_err(|_| FAILED.into())
}

fn export(input: ExportInput) -> Result<ExportResult, String> {
    let folder = base_directory(&input.folder)?;
    let path = absolute_path(input.target)?;
    let source = certificate_path(&folder, &input.cert_file)?;
    let private = input.format == Format::Pfx;
    let password = input
        .pfx_password
        .as_ref()
        .map(|password| password.as_str());
    if private && password.is_none_or(str::is_empty) {
        return Err(invalid("pfx_password").into());
    }

    let (mut chain, files) = export_source(&folder, &source)?;
    if matches!(input.format, Format::Pem | Format::Der) {
        chain.truncate(1);
    }
    let certificates = chain.len() as u32;
    let bytes = match input.format {
        Format::Pem | Format::PemChain => {
            let mut output = Vec::new();
            for cert in &chain {
                let block = certificate_pem(cert)?;
                output.extend_from_slice(block.as_bytes());
            }
            output
        }
        Format::Der => chain.remove(0),
        Format::P7bDer => pkcs7(&chain).map_err(|_| FAILED)?,
        Format::P7bPem => {
            let der = pkcs7(&chain).map_err(|_| FAILED)?;
            pem::encode_string("PKCS7", LineEnding::LF, &der)
                .map_err(|_| FAILED)?
                .into_bytes()
        }
        Format::Pfx => pkcs12(
            &chain,
            &files,
            input.key_passphrase.as_ref().map(|p| p.as_str()),
            password.unwrap_or_default(),
        )?,
    };
    write_atomic(&path, &bytes, private, input.overwrite)?;
    Ok(ExportResult {
        path: escape_ui(&path.to_string_lossy()),
        format: input.format,
        certificates,
    })
}

#[tauri::command]
pub async fn cert_store_export(input: ExportInput) -> Result<ExportResult, String> {
    tauri::async_runtime::spawn_blocking(move || export(input))
        .await
        .map_err(|_| FAILED)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_error::code_of;
    use p12_keystore::Pkcs12ImportPolicy;
    use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};

    struct Fixture {
        dir: tempfile::TempDir,
        leaf: rcgen::Certificate,
        ca: rcgen::Certificate,
        key: keys::StoredKey,
    }

    fn params(name: &str) -> CertificateParams {
        let mut params = CertificateParams::default();
        params.distinguished_name.push(DnType::CommonName, name);
        params
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let ca_key = Zeroizing::new(KeyPair::generate().unwrap());
            let mut ca_params = params("Test CA");
            ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
            let ca = ca_params.self_signed(&*ca_key).unwrap();
            let issuer = Issuer::from_params(&ca_params, &*ca_key);
            let (key, _) = keys::generate("p256", None).unwrap();
            let pair = Zeroizing::new(KeyPair::try_from(key.der.as_slice()).unwrap());
            let leaf = params("leaf.example").signed_by(&*pair, &issuer).unwrap();
            fs::write(dir.path().join("cert.pem"), ca.pem() + &leaf.pem()).unwrap();
            Self { dir, leaf, ca, key }
        }

        fn input(&self, format: &str) -> ExportInput {
            serde_json::from_value(serde_json::json!({
                "folder": self.dir.path(),
                "certFile": "cert.pem",
                "format": format,
                "target": self.dir.path().join(format),
                "overwrite": false,
                "pfxPassword": if format == "pfx" { Some("export secret") } else { None },
            }))
            .unwrap()
        }

        fn output(&self, format: &str, count: u32) -> Vec<u8> {
            let input = self.input(format);
            let path = input.target.clone();
            let result = export(input).unwrap();
            assert_eq!(
                serde_json::to_value(result).unwrap(),
                serde_json::json!({
                    "path": path, "format": format, "certificates": count,
                })
            );
            fs::read(path).unwrap()
        }
    }

    fn parsed_chain(data: &[u8]) -> Vec<Vec<u8>> {
        let mut certs = Vec::new();
        view_store_with_der(data, now_unix(), &mut |der| certs.push(der.to_vec())).unwrap();
        certs
    }

    #[test]
    fn public_formats_round_trip() {
        let fixture = Fixture::new();
        let leaf = fixture.leaf.der().to_vec();
        let ca = fixture.ca.der().to_vec();
        let pem = fixture.output("pem", 1);
        assert!(pem.starts_with(b"-----BEGIN CERTIFICATE-----"));
        assert_eq!(parsed_chain(&pem), std::slice::from_ref(&leaf));
        assert_eq!(
            parsed_chain(&fixture.output("pem_chain", 2)),
            [leaf.clone(), ca.clone()]
        );
        assert_eq!(fixture.output("der", 1), leaf);

        for format in ["p7b_der", "p7b_pem"] {
            let bytes = fixture.output(format, 2);
            let der = if format == "p7b_pem" {
                let (label, der) = pem::decode_vec(&bytes).unwrap();
                assert_eq!(label, "PKCS7");
                der
            } else {
                bytes
            };
            let info = ContentInfo::from_der(&der).unwrap();
            assert_eq!(info.content_type, SIGNED_DATA);
            let signed: SignedData = info.content.decode_as().unwrap();
            assert_eq!(signed.version, CmsVersion::V1);
            assert!(signed.digest_algorithms.is_empty());
            assert!(signed.signer_infos.0.is_empty());
            assert_eq!(signed.encap_content_info.econtent_type, DATA);
            assert!(signed.encap_content_info.econtent.is_none());
            let certs = signed.certificates.unwrap();
            let mut actual: Vec<_> = certs.0.iter().map(|cert| cert.to_der().unwrap()).collect();
            let mut expected = [leaf.clone(), ca.clone()];
            actual.sort_unstable();
            expected.sort_unstable();
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn csr_spki_selects_leaf_and_preserves_remaining_der_order() {
        let fixture = Fixture::new();
        let other_key = Zeroizing::new(KeyPair::generate().unwrap());
        let other = params("other.example").self_signed(&*other_key).unwrap();
        let mut bundle = Vec::new();
        for cert in [&fixture.ca, &other, &fixture.leaf] {
            bundle.extend_from_slice(cert.der());
        }
        fs::write(fixture.dir.path().join("cert.pem"), bundle).unwrap();
        let pair = Zeroizing::new(KeyPair::try_from(fixture.key.der.as_slice()).unwrap());
        let csr = params("different-name.example")
            .serialize_request(&*pair)
            .unwrap();
        fs::write(fixture.dir.path().join("request.csr"), csr.pem().unwrap()).unwrap();
        let certs = parsed_chain(&fixture.output("pem_chain", 3));
        assert_eq!(
            certs,
            [
                fixture.leaf.der().to_vec(),
                fixture.ca.der().to_vec(),
                other.der().to_vec()
            ]
        );
    }

    #[test]
    fn pfx_round_trips_key_and_chain() {
        let fixture = Fixture::new();
        let key = fixture.dir.path().join("private.pem");
        keys::save(&fixture.key, &key, None, false).unwrap();
        let bytes = fixture.output("pfx", 2);
        let store =
            KeyStore::from_pkcs12(&bytes, "export secret", Pkcs12ImportPolicy::Strict).unwrap();
        let (alias, chain) = store.private_key_chain().unwrap();
        assert_eq!(alias, "leaf.example");
        assert_eq!(chain.key().as_der(), fixture.key.der.as_slice());
        let certs: Vec<_> = chain.certs().iter().map(P12Certificate::as_der).collect();
        assert_eq!(
            certs,
            [fixture.leaf.der().as_ref(), fixture.ca.der().as_ref()]
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(fixture.dir.path().join("pfx"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn missing_mismatched_and_ambiguous_keys() {
        let fixture = Fixture::new();
        let error = |detail: &str| {
            assert_eq!(
                export(fixture.input("pfx")).err().unwrap(),
                invalid(detail).to_string()
            );
        };
        error("no_key");
        let (other, _) = keys::generate("p256", None).unwrap();
        keys::save(&other, &fixture.dir.path().join("other.key"), None, false).unwrap();
        error("key_mismatch");
        let leaf_key = fixture.dir.path().join("leaf.pem");
        keys::save(&fixture.key, &leaf_key, None, false).unwrap();
        // The key that matches the leaf wins over the other candidate.
        assert_eq!(export(fixture.input("pfx")).unwrap().certificates, 2);
        fs::remove_file(fixture.dir.path().join("pfx")).unwrap();
        // A combined file with a public block is no key candidate (same rule as the overview).
        let combined = [
            fs::read(&leaf_key).unwrap(),
            fixture.leaf.pem().into_bytes(),
        ]
        .concat();
        fs::write(&leaf_key, combined).unwrap();
        error("key_mismatch");
        fs::remove_file(&leaf_key).unwrap();
        keys::save(&other, &fixture.dir.path().join("third.key"), None, false).unwrap();
        error("key_ambiguous");
        // An encrypted candidate without passphrase asks for it before reporting ambiguity.
        keys::save(
            &fixture.key,
            &fixture.dir.path().join("encrypted.key"),
            Some("secret"),
            false,
        )
        .unwrap();
        assert_eq!(
            export(fixture.input("pfx")).err().as_deref(),
            Some("CERT_KEY_PASSPHRASE_REQUIRED")
        );
    }

    #[test]
    fn pfx_encrypted_key_passphrase() {
        let fixture = Fixture::new();
        let path = fixture.dir.path().join("leaf.key");
        keys::save(&fixture.key, &path, Some("source secret"), false).unwrap();
        let mut input = fixture.input("pfx");
        assert_eq!(
            export(fixture.input("pfx")).err().as_deref(),
            Some("CERT_KEY_PASSPHRASE_REQUIRED")
        );
        let mut wrong = fixture.input("pfx");
        wrong.key_passphrase = Some(Zeroizing::new("incorrect".into()));
        assert_eq!(
            export(wrong).err().as_deref(),
            Some("CERT_KEY_PASSPHRASE_WRONG")
        );
        input.key_passphrase = Some(Zeroizing::new("source secret".into()));
        let target = input.target.clone();
        assert_eq!(export(input).unwrap().certificates, 2);
        KeyStore::from_pkcs12(
            &fs::read(target).unwrap(),
            "export secret",
            Pkcs12ImportPolicy::Strict,
        )
        .unwrap();
    }

    #[test]
    fn pfx_friendly_name_avoids_characters_outside_the_bmp() {
        let fixture = Fixture::new();
        keys::save(
            &fixture.key,
            &fixture.dir.path().join("leaf.key"),
            None,
            false,
        )
        .unwrap();
        let pair = Zeroizing::new(KeyPair::try_from(fixture.key.der.as_slice()).unwrap());
        for (sans, alias) in [
            (
                vec!["leaf.example".into(), "other.example".into()],
                "leaf.example",
            ),
            (vec![], "certificate"),
        ] {
            let mut leaf = CertificateParams::new(sans).unwrap();
            leaf.distinguished_name
                .push(DnType::CommonName, "Lock \u{1f512}");
            let leaf = leaf.self_signed(&*pair).unwrap();
            fs::write(fixture.dir.path().join("cert.pem"), leaf.pem()).unwrap();
            let target = fixture.dir.path().join("pfx");
            let _ = fs::remove_file(&target);
            export(fixture.input("pfx")).unwrap();
            let store = KeyStore::from_pkcs12(
                &fs::read(target).unwrap(),
                "export secret",
                Pkcs12ImportPolicy::Strict,
            )
            .unwrap();
            assert_eq!(store.private_key_chain().unwrap().0, alias);
        }
    }

    #[test]
    fn stops_reading_large_request_folders() {
        let fixture = Fixture::new();
        for index in 0..MAX_FOLDER_ENTRIES {
            fs::write(fixture.dir.path().join(format!("{index:03}.txt")), b"").unwrap();
        }
        assert_eq!(
            code_of(&export(fixture.input("pem")).err().unwrap()),
            Some("CERT_FAILED")
        );
    }

    #[test]
    fn upload_checks_containment_expiration_and_key_match() {
        let fixture = Fixture::new();
        let base = tempfile::tempdir().unwrap();
        let folder = base.path().join("request");
        fs::create_dir(&folder).unwrap();
        let load = |folder: &Path| {
            upload_material(
                base.path().to_str().unwrap(),
                folder.to_str().unwrap(),
                "cert.pem",
                None,
            )
        };
        assert_eq!(
            load(fixture.dir.path()).err().unwrap(),
            invalid("folder").to_string()
        );

        let key = folder.join("private.key");
        keys::save(&fixture.key, &key, None, false).unwrap();
        let other = Zeroizing::new(KeyPair::generate().unwrap());
        let mismatched = params("other.example").self_signed(&*other).unwrap();
        let cert = folder.join("cert.pem");
        fs::write(&cert, mismatched.pem()).unwrap();
        assert_eq!(
            load(&folder).err().unwrap(),
            invalid("key_mismatch").to_string()
        );

        let pair = Zeroizing::new(KeyPair::try_from(fixture.key.der.as_slice()).unwrap());
        let mut expired = params("expired.example");
        expired.not_before = rcgen::date_time_ymd(2000, 1, 1);
        expired.not_after = rcgen::date_time_ymd(2001, 1, 1);
        fs::write(&cert, expired.self_signed(&*pair).unwrap().pem()).unwrap();
        assert_eq!(
            code_of(&load(&folder).err().unwrap()),
            Some("NPM_LOCAL_EXPIRED")
        );

        fs::write(&cert, fixture.leaf.pem()).unwrap();
        assert!(load(&folder).unwrap().intermediates.is_empty());
    }

    #[test]
    fn validates_paths_and_overwrite() {
        let fixture = Fixture::new();
        for name in [
            "../cert.pem",
            "nested/cert.pem",
            r"nested\cert.pem",
            "cert..pem",
        ] {
            let mut input = fixture.input("pem");
            input.cert_file = name.into();
            assert_eq!(
                export(input).err().unwrap(),
                invalid("cert_file").to_string()
            );
        }
        let mut input = fixture.input("der");
        fs::write(&input.target, b"existing").unwrap();
        assert_eq!(
            code_of(&export(fixture.input("der")).err().unwrap()),
            Some("EXISTS")
        );
        assert_eq!(fs::read(&input.target).unwrap(), b"existing");
        input.overwrite = true;
        export(input).unwrap();
        assert_eq!(
            fs::read(fixture.dir.path().join("der")).unwrap(),
            fixture.leaf.der().as_ref()
        );
    }
}
