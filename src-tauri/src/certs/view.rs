use crate::ui_error::ui_code;
use p12_keystore::{Pkcs12Archive, error::Error as P12Error};
use serde::Serialize;
use sha1::{Digest, Sha1};
use std::{fs::File, io::Read, net::IpAddr};
use x509_parser::{
    certification_request::X509CertificationRequest,
    error::X509Error,
    pem::parse_x509_pem,
    prelude::{
        AlgorithmIdentifier, FromDer, GeneralName, ParsedExtension, SubjectPublicKeyInfo,
        X509Certificate, parse_x509_certificate,
    },
};
use zeroize::Zeroizing;

pub(super) const UNRECOGNISED: &str = ui_code("CERT_UNRECOGNISED");
const TOO_MANY: &str = ui_code("CERT_TOO_MANY");
const MAX_CERTS: usize = 100;
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
const DAY: i64 = 86_400;
const PEM_BEGIN: &[u8] = b"-----BEGIN ";

#[derive(Debug, Serialize)]
pub struct CertView {
    kind: &'static str,
    certificates: Vec<CertInfo>,
    csr: Option<CsrView>,
    contains_private_key: bool,
    skipped_blocks: u32,
    chain_ordered: bool,
}

#[derive(Debug, Serialize)]
pub struct CertInfo {
    subject: String,
    issuer: String,
    #[serde(skip)]
    subject_der: Vec<u8>,
    #[serde(skip)]
    issuer_der: Vec<u8>,
    serial: String,
    version: u32,
    not_before: i64,
    not_after: i64,
    status: &'static str,
    days_left: i64,
    sans: Vec<String>,
    key_usage: Vec<String>,
    extended_key_usage: Vec<String>,
    is_ca: bool,
    path_len: Option<u32>,
    public_key: String,
    signature_algorithm: String,
    self_signed: bool,
    sha1: String,
    sha256: String,
}

#[derive(Debug, Serialize)]
pub struct CsrView {
    subject: String,
    sans: Vec<String>,
    public_key: String,
    signature_algorithm: String,
    signature_valid: bool,
}

impl CertView {
    fn new(kind: &'static str) -> Self {
        Self {
            kind,
            certificates: Vec::new(),
            csr: None,
            contains_private_key: false,
            skipped_blocks: 0,
            chain_ordered: true,
        }
    }

    fn finish(mut self) -> Result<Self, String> {
        if self.certificates.is_empty() && self.csr.is_none() {
            return Err(UNRECOGNISED.into());
        }
        self.chain_ordered = chain_ordered(&self.certificates);
        Ok(self)
    }
}

pub(super) fn chain_ordered(certificates: &[CertInfo]) -> bool {
    certificates
        .windows(2)
        .all(|pair| pair[0].issuer_der == pair[1].subject_der)
}

pub(super) fn now_unix() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

pub(super) fn parse_certificate(data: &[u8]) -> Option<X509Certificate<'_>> {
    let (rest, cert) = parse_x509_certificate(data).ok()?;
    rest.is_empty().then_some(cert)
}

pub(super) fn inspect_chain<'a>(
    certificates: impl IntoIterator<Item = &'a [u8]>,
    now: i64,
) -> Result<Vec<CertInfo>, String> {
    let mut result = Vec::new();
    for der in certificates {
        check_count(result.len())?;
        let cert = parse_certificate(der).ok_or(UNRECOGNISED)?;
        result.push(cert_info(&cert, der, now));
    }
    Ok(result)
}

fn check_count(count: usize) -> Result<(), String> {
    if count >= MAX_CERTS {
        return Err(TOO_MANY.into());
    }
    Ok(())
}

