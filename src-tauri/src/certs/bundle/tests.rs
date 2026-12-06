use super::*;
use crate::certs::export::pkcs7;
use flate2::{Compression, Crc, write::DeflateEncoder};
use rcgen::{
    BasicConstraints, Certificate, CertificateParams, DnType, IsCa, Issuer, KeyIdMethod, KeyPair,
};
use std::{fs, io::Write as _};
use tempfile::TempDir;

const STEM: &str = "www.example.test";
const NAMES: [&str; 2] = [STEM, "example.test"];

struct Fixture {
    dir: TempDir,
    key: KeyPair,
    leaf: Certificate,
    dv: Certificate,
    cross: Certificate,
    root_a: Certificate,
    root_b: Certificate,
}

fn params(name: &str, ca: bool) -> CertificateParams {
    let mut params = CertificateParams::new(if ca {
        Vec::new()
    } else {
        NAMES.map(str::to_owned).to_vec()
    })
    .unwrap();
    params.distinguished_name.push(DnType::CommonName, name);
    if ca {
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    }
    params.use_authority_key_identifier_extension = true;
    params
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let a = params("root-a.example.test", true);
        let mut b = params("root-b.example.test", true);
        let now = time::OffsetDateTime::now_utc();
        b.not_after = now + time::Duration::days(12 * 365);
        let dv_params = params("dv.example.test", true);
        let a_key = KeyPair::generate().unwrap();
        let b_key = KeyPair::generate().unwrap();
        let dv_key = KeyPair::generate().unwrap();
        let root_a = a.self_signed(&a_key).unwrap();
        let root_b = b.self_signed(&b_key).unwrap();
        let mut cross_params = b.clone();
        cross_params.not_after = now + time::Duration::days(2 * 365);
        let cross = cross_params
            .signed_by(&b_key, &Issuer::from_params(&a, a_key))
            .unwrap();
        let dv = dv_params
            .signed_by(&dv_key, &Issuer::from_params(&b, b_key))
            .unwrap();
        let key = KeyPair::generate().unwrap();
        let mut leaf_params = params(STEM, false);
        let leaf = leaf_params
            .signed_by(&key, &Issuer::from_params(&dv_params, dv_key))
            .unwrap();
        leaf_params.use_authority_key_identifier_extension = false;
        fs::write(
            dir.path().join(format!("{STEM}.csr")),
            leaf_params.serialize_request(&key).unwrap().pem().unwrap(),
        )
        .unwrap();
        Self {
            dir,
            key,
            leaf,
            dv,
            cross,
            root_a,
            root_b,
        }
    }

    fn source(&self, name: &str, bytes: impl AsRef<[u8]>) -> String {
        let path = self.dir.path().join(name);
        fs::write(&path, bytes).unwrap();
        path.to_str().unwrap().to_owned()
    }

    fn input(&self, sources: Vec<String>) -> ImportInput {
        ImportInput {
            folder: self.dir.path().to_str().unwrap().to_owned(),
            sources,
            expected_names: Some(NAMES.map(str::to_owned).to_vec()),
            write: false,
            overwrite: false,
        }
    }

    fn delivery(&self) -> [(&str, String); 4] {
        [
            ("www_example_test.crt", self.leaf.pem()),
            ("dv.example.test.crt", self.dv.pem()),
            ("cross-root-b.example.test.crt", self.cross.pem()),
            ("root-a.example.test.crt", self.root_a.pem()),
        ]
    }

    fn cms(&self) -> Vec<u8> {
        pkcs7(&[&self.leaf, &self.dv, &self.cross, &self.root_a].map(|cert| cert.der().to_vec()))
            .unwrap()
    }

    fn assert_chain(&self, result: &ImportResult) {
        let digest = |cert: &Certificate| {
            inspect_chain([cert.der().as_ref()], 0)
                .unwrap()
                .remove(0)
                .sha256
        };
        assert_eq!(result.leaf.certificate.sha256, digest(&self.leaf));
        assert_eq!(
            result
                .chain
                .iter()
                .map(|cert| cert.sha256.clone())
                .collect::<Vec<_>>(),
            [digest(&self.dv), digest(&self.cross)]
        );
        assert!(
            result
                .excluded_roots
                .iter()
                .any(|cert| cert.sha256 == digest(&self.root_a))
        );
        assert!(result.warnings.is_empty());
    }
}

struct ZipEntry<'a> {
    name: &'a str,
    data: &'a [u8],
    method: u16,
    flags: u16,
    unsigned_descriptor: bool,
    attrs: u32,
    declared_size: Option<u32>,
}

fn entry<'a>(name: &'a str, data: &'a [u8]) -> ZipEntry<'a> {
    ZipEntry {
        name,
        data,
        method: 0,
        flags: 0,
        unsigned_descriptor: false,
        attrs: 0,
        declared_size: None,
    }
}

