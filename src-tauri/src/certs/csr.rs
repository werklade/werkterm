use super::{
    FAILED, invalid,
    keys::{Kind, StoredKey},
};
use rcgen::{
    CertificateParams, DistinguishedName, DnType, DnValue, KeyPair, PKCS_ECDSA_P256_SHA256,
    PKCS_ECDSA_P384_SHA384, PKCS_ED25519, PKCS_RSA_SHA256, SanType,
    string::{Ia5String, PrintableString},
};
use serde::Deserialize;
use zeroize::Zeroizing;

pub(super) const MAX_NAMES: usize = 100;

#[derive(Default, Deserialize)]
pub struct OrgInput {
    organization: Option<String>,
    locality: Option<String>,
    state: Option<String>,
    country: Option<String>,
}

pub(super) fn dns_valid(value: &str, wildcard: bool) -> bool {
    if value.len() > 253 {
        return false;
    }
    let domain = match value.strip_prefix("*.") {
        Some(domain) if wildcard && domain.contains('.') => domain,
        Some(_) => return false,
        None => value,
    };
    domain.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

fn escape_dn(value: &str) -> String {
    let mut text = String::new();
    for (index, ch) in value.char_indices() {
        if matches!(ch, ',' | '+' | '"' | '\\' | '<' | '>' | ';' | '=') || (index == 0 && ch == '#')
        {
            text.push('\\');
        }
        text.push(ch);
    }
    text
}

pub(super) fn prepare(
    names: &[String],
    organization: OrgInput,
) -> Result<(CertificateParams, String), String> {
    let mut dn = DistinguishedName::new();
    let mut display = Vec::new();
    for (field, label, kind, value) in [
        ("country", "C", DnType::CountryName, organization.country),
        (
            "state",
            "ST",
            DnType::StateOrProvinceName,
            organization.state,
        ),
        ("locality", "L", DnType::LocalityName, organization.locality),
        (
            "organization",
            "O",
            DnType::OrganizationName,
            organization.organization,
        ),
        (
            "common_name",
            "CN",
            DnType::CommonName,
            names.first().cloned(),
        ),
    ] {
        let Some(raw) = value else { continue };
        if super::view::escape_ui(&raw) != raw {
            return Err(invalid(field).into());
        }
        let mut value = raw.trim().to_owned();
        if value.is_empty() {
            continue;
        }
        if value.chars().count() > 64 {
            return Err(invalid(field).into());
        }
        let encoded = if field == "country" {
            if value.len() != 2 || !value.bytes().all(|byte| byte.is_ascii_alphabetic()) {
                return Err(invalid(field).into());
            }
            value.make_ascii_uppercase();
            DnValue::PrintableString(
                PrintableString::try_from(value.as_str()).map_err(|_| invalid(field))?,
            )
        } else {
            DnValue::Utf8String(value.clone())
        };
        dn.push(kind, encoded);
        display.push(format!("{label}={}", escape_dn(&value)));
    }
    display.reverse();
    let mut params = CertificateParams::default();
    params.distinguished_name = dn;
    params.subject_alt_names = names
        .iter()
        .map(|name| Ia5String::try_from(name.as_str()).map(SanType::DnsName))
        .collect::<Result<_, _>>()
        .map_err(|_| invalid("sans"))?;
    Ok((params, display.join(",")))
}

/// The rcgen key copy is zeroized on drop. Ring manages its own internal key state.
pub(super) fn create(key: &StoredKey, params: &CertificateParams) -> Result<String, String> {
    let algorithm = match key.kind {
        Kind::Rsa => &PKCS_RSA_SHA256,
        Kind::P256 => &PKCS_ECDSA_P256_SHA256,
        Kind::P384 => &PKCS_ECDSA_P384_SHA384,
        Kind::Ed25519 => &PKCS_ED25519,
    };
    let pair = Zeroizing::new(
        KeyPair::from_pkcs8_der_and_sign_algo(&key.der.as_slice().into(), algorithm)
            .map_err(|_| FAILED)?,
    );
    let csr = params.serialize_request(&*pair).map_err(|_| FAILED)?;
    Ok(csr.pem().map_err(|_| FAILED)?.replace("\r\n", "\n"))
}