pub fn view_bytes(data: &[u8], password: Option<&str>, now_unix: i64) -> Result<CertView, String> {
    if let Some(start) = pem_start(data) {
        return view_pem(&data[start..], now_unix);
    }
    if let Some(cert) = parse_certificate(data) {
        let mut view = CertView::new("certificates");
        view.certificates.push(cert_info(&cert, data, now_unix));
        return Ok(view);
    }
    if let Some(csr) = parse_csr(data) {
        let mut view = CertView::new("csr");
        view.csr = Some(csr);
        return Ok(view);
    }

    // Inspect the bags before keystore import can reorder or discard certificates or keys.
    let archive = Pkcs12Archive::from_pkcs12(data, password.unwrap_or_default()).map_err(
        |error| match error {
            P12Error::MacError(_) | P12Error::UnpadError | P12Error::Pkcs5Error(_) => {
                if password.is_some() {
                    ui_code("CERT_P12_PASSWORD_WRONG")
                } else {
                    ui_code("CERT_P12_PASSWORD_REQUIRED")
                }
            }
            _ => UNRECOGNISED,
        },
    )?;
    let mut view = CertView::new("pkcs12");
    view.contains_private_key = !archive.keys.is_empty() || !archive.secrets.is_empty();
    view.certificates = inspect_chain(archive.certs.iter().map(|bag| bag.cert.as_der()), now_unix)?;
    view.finish()
}

fn pem_start(data: &[u8]) -> Option<usize> {
    data.windows(PEM_BEGIN.len())
        .position(|window| window == PEM_BEGIN)
}

fn view_pem(mut data: &[u8], now: i64) -> Result<CertView, String> {
    let mut view = CertView::new("certificates");
    while !data.is_empty() {
        let end = pem_start(&data[PEM_BEGIN.len()..])
            .map_or(data.len(), |offset| offset + PEM_BEGIN.len());
        let block = &data[..end];
        data = &data[end..];

        let mut lines = block
            .split(|byte| *byte == b'\n')
            .map(|line| line.strip_suffix(b"\r").unwrap_or(line));
        let Some(label) = lines
            .next()
            .and_then(|line| line.strip_prefix(PEM_BEGIN)?.strip_suffix(b"-----"))
        else {
            view.skipped_blocks += 1;
            continue;
        };
        if label
            .windows(b"PRIVATE KEY".len())
            .any(|part| part == b"PRIVATE KEY")
        {
            view.contains_private_key = true;
            continue;
        }
        let is_cert = matches!(label, b"CERTIFICATE" | b"TRUSTED CERTIFICATE");
        let is_csr = matches!(label, b"CERTIFICATE REQUEST" | b"NEW CERTIFICATE REQUEST");
        if !(is_cert || (is_csr && view.csr.is_none())) {
            view.skipped_blocks += 1;
            continue;
        }
        let matching_end = lines
            .find_map(|line| line.strip_prefix(b"-----END "))
            .and_then(|line| line.strip_suffix(b"-----"))
            == Some(label);
        let Some(pem) = matching_end
            .then(|| parse_x509_pem(block).ok())
            .flatten()
            .map(|(_, pem)| pem)
        else {
            view.skipped_blocks += 1;
            continue;
        };

        if is_cert {
            // OpenSSL TRUSTED CERTIFICATE may append X509_AUX after the certificate.
            match parse_x509_certificate(&pem.contents) {
                Ok((rest, cert)) if rest.is_empty() || label == b"TRUSTED CERTIFICATE" => {
                    check_count(view.certificates.len())?;
                    let der = &pem.contents[..pem.contents.len() - rest.len()];
                    view.certificates.push(cert_info(&cert, der, now));
                }
                _ => view.skipped_blocks += 1,
            }
        } else if let Some(csr) = parse_csr(&pem.contents) {
            view.csr = Some(csr);
        } else {
            view.skipped_blocks += 1;
        }
    }
    if view.certificates.is_empty() {
        view.kind = "csr";
    }
    view.finish()
}