fn zip_bytes(entries: &[ZipEntry<'_>]) -> Vec<u8> {
    fn word(bytes: &mut Vec<u8>, value: u16) {
        bytes.extend(value.to_le_bytes());
    }
    fn long(bytes: &mut Vec<u8>, value: u32) {
        bytes.extend(value.to_le_bytes());
    }
    let mut locals = Vec::new();
    let mut central = Vec::new();
    for entry in entries {
        let offset = locals.len() as u32;
        let mut crc = Crc::new();
        crc.update(entry.data);
        let checksum = crc.sum();
        let compressed = if entry.method == 8 {
            let mut writer = DeflateEncoder::new(Vec::new(), Compression::default());
            writer.write_all(entry.data).unwrap();
            writer.finish().unwrap()
        } else {
            entry.data.to_vec()
        };
        let size = entry.declared_size.unwrap_or(entry.data.len() as u32);
        let name = entry.name.as_bytes();
        let fields = [checksum, compressed.len() as u32, size];
        locals.extend(b"PK\x03\x04");
        for value in [20, entry.flags, entry.method, 0, 0] {
            word(&mut locals, value);
        }
        for field in fields {
            long(&mut locals, if entry.flags & 8 == 0 { field } else { 0 });
        }
        word(&mut locals, name.len() as u16);
        word(&mut locals, 0);
        locals.extend(name);
        locals.extend(compressed);
        if entry.flags & 8 != 0 {
            if !entry.unsigned_descriptor {
                locals.extend(b"PK\x07\x08");
            }
            for field in fields {
                long(&mut locals, field);
            }
        }

        central.extend(b"PK\x01\x02");
        for value in [0x0314, 20, entry.flags, entry.method, 0, 0] {
            word(&mut central, value);
        }
        for field in fields {
            long(&mut central, field);
        }
        for value in [name.len() as u16, 0, 0, 0, 0] {
            word(&mut central, value);
        }
        long(&mut central, entry.attrs);
        long(&mut central, offset);
        central.extend(name);
    }
    let start = locals.len() as u32;
    let size = central.len() as u32;
    locals.extend(central);
    locals.extend(b"PK\x05\x06");
    for value in [0, 0, entries.len() as u16, entries.len() as u16] {
        word(&mut locals, value);
    }
    long(&mut locals, size);
    long(&mut locals, start);
    word(&mut locals, 7);
    locals.extend(b"comment");
    locals
}

#[test]
fn mail_and_portal_zip_build_the_cross_signed_chain() {
    let f = Fixture::new();
    let delivery = f.delivery();
    let mail: Vec<_> = delivery
        .iter()
        .map(|(name, pem)| ZipEntry {
            method: 8,
            ..entry(name, pem.as_bytes())
        })
        .collect();
    let mail = f.source("mail.zip", zip_bytes(&mail));
    let result = import(f.input(vec![mail])).unwrap();
    f.assert_chain(&result);
    assert_eq!(result.duplicates, 0);
    assert!(result.ignored.is_empty());
    assert!(result.written.is_none());

    let ca_bundle = delivery[1..]
        .iter()
        .map(|(_, pem)| pem.as_str())
        .collect::<String>();
    let cms_base64 = Base64::encode_string(&f.cms());
    let cms_base64 = cms_base64
        .as_bytes()
        .chunks(72)
        .map(|line| std::str::from_utf8(line).unwrap())
        .collect::<Vec<_>>()
        .join("\r\n");
    let mut portal = vec![
        entry("CER - CRT Files/", b""),
        entry("Plain Text Files/", b""),
        entry("PKCS7 File/", b""),
        entry(
            "CER - CRT Files/My_CA_Bundle.ca-bundle",
            ca_bundle.as_bytes(),
        ),
        entry("Plain Text Files/CA Bundle.txt", ca_bundle.as_bytes()),
        ZipEntry {
            flags: 8,
            method: 8,
            ..entry("PKCS7 File/PKCS7.p7b", cms_base64.as_bytes())
        },
        entry(
            "! PRIVATE KEY INFO !.txt",
            b"Keep the original private key.",
        ),
        entry(
            "Choosing the Right Files to Install.txt",
            b"See your server documentation.",
        ),
    ];
    let paths = delivery.each_ref().map(|(name, _)| {
        [
            format!("CER - CRT Files/{name}"),
            format!("Plain Text Files/{}.txt", name.trim_end_matches(".crt")),
        ]
    });
    for ((_, pem), paths) in delivery.iter().zip(&paths) {
        portal.extend(paths.iter().map(|path| entry(path, pem.as_bytes())));
    }
    let root_b = f.source("root-b.example.test.CER", f.root_b.der().as_ref());
    let portal = f.source("portal.zip", zip_bytes(&portal));
    let result = import(f.input(vec![root_b, portal])).unwrap();
    f.assert_chain(&result);
    assert_eq!(result.duplicates, 14);
    assert_eq!(result.excluded_roots.len(), 2);
    assert_eq!(
        result
            .ignored
            .iter()
            .map(|item| (item.name.as_str(), item.reason))
            .collect::<Vec<_>>(),
        [
            ("! PRIVATE KEY INFO !.txt", "not_certificate"),
            ("Choosing the Right Files to Install.txt", "not_certificate"),
        ]
    );
}

#[test]
fn imports_standalone_formats_and_writes_atomically() {
    let f = Fixture::new();
    let cms = f.cms();
    let crlf = f.leaf.pem().replace("\r\n", "\n").replace('\n', "\r\n");
    let p7b = f.source("issued.p7b", &cms);
    let pkcs7_pem = f.source(
        "issued.p7c",
        pem::encode_string("PKCS7", pkcs8::LineEnding::CRLF, &cms).unwrap(),
    );
    let crt = f.source("issued.crt", crlf);
    let mut input = f.input(vec![crt, pkcs7_pem, p7b]);
    input.write = true;
    let result = import(input).unwrap();
    f.assert_chain(&result);
    assert_eq!(result.duplicates, 5);
    let filename = format!("{STEM}.crt");
    assert_eq!(result.written.as_deref(), Some(filename.as_str()));
    let written = f.dir.path().join(filename);
    let expected = [&f.leaf, &f.dv, &f.cross]
        .iter()
        .map(|cert| certificate_pem(cert.der().as_ref()).unwrap())
        .collect::<String>();
    assert_eq!(fs::read_to_string(&written).unwrap(), expected);

    let mut input = f.input(vec![f.source("again.p7b", &cms)]);
    input.write = true;
    assert_eq!(import(input).unwrap_err(), EXISTS);
    assert_eq!(fs::read_to_string(&written).unwrap(), expected);
    fs::write(&written, b"old certificate").unwrap();
    let mut overwrite = f.input(vec![f.source("again.p7b", &cms)]);
    overwrite.write = true;
    overwrite.overwrite = true;
    assert_eq!(import(overwrite).unwrap().written, result.written);
    assert_eq!(fs::read_to_string(&written).unwrap(), expected);

    let json = serde_json::to_value(result).unwrap();
    assert!(json["leaf"]["notBefore"].is_i64());
    assert!(json["leaf"]["notAfter"].is_i64());
    assert_eq!(json["excludedRoots"].as_array().unwrap().len(), 1);
    assert_eq!(json["chain"][0].as_object().unwrap().len(), 3);
}

#[test]
fn key_only_requests_and_warnings() {
    let f = Fixture::new();
    fs::remove_file(f.dir.path().join(format!("{STEM}.csr"))).unwrap();
    f.source(&format!("{STEM}.key"), f.key.serialize_pem());
    let leaf = f.source("issued.cer", f.leaf.der().as_ref());
    let mut input = f.input(vec![leaf.clone()]);
    input.expected_names = Some(vec!["other.example.test".into()]);
    assert_eq!(
        import(input).unwrap().warnings,
        ["chain_incomplete", "names_missing"]
    );
    let ca = f.source("ca.crt", f.dv.pem());
    assert_eq!(import(f.input(vec![ca])).unwrap_err(), NO_LEAF);

    f.source(
        &format!("{STEM}.key"),
        "-----BEGIN ENCRYPTED PRIVATE KEY-----\n-----END ENCRYPTED PRIVATE KEY-----\n",
    );
    assert_eq!(import(f.input(vec![leaf])).unwrap_err(), ENCRYPTED);
}

#[test]
fn rejects_an_issuer_with_the_right_name_but_the_wrong_signature() {
    let f = Fixture::new();
    let actual = parse_certificate(f.dv.der().as_ref()).unwrap();
    let ski = actual
        .extensions()
        .iter()
        .find_map(|extension| {
            if let x509_parser::extensions::ParsedExtension::SubjectKeyIdentifier(id) =
                extension.parsed_extension()
            {
                Some(id.0.to_vec())
            } else {
                None
            }
        })
        .unwrap();
    let mut impostor = params("dv.example.test", true);
    impostor.key_identifier_method = KeyIdMethod::PreSpecified(ski);
    let dv = impostor.self_signed(&KeyPair::generate().unwrap()).unwrap();
    let source = f.source("issued.txt", format!("{}{}", f.leaf.pem(), dv.pem()));
    let result = import(f.input(vec![source])).unwrap();
    assert!(result.chain.is_empty());
    assert_eq!(result.warnings, ["chain_incomplete"]);
}

#[test]
fn zip_skips_hostile_entries_and_rejects_corruption_and_limits() {
    let f = Fixture::new();
    let leaf = f.leaf.pem();
    let zip = zip_bytes(&[
        entry("issued.crt", leaf.as_bytes()),
        entry("../x.crt", b""),
        entry("/abs.crt", b""),
        entry("C:\\x.crt", b""),
        entry("folder\\..\\x.crt", b""),
        ZipEntry {
            attrs: 0o120777 << 16,
            ..entry("symlink.crt", b"")
        },
        ZipEntry {
            flags: 1,
            ..entry("encrypted.crt", b"")
        },
        ZipEntry {
            method: 12,
            ..entry("bzip2.crt", b"")
        },
        entry("nested.ZIP", b""),
        entry("ignored.dat", b""),
    ]);
    let result = import(f.input(vec![f.source("hostile.zip", zip)])).unwrap();
    assert_eq!(
        result
            .ignored
            .iter()
            .map(|item| item.reason)
            .collect::<Vec<_>>(),
        [
            "unsafe_name",
            "unsafe_name",
            "unsafe_name",
            "unsafe_name",
            "symlink",
            "encrypted",
            "unsupported_method",
            "nested_zip",
            "ignored_extension",
        ]
    );

    let bomb = vec![0; 1024 * 1024 + 1];
    let bomb = zip_bytes(&[ZipEntry {
        method: 8,
        declared_size: Some(5),
        ..entry("bomb.crt", &bomb)
    }]);
    let too_many = zip_bytes(&(0..101).map(|_| entry("empty/", b"")).collect::<Vec<_>>());
    let valid = zip_bytes(&[entry("issued.crt", leaf.as_bytes())]);
    let central = 30 + "issued.crt".len() + leaf.len();
    let mut truncated = valid.clone();
    truncated.remove(central + 40);
    let mut bad_crc = valid;
    bad_crc[30 + "issued.crt".len()] ^= 1;
    let large = vec![0; 1024 * 1024];
    let total = zip_bytes(
        &(0..9)
            .map(|_| ZipEntry {
                method: 8,
                ..entry("large.crt", &large)
            })
            .collect::<Vec<_>>(),
    );
    for bytes in [bomb, too_many, truncated, bad_crc, total] {
        assert_eq!(
            import(f.input(vec![f.source("invalid.zip", bytes)])).unwrap_err(),
            "CERT_IMPORT_ZIP_INVALID"
        );
    }
}

#[test]
fn certificate_limit_counts_duplicates_across_sources() {
    let f = Fixture::new();
    let leaf = f.leaf.pem();
    let limit = f.source("repeated.pem", leaf.repeat(MAX_CERTS));
    let extra = f.source("extra.pem", leaf);
    assert_eq!(
        import(f.input(vec![limit.clone()])).unwrap().duplicates,
        MAX_CERTS - 1
    );
    assert_eq!(import(f.input(vec![limit, extra])).unwrap_err(), TOO_MANY);
}

#[test]
fn chain_backtracks_to_a_root_after_the_preferred_issuer_dead_ends() {
    let f = Fixture::new();
    let ca_key = KeyPair::generate().unwrap();
    let ca = params("shared issuer", true);
    let expired = params("missing root", true);
    let root = params("present root", true);
    let root_key = KeyPair::generate().unwrap();
    let root_cert = root.self_signed(&root_key).unwrap();
    let dead_end = ca
        .signed_by(
            &ca_key,
            &Issuer::from_params(&expired, KeyPair::generate().unwrap()),
        )
        .unwrap();
    let mut shorter_validity = ca.clone();
    shorter_validity.not_after = rcgen::date_time_ymd(2090, 1, 1);
    let connected = shorter_validity
        .signed_by(&ca_key, &Issuer::from_params(&root, root_key))
        .unwrap();
    let leaf = params(STEM, false)
        .signed_by(&f.key, &Issuer::from_params(&ca, ca_key))
        .unwrap();
    let source = f.source(
        "paths.pem",
        [leaf.pem(), dead_end.pem(), connected.pem(), root_cert.pem()].concat(),
    );
    let result = import(f.input(vec![source])).unwrap();
    assert_eq!(result.chain.len(), 1);
    assert_eq!(
        result.chain[0].sha256,
        inspect_chain([connected.der().as_ref()], 0).unwrap()[0].sha256
    );
    assert!(result.warnings.is_empty());
}

#[test]
fn chain_requires_ca_key_usage_and_respects_path_length() {
    let f = Fixture::new();
    for (is_ca, key_cert_sign, root_path_len, chain_len, complete) in [
        (false, true, 1, 0, false),
        (true, false, 1, 0, false),
        (true, true, 0, 1, false),
        (true, true, 1, 1, true),
    ] {
        let mut root = params("constrained root", true);
        root.is_ca = IsCa::Ca(BasicConstraints::Constrained(root_path_len));
        let root_key = KeyPair::generate().unwrap();
        let root_cert = root.self_signed(&root_key).unwrap();
        let mut ca = params("issuer", is_ca);
        ca.key_usages = vec![if key_cert_sign {
            rcgen::KeyUsagePurpose::KeyCertSign
        } else {
            rcgen::KeyUsagePurpose::DigitalSignature
        }];
        let ca_key = KeyPair::generate().unwrap();
        let ca_cert = ca
            .signed_by(&ca_key, &Issuer::from_params(&root, root_key))
            .unwrap();
        let leaf = params(STEM, false)
            .signed_by(&f.key, &Issuer::from_params(&ca, ca_key))
            .unwrap();
        let source = f.source(
            "constraints.pem",
            [leaf.pem(), ca_cert.pem(), root_cert.pem()].concat(),
        );
        let result = import(f.input(vec![source])).unwrap();
        assert_eq!(result.chain.len(), chain_len);
        assert_eq!(!result.warnings.contains(&"chain_incomplete"), complete);
    }
}

#[test]
fn reused_key_selects_the_latest_current_leaf() {
    let f = Fixture::new();
    let mut certs = Vec::new();
    for (start, end) in [
        (1990, 2000),
        (2001, 2090),
        (2002, 2090),
        (2003, 2080),
        (2100, 2200),
    ] {
        let mut leaf = params(STEM, false);
        leaf.not_before = rcgen::date_time_ymd(start, 1, 1);
        leaf.not_after = rcgen::date_time_ymd(end, 1, 1);
        certs.push(leaf.self_signed(&f.key).unwrap().pem());
    }
    let source = f.source("renewal.pem", certs.concat());
    let result = import(f.input(vec![source])).unwrap();
    assert_eq!(
        result.leaf.not_before,
        rcgen::date_time_ymd(2002, 1, 1).unix_timestamp()
    );
    assert_eq!(result.warnings, ["older_leaf_ignored"]);
}

#[test]
fn zip_budgets_are_shared_across_sources() {
    let f = Fixture::new();
    let large = vec![0; 1024 * 1024];
    let bytes = zip_bytes(&[entry("ignored.dat", &large)]);
    let entries = zip_bytes(&(0..51).map(|_| entry("empty/", b"")).collect::<Vec<_>>());
    let inflated = zip_bytes(
        &(0..5)
            .map(|_| ZipEntry {
                method: 8,
                ..entry("large.crt", &large)
            })
            .collect::<Vec<_>>(),
    );
    for (archive, count) in [(bytes, 5), (entries, 2), (inflated, 2)] {
        let source = f.source("budget.zip", archive);
        let leaf = f.source("issued.crt", f.leaf.pem());
        assert!(import(f.input(vec![leaf.clone(), source.clone()])).is_ok());
        let mut sources = vec![leaf];
        sources.extend(std::iter::repeat_n(source, count));
        assert_eq!(
            import(f.input(sources)).unwrap_err(),
            "CERT_IMPORT_ZIP_INVALID"
        );
    }
}

#[test]
fn ignored_names_and_list_are_bounded() {
    let f = Fixture::new();
    let name = format!("{}\tignored", "é".repeat(199));
    let archive = f.source("long.zip", zip_bytes(&[entry(&name, b"")]));
    let text = f.source("notes.txt", "not a certificate");
    let leaf = f.source("issued.crt", f.leaf.pem());
    let mut sources = vec![leaf, archive];
    sources.extend(std::iter::repeat_n(text, 202));
    let result = import(f.input(sources)).unwrap();
    assert_eq!(result.ignored.len(), 200);
    assert_eq!(
        result.ignored[0].name,
        format!("{}\\u{{0009}}", "é".repeat(199))
    );
    assert_eq!(serde_json::to_value(result).unwrap()["ignoredMore"], 3);
}

#[test]
fn write_folder_recheck_rejects_replaced_directory() {
    let f = Fixture::new();
    let dir = f.dir.path().join("target");
    fs::create_dir(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    assert!(check_folder(&dir).is_ok());
    fs::rename(&dir, dir.with_extension("old")).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.with_extension("old"), &dir).unwrap();
        assert!(check_folder(&dir).is_err());
        assert!(
            write_atomic_inner(
                &dir.join("issued.crt"),
                b"certificate",
                false,
                false,
                Some(&dir)
            )
            .is_err()
        );
        assert_eq!(fs::read_dir(dir.with_extension("old")).unwrap().count(), 0);
        fs::remove_file(&dir).unwrap();
    }
    fs::write(&dir, "").unwrap();
    assert!(check_folder(&dir).is_err());
}

