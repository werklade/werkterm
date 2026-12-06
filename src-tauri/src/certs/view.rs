use crate::ui_error::ui_code;
use serde::Serialize;
use sha1::{Digest, Sha1};
use std::{
    collections::HashSet,
    fmt::Write as _,
    fs::OpenOptions,
    io::{self, Read},
    net::IpAddr,
    path::Path,
};
use x509_parser::{
    certification_request::X509CertificationRequest,
    cri_attributes::ParsedCriAttribute,
    error::X509Error,
    pem::parse_x509_pem,
    prelude::{
        AlgorithmIdentifier, FromDer, GeneralName, ParsedExtension, SubjectPublicKeyInfo,
        X509Certificate, parse_x509_certificate,
    },
};
use zeroize::Zeroizing;

pub(super) const UNRECOGNISED: &str = ui_code("CERT_UNRECOGNISED");
pub(super) const TOO_MANY: &str = ui_code("CERT_TOO_MANY");
pub(super) const MAX_CERTS: usize = 100;
pub(super) const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
const DAY: i64 = 86_400;
const PEM_BEGIN: &[u8] = b"-----BEGIN ";

#[derive(Debug, Serialize)]
pub struct CertView {
    kind: &'static str,
    pub(crate) certificates: Vec<CertInfo>,
    pub(super) csr: Option<CsrView>,
    contains_private_key: bool,
    pub(super) skipped_blocks: u32,
    chain_ordered: bool,
}

#[derive(Debug, Default, Clone, Serialize, PartialEq, Eq)]
pub(crate) struct SubjectOrg {
    pub(crate) organization: String,
    pub(crate) locality: String,
    pub(crate) state: String,
    pub(crate) country: String,
}

#[derive(Debug, Default, Serialize)]
pub struct CertInfo {
    pub(crate) parse_error: bool,
    pub(crate) subject: String,
    pub(crate) subject_org: SubjectOrg,
    pub(crate) issuer: String,
    #[serde(skip)]
    pub(super) subject_der: Vec<u8>,
    #[serde(skip)]
    pub(super) issuer_der: Vec<u8>,
    #[serde(skip)]
    pub(super) spki: Vec<u8>,
    pub(crate) serial: String,
    version: u32,
    pub(crate) not_before: i64,
    pub(crate) not_after: i64,
    status: &'static str,
    days_left: i64,
    days_until_valid: Option<i64>,
    pub(super) sans: Vec<String>,
    sans_truncated: bool,
    pub(super) subject_key_id: Option<String>,
    pub(super) authority_key_id: Option<String>,
    key_usage: Vec<String>,
    extended_key_usage: Vec<String>,
    pub(super) is_ca: bool,
    path_len: Option<u32>,
    pub(super) public_key: String,
    signature_algorithm: String,
    pub(crate) self_signed: &'static str,
    sha1: String,
    pub(crate) sha256: String,
}

#[derive(Debug, Serialize)]
pub struct CsrView {
    subject: String,
    pub(super) subject_org: SubjectOrg,
    #[serde(skip)]
    pub(super) common_name: Option<String>,
    #[serde(skip)]
    pub(super) spki: Vec<u8>,
    pub(super) sans: Vec<String>,
    pub(super) public_key: String,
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
    certificates.windows(2).all(|pair| {
        !pair[0].parse_error && !pair[1].parse_error && pair[0].issuer_der == pair[1].subject_der
    })
}

pub(crate) fn now_unix() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

pub(super) fn parse_certificate(data: &[u8]) -> Option<X509Certificate<'_>> {
    let (rest, cert) = parse_x509_certificate(data).ok()?;
    (rest.is_empty() && cert.version().0 <= 2).then_some(cert)
}

pub(super) fn inspect_chain<'a>(
    certificates: impl IntoIterator<Item = &'a [u8]>,
    now: i64,
) -> Result<Vec<CertInfo>, String> {
    let mut result = Vec::new();
    for der in certificates {
        check_count(result.len())?;
        result.push(parse_certificate(der).map_or_else(
            || CertInfo {
                parse_error: true,
                sha1: hex_colons(&Sha1::digest(der)),
                sha256: hex_colons(&rsa::sha2::Sha256::digest(der)),
                ..CertInfo::default()
            },
            |cert| cert_info(&cert, der, now),
        ));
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
    match view_public_bytes(data, now_unix, &mut |_| {}) {
        Err(error) if error == UNRECOGNISED => p12::view(data, password, now_unix),
        result => result,
    }
}

fn view_public_bytes(
    data: &[u8],
    now_unix: i64,
    capture: &mut impl FnMut(&[u8]),
) -> Result<CertView, String> {
    if let Some(start) = pem_start(data) {
        match view_pem(&data[start..], now_unix, capture) {
            Err(error) if error == UNRECOGNISED => {}
            result => return result,
        }
    }
    if let Some(cert) = parse_certificate(data) {
        let mut view = CertView::new("certificates");
        capture(data);
        view.certificates.push(cert_info(&cert, data, now_unix));
        return Ok(view);
    }
    if let Some(csr) = parse_csr(data) {
        let mut view = CertView::new("csr");
        view.csr = Some(csr);
        return Ok(view);
    }

    Err(UNRECOGNISED.into())
}

pub(super) fn view_store_bytes(data: &[u8], now: i64) -> Result<CertView, String> {
    view_store_with_der(data, now, &mut |_| {})
}

pub(super) fn view_store_with_der(
    data: &[u8],
    now: i64,
    capture: &mut impl FnMut(&[u8]),
) -> Result<CertView, String> {
    match view_public_bytes(data, now, capture) {
        Err(error) if error == UNRECOGNISED => {}
        result => return result,
    }

    // Some tools concatenate DER certificates without a PEM envelope.
    let mut remaining = data;
    let mut view = CertView::new("certificates");
    while !remaining.is_empty() {
        let (rest, cert) = parse_x509_certificate(remaining).map_err(|_| UNRECOGNISED)?;
        if cert.version().0 > 2 {
            return Err(UNRECOGNISED.into());
        }
        check_count(view.certificates.len())?;
        let der = &remaining[..remaining.len() - rest.len()];
        capture(der);
        view.certificates.push(cert_info(&cert, der, now));
        remaining = rest;
    }
    view.finish()
}

fn pem_start(data: &[u8]) -> Option<usize> {
    data.windows(PEM_BEGIN.len())
        .position(|window| window == PEM_BEGIN)
}

pub(super) fn pem_blocks(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut remaining = pem_start(data).map_or(&[][..], |start| &data[start..]);
    std::iter::from_fn(move || {
        if remaining.is_empty() {
            return None;
        }
        let end = pem_start(&remaining[PEM_BEGIN.len()..])
            .map_or(remaining.len(), |offset| offset + PEM_BEGIN.len());
        let (block, rest) = remaining.split_at(end);
        remaining = rest;
        Some(block)
    })
}

fn view_pem(data: &[u8], now: i64, capture: &mut impl FnMut(&[u8])) -> Result<CertView, String> {
    let mut view = CertView::new("certificates");
    for block in pem_blocks(data) {
        let mut lines = block
            .split(|byte| *byte == b'\n')
            .map(|line| line.strip_suffix(b"\r").unwrap_or(line));
        let Some(label) = lines
            .next()
            .and_then(|line| line.strip_prefix(PEM_BEGIN)?.strip_suffix(b"-----"))
        else {
            view.skipped_blocks = view.skipped_blocks.saturating_add(1);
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
            view.skipped_blocks = view.skipped_blocks.saturating_add(1);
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
            view.skipped_blocks = view.skipped_blocks.saturating_add(1);
            continue;
        };

        if is_cert {
            // OpenSSL TRUSTED CERTIFICATE may append X509_AUX after the certificate.
            match parse_x509_certificate(&pem.contents) {
                Ok((rest, cert))
                    if cert.version().0 <= 2
                        && (rest.is_empty() || label == b"TRUSTED CERTIFICATE") =>
                {
                    check_count(view.certificates.len())?;
                    let der = &pem.contents[..pem.contents.len().saturating_sub(rest.len())];
                    capture(der);
                    view.certificates.push(cert_info(&cert, der, now));
                }
                _ => view.skipped_blocks = view.skipped_blocks.saturating_add(1),
            }
        } else if let Some(csr) = parse_csr(&pem.contents) {
            view.csr = Some(csr);
        } else {
            view.skipped_blocks = view.skipped_blocks.saturating_add(1);
        }
    }
    if view.certificates.is_empty() {
        view.kind = "csr";
    }
    view.finish()
}

fn parse_csr_der(data: &[u8]) -> Option<X509CertificationRequest<'_>> {
    let (rest, csr) = X509CertificationRequest::from_der(data).ok()?;
    rest.is_empty().then_some(csr)
}

