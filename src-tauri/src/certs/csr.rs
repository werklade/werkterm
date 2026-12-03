use super::{
    FAILED,
    keys::{Kind, StoredKey},
};
use crate::ui_error::ui_err;
use rcgen::{
    CertificateParams, DistinguishedName, DnType, DnValue, KeyPair, PKCS_ECDSA_P256_SHA256,
    PKCS_ECDSA_P384_SHA384, PKCS_ED25519, PKCS_RSA_SHA256, SanType,
    string::{Ia5String, PrintableString},
};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, net::IpAddr};
use zeroize::Zeroizing;

const EMAIL_OID: &[u64] = &[1, 2, 840, 113549, 1, 9, 1];

#[derive(Default, Deserialize)]
pub struct CsrSubject {
    common_name: Option<String>,
    organization: Option<String>,
    organizational_unit: Option<String>,
    locality: Option<String>,
    state: Option<String>,
    country: Option<String>,
    email: Option<String>,
}

#[derive(Deserialize)]
pub struct CsrSan {
    kind: String,
    value: String,
}

#[derive(Clone, Serialize)]
pub struct CsrInfo {
    pub(super) pem: String,
    subject: String,
    sans: Vec<String>,
}

struct Validated {
    dn: DistinguishedName,
    subject: String,
    san_types: Vec<SanType>,
    sans: Vec<String>,
}

fn invalid(field: &str) -> String {
    ui_err("CERT_CSR_INVALID").detail(field).into()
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

fn email_valid(value: &str) -> bool {
    value.len() <= 254
        && value.split_once('@').is_some_and(|(local, domain)| {
            (1..=64).contains(&local.len())
                && !local.starts_with('.')
                && !local.ends_with('.')
                && !local.contains("..")
                && local.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~.".contains(&byte)
                })
                && dns_valid(domain, false)
        })
}