#[test]
fn zip_falls_back_to_earlier_eocd_when_comment_contains_a_fake_one() {
    let f = Fixture::new();
    let leaf = f.leaf.pem();
    let mut bytes = zip_bytes(&[entry("issued.crt", leaf.as_bytes())]);
    bytes.truncate(bytes.len() - 7);
    let length_offset = bytes.len() - 2;
    bytes[length_offset..].copy_from_slice(&22u16.to_le_bytes());
    bytes.extend(b"PK\x05\x06");
    bytes.extend([0; 18]);
    let result = import(f.input(vec![f.source("comment.zip", bytes)])).unwrap();
    assert_eq!(
        result.leaf.certificate.sha256,
        inspect_chain([f.leaf.der().as_ref()], 0).unwrap()[0].sha256
    );
}

#[test]
fn zip_skips_all_encryption_flags() {
    let f = Fixture::new();
    let leaf = f.leaf.pem();
    let mut bytes = zip_bytes(&[
        ZipEntry {
            flags: 1 << 13,
            ..entry("masked.crt", b"secret")
        },
        ZipEntry {
            flags: 1 << 6,
            ..entry("strong.crt", b"secret")
        },
        ZipEntry {
            flags: 1,
            ..entry("encrypted.crt", b"secret")
        },
        entry("issued.crt", leaf.as_bytes()),
    ]);
    bytes[14..26].fill(0);
    bytes[30..40].copy_from_slice(b"0000000000");
    let result = import(f.input(vec![f.source("encrypted.zip", bytes)])).unwrap();
    assert_eq!(
        result
            .ignored
            .iter()
            .map(|item| item.reason)
            .collect::<Vec<_>>(),
        ["encrypted"; 3]
    );
}