fn parse_csr(data: &[u8]) -> Option<CsrView> {
    let (rest, csr) = X509CertificationRequest::from_der(data).ok()?;
    if !rest.is_empty() {
        return None;
    }
    Some(CsrView {
        subject: csr.certification_request_info.subject.to_string(),
        sans: csr
            .requested_extensions()
            .into_iter()
            .flatten()
            .filter_map(|extension| match extension {
                ParsedExtension::SubjectAlternativeName(san) => Some(san),
                _ => None,
            })
            .flat_map(|san| format_sans(&san.general_names))
            .collect(),
        public_key: public_key(&csr.certification_request_info.subject_pki),
        signature_algorithm: signature_algorithm(&csr.signature_algorithm),
        signature_valid: csr.verify_signature().is_ok(),
    })
}

pub(super) fn san_ip(bytes: &[u8]) -> Option<IpAddr> {
    match bytes.len() {
        4 => <[u8; 4]>::try_from(bytes).ok().map(IpAddr::from),
        16 => <[u8; 16]>::try_from(bytes).ok().map(IpAddr::from),
        _ => None,
    }
}

fn format_sans(names: &[GeneralName<'_>]) -> Vec<String> {
    names
        .iter()
        .filter_map(|name| match name {
            GeneralName::DNSName(name) => Some(format!("DNS:{name}")),
            GeneralName::IPAddress(bytes) => san_ip(bytes).map(|ip| format!("IP:{ip}")),
            GeneralName::RFC822Name(email) => Some(format!("email:{email}")),
            GeneralName::URI(uri) => Some(format!("URI:{uri}")),
            _ => None,
        })
        .collect()
}

fn public_key(key: &SubjectPublicKeyInfo<'_>) -> String {
    let oid = key.algorithm.algorithm.to_id_string();
    match oid.as_str() {
        "1.2.840.113549.1.1.1" | "1.2.840.113549.1.1.10" => {
            if let Ok(([], rsa)) =
                x509_parser::public_key::RSAPublicKey::from_der(&key.subject_public_key.data)
            {
                let modulus = rsa
                    .modulus
                    .iter()
                    .position(|byte| *byte != 0)
                    .map_or(&[][..], |index| &rsa.modulus[index..]);
                return format!(
                    "RSA {}",
                    modulus.len() * 8
                        - modulus
                            .first()
                            .map_or(0, |byte| byte.leading_zeros() as usize)
                );
            }
            oid
        }
        "1.2.840.10045.2.1" => {
            match key
                .algorithm
                .parameters
                .as_ref()
                .and_then(|params| params.as_oid().ok())
                .map(|curve| curve.to_id_string())
                .as_deref()
            {
                Some("1.2.840.10045.3.1.7") => "ECDSA P-256".into(),
                Some("1.3.132.0.34") => "ECDSA P-384".into(),
                _ => oid,
            }
        }
        "1.3.101.112" => "Ed25519".into(),
        _ => oid,
    }
}

fn signature_algorithm(algorithm: &AlgorithmIdentifier<'_>) -> String {
    let oid = algorithm.algorithm.to_id_string();
    match oid.as_str() {
        "1.2.840.113549.1.1.5" | "1.3.14.3.2.29" => "RSA with SHA-1",
        "1.2.840.113549.1.1.10" => "RSA-PSS",
        "1.2.840.113549.1.1.11" => "RSA with SHA-256",
        "1.2.840.113549.1.1.12" => "RSA with SHA-384",
        "1.2.840.113549.1.1.13" => "RSA with SHA-512",
        "1.2.840.10045.4.3.2" => "ECDSA with SHA-256",
        "1.2.840.10045.4.3.3" => "ECDSA with SHA-384",
        "1.2.840.10045.4.3.4" => "ECDSA with SHA-512",
        "1.3.101.112" => "Ed25519",
        "1.3.101.113" => "Ed448",
        _ => return oid,
    }
    .into()
}

fn hex_colons(data: &[u8]) -> String {
    data.iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

fn usage_names(flags: impl IntoIterator<Item = (bool, &'static str)>) -> Vec<String> {
    flags
        .into_iter()
        .filter(|(set, _)| *set)
        .map(|(_, name)| name.into())
        .collect()
}

fn cert_info(cert: &X509Certificate<'_>, der: &[u8], now: i64) -> CertInfo {
    let not_before = cert.validity().not_before.timestamp();
    let not_after = cert.validity().not_after.timestamp();
    let remaining = not_after.saturating_sub(now);
    let status = if now < not_before {
        "not_yet_valid"
    } else if remaining < 0 {
        "expired"
    } else if remaining <= 30 * DAY {
        "expiring"
    } else {
        "valid"
    };
    let key_usage = cert
        .key_usage()
        .ok()
        .flatten()
        .map_or_else(Vec::new, |usage| {
            let k = usage.value;
            usage_names([
                (k.digital_signature(), "digitalSignature"),
                (k.non_repudiation(), "nonRepudiation"),
                (k.key_encipherment(), "keyEncipherment"),
                (k.data_encipherment(), "dataEncipherment"),
                (k.key_agreement(), "keyAgreement"),
                (k.key_cert_sign(), "keyCertSign"),
                (k.crl_sign(), "cRLSign"),
                (k.encipher_only(), "encipherOnly"),
                (k.decipher_only(), "decipherOnly"),
            ])
        });
    let extended_key_usage =
        cert.extended_key_usage()
            .ok()
            .flatten()
            .map_or_else(Vec::new, |usage| {
                let k = usage.value;
                let mut names = usage_names([
                    (k.any, "2.5.29.37.0"),
                    (k.server_auth, "serverAuth"),
                    (k.client_auth, "clientAuth"),
                    (k.code_signing, "codeSigning"),
                    (k.email_protection, "emailProtection"),
                    (k.time_stamping, "timeStamping"),
                    (k.ocsp_signing, "OCSPSigning"),
                ]);
                names.extend(k.other.iter().map(|oid| oid.to_id_string()));
                names
            });
    let constraints = cert
        .basic_constraints()
        .ok()
        .flatten()
        .map(|constraint| constraint.value);
    // Verify with x509-parser where supported; for unsupported algorithms use name equality.
    let self_signed = cert.subject() == cert.issuer()
        && matches!(
            cert.verify_signature(None),
            Ok(()) | Err(X509Error::SignatureUnsupportedAlgorithm)
        );
    CertInfo {
        subject: cert.subject().to_string(),
        issuer: cert.issuer().to_string(),
        subject_der: cert.subject().as_raw().to_vec(),
        issuer_der: cert.issuer().as_raw().to_vec(),
        serial: hex_colons(cert.raw_serial()),
        version: cert.version().0 + 1,
        not_before,
        not_after,
        status,
        days_left: remaining.div_euclid(DAY),
        sans: cert
            .subject_alternative_name()
            .ok()
            .flatten()
            .map_or_else(Vec::new, |san| format_sans(&san.value.general_names)),
        key_usage,
        extended_key_usage,
        is_ca: constraints.is_some_and(|constraint| constraint.ca),
        path_len: constraints.and_then(|constraint| constraint.path_len_constraint),
        public_key: public_key(cert.public_key()),
        signature_algorithm: signature_algorithm(&cert.signature_algorithm),
        self_signed,
        sha1: hex_colons(&Sha1::digest(der)),
        sha256: hex_colons(&rsa::sha2::Sha256::digest(der)),
    }
}

#[tauri::command]
pub async fn cert_view_file(path: String, password: Option<String>) -> Result<CertView, String> {
    let password = password.map(Zeroizing::new);
    let path = super::absolute_path(path)?;
    tauri::async_runtime::spawn_blocking(move || {
        let file = File::open(path).map_err(super::file_error)?;
        let mut data = Zeroizing::new(Vec::new());
        file.take(MAX_FILE_BYTES + 1)
            .read_to_end(&mut data)
            .map_err(super::file_error)?;
        if data.len() as u64 > MAX_FILE_BYTES {
            return Err(super::file_too_large("4 MiB"));
        }
        view_bytes(
            &data,
            password.as_ref().map(|value| value.as_str()),
            now_unix(),
        )
    })
    .await
    .map_err(|_| super::FAILED)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use p12_keystore::{Certificate, KeyStore, KeyStoreEntry, PrivateKey, PrivateKeyChain};
    use rcgen::{
        BasicConstraints, CertificateParams, CertifiedIssuer, DnType, ExtendedKeyUsagePurpose,
        IsCa, KeyPair, KeyUsagePurpose, SanType, date_time_ymd,
    };

    #[test]
    fn views_pem_and_der_chains_and_checks_validity_boundaries() {
        let now = date_time_ymd(2026, 1, 15);
        let mut ca_params = CertificateParams::default();
        ca_params
            .distinguished_name
            .push(DnType::CommonName, "Test CA");
        ca_params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        ca_params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let ca = CertifiedIssuer::self_signed(ca_params, KeyPair::generate().unwrap()).unwrap();

        let mut leaf_params =
            CertificateParams::new(vec!["example.com".into(), "127.0.0.1".into()]).unwrap();
        leaf_params.subject_alt_names.extend([
            SanType::Rfc822Name("admin@example.com".try_into().unwrap()),
            SanType::URI("https://example.com".try_into().unwrap()),
        ]);
        leaf_params.not_before = date_time_ymd(2026, 1, 1);
        leaf_params.not_after = date_time_ymd(2026, 1, 25);
        leaf_params.key_usages = vec![
            KeyUsagePurpose::DigitalSignature,
            KeyUsagePurpose::KeyEncipherment,
        ];
        leaf_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        let key = KeyPair::generate().unwrap();
        let leaf = leaf_params.signed_by(&key, &ca).unwrap();
        let view = view_bytes(
            format!("{}{}", leaf.pem(), ca.pem()).as_bytes(),
            None,
            now.unix_timestamp(),
        )
        .unwrap();
        assert_eq!(view.kind, "certificates");
        assert!(view.chain_ordered);
        assert_eq!(view.certificates.len(), 2);
        let info = &view.certificates[0];
        assert!(!info.self_signed);
        assert_eq!(info.version, 3);
        assert_eq!(info.status, "expiring");
        assert_eq!(info.days_left, 10);
        assert_eq!(
            info.sans,
            [
                "DNS:example.com",
                "IP:127.0.0.1",
                "email:admin@example.com",
                "URI:https://example.com"
            ]
        );
        assert_eq!(info.key_usage, ["digitalSignature", "keyEncipherment"]);
        assert_eq!(info.extended_key_usage, ["serverAuth"]);
        assert_eq!(info.public_key, "ECDSA P-256");
        for (fingerprint, count) in [(&info.sha1, 20), (&info.sha256, 32)] {
            let bytes: Vec<_> = fingerprint.split(':').collect();
            assert_eq!(bytes.len(), count);
            assert!(bytes.iter().all(|byte| {
                byte.len() == 2
                    && byte
                        .bytes()
                        .all(|digit| digit.is_ascii_hexdigit() && !digit.is_ascii_lowercase())
            }));
        }
        let root = &view.certificates[1];
        assert!(root.self_signed && root.is_ca);
        assert_eq!(root.path_len, Some(0));

        let reversed = format!("{}{}", ca.pem(), leaf.pem());
        assert!(
            !view_bytes(reversed.as_bytes(), None, now.unix_timestamp())
                .unwrap()
                .chain_ordered
        );

        leaf_params.not_before = date_time_ymd(2025, 1, 1);
        leaf_params.not_after = date_time_ymd(2026, 1, 14);
        let expired = leaf_params.signed_by(&key, &ca).unwrap();
        let latest = leaf_params.not_after.unix_timestamp();
        for (time, status, days) in [
            (
                leaf_params.not_before.unix_timestamp() - 1,
                "not_yet_valid",
                378,
            ),
            (leaf_params.not_before.unix_timestamp(), "valid", 378),
            (latest - 30 * DAY - 1, "valid", 30),
            (latest - 30 * DAY, "expiring", 30),
            (latest, "expiring", 0),
            (latest + 1, "expired", -1),
            (now.unix_timestamp(), "expired", -1),
        ] {
            let single = view_bytes(expired.der(), None, time).unwrap();
            assert!(single.chain_ordered);
            assert_eq!(
                (
                    single.certificates[0].status,
                    single.certificates[0].days_left
                ),
                (status, days)
            );
        }
    }

    #[test]
    fn views_csr_and_skips_private_keys_and_malformed_blocks() {
        let params = CertificateParams::new(vec!["csr.example".into()]).unwrap();
        let key = KeyPair::generate().unwrap();
        let csr = params.serialize_request(&key).unwrap();
        let private_block = key.serialize_pem();
        let input = format!(
            "-----BEGIN CERTIFICATE-----\nbad\n{}-----BEGIN OTHER-----\nAA==\n-----END OTHER-----\n{private_block}",
            csr.pem()
                .unwrap()
                .replace("CERTIFICATE REQUEST", "NEW CERTIFICATE REQUEST"),
        );
        let view = view_bytes(input.as_bytes(), None, 0).unwrap();
        assert_eq!(view.kind, "csr");
        assert!(view.contains_private_key);
        assert_eq!(view.skipped_blocks, 2);
        let serialized = serde_json::to_string(&view).unwrap();
        assert!(!serialized.contains("PRIVATE KEY"));
        assert!(!serialized.contains(private_block.lines().nth(1).unwrap()));
        let request = view.csr.unwrap();
        assert!(request.signature_valid);
        assert_eq!(request.sans, ["DNS:csr.example"]);
        assert!(view_bytes(csr.der(), None, 0).unwrap().csr.is_some());

        let cert = params.self_signed(&key).unwrap().pem();
        let input = format!("-----BEGIN CERTIFICATE-----\n@@@\n-----END CERTIFICATE-----\n{cert}");
        assert_eq!(
            view_bytes(input.as_bytes(), None, 0)
                .unwrap()
                .skipped_blocks,
            1
        );
        let trusted = cert.replace("CERTIFICATE", "TRUSTED CERTIFICATE");
        assert_eq!(
            view_bytes(trusted.as_bytes(), None, 0)
                .unwrap()
                .certificates
                .len(),
            1
        );
        assert_eq!(
            view_bytes(cert.repeat(100).as_bytes(), None, 0)
                .unwrap()
                .certificates
                .len(),
            100
        );
        assert_eq!(
            view_bytes(cert.repeat(101).as_bytes(), None, 0).unwrap_err(),
            TOO_MANY
        );
        for garbage in [
            b"random bytes".as_slice(),
            b"-----BEGIN CERTIFICATE-----\nbad",
        ] {
            assert_eq!(view_bytes(garbage, None, 0).unwrap_err(), UNRECOGNISED);
        }
    }

    #[test]
    fn views_pkcs12_with_correct_and_empty_passwords() {
        let key = KeyPair::generate().unwrap();
        let cert = CertificateParams::default().self_signed(&key).unwrap();
        let entry = PrivateKeyChain::new(
            vec![1, 2, 3],
            PrivateKey::from_der(&key.serialize_der()).unwrap(),
            [Certificate::from_der(cert.der()).unwrap()],
        );
        let mut store = KeyStore::new();
        store.add_entry("test", KeyStoreEntry::PrivateKeyChain(entry));
        let data = store.writer("test").write().unwrap();
        let view = view_bytes(&data, Some("test"), 0).unwrap();
        assert_eq!(view.kind, "pkcs12");
        assert!(view.contains_private_key);
        assert_eq!(view.certificates.len(), 1);
        assert_eq!(
            view_bytes(&data, Some("wrong"), 0).unwrap_err(),
            "CERT_P12_PASSWORD_WRONG"
        );
        assert_eq!(
            view_bytes(&data, None, 0).unwrap_err(),
            "CERT_P12_PASSWORD_REQUIRED"
        );
        let empty_password = store.writer("").write().unwrap();
        assert!(
            view_bytes(&empty_password, None, 0)
                .unwrap()
                .contains_private_key
        );
    }
}