fn forbidden_character(ch: char) -> bool {
    ch.is_control()
        || matches!(ch,
            '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' |
            '\u{2066}'..='\u{2069}' | '\u{FEFF}'
        )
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

fn validate(subject: CsrSubject, sans: Vec<CsrSan>) -> Result<Validated, String> {
    if sans.len() > 100 {
        return Err(invalid("sans"));
    }
    if subject
        .common_name
        .as_deref()
        .is_none_or(|name| name.trim().is_empty())
        && sans.is_empty()
    {
        return Err(invalid("common_name"));
    }

    let mut dn = DistinguishedName::new();
    let mut names = Vec::new();
    for (field, label, kind, value) in [
        ("country", "C", DnType::CountryName, subject.country),
        ("state", "ST", DnType::StateOrProvinceName, subject.state),
        ("locality", "L", DnType::LocalityName, subject.locality),
        (
            "organization",
            "O",
            DnType::OrganizationName,
            subject.organization,
        ),
        (
            "organizational_unit",
            "OU",
            DnType::OrganizationalUnitName,
            subject.organizational_unit,
        ),
        ("common_name", "CN", DnType::CommonName, subject.common_name),
        (
            "email",
            "EMAILADDRESS",
            DnType::CustomDnType(EMAIL_OID.to_vec()),
            subject.email,
        ),
    ] {
        let Some(raw) = value.as_deref() else {
            continue;
        };
        if raw.chars().any(forbidden_character) {
            return Err(invalid(field));
        }
        let value = if field == "email" {
            if !email_valid(raw) {
                return Err(invalid(field));
            }
            raw
        } else {
            raw.trim()
        };
        if value.is_empty() {
            continue;
        }
        if field != "email" && value.chars().count() > 64 {
            return Err(invalid(field));
        }
        let mut value = value.to_owned();
        let encoded = match field {
            "country" => {
                if value.len() != 2 || !value.bytes().all(|b| b.is_ascii_alphabetic()) {
                    return Err(invalid(field));
                }
                value.make_ascii_uppercase();
                DnValue::PrintableString(
                    PrintableString::try_from(value.as_str()).map_err(|_| invalid(field))?,
                )
            }
            "email" => {
                DnValue::Ia5String(Ia5String::try_from(value.as_str()).map_err(|_| invalid(field))?)
            }
            _ => DnValue::Utf8String(value.clone()),
        };
        dn.push(kind, encoded);
        names.push(format!("{label}={}", escape_dn(&value)));
    }
    names.reverse();

    let mut seen = HashSet::new();
    let mut san_types = Vec::new();
    let mut display = Vec::new();
    for CsrSan { kind, value } in sans {
        let field = match kind.as_str() {
            "dns" => "sans.dns",
            "ip" => "sans.ip",
            "email" => "sans.email",
            _ => return Err(invalid("sans.kind")),
        };
        if value.chars().any(forbidden_character) {
            return Err(invalid(field));
        }
        let trimmed = value.trim();
        let (prefix, value, san) = match kind.as_str() {
            "dns" if dns_valid(trimmed, true) && trimmed.parse::<IpAddr>().is_err() => (
                "DNS",
                trimmed.to_owned(),
                SanType::DnsName(Ia5String::try_from(trimmed).map_err(|_| invalid(field))?),
            ),
            "email" if email_valid(&value) => (
                "email",
                trimmed.to_owned(),
                SanType::Rfc822Name(Ia5String::try_from(trimmed).map_err(|_| invalid(field))?),
            ),
            "ip" => {
                let ip: IpAddr = trimmed.parse().map_err(|_| invalid(field))?;
                ("IP", ip.to_string(), SanType::IpAddress(ip))
            }
            _ => return Err(invalid(field)),
        };
        if seen.insert((prefix, value.to_ascii_lowercase())) {
            san_types.push(san);
            display.push(format!("{prefix}:{value}"));
        }
    }

    Ok(Validated {
        dn,
        subject: names.join(","),
        san_types,
        sans: display,
    })
}

/// The rcgen key copy is zeroized on drop; ring's internal key state is not wiped.
pub(super) fn create(
    key: &StoredKey,
    subject: CsrSubject,
    sans: Vec<CsrSan>,
) -> Result<CsrInfo, String> {
    let validated = validate(subject, sans)?;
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
    let mut params = CertificateParams::new(Vec::<String>::new()).map_err(|_| FAILED)?;
    params.distinguished_name = validated.dn;
    params.subject_alt_names = validated.san_types;
    let csr = params.serialize_request(&*pair).map_err(|_| FAILED)?;
    Ok(CsrInfo {
        pem: csr.pem().map_err(|_| FAILED)?.replace("\r\n", "\n"),
        subject: validated.subject,
        sans: validated.sans,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::certs::keys;
    use pkcs8::der::Document;

    fn san(kind: &str, value: &str) -> CsrSan {
        CsrSan {
            kind: kind.into(),
            value: value.into(),
        }
    }

    #[test]
    fn generates_csrs_for_every_key_kind() {
        for kind in ["rsa", "ecdsa-p256", "ecdsa-p384", "ed25519"] {
            let (key, _) = keys::generate(kind, (kind == "rsa").then_some(2048)).unwrap();
            if kind == "rsa" {
                keys::tests::check_rsa_fixture(&key);
            }
            let csr = create(
                &key,
                CsrSubject {
                    common_name: Some("example, inc.".into()),
                    country: Some(" de ".into()),
                    ..CsrSubject::default()
                },
                vec![
                    san("dns", "example.com"),
                    san("dns", " EXAMPLE.COM "),
                    san("ip", "192.0.2.1"),
                    san("ip", "2001:0db8::1"),
                    san("ip", "2001:db8::1"),
                    san("email", "a@example.com"),
                    san("email", "A@EXAMPLE.COM"),
                ],
            )
            .unwrap();
            assert_eq!(csr.subject, r"CN=example\, inc.,C=DE");
            assert_eq!(
                csr.sans,
                [
                    "DNS:example.com",
                    "IP:192.0.2.1",
                    "IP:2001:db8::1",
                    "email:a@example.com"
                ]
            );
            let (label, der) = Document::from_pem(&csr.pem).unwrap();
            assert_eq!(label, "CERTIFICATE REQUEST");
            assert_eq!(der.as_bytes()[0], 0x30);
            for encoded_san in [
                b"\x82\x0bexample.com".as_slice(),
                b"\x87\x04\xc0\x00\x02\x01",
                b"\x87\x10\x20\x01\x0d\xb8\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x01",
                b"\x81\x0da@example.com",
            ] {
                assert!(
                    der.as_bytes()
                        .windows(encoded_san.len())
                        .any(|window| window == encoded_san)
                );
            }
        }
    }

    #[test]
    fn validates_subject_fields() {
        for (subject, field) in [
            (CsrSubject::default(), "common_name"),
            (
                CsrSubject {
                    common_name: Some("  ".into()),
                    ..CsrSubject::default()
                },
                "common_name",
            ),
            (
                CsrSubject {
                    common_name: Some("a".repeat(65)),
                    ..CsrSubject::default()
                },
                "common_name",
            ),
            (
                CsrSubject {
                    organization: Some("org\n".into()),
                    ..CsrSubject::default()
                },
                "organization",
            ),
            (
                CsrSubject {
                    country: Some("D1".into()),
                    ..CsrSubject::default()
                },
                "country",
            ),
            (
                CsrSubject {
                    country: Some("DEU".into()),
                    ..CsrSubject::default()
                },
                "country",
            ),
            (
                CsrSubject {
                    country: Some("é".into()),
                    ..CsrSubject::default()
                },
                "country",
            ),
            (
                CsrSubject {
                    email: Some("a".repeat(128)),
                    ..CsrSubject::default()
                },
                "email",
            ),
        ] {
            let sans = if field == "common_name" {
                vec![]
            } else {
                vec![san("dns", "example.com")]
            };
            assert_eq!(validate(subject, sans).err().unwrap(), invalid(field));
        }

        let validated = validate(
            CsrSubject {
                common_name: Some("é".repeat(64)),
                organization: Some(" ".into()),
                email: Some("a@example.com".into()),
                ..CsrSubject::default()
            },
            vec![],
        )
        .unwrap();
        assert!(validated.subject.contains("CN="));
        assert!(validated.dn.get(&DnType::OrganizationName).is_none());
    }

    #[test]
    fn enforces_the_same_email_rules_for_subject_and_san() {
        let local = "a".repeat(64);
        let domain = [63, 63, 61].map(|size| "a".repeat(size)).join(".");
        for (email, valid) in [
            ("a.b+tag@example.com", true),
            (&format!("{local}@{domain}"), true),
            (&format!("{local}@{domain}a"), false),
            (&format!("{local}a@example.com"), false),
            (".a@example.com", false),
            ("a.@example.com", false),
            ("a..b@example.com", false),
            ("a b@example.com", false),
            (" a@example.com", false),
            ("a@b@example.com", false),
            ("a@*.example.com", false),
            ("a(b)@example.com", false),
            ("é@example.com", false),
        ] {
            let subject = CsrSubject {
                common_name: Some("example".into()),
                email: Some(email.into()),
                ..CsrSubject::default()
            };
            assert_eq!(validate(subject, vec![]).is_ok(), valid, "{email}");
            assert_eq!(
                validate(CsrSubject::default(), vec![san("email", email)]).is_ok(),
                valid,
                "{email}"
            );
        }
    }

    #[test]
    fn rejects_bidi_and_format_characters_in_subject_and_sans() {
        for code in (0x200b..=0x200f)
            .chain(0x202a..=0x202e)
            .chain(0x2066..=0x2069)
            .chain([0xfeff])
        {
            let ch = char::from_u32(code).unwrap();
            let subject = CsrSubject {
                organization: Some(format!("Example{ch}")),
                common_name: Some("example".into()),
                ..CsrSubject::default()
            };
            assert_eq!(
                validate(subject, vec![]).err().unwrap(),
                invalid("organization")
            );
            for (kind, value) in [
                ("dns", "example.com"),
                ("ip", "127.0.0.1"),
                ("email", "a@example.com"),
            ] {
                assert_eq!(
                    validate(
                        CsrSubject::default(),
                        vec![san(kind, &format!("{value}{ch}"))]
                    )
                    .err()
                    .unwrap(),
                    invalid(&format!("sans.{kind}"))
                );
            }
        }
    }

    #[test]
    fn validates_sans() {
        let max_domain = [63, 63, 63, 61].map(|size| "a".repeat(size)).join(".");
        for (kind, value, valid) in [
            ("dns", "*.example.com", true),
            ("dns", "*.com", false),
            ("dns", "192.0.2.1", false),
            ("dns", "::1", false),
            ("dns", " host-1 ", true),
            ("dns", "EXAMPLE.COM", true),
            ("dns", "example.com.", false),
            ("dns", "host.*.com", false),
            ("dns", "*host.example.com", false),
            ("dns", "foo..com", false),
            ("dns", "-foo.com", false),
            ("dns", "foo-.com", false),
            ("dns", "foo_bar.com", false),
            ("dns", "example.com\t", false),
            ("dns", "", false),
            ("dns", &"a".repeat(64), false),
            ("dns", &max_domain, true),
            ("dns", &format!("{max_domain}a"), false),
            ("ip", "::1", true),
            ("ip", "192.0.2.1", true),
            ("ip", "192.0.2.256", false),
            ("ip", "192.0.2.1/32", false),
            ("email", "a+tag@example.com", true),
            ("email", "@example.com", false),
            ("email", "a@", false),
            ("email", "a@b@example.com", false),
            ("email", "a@*.example.com", false),
            ("uri", "https://example.com", false),
        ] {
            let result = validate(CsrSubject::default(), vec![san(kind, value)]);
            assert_eq!(result.is_ok(), valid, "{kind}: {value}");
        }

        for count in [100, 101] {
            let sans = (0..count).map(|_| san("dns", "example.com")).collect();
            assert_eq!(validate(CsrSubject::default(), sans).is_ok(), count == 100);
        }
    }
}