#[test]
fn incomplete_chain_keeps_the_longest_path_without_repeating_certificates() {
    let f = Fixture::new();
    let a = params("issuer A", true);
    let b = params("issuer B", true);
    let a_key = KeyPair::generate().unwrap();
    let b_key = KeyPair::generate().unwrap();
    let missing = params("missing root", true);
    let missing = Issuer::from_params(&missing, KeyPair::generate().unwrap());
    let mut preferred = a.clone();
    preferred.not_after = rcgen::date_time_ymd(4097, 1, 1);
    let dead_end = preferred.signed_by(&a_key, &missing).unwrap();
    let b_cert = b
        .signed_by(&b_key, &Issuer::from_params(&a, &a_key))
        .unwrap();
    let a_cert = a
        .signed_by(&a_key, &Issuer::from_params(&b, &b_key))
        .unwrap();
    let leaf = params(STEM, false)
        .signed_by(&f.key, &Issuer::from_params(&a, &a_key))
        .unwrap();
    let source = f.source(
        "cycle.pem",
        [leaf.pem(), dead_end.pem(), a_cert.pem(), b_cert.pem()].concat(),
    );
    let result = import(f.input(vec![source])).unwrap();
    assert_eq!(result.chain.len(), 3);
    assert_eq!(
        result
            .chain
            .iter()
            .map(|cert| &cert.sha256)
            .collect::<HashSet<_>>()
            .len(),
        3
    );
    assert_eq!(result.warnings, ["chain_incomplete"]);
}