pub(super) fn verified_csr_dns_names(pem: &str) -> Option<HashSet<String>> {
    let pem = pem.trim();
    let (header, _) = pem.split_once('\n')?;
    let label = header
        .trim_end_matches('\r')
        .strip_prefix("-----BEGIN ")?
        .strip_suffix("-----")?;
    if !matches!(label, "CERTIFICATE REQUEST" | "NEW CERTIFICATE REQUEST")
        || pem.lines().last()? != format!("-----END {label}-----")
    {
        return None;
    }
    let (rest, pem) = parse_x509_pem(pem.as_bytes()).ok()?;
    if !rest.is_empty() {
        return None;
    }
    let csr = parse_csr_der(&pem.contents)?;
    csr.verify_signature().ok()?;
    csr.certification_request_info
        .iter_attributes()
        .filter_map(|attribute| match attribute.parsed_attribute() {
            ParsedCriAttribute::ExtensionRequest(requested) => Some(&requested.extensions),
            _ => None,
        })
        .flatten()
        .filter_map(|extension| match extension.parsed_extension() {
            ParsedExtension::SubjectAlternativeName(san) => Some(&san.general_names),
            _ => None,
        })
        .flatten()
        .map(|name| match name {
            GeneralName::DNSName(name) => Some(name.to_ascii_lowercase()),
            _ => None,
        })
        .collect()
}