#[test]
fn chain_stops_after_ten_intermediates() {
    let f = Fixture::new();
    let root = params("root", true);
    let root_key = KeyPair::generate().unwrap();
    let mut pem = root.self_signed(&root_key).unwrap().pem();
    let mut issuer = Issuer::from_params(&root, root_key);
    let intermediates: Vec<_> = (0..11)
        .map(|index| params(&format!("issuer {index}"), true))
        .collect();
    for ca in &intermediates {
        let key = KeyPair::generate().unwrap();
        pem.push_str(&ca.signed_by(&key, &issuer).unwrap().pem());
        issuer = Issuer::from_params(ca, key);
    }
    pem.push_str(
        &params(STEM, false)
            .signed_by(&f.key, &issuer)
            .unwrap()
            .pem(),
    );
    let result = import(f.input(vec![f.source("deep.pem", pem)])).unwrap();
    assert_eq!(result.chain.len(), 10);
    assert_eq!(result.warnings, ["chain_incomplete"]);
}

#[test]
fn chain_search_is_bounded_in_a_cross_issued_mesh() {
    let f = Fixture::new();
    let mut params_x = params("X", true);
    let mut params_y = params("Y", true);
    let key_x = KeyPair::generate().unwrap();
    let key_y = KeyPair::generate().unwrap();
    let x = Issuer::new(params_x.clone(), &key_x);
    let y = Issuer::new(params_y.clone(), &key_y);
    let mut pem = params(STEM, false).signed_by(&f.key, &x).unwrap().pem();
    for year in 2050..2090 {
        params_x.not_after = rcgen::date_time_ymd(year, 1, 1);
        params_y.not_after = params_x.not_after;
        pem.push_str(&params_x.signed_by(&key_x, &y).unwrap().pem());
        pem.push_str(&params_y.signed_by(&key_y, &x).unwrap().pem());
    }
    let result = import(f.input(vec![f.source("mesh.pem", pem)])).unwrap();
    assert_eq!(result.chain.len(), MAX_CHAIN_DEPTH);
    assert_eq!(result.warnings, ["chain_incomplete"]);
}

#[test]
fn chain_falls_back_to_self_signed_root_if_cross_sign_is_unanchored() {
    let f = Fixture::new();
    let pem = [f.leaf.pem(), f.dv.pem(), f.cross.pem(), f.root_b.pem()].concat();
    let result = import(f.input(vec![f.source("fallback.pem", pem)])).unwrap();
    assert_eq!(result.chain.len(), 1);
    assert!(result.warnings.is_empty());
}

#[test]
fn warns_for_expired_and_future_leaf_and_chain_certificates() {
    let f = Fixture::new();
    let root = params("root", true);
    let root_key = KeyPair::generate().unwrap();
    let root_cert = root.self_signed(&root_key).unwrap();
    let root = Issuer::from_params(&root, root_key);
    for (start, end) in [(1990, 1991), (4090, 4091)] {
        let dates = |params: &mut CertificateParams| {
            params.not_before = rcgen::date_time_ymd(start, 1, 1);
            params.not_after = rcgen::date_time_ymd(end, 1, 1);
        };
        let mut ca = params("issuer", true);
        dates(&mut ca);
        let ca_key = KeyPair::generate().unwrap();
        let ca_cert = ca.signed_by(&ca_key, &root).unwrap();
        let ca = Issuer::from_params(&ca, ca_key);
        let mut leaf = params(STEM, false);
        dates(&mut leaf);
        let leaf = leaf.signed_by(&f.key, &ca).unwrap();
        let pem = [leaf.pem(), ca_cert.pem(), root_cert.pem()].concat();
        let result = import(f.input(vec![f.source("dates.pem", pem)])).unwrap();
        assert_eq!(result.warnings, ["leaf_not_current", "chain_expired"]);
    }
}