fn parse_csr(data: &[u8]) -> Option<CsrView> {
    let csr = parse_csr_der(data)?;
    let subject = &csr.certification_request_info.subject;
    Some(CsrView {
        common_name: subject
            .iter_common_name()
            .find_map(|name| name.as_str().ok())
            .map(escape_ui),
        spki: csr.certification_request_info.subject_pki.raw.to_vec(),
        subject: escape_ui(&subject.to_string()),
        subject_org: subject_org(subject),
        sans: csr
            .requested_extensions()
            .into_iter()
            .flatten()
            .filter_map(|extension| match extension {
                ParsedExtension::SubjectAlternativeName(san) => Some(san),
                _ => None,
            })
            .flat_map(|san| format_sans(&san.general_names))
            .take(MAX_SANS)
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

const MAX_SANS: usize = 1000;

pub(crate) fn escape_ui(value: &str) -> String {
    escape_ui_text(value, false)
}

pub(crate) fn escape_ui_multiline(value: &str) -> String {
    escape_ui_text(value, true)
}

fn escape_ui_text(value: &str, multiline: bool) -> String {
    let mut escaped = String::new();
    for ch in value.chars() {
        if multiline && matches!(ch, '\n' | '\t') {
            escaped.push(ch);
        } else if ch.is_control()
            || (multiline && ch == '\u{061c}')
            || matches!(ch, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
        {
            let _ = write!(escaped, "\\u{{{:04X}}}", u32::from(ch));
        } else {
            escaped.push(ch);
        }
    }
    escaped
}

#[test]
fn multiline_command_output_preserves_line_breaks_and_tabs() {
    let output = "Syntax OK\n\tAH99999 \x1b[31m\u{202e}\u{061c}\r";
    assert_eq!(
        escape_ui_multiline(output),
        "Syntax OK\n\tAH99999 \\u{001B}[31m\\u{202E}\\u{061C}\\u{000D}"
    );
    assert_eq!(escape_ui("\n\t"), r"\u{000A}\u{0009}");
}

fn subject_org(name: &x509_parser::x509::X509Name) -> SubjectOrg {
    let clean = |value: &x509_parser::x509::AttributeTypeAndValue<'_>| {
        let text = match value.as_str() {
            Ok(text) => text.to_owned(),
            // as_str() reads only the 8-bit string types; some CAs and tools write BMPString (UTF-16BE).
            Err(_)
                if value.attr_value().tag() == x509_parser::der_parser::asn1_rs::Tag::BmpString =>
            {
                let bytes = value.as_slice();
                let (pairs, rest) = bytes.as_chunks::<2>();
                if !rest.is_empty() {
                    return String::new();
                }
                let units = pairs.iter().map(|pair| u16::from_be_bytes(*pair));
                match char::decode_utf16(units).collect::<Result<String, _>>() {
                    Ok(text) => text,
                    Err(_) => return String::new(),
                }
            }
            Err(_) => return String::new(),
        };
        // Runs of whitespace (tabs, line breaks) become one space before other control characters are escaped,
        // so "Muster<TAB>GmbH" still compares equal to a profile "Muster GmbH".
        escape_ui(&text.split_whitespace().collect::<Vec<_>>().join(" "))
    };
    SubjectOrg {
        organization: name
            .iter_organization()
            .next()
            .map(clean)
            .unwrap_or_default(),
        locality: name.iter_locality().next().map(clean).unwrap_or_default(),
        state: name
            .iter_state_or_province()
            .next()
            .map(clean)
            .unwrap_or_default(),
        country: name.iter_country().next().map(clean).unwrap_or_default(),
    }
}

pub(super) fn format_sans<'a>(names: &'a [GeneralName<'a>]) -> impl Iterator<Item = String> + 'a {
    names.iter().filter_map(|name| match name {
        GeneralName::DNSName(name) => Some(format!("DNS:{}", escape_ui(name))),
        GeneralName::IPAddress(bytes) => san_ip(bytes).map(|ip| format!("IP:{ip}")),
        GeneralName::RFC822Name(email) => Some(format!("email:{}", escape_ui(email))),
        GeneralName::URI(uri) => Some(format!("URI:{}", escape_ui(uri))),
        _ => None,
    })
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
                    modulus.len().saturating_mul(8).saturating_sub(
                        modulus
                            .first()
                            .map_or(0, |byte| byte.leading_zeros() as usize)
                    )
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
                Some("1.3.132.0.35") => "ECDSA P-521".into(),
                _ => oid,
            }
        }
        "1.3.101.112" => "Ed25519".into(),
        "1.3.101.113" => "Ed448".into(),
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
                    (k.any, "anyExtendedKeyUsage"),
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
    let self_signed = if cert.subject() == cert.issuer() {
        match cert.verify_signature(None) {
            Ok(()) => "verified",
            Err(X509Error::SignatureUnsupportedAlgorithm) => "name_only",
            Err(_) => "no",
        }
    } else {
        "no"
    };
    let (sans, sans_truncated) = cert.subject_alternative_name().ok().flatten().map_or_else(
        || (Vec::new(), false),
        |san| {
            let mut names = format_sans(&san.value.general_names);
            let displayed = names.by_ref().take(MAX_SANS).collect();
            (displayed, names.next().is_some())
        },
    );
    let mut subject_key_id = None;
    let mut authority_key_id = None;
    for extension in cert.extensions() {
        match extension.parsed_extension() {
            ParsedExtension::SubjectKeyIdentifier(key) => subject_key_id = Some(hex_colons(key.0)),
            ParsedExtension::AuthorityKeyIdentifier(key) => {
                authority_key_id = key.key_identifier.as_ref().map(|id| hex_colons(id.0));
            }
            _ => {}
        }
    }
    CertInfo {
        parse_error: false,
        subject: escape_ui(&cert.subject().to_string()),
        subject_org: subject_org(cert.subject()),
        issuer: escape_ui(&cert.issuer().to_string()),
        subject_der: cert.subject().as_raw().to_vec(),
        issuer_der: cert.issuer().as_raw().to_vec(),
        spki: cert.public_key().raw.to_vec(),
        serial: hex_colons(cert.raw_serial()),
        version: cert.version().0.saturating_add(1),
        not_before,
        not_after,
        status,
        days_left: remaining.div_euclid(DAY),
        days_until_valid: (status == "not_yet_valid").then(|| {
            let seconds = not_before.saturating_sub(now);
            (seconds / DAY).saturating_add(i64::from(seconds % DAY != 0))
        }),
        sans,
        sans_truncated,
        subject_key_id,
        authority_key_id,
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

fn view_file(path: &Path, password: Option<&str>) -> Result<CertView, String> {
    let check_metadata = |metadata: std::fs::Metadata| {
        if !metadata.is_file() {
            return Err(super::file_error(io::ErrorKind::InvalidInput.into()));
        }
        if metadata.len() > MAX_FILE_BYTES {
            return Err(super::file_too_large("4 MiB"));
        }
        Ok(())
    };
    check_metadata(path.metadata().map_err(super::file_error)?)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // A path can change between the metadata check and open.
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(super::file_error)?;
    check_metadata(file.metadata().map_err(super::file_error)?)?;
    let mut data = Zeroizing::new(Vec::new());
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut data)
        .map_err(super::file_error)?;
    if data.len() as u64 > MAX_FILE_BYTES {
        return Err(super::file_too_large("4 MiB"));
    }
    view_bytes(&data, password, now_unix())
}

#[tauri::command]
pub async fn cert_view_file(path: String, password: Option<String>) -> Result<CertView, String> {
    let password = password.map(Zeroizing::new);
    let path = super::absolute_path(path)?;
    tauri::async_runtime::spawn_blocking(move || {
        view_file(&path, password.as_deref().map(String::as_str))
    })
    .await
    .map_err(|_| super::FAILED)?
}

fn validate_remote_path(path: &str) -> Result<(), String> {
    if path.is_empty() || path.contains('\0') {
        return Err(super::INVALID_INPUT.into());
    }
    Ok(())
}

#[tauri::command]
pub async fn cert_view_remote(
    ssh: tauri::State<'_, std::sync::Arc<crate::ssh::SshManager>>,
    id: u32,
    path: String,
    password: Option<String>,
) -> Result<CertView, String> {
    use crate::{editor::io_error, ui_error::UiError};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let password = password.map(Zeroizing::new);
    validate_remote_path(&path)?;
    let sftp = ssh.editor_sftp(id, ssh.sudo_active(id).await?).await?;
    let metadata = sftp.metadata(path.clone()).await.map_err(io_error)?;
    if !metadata.is_regular() {
        return Err(UiError::new("CERT_INVALID_INPUT").detail("not_file").into());
    }
    if metadata.size.ok_or(ui_code("FILE_SIZE_UNKNOWN"))? > MAX_FILE_BYTES {
        return Err(super::file_too_large("4 MiB"));
    }
    let mut remote = sftp.open(path).await.map_err(io_error)?;
    let mut data = Zeroizing::new(Vec::new());
    let read = (&mut remote)
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut data)
        .await
        .map_err(io_error);
    let closed = remote.shutdown().await.map_err(io_error);
    read?;
    closed?;
    if data.len() as u64 > MAX_FILE_BYTES {
        return Err(super::file_too_large("4 MiB"));
    }
    tauri::async_runtime::spawn_blocking(move || {
        view_bytes(&data, password.as_deref().map(String::as_str), now_unix())
    })
    .await
    .map_err(|_| super::FAILED)?
}

#[tauri::command]
pub async fn cert_view_wsl(
    distro: String,
    path: String,
    password: Option<String>,
) -> Result<CertView, String> {
    let password = password.map(Zeroizing::new);
    if !cfg!(windows) {
        return Err(super::INVALID_INPUT.into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let local_path = crate::local_fs::wsl_local_path(&distro, &path)?;
        let local_path = local_path
            .canonicalize()
            .or_else(|original_error| {
                crate::local_fs::wsl_resolved_local_path(&distro, &path)
                    .and_then(|resolved| resolved.canonicalize().ok())
                    .ok_or(original_error)
            })
            .map_err(super::file_error)?;
        if !local_path.is_absolute() {
            return Err(super::INVALID_INPUT.into());
        }
        view_file(&local_path, password.as_deref().map(String::as_str))
    })
    .await
    .map_err(|_| super::FAILED)?
}

mod p12 {
    use super::*;
    use cms::{
        cert::x509::spki::AlgorithmIdentifierOwned,
        content_info::{CmsVersion, ContentInfo},
        encrypted_data::EncryptedData,
    };
    use der::{
        AnyRef, Decode, Reader, Tagged,
        asn1::{ContextSpecific, ObjectIdentifier, OctetStringRef, UintRef},
    };
    use p12_keystore::{
        KeyStore, KeyStoreEntry, Pkcs12ImportPolicy, error::Error as KeyStoreError,
    };
    use pkcs5::pbes2;
    use pkcs12::{
        CertBag, MacData, PKCS_12_CERT_BAG_OID, PKCS_12_KEY_BAG_OID,
        PKCS_12_PBE_WITH_SHAAND3_KEY_TRIPLE_DES_CBC, PKCS_12_PBE_WITH_SHAAND128_BIT_RC2_CBC,
        PKCS_12_PBEWITH_SHAAND40_BIT_RC2_CBC, PKCS_12_PKCS8_KEY_BAG_OID,
        PKCS_12_SAFE_CONTENTS_BAG_OID, PKCS_12_SECRET_BAG_OID, PKCS_12_X509_CERT_OID,
        pbe_params::{EncryptedPrivateKeyInfo, Pbes2Params},
    };

    const DATA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.1");
    const ENCRYPTED_DATA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.6");
    const TOO_EXPENSIVE: &str = ui_code("CERT_P12_TOO_EXPENSIVE");

    #[derive(Debug)]
    enum Error {
        Invalid,
        Expensive,
        Password,
        CertificateLimit,
    }

    impl From<der::Error> for Error {
        fn from(_: der::Error) -> Self {
            Self::Invalid
        }
    }

    #[derive(Default)]
    struct Budget {
        iterations: u64,
        bags: usize,
    }

    impl Budget {
        fn add_iterations(&mut self, count: u64) -> Result<(), Error> {
            self.iterations = self.iterations.saturating_add(count);
            if count > 200_000 || self.iterations > 2_000_000 {
                return Err(Error::Expensive);
            }
            if count == 0 {
                return Err(Error::Invalid);
            }
            Ok(())
        }

        fn check_algorithm(&mut self, algorithm: &AlgorithmIdentifierOwned) -> Result<(), Error> {
            if algorithm.oid == pbes2::PBES2_OID {
                let params: Pbes2Params = algorithm
                    .parameters
                    .as_ref()
                    .ok_or(Error::Invalid)?
                    .decode_as()?;
                if matches!(params.kdf.oid, pbes2::PBKDF2_OID | pbes2::SCRYPT_OID) {
                    let kdf = params.kdf.parameters.as_ref().ok_or(Error::Invalid)?;
                    AnyRef::from(kdf).sequence(|reader| {
                        let _: AnyRef<'_> = reader.decode()?; // salt
                        let cost = read_cost(reader)?;
                        if params.kdf.oid == pbes2::PBKDF2_OID {
                            self.add_iterations(cost)?;
                        } else {
                            let block_size = read_cost(reader)?;
                            let parallelism = read_cost(reader)?;
                            // scrypt allocates N blocks, one scratch block, and p input blocks.
                            let memory = 128u64
                                .saturating_mul(block_size)
                                .saturating_mul(cost.saturating_add(parallelism).saturating_add(1));
                            if memory > 64 * 1024 * 1024 || parallelism > 16 {
                                return Err(Error::Expensive);
                            }
                        }
                        while !reader.is_finished() {
                            let _: AnyRef<'_> = reader.decode()?;
                        }
                        Ok(())
                    })?;
                }
            } else if pkcs5::pbes1::EncryptionScheme::try_from(algorithm.oid).is_ok()
                || matches!(
                    algorithm.oid.arcs().collect::<Vec<_>>().as_slice(),
                    [1, 2, 840, 113549, 1, 12, 1, 1..=6]
                )
            {
                let params = algorithm.parameters.as_ref().ok_or(Error::Invalid)?;
                AnyRef::from(params).sequence(|reader| {
                    let _: &OctetStringRef = reader.decode()?;
                    self.add_iterations(read_cost(reader)?)
                })?;
            }
            Ok(())
        }
    }

    fn read_cost<'a>(reader: &mut impl Reader<'a>) -> Result<u64, Error> {
        let value: UintRef<'_> = reader.decode()?;
        Ok(value.as_bytes().iter().fold(0u64, |cost, byte| {
            cost.saturating_mul(256).saturating_add(u64::from(*byte))
        }))
    }

    fn walk_bags(
        contents: AnyRef<'_>,
        budget: &mut Budget,
        certificates: &mut Vec<Vec<u8>>,
        contains_private_key: &mut bool,
    ) -> Result<(), Error> {
        contents.sequence(|reader| {
            while !reader.is_finished() {
                budget.bags = budget.bags.saturating_add(1);
                if budget.bags > 108 {
                    return Err(Error::Expensive);
                }
                let (oid, bag) = reader.sequence(|reader| {
                    let oid: ObjectIdentifier = reader.decode()?;
                    let bag: ContextSpecific<AnyRef<'_>> = reader.decode()?;
                    bag.tag().assert_eq(der::Tag::ContextSpecific {
                        constructed: true,
                        number: der::TagNumber(0),
                    })?;
                    let _: Option<der::asn1::SetOfVec<AnyRef<'_>>> = reader.decode()?;
                    Ok::<_, der::Error>((oid, bag.value))
                })?;
                match oid {
                    PKCS_12_KEY_BAG_OID => *contains_private_key = true,
                    PKCS_12_PKCS8_KEY_BAG_OID => {
                        let key: EncryptedPrivateKeyInfo = bag.decode_as()?;
                        budget.check_algorithm(&key.encryption_algorithm)?;
                        *contains_private_key = true;
                    }
                    PKCS_12_SECRET_BAG_OID => {
                        // Java keystores can wrap encrypted PKCS#8 in a secret bag.
                        if let Ok(key) = bag.sequence(|reader| {
                            let _: ObjectIdentifier = reader.decode()?;
                            let wrapped: ContextSpecific<&OctetStringRef> = reader.decode()?;
                            EncryptedPrivateKeyInfo::from_der(wrapped.value.as_bytes())
                        }) {
                            budget.check_algorithm(&key.encryption_algorithm)?;
                            *contains_private_key = true;
                        }
                    }
                    PKCS_12_CERT_BAG_OID => {
                        let cert: CertBag = bag.decode_as()?;
                        if cert.cert_id != PKCS_12_X509_CERT_OID {
                            return Err(Error::Invalid);
                        }
                        certificates.push(cert.cert_value.into_bytes().into_vec());
                    }
                    PKCS_12_SAFE_CONTENTS_BAG_OID => {
                        walk_bags(bag, budget, certificates, contains_private_key)?
                    }
                    _ => {}
                }
            }
            Ok(())
        })
    }

    fn verify_mac_with<D>(mac: &MacData, password: &str, data: &[u8]) -> Result<(), Error>
    where
        D: Digest + sha1::digest::FixedOutputReset + sha1::digest::block_api::BlockSizeUser,
    {
        use p256::elliptic_curve::subtle::ConstantTimeEq;
        use sha1::digest::typenum::Unsigned;
        let key = Zeroizing::new(pkcs12::kdf::derive_key_utf8::<D>(
            password,
            mac.mac_salt.as_bytes(),
            pkcs12::kdf::Pkcs12KeyType::Mac,
            mac.iterations,
            <D as Digest>::output_size(),
        )?);
        // The PKCS#12 MAC key is one digest long, so it fits in one HMAC block.
        let mut pad = Zeroizing::new(vec![0x36; D::BlockSize::USIZE]);
        for (byte, key) in pad.iter_mut().zip(key.iter()) {
            *byte ^= key;
        }
        let inner = D::new()
            .chain_update(pad.as_slice())
            .chain_update(data)
            .finalize();
        for byte in pad.iter_mut() {
            *byte ^= 0x36 ^ 0x5C;
        }
        let actual = D::new()
            .chain_update(pad.as_slice())
            .chain_update(inner)
            .finalize();
        if bool::from(actual.as_slice().ct_eq(mac.mac.digest.as_bytes())) {
            Ok(())
        } else {
            Err(Error::Password)
        }
    }

    fn verify_mac(mac: &MacData, password: &str, data: &[u8]) -> Result<(), Error> {
        use rsa::sha2::{Sha224, Sha256, Sha384, Sha512, Sha512_224, Sha512_256};
        match mac.mac.algorithm.oid.to_string().as_str() {
            "1.3.14.3.2.26" => verify_mac_with::<Sha1>(mac, password, data),
            "2.16.840.1.101.3.4.2.4" => verify_mac_with::<Sha224>(mac, password, data),
            "2.16.840.1.101.3.4.2.1" => verify_mac_with::<Sha256>(mac, password, data),
            "2.16.840.1.101.3.4.2.2" => verify_mac_with::<Sha384>(mac, password, data),
            "2.16.840.1.101.3.4.2.3" => verify_mac_with::<Sha512>(mac, password, data),
            "2.16.840.1.101.3.4.2.5" => verify_mac_with::<Sha512_224>(mac, password, data),
            "2.16.840.1.101.3.4.2.6" => verify_mac_with::<Sha512_256>(mac, password, data),
            _ => Err(Error::Invalid),
        }
    }

    enum Safe {
        Clear(Vec<Vec<u8>>),
        Encrypted(EncryptedData),
    }

    fn inspect(data: &[u8], password: Option<&str>, now: i64) -> Result<CertView, Error> {
        let (auth_safe, mac) = AnyRef::from_der(data)?.sequence(|reader| {
            let _: pkcs12::pfx::Version = reader.decode()?;
            let auth_safe: ContentInfo = reader.decode()?;
            let mac: Option<AnyRef<'_>> = reader.decode()?;
            Ok::<_, der::Error>((auth_safe, mac))
        })?;
        if auth_safe.content_type != DATA {
            return Err(Error::Invalid);
        }
        let auth_safe: &OctetStringRef = auth_safe.content.decode_as()?;
        let mut budget = Budget::default();
        if let Some(mac) = mac {
            let count = mac.sequence(|reader| {
                let _: AnyRef<'_> = reader.decode()?; // DigestInfo
                let _: &OctetStringRef = reader.decode()?;
                if reader.is_finished() {
                    Ok(1)
                } else {
                    read_cost(reader)
                }
            })?;
            budget.add_iterations(count)?;
        }

        let mut safes = Vec::new();
        let mut encrypted_count = 0usize;
        let mut contains_private_key = false;
        // Finish the cleartext scan before doing any password-dependent work.
        AnyRef::from_der(auth_safe.as_bytes())?.sequence(|reader| {
            while !reader.is_finished() {
                if safes.len() >= 4 {
                    return Err(Error::Expensive);
                }
                let safe: ContentInfo = reader.decode()?;
                match safe.content_type {
                    DATA => {
                        let bags: &OctetStringRef = safe.content.decode_as()?;
                        let mut certs = Vec::new();
                        walk_bags(
                            AnyRef::from_der(bags.as_bytes())?,
                            &mut budget,
                            &mut certs,
                            &mut contains_private_key,
                        )?;
                        safes.push(Safe::Clear(certs));
                    }
                    ENCRYPTED_DATA => {
                        encrypted_count = encrypted_count.saturating_add(1);
                        if encrypted_count > 2 {
                            return Err(Error::Expensive);
                        }
                        let encrypted: EncryptedData = safe.content.decode_as()?;
                        budget.check_algorithm(&encrypted.enc_content_info.content_enc_alg)?;
                        safes.push(Safe::Encrypted(encrypted));
                    }
                    _ => return Err(Error::Invalid),
                }
            }
            Ok(())
        })?;
        let password = password.unwrap_or_default();
        if safes.iter().any(|safe| {
            matches!(safe, Safe::Encrypted(encrypted) if matches!(
                encrypted.enc_content_info.content_enc_alg.oid,
                PKCS_12_PBE_WITH_SHAAND3_KEY_TRIPLE_DES_CBC
                    | PKCS_12_PBEWITH_SHAAND40_BIT_RC2_CBC
                    | PKCS_12_PBE_WITH_SHAAND128_BIT_RC2_CBC
            ))
        }) {
            return inspect_legacy(data, password, now, contains_private_key);
        }

        if let Some(mac) = mac {
            verify_mac(&mac.decode_as()?, password, auth_safe.as_bytes())?;
        }
        let mut certificates = Vec::new();
        for safe in safes {
            match safe {
                Safe::Clear(certs) => certificates.extend(certs),
                Safe::Encrypted(encrypted) => {
                    let info = encrypted.enc_content_info;
                    if encrypted.version != CmsVersion::V0
                        || info.content_type != DATA
                        || info.content_enc_alg.oid != pbes2::PBES2_OID
                    {
                        return Err(Error::Invalid);
                    }
                    let mut ciphertext =
                        Zeroizing::new(info.encrypted_content.ok_or(Error::Invalid)?.into_bytes());
                    let params: pbes2::Parameters = info
                        .content_enc_alg
                        .parameters
                        .ok_or(Error::Invalid)?
                        .decode_as()?;
                    let plaintext = params
                        .decrypt_in_place(password.as_bytes(), &mut ciphertext)
                        .map_err(|error| match error {
                            pkcs5::Error::DecryptFailed => Error::Password,
                            _ => Error::Invalid,
                        })?;
                    // Encrypted safes hide their bag metadata. Inspect it immediately after
                    // bounded decryption and never decrypt keys inside those bags.
                    walk_bags(
                        AnyRef::from_der(plaintext)?,
                        &mut budget,
                        &mut certificates,
                        &mut contains_private_key,
                    )?;
                }
            }
        }
        if certificates.len() > MAX_CERTS {
            return Err(Error::CertificateLimit);
        }
        let mut view = CertView::new("pkcs12");
        view.contains_private_key = contains_private_key;
        for der in certificates {
            let cert = parse_certificate(&der).ok_or(Error::Invalid)?;
            view.certificates.push(cert_info(&cert, &der, now));
        }
        Ok(view)
    }

    fn inspect_legacy(
        data: &[u8],
        password: &str,
        now: i64,
        contains_private_key: bool,
    ) -> Result<CertView, Error> {
        // Raw policy keeps standalone certificates and does not duplicate linked chains.
        let store =
            KeyStore::from_pkcs12(data, password, Pkcs12ImportPolicy::Raw).map_err(|error| {
                match error {
                    KeyStoreError::MacError(_) | KeyStoreError::UnpadError => Error::Password,
                    _ => Error::Invalid,
                }
            })?;
        let mut view = CertView::new("pkcs12");
        view.contains_private_key = contains_private_key;
        for (_, entry) in store.entries() {
            match entry {
                KeyStoreEntry::Certificate(cert) => {
                    let der = cert.as_der();
                    if view.certificates.len() >= MAX_CERTS {
                        return Err(Error::CertificateLimit);
                    }
                    let cert = parse_certificate(der).ok_or(Error::Invalid)?;
                    view.certificates.push(cert_info(&cert, der, now));
                }
                KeyStoreEntry::PrivateKeyChain(_) => view.contains_private_key = true,
                KeyStoreEntry::Secret(_) => {}
            }
        }
        // The keystore does not zeroize its private keys on drop.
        drop(store);
        Ok(view)
    }

    pub(super) fn view(data: &[u8], password: Option<&str>, now: i64) -> Result<CertView, String> {
        inspect(data, password, now)
            .map_err(|error| {
                match error {
                    Error::Invalid => UNRECOGNISED,
                    Error::Expensive => TOO_EXPENSIVE,
                    Error::CertificateLimit => TOO_MANY,
                    Error::Password if password.is_some() => ui_code("CERT_P12_PASSWORD_WRONG"),
                    Error::Password => ui_code("CERT_P12_PASSWORD_REQUIRED"),
                }
                .to_owned()
            })?
            .finish()
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        use der::{Any, Encode, asn1::OctetString};
        use pkcs12::{
            AuthenticatedSafe, Pfx, SafeBag, pbe_params::Pkcs12PbeParams, pfx::Version,
            safe_bag::SafeContents,
        };

        fn with_clear_bags(fixture: Option<&[u8]>, bags: SafeContents) -> Vec<u8> {
            let mut safes = fixture.map_or_else(Vec::new, |fixture| {
                let pfx = Pfx::from_der(fixture).unwrap();
                AuthenticatedSafe::from_der(pfx.auth_safe.content.value()).unwrap()
            });
            safes.push(ContentInfo {
                content_type: DATA,
                content: Any::new(der::Tag::OctetString, bags.to_der().unwrap()).unwrap(),
            });
            Pfx {
                version: Version::V3,
                auth_safe: ContentInfo {
                    content_type: DATA,
                    content: Any::new(der::Tag::OctetString, safes.to_der().unwrap()).unwrap(),
                },
                mac_data: None,
            }
            .to_der()
            .unwrap()
        }

        fn shrouded_key(oid: ObjectIdentifier, parameters: Any) -> SafeBag {
            SafeBag {
                bag_id: PKCS_12_PKCS8_KEY_BAG_OID,
                bag_value: EncryptedPrivateKeyInfo {
                    encryption_algorithm: AlgorithmIdentifierOwned {
                        oid,
                        parameters: Some(parameters),
                    },
                    encrypted_data: OctetString::new([0]).unwrap(), // Invalid ciphertext
                }
                .to_der()
                .unwrap(),
                bag_attributes: None,
            }
        }

        fn pbkdf2(iterations: u32) -> pbes2::Parameters {
            pbes2::Parameters::generate_pbkdf2_sha256_aes256cbc(iterations, &[0; 16], [0; 16])
                .unwrap()
        }

        #[test]
        fn rejects_excessive_kdf_costs_and_bag_counts() {
            let pbes1 = Pkcs12PbeParams {
                salt: OctetString::new([0; 8]).unwrap(),
                iterations: 200_001,
            };
            let scrypt = pbes2::Parameters {
                kdf: pbes2::Kdf::Scrypt(pbes2::ScryptParams {
                    salt: [0; 16].as_slice().try_into().unwrap(),
                    cost_parameter: 1 << 17,
                    block_size: 8,
                    parallelization: 1,
                    key_length: None,
                }),
                encryption: pbes2::EncryptionScheme::Aes256Cbc { iv: [0; 16] },
            };
            for bags in [
                vec![shrouded_key(
                    pbes2::PBES2_OID,
                    Any::encode_from(&pbkdf2(200_001)).unwrap(),
                )],
                vec![shrouded_key(
                    PKCS_12_PBE_WITH_SHAAND3_KEY_TRIPLE_DES_CBC,
                    Any::encode_from(&pbes1).unwrap(),
                )],
                vec![shrouded_key(
                    pbes2::PBES2_OID,
                    Any::encode_from(&scrypt).unwrap(),
                )],
                vec![
                    shrouded_key(
                        pbes2::PBES2_OID,
                        Any::encode_from(&pbkdf2(200_000)).unwrap()
                    );
                    11
                ],
                vec![shrouded_key(pbes2::PBES2_OID, Any::encode_from(&pbkdf2(1)).unwrap()); 109],
            ] {
                assert_eq!(
                    view(&with_clear_bags(None, bags), None, 0).unwrap_err(),
                    TOO_EXPENSIVE
                );
            }
        }

        #[test]
        fn inspects_shrouded_key_parameters_without_decrypting_keys() {
            let fixture = super::super::tests::pkcs12_fixture("test");
            let bag = shrouded_key(pbes2::PBES2_OID, Any::encode_from(&pbkdf2(10)).unwrap());
            let data = with_clear_bags(Some(&fixture), vec![bag]);
            let inspected = view(&data, Some("test"), 0).unwrap();
            assert!(inspected.contains_private_key);
            assert_eq!(inspected.certificates.len(), 1);
        }
    }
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
    fn extracts_structured_subject_organization_from_certificates_and_csrs() {
        let key = KeyPair::generate().unwrap();
        for (organization, expected) in [
            (None, SubjectOrg::default()),
            (
                Some("Muster GmbH"),
                SubjectOrg {
                    organization: "Muster GmbH".into(),
                    locality: "Köln".into(),
                    state: "NRW".into(),
                    country: "DE".into(),
                },
            ),
            (
                Some("  Muster, Söhne GmbH\n  "),
                SubjectOrg {
                    organization: "Muster, Söhne GmbH".into(),
                    locality: "Köln".into(),
                    state: "NRW".into(),
                    country: "DE".into(),
                },
            ),
            (
                Some("Muster\t\r\nGmbH"),
                SubjectOrg {
                    organization: "Muster GmbH".into(),
                    locality: "Köln".into(),
                    state: "NRW".into(),
                    country: "DE".into(),
                },
            ),
            (
                Some("Muster\u{0007}GmbH"),
                SubjectOrg {
                    organization: r"Muster\u{0007}GmbH".into(),
                    locality: "Köln".into(),
                    state: "NRW".into(),
                    country: "DE".into(),
                },
            ),
        ] {
            let mut params = CertificateParams::default();
            params
                .distinguished_name
                .push(DnType::CommonName, "example.com");
            if let Some(organization) = organization {
                let name = &mut params.distinguished_name;
                name.push(DnType::OrganizationName, organization);
                name.push(DnType::LocalityName, "Köln");
                name.push(DnType::StateOrProvinceName, "NRW");
                name.push(DnType::CountryName, "DE");
            }

            let cert = params.self_signed(&key).unwrap();
            let cert_view = view_bytes(cert.der(), None, 0).unwrap();
            let cert_info = &cert_view.certificates[0];
            assert!(!cert_info.parse_error);
            assert_eq!(cert_info.subject_org, expected);

            let csr = params.serialize_request(&key).unwrap();
            let csr_view = parse_csr(csr.der()).unwrap();
            assert_eq!(csr_view.subject_org, expected);

            if organization.is_some_and(|value| !value.contains(['\t', '\r'])) {
                assert!(cert_info.subject.contains(&expected.organization));
                assert!(csr_view.subject.contains(&expected.organization));
            }
        }
    }

    #[test]
    fn reads_bmp_string_organization_values() {
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::default();
        let name = &mut params.distinguished_name;
        name.push(DnType::CommonName, "example.com");
        name.push(
            DnType::OrganizationName,
            rcgen::DnValue::BmpString(rcgen::string::BmpString::try_from("Müster  GmbH").unwrap()),
        );
        name.push(DnType::CountryName, "DE");
        let csr = params.serialize_request(&key).unwrap();
        let view = parse_csr(csr.der()).unwrap();
        assert_eq!(view.subject_org.organization, "Müster GmbH");
        assert_eq!(view.subject_org.country, "DE");
        let cert = params.self_signed(&key).unwrap();
        let info = &view_bytes(cert.der(), None, 0).unwrap().certificates[0];
        assert_eq!(info.subject_org.organization, "Müster GmbH");
    }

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
        assert_eq!(info.self_signed, "no");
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
        assert_eq!(root.self_signed, "verified");
        assert!(root.is_ca);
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
    fn rejects_out_of_range_versions_in_der_and_skips_them_in_pem() {
        let cert = CertificateParams::default()
            .self_signed(&KeyPair::generate().unwrap())
            .unwrap();
        use der::{Any, Decode, Encode, asn1::ContextSpecific};
        let mut certificate = Vec::<Any>::from_der(cert.der()).unwrap();
        let mut tbs: Vec<Any> = certificate[0].decode_as().unwrap();
        let version = ContextSpecific {
            tag_number: der::TagNumber(0),
            tag_mode: der::TagMode::Explicit,
            value: u32::MAX,
        }
        .to_der()
        .unwrap();
        tbs[0] = Any::from_der(&version).unwrap();
        certificate[0] = Any::from_der(&tbs.to_der().unwrap()).unwrap();
        let der = certificate.to_der().unwrap();
        let (_, parsed) = parse_x509_certificate(&der).unwrap();
        assert_eq!(parsed.version().0, u32::MAX);
        assert_eq!(view_bytes(&der, None, 0).unwrap_err(), UNRECOGNISED);
        let invalid =
            der::pem::encode_string("CERTIFICATE", der::pem::LineEnding::LF, &der).unwrap();
        let bundle = format!("{invalid}{}", cert.pem());
        let view = view_bytes(bundle.as_bytes(), None, 0).unwrap();
        assert_eq!(view.certificates.len(), 1);
        assert_eq!(view.skipped_blocks, 1);
    }

    #[test]
    fn reports_name_only_for_unsupported_self_signatures() {
        let cert = CertificateParams::default()
            .self_signed(&KeyPair::generate().unwrap())
            .unwrap();
        let mut der = cert.der().to_vec();
        let ecdsa_sha256 = [0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
        let positions: Vec<_> = der
            .windows(ecdsa_sha256.len())
            .enumerate()
            .filter_map(|(index, bytes)| (bytes == ecdsa_sha256).then_some(index))
            .collect();
        assert_eq!(positions.len(), 2);
        for index in positions {
            der[index + ecdsa_sha256.len() - 1] = 0x7f;
        }
        let view = view_bytes(&der, None, 0).unwrap();
        assert_eq!(view.certificates[0].self_signed, "name_only");

        let mut bad_signature = cert.der().to_vec();
        *bad_signature.last_mut().unwrap() ^= 1;
        let view = view_bytes(&bad_signature, None, 0).unwrap();
        assert_eq!(view.certificates[0].self_signed, "no");
    }

    #[test]
    fn falls_back_to_der_with_a_pem_marker_and_reads_crlf_pem() {
        let mut params = CertificateParams::default();
        params
            .distinguished_name
            .push(DnType::CommonName, "Literal -----BEGIN marker");
        let cert = params.self_signed(&KeyPair::generate().unwrap()).unwrap();
        assert!(pem_start(cert.der()).is_some());
        assert_eq!(
            view_bytes(cert.der(), None, 0).unwrap().certificates.len(),
            1
        );
        let pem = cert.pem().replace("\r\n", "\n").replace('\n', "\r\n");
        assert_eq!(
            view_bytes(pem.as_bytes(), None, 0)
                .unwrap()
                .certificates
                .len(),
            1
        );
    }

    #[test]
    fn escapes_display_text_and_reports_san_limit_key_ids_and_validity() {
        let mut params = CertificateParams::new(vec!["example.com".into(); MAX_SANS + 1]).unwrap();
        params
            .distinguished_name
            .push(DnType::CommonName, "one\n\u{200B}\u{202E}\u{2069}\u{FEFF}");
        params.subject_alt_names[0] = SanType::DnsName("one\u{007F}.example".try_into().unwrap());
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.use_authority_key_identifier_extension = true;
        params.not_before = date_time_ymd(2026, 1, 2);
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::Any];
        let cert = params.self_signed(&KeyPair::generate().unwrap()).unwrap();
        let view = view_bytes(
            cert.der(),
            None,
            date_time_ymd(2026, 1, 1).unix_timestamp() - 1,
        )
        .unwrap();
        let info = &view.certificates[0];
        assert!(!info.parse_error);
        assert!(
            info.subject
                .contains(r"one\u{000A}\u{200B}\u{202E}\u{2069}\u{FEFF}")
        );
        assert_eq!(info.subject, info.issuer);
        assert_eq!(info.sans[0], r"DNS:one\u{007F}.example");
        assert_eq!(info.sans.len(), MAX_SANS);
        assert!(info.sans_truncated);
        assert_eq!(info.days_until_valid, Some(2));
        assert_eq!(info.extended_key_usage, ["anyExtendedKeyUsage"]);
        assert_eq!(info.subject_key_id, info.authority_key_id);
        assert!(info.subject_key_id.as_ref().unwrap().contains(':'));
    }

    #[test]
    fn names_ed448_and_p521_public_keys() {
        use cms::cert::x509::spki::{AlgorithmIdentifierOwned, SubjectPublicKeyInfoOwned};
        use der::{
            Any, Encode,
            asn1::{BitString, ObjectIdentifier},
        };
        for (oid, curve, expected) in [
            ("1.3.101.113", None, "Ed448"),
            ("1.2.840.10045.2.1", Some("1.3.132.0.35"), "ECDSA P-521"),
        ] {
            let key = SubjectPublicKeyInfoOwned {
                algorithm: AlgorithmIdentifierOwned {
                    oid: oid.parse().unwrap(),
                    parameters: curve.map(|oid| {
                        Any::encode_from(&oid.parse::<ObjectIdentifier>().unwrap()).unwrap()
                    }),
                },
                subject_public_key: BitString::from_bytes(&[4]).unwrap(),
            }
            .to_der()
            .unwrap();
            let (_, key) = SubjectPublicKeyInfo::from_der(&key).unwrap();
            assert_eq!(public_key(&key), expected);
        }
    }

    #[test]
    fn checks_the_view_file_size_boundary_and_rejects_nonfiles() {
        let file = tempfile::NamedTempFile::new().unwrap();
        file.as_file().set_len(MAX_FILE_BYTES).unwrap();
        assert_eq!(view_file(file.path(), None).unwrap_err(), UNRECOGNISED);
        file.as_file().set_len(MAX_FILE_BYTES + 1).unwrap();
        assert_eq!(
            view_file(file.path(), None).unwrap_err(),
            super::super::file_too_large("4 MiB")
        );
        let directory = tempfile::tempdir().unwrap();
        assert_eq!(
            view_file(directory.path(), None).unwrap_err(),
            super::super::file_error(io::ErrorKind::InvalidInput.into())
        );
    }

    #[test]
    fn validates_remote_view_paths() {
        for path in ["", "/tmp/bad\0name"] {
            assert_eq!(
                validate_remote_path(path).unwrap_err(),
                super::super::INVALID_INPUT
            );
        }
        for path in ["certificate.p12", "/tmp/my certificate.p12"] {
            assert!(validate_remote_path(path).is_ok());
        }
    }

    pub(super) fn pkcs12_fixture(password: &str) -> Vec<u8> {
        pkcs12_fixture_with_algorithm(
            password,
            p12_keystore::EncryptionAlgorithm::PbeWithHmacSha256AndAes256,
        )
    }

    fn pkcs12_fixture_with_algorithm(
        password: &str,
        algorithm: p12_keystore::EncryptionAlgorithm,
    ) -> Vec<u8> {
        let key = KeyPair::generate().unwrap();
        let cert = CertificateParams::default().self_signed(&key).unwrap();
        let entry = PrivateKeyChain::new(
            vec![1, 2, 3],
            PrivateKey::from_der(&key.serialize_der()).unwrap(),
            [Certificate::from_der(cert.der()).unwrap()],
        );
        let mut store = KeyStore::new();
        store.add_entry("test", KeyStoreEntry::PrivateKeyChain(entry));
        store
            .writer(password)
            .encryption_algorithm(algorithm)
            .encryption_iterations(10)
            .mac_iterations(10)
            .write()
            .unwrap()
    }

    #[test]
    fn views_legacy_pkcs12_and_reports_password_errors() {
        use p12_keystore::EncryptionAlgorithm::*;

        // The writer's Rc4-named variant emits the 40-bit RC2 OID.
        for algorithm in [PbeWithShaAnd3KeyTripleDesCbc, PbeWithShaAnd40BitRc4Cbc] {
            let data = pkcs12_fixture_with_algorithm("test", algorithm);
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
            let data = pkcs12_fixture_with_algorithm("", algorithm);
            assert!(view_bytes(&data, None, 0).unwrap().contains_private_key);
        }
    }

    #[test]
    fn rejects_expensive_legacy_safe_before_import() {
        use cms::encrypted_data::EncryptedData;
        use der::{Decode, Encode, asn1::Any};
        use p12_keystore::EncryptionAlgorithm::PbeWithShaAnd3KeyTripleDesCbc;
        use pkcs12::{AuthenticatedSafe, Pfx, pbe_params::Pkcs12PbeParams};

        let data = pkcs12_fixture_with_algorithm("test", PbeWithShaAnd3KeyTripleDesCbc);
        let mut pfx = Pfx::from_der(&data).unwrap();
        let mut safes = AuthenticatedSafe::from_der(pfx.auth_safe.content.value()).unwrap();
        let safe = safes
            .iter_mut()
            .find(|safe| safe.content_type.to_string() == "1.2.840.113549.1.7.6")
            .unwrap();
        let mut encrypted: EncryptedData = safe.content.decode_as().unwrap();
        let algorithm = &mut encrypted.enc_content_info.content_enc_alg;
        let mut params: Pkcs12PbeParams =
            algorithm.parameters.as_ref().unwrap().decode_as().unwrap();
        params.iterations = 200_001;
        algorithm.parameters = Some(Any::encode_from(&params).unwrap());
        safe.content = Any::encode_from(&encrypted).unwrap();
        pfx.auth_safe.content = Any::new(der::Tag::OctetString, safes.to_der().unwrap()).unwrap();
        assert_eq!(
            view_bytes(&pfx.to_der().unwrap(), Some("test"), 0).unwrap_err(),
            "CERT_P12_TOO_EXPENSIVE"
        );
    }

    #[test]
    fn quickly_rejects_expensive_pkcs12_mac_and_large_safe_counts() {
        use der::{Any, Decode, Encode, Tag};
        use pkcs12::{AuthenticatedSafe, Pfx};
        use std::time::{Duration, Instant};

        let fixture = pkcs12_fixture("test");
        let check = |data: &Pfx| {
            let data = data.to_der().unwrap();
            let start = Instant::now();
            assert_eq!(
                view_bytes(&data, None, 0).unwrap_err(),
                "CERT_P12_TOO_EXPENSIVE"
            );
            assert!(start.elapsed() < Duration::from_secs(1));
        };
        let mut pfx = Pfx::from_der(&fixture).unwrap();
        pfx.mac_data.as_mut().unwrap().iterations = 10_000_000;
        check(&pfx);

        let mut pfx = Pfx::from_der(&fixture).unwrap();
        let safes = AuthenticatedSafe::from_der(pfx.auth_safe.content.value()).unwrap();
        let encrypted = safes
            .iter()
            .find(|safe| safe.content_type.to_string() == "1.2.840.113549.1.7.6")
            .unwrap();
        let clear = safes
            .iter()
            .find(|safe| safe.content_type.to_string() == "1.2.840.113549.1.7.1")
            .unwrap();
        for too_many in [vec![encrypted.clone(); 3], vec![clear.clone(); 5]] {
            let safes = too_many.to_der().unwrap();
            pfx.auth_safe.content = Any::new(Tag::OctetString, safes).unwrap();
            check(&pfx);
        }
    }

    #[test]
    fn views_pkcs12_with_correct_and_empty_passwords() {
        let data = pkcs12_fixture("test");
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
        let empty_password = pkcs12_fixture("");
        assert!(
            view_bytes(&empty_password, None, 0)
                .unwrap()
                .contains_private_key
        );
    }
}