#[test]
fn additional_certificate_names_are_allowed() {
    let f = Fixture::new();
    let mut input = f.input(vec![f.source("issued.p7b", f.cms())]);
    input.expected_names = Some(vec![" EXAMPLE.TEST. ".into()]);
    assert!(import(input).unwrap().warnings.is_empty());
}

#[test]
fn scans_pkcs7_pem_alongside_certificates_and_vendor_text() {
    let f = Fixture::new();
    let cms = pem::encode_string("PKCS7", pkcs8::LineEnding::CRLF, &f.cms()).unwrap();
    for (contents, duplicates) in [
        (format!("Vendor instructions\r\n{cms}Vendor footer\r\n"), 0),
        (
            format!("{}{cms}Vendor footer\r\n{}", f.leaf.pem(), f.dv.pem()),
            2,
        ),
    ] {
        let result = import(f.input(vec![f.source("mixed.txt", contents)])).unwrap();
        f.assert_chain(&result);
        assert_eq!(result.duplicates, duplicates);
    }
}

#[test]
fn zip_accepts_unsigned_descriptor_and_empty_deflate() {
    let f = Fixture::new();
    let pem = f.leaf.pem();
    let archive = zip_bytes(&[
        ZipEntry {
            method: 8,
            flags: 8,
            unsigned_descriptor: true,
            ..entry("issued.crt", pem.as_bytes())
        },
        ZipEntry {
            method: 8,
            ..entry("empty.crt", b"")
        },
    ]);
    let result = import(f.input(vec![f.source("stream.zip", archive)])).unwrap();
    assert_eq!(result.ignored.len(), 1);
    assert_eq!(result.ignored[0].name, "empty.crt");
    assert_eq!(result.ignored[0].reason, "not_certificate");
}

#[test]
fn zip_rejects_reused_local_header_mismatches_and_zip64_locator() {
    let f = Fixture::new();
    let pem = f.leaf.pem();
    let issued = "issued.crt";
    let archive = zip_bytes(&[entry(issued, pem.as_bytes())]);
    let local_len = 30 + issued.len() + pem.len();

    let mut reused = zip_bytes(&[entry(issued, pem.as_bytes()), entry(issued, pem.as_bytes())]);
    let second_offset = 2 * local_len + 46 + issued.len() + 42;
    reused[second_offset..second_offset + 4].fill(0);

    let mut wrong_name = archive.clone();
    wrong_name[local_len + 46] = b'X';
    let mut wrong_method = archive.clone();
    wrong_method[local_len + 10] = 8;

    // Store the locator in the central entry comment so the directory bounds are valid.
    let mut zip64 = archive;
    let end = zip64.len() - 29;
    let locator = [b"PK\x06\x07".as_slice(), &[0; 16]].concat();
    zip64[local_len + 32..local_len + 34].copy_from_slice(&20u16.to_le_bytes());
    zip64[end + 12..end + 16].copy_from_slice(&(46 + issued.len() as u32 + 20).to_le_bytes());
    zip64.splice(end..end, locator);

    for (name, bytes) in [
        ("reused.zip", reused),
        ("name.zip", wrong_name),
        ("method.zip", wrong_method),
        ("zip64.zip", zip64),
    ] {
        assert_eq!(
            import(f.input(vec![f.source(name, bytes)])).unwrap_err(),
            "CERT_IMPORT_ZIP_INVALID",
            "{name}"
        );
    }
}

fn record_folder(fixture: &Fixture, mode: &str) -> PathBuf {
    let folder = fixture.dir.path().join("renewal");
    fs::create_dir(&folder).unwrap();
    let csr = format!("{STEM}.csr");
    fs::rename(fixture.dir.path().join(&csr), folder.join(csr)).unwrap();
    let record = serde_json::json!({
        "version": 1,
        "mode": mode,
        "createdAt": 0,
        "serverId": "server",
        "serverName": "Server",
        "certificatePath": "/etc/ssl/example.crt",
        "previousFingerprintSha256": "ab".repeat(32),
        "layout": "none",
        "remote": { "previousFiles": {} },
        "names": [STEM]
    });
    fs::write(
        folder.join(super::super::renewal_record::FILE_NAME),
        record.to_string(),
    )
    .unwrap();
    folder
}

#[test]
fn install_material_splits_imported_leaf_and_intermediates() {
    let fixture = Fixture::new();
    let folder = record_folder(&fixture, "server");
    let mut input = fixture.input(
        fixture
            .delivery()
            .map(|(name, pem)| fixture.source(name, pem))
            .to_vec(),
    );
    input.folder = folder.to_str().unwrap().into();
    input.write = true;
    import(input).unwrap();

    let material = install_material(fixture.dir.path().to_str().unwrap(), &folder).unwrap();
    let canonical = |cert: &Certificate| certificate_pem(cert.der().as_ref()).unwrap();
    assert_eq!(
        serde_json::to_value(material).unwrap(),
        serde_json::json!({
            "certificatePem": canonical(&fixture.leaf),
            "chainPem": canonical(&fixture.dv) + &canonical(&fixture.cross),
            "certificateFile": format!("{STEM}.crt"),
        })
    );
}

#[test]
fn install_material_leaf_only_has_no_chain() {
    let fixture = Fixture::new();
    let folder = record_folder(&fixture, "server");
    fs::write(folder.join(format!("{STEM}.crt")), fixture.leaf.pem()).unwrap();
    let material = install_material(fixture.dir.path().to_str().unwrap(), &folder).unwrap();
    assert_eq!(
        material.certificate_pem,
        certificate_pem(fixture.leaf.der().as_ref()).unwrap()
    );
    assert_eq!(material.chain_pem, None);
}

#[test]
fn install_material_uses_the_key_filename_without_reading_the_key() {
    let fixture = Fixture::new();
    let folder = record_folder(&fixture, "server");
    fs::remove_file(folder.join(format!("{STEM}.csr"))).unwrap();
    fs::write(folder.join("request.v2.KEY"), "unreadable as a key").unwrap();
    fs::write(folder.join("request.v2.crt"), fixture.leaf.pem()).unwrap();
    let material = install_material(fixture.dir.path().to_str().unwrap(), &folder).unwrap();
    assert_eq!(material.certificate_file, "request.v2.crt");
}

#[test]
fn install_material_refuses_local_records() {
    let fixture = Fixture::new();
    let folder = record_folder(&fixture, "local");
    fs::write(folder.join(format!("{STEM}.crt")), fixture.leaf.pem()).unwrap();
    assert_eq!(
        install_material(fixture.dir.path().to_str().unwrap(), &folder).unwrap_err(),
        MATERIAL_NOT_SERVER
    );
}

#[test]
fn install_material_refuses_private_key_blocks() {
    let fixture = Fixture::new();
    let folder = record_folder(&fixture, "server");
    fs::write(
        folder.join(format!("{STEM}.crt")),
        fixture.leaf.pem() + &fixture.key.serialize_pem(),
    )
    .unwrap();
    assert_eq!(
        install_material(fixture.dir.path().to_str().unwrap(), &folder).unwrap_err(),
        MATERIAL_INVALID
    );
}

#[test]
fn install_material_requires_the_import_filename_and_an_unambiguous_request() {
    let fixture = Fixture::new();
    let folder = record_folder(&fixture, "server");
    let base = fixture.dir.path().to_str().unwrap();
    fs::write(folder.join("unrelated.crt"), fixture.leaf.pem()).unwrap();
    assert_eq!(
        install_material(base, &folder).unwrap_err(),
        MATERIAL_MISSING
    );

    fs::write(folder.join(format!("{STEM}.crt")), fixture.leaf.pem()).unwrap();
    fs::write(folder.join("other.CSR"), "").unwrap();
    assert_eq!(
        install_material(base, &folder).unwrap_err(),
        MATERIAL_MISSING
    );
}

#[cfg(unix)]
#[test]
fn install_material_refuses_symlinked_certificates() {
    let fixture = Fixture::new();
    let folder = record_folder(&fixture, "server");
    let leaf = fixture.source("leaf.pem", fixture.leaf.pem());
    std::os::unix::fs::symlink(leaf, folder.join(format!("{STEM}.crt"))).unwrap();
    assert_eq!(
        install_material(fixture.dir.path().to_str().unwrap(), &folder).unwrap_err(),
        MATERIAL_INVALID
    );
}

#[test]
fn install_material_refuses_folders_outside_the_store() {
    let fixture = Fixture::new();
    let folder = record_folder(&fixture, "server");
    fs::write(folder.join(format!("{STEM}.crt")), fixture.leaf.pem()).unwrap();
    let base = tempfile::tempdir().unwrap();
    let error = install_material(base.path().to_str().unwrap(), &folder).unwrap_err();
    assert_eq!(error, String::from(invalid("folder")));
}
