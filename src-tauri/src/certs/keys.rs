use super::{FAILED, INVALID_INPUT, file_error, file_too_large, write_atomic};
use crate::{keygen::OsRandom, ui_error::ui_code};
use ed25519_dalek::SigningKey;
use p256::elliptic_curve::Generate;
use pkcs8::{
    DecodePrivateKey, EncodePrivateKey, EncodePublicKey, EncryptedPrivateKeyInfoRef, LineEnding,
    PrivateKeyInfoRef, SecretDocument,
    der::{Decode, pem},
    pkcs5::pbes2::{self, Kdf},
};
use rsa::{
    PrivateKey,
    pkcs1::DecodeRsaPrivateKey,
    sha2::{Digest, Sha256},
    traits::PublicKeyParts,
};
use russh::keys::ssh_key::rand_core::{TryRng, UnwrapErr};
use serde::Serialize;
use std::{fs::File, io::Read, path::Path};
use zeroize::Zeroizing;

const UNSUPPORTED: &str = ui_code("CERT_KEY_UNSUPPORTED");
const REQUIRED: &str = ui_code("CERT_KEY_PASSPHRASE_REQUIRED");
const WRONG: &str = ui_code("CERT_KEY_PASSPHRASE_WRONG");
const LEGACY: &str = ui_code("CERT_KEY_LEGACY_ENCRYPTED");
const TOO_WEAK: &str = ui_code("CERT_KEY_TOO_WEAK");
const RSA_UNSUPPORTED: &str = ui_code("CERT_KEY_RSA_UNSUPPORTED");
const MAX_FILE_SIZE: u64 = 1024 * 1024;

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Rsa,
    P256,
    P384,
    Ed25519,
}

#[derive(Clone)]
pub(super) struct StoredKey {
    pub(super) der: Zeroizing<Vec<u8>>,
    pub(super) kind: Kind,
}

#[derive(Serialize)]
pub struct KeyInfo {
    algorithm: &'static str,
    bits: u32,
    encrypted: bool,
    public_key_pem: String,
    spki_sha256: String,
}

fn describe(
    key: &impl EncodePrivateKey,
    public: &impl EncodePublicKey,
    kind: Kind,
    bits: u32,
) -> Result<(StoredKey, KeyInfo), String> {
    let der = key.to_pkcs8_der().map_err(|_| FAILED)?;
    let spki = public.to_public_key_der().map_err(|_| FAILED)?;
    let algorithm = match kind {
        Kind::Rsa => "RSA",
        Kind::P256 => "ECDSA P-256",
        Kind::P384 => "ECDSA P-384",
        Kind::Ed25519 => "Ed25519",
    };
    Ok((
        StoredKey {
            der: der.to_bytes(),
            kind,
        },
        KeyInfo {
            algorithm,
            bits,
            encrypted: false,
            public_key_pem: spki
                .to_pem("PUBLIC KEY", LineEnding::LF)
                .map_err(|_| FAILED)?,
            spki_sha256: Sha256::digest(spki.as_bytes())
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<Vec<_>>()
                .join(":"),
        },
    ))
}

fn describe_rsa(key: PrivateKey) -> Result<(StoredKey, KeyInfo), String> {
    let bits = key.n().bit_width_vartime();
    if bits < 2048 {
        return Err(TOO_WEAK.into());
    }
    describe(&key, &key.to_public_key(), Kind::Rsa, bits)
}

pub(super) fn generate(kind: &str, bits: Option<u32>) -> Result<(StoredKey, KeyInfo), String> {
    let mut rng = UnwrapErr(OsRandom);
    match kind {
        "rsa" => {
            let bits = bits.unwrap_or(3072);
            if !matches!(bits, 2048 | 3072 | 4096) {
                return Err(INVALID_INPUT.into());
            }
            describe_rsa(PrivateKey::new(&mut OsRandom, bits as usize).map_err(|_| FAILED)?)
        }
        "ecdsa-p256" => {
            let key = p256::SecretKey::try_generate_from_rng(&mut OsRandom).map_err(|_| FAILED)?;
            describe(&key, &key.public_key(), Kind::P256, 256)
        }
        "ecdsa-p384" => {
            let key = p384::SecretKey::try_generate_from_rng(&mut OsRandom).map_err(|_| FAILED)?;
            describe(&key, &key.public_key(), Kind::P384, 384)
        }
        "ed25519" => {
            let key = SigningKey::generate(&mut rng);
            describe(&key, &key.verifying_key(), Kind::Ed25519, 256)
        }
        _ => Err(INVALID_INPUT.into()),
    }
}

fn check_rsa_size(der: &[u8]) -> Result<(), String> {
    let encoded = rsa::pkcs1::RsaPrivateKeyRef::from_der(der).map_err(|_| UNSUPPORTED)?;
    let modulus = encoded.modulus.as_bytes();
    if modulus.len() < 256 || (modulus.len() == 256 && modulus[0] < 0x80) {
        return Err(TOO_WEAK.into());
    }
    let exponent = encoded.public_exponent.as_bytes();
    if modulus.len() > 512
        || exponent.len() < 3
        || (exponent.len() == 3 && exponent < [1, 0, 1].as_slice())
    {
        return Err(RSA_UNSUPPORTED.into());
    }
    Ok(())
}

fn pkcs1(der: &[u8]) -> Result<(StoredKey, KeyInfo), String> {
    check_rsa_size(der)?;
    describe_rsa(PrivateKey::from_pkcs1_der(der).map_err(|_| UNSUPPORTED)?)
}

fn pkcs8(der: &[u8]) -> Result<(StoredKey, KeyInfo), String> {
    let info = PrivateKeyInfoRef::from_der(der).map_err(|_| UNSUPPORTED)?;
    if info.algorithm.oid == rsa::pkcs1::ALGORITHM_OID {
        check_rsa_size(info.private_key.as_bytes())?;
        describe_rsa(PrivateKey::from_pkcs8_der(der).map_err(|_| UNSUPPORTED)?)
    } else if let Ok(key) = p256::SecretKey::from_pkcs8_der(der) {
        describe(&key, &key.public_key(), Kind::P256, 256)
    } else if let Ok(key) = p384::SecretKey::from_pkcs8_der(der) {
        describe(&key, &key.public_key(), Kind::P384, 384)
    } else if let Ok(key) = SigningKey::from_pkcs8_der(der) {
        describe(&key, &key.verifying_key(), Kind::Ed25519, 256)
    } else {
        Err(UNSUPPORTED.into())
    }
}

fn sec1(der: &[u8]) -> Result<(StoredKey, KeyInfo), String> {
    let encoded = sec1::EcPrivateKey::from_der(der).map_err(|_| UNSUPPORTED)?;
    // With no named curve, RFC 5915's fixed-width scalar selects the supported curve.
    match encoded.private_key.len() {
        32 => {
            let key = p256::SecretKey::try_from(encoded).map_err(|_| UNSUPPORTED)?;
            describe(&key, &key.public_key(), Kind::P256, 256)
        }
        48 => {
            let key = p384::SecretKey::try_from(encoded).map_err(|_| UNSUPPORTED)?;
            describe(&key, &key.public_key(), Kind::P384, 384)
        }
        _ => Err(UNSUPPORTED.into()),
    }
}

fn decrypt(
    encrypted: EncryptedPrivateKeyInfoRef<'_>,
    passphrase: Option<&str>,
) -> Result<(StoredKey, KeyInfo), String> {
    let params = encrypted.encryption_algorithm.pbes2().ok_or(LEGACY)?;
    check_kdf(params)?;
    let passphrase = passphrase.filter(|text| !text.is_empty()).ok_or(REQUIRED)?;
    let mut buffer = Zeroizing::new(encrypted.encrypted_data.as_ref().to_vec());
    let der = params
        .decrypt_in_place(passphrase, &mut buffer)
        .map_err(|error| match error {
            pkcs8::pkcs5::Error::DecryptFailed => WRONG,
            _ => UNSUPPORTED,
        })?;
    // CBC can produce valid padding even under an incorrect passphrase.
    PrivateKeyInfoRef::from_der(der).map_err(|_| WRONG)?;
    let (key, mut info) = pkcs8(der)?;
    info.encrypted = true;
    Ok((key, info))
}

fn check_kdf(params: &pbes2::Parameters) -> Result<(), String> {
    let allowed = match &params.kdf {
        Kdf::Pbkdf2(params) => params.iteration_count <= 10_000_000,
        Kdf::Scrypt(params) => {
            params.cost_parameter.is_power_of_two()
                && params.cost_parameter <= 1 << 20
                && params.block_size <= 32
                && params.parallelization <= 16
                && params.cost_parameter * u64::from(params.block_size) * 128 <= 1 << 30
        }
        _ => false,
    };
    if allowed {
        Ok(())
    } else {
        Err(UNSUPPORTED.into())
    }
}

fn decode(bytes: &[u8], passphrase: Option<&str>) -> Result<(StoredKey, KeyInfo), String> {
    if let Ok(pem) = std::str::from_utf8(bytes)
        && let Some(start) = pem.find("-----BEGIN ")
    {
        let mut blocks = &pem[start..];
        while !blocks.is_empty() {
            let prefix = "-----BEGIN ";
            let end = blocks[prefix.len()..]
                .find(prefix)
                .map_or(blocks.len(), |offset| offset + prefix.len());
            let (block, rest) = blocks.split_at(end);
            blocks = rest;
            let label = block
                .lines()
                .next()
                .and_then(|line| line.strip_prefix(prefix)?.strip_suffix("-----"))
                .ok_or(UNSUPPORTED)?;
            if matches!(
                label,
                "EC PARAMETERS"
                    | "CERTIFICATE"
                    | "TRUSTED CERTIFICATE"
                    | "CERTIFICATE REQUEST"
                    | "NEW CERTIFICATE REQUEST"
                    | "PUBLIC KEY"
            ) {
                continue;
            }
            if !matches!(
                label,
                "PRIVATE KEY" | "ENCRYPTED PRIVATE KEY" | "RSA PRIVATE KEY" | "EC PRIVATE KEY"
            ) {
                if label.ends_with("PRIVATE KEY") {
                    return Err(UNSUPPORTED.into());
                }
                continue;
            }
            let end = format!("-----END {label}-----");
            let mut end_offset = 0;
            let mut found_end = false;
            for line in block.split_inclusive('\n') {
                end_offset += line.len();
                let line = line.trim_end_matches(['\r', '\n']);
                if line == end {
                    found_end = true;
                    break;
                }
                if line.split_once(':').is_some_and(|(header, value)| {
                    header.eq_ignore_ascii_case("Proc-Type")
                        && value.trim().eq_ignore_ascii_case("4,ENCRYPTED")
                }) {
                    return Err(LEGACY.into());
                }
            }
            if !found_end {
                return Err(UNSUPPORTED.into());
            }
            let block = block[..end_offset].trim_end_matches(['\r', '\n']);
            let (_, der) = SecretDocument::from_pem(block).map_err(|_| UNSUPPORTED)?;
            let der = der.as_bytes();
            return match label {
                "PRIVATE KEY" => pkcs8(der),
                "ENCRYPTED PRIVATE KEY" => decrypt(
                    EncryptedPrivateKeyInfoRef::from_der(der).map_err(|_| UNSUPPORTED)?,
                    passphrase,
                ),
                "RSA PRIVATE KEY" => pkcs1(der),
                "EC PRIVATE KEY" => sec1(der),
                _ => Err(UNSUPPORTED.into()),
            };
        }
        return Err(UNSUPPORTED.into());
    }

    if PrivateKeyInfoRef::from_der(bytes).is_ok() {
        pkcs8(bytes)
    } else if let Ok(encrypted) = EncryptedPrivateKeyInfoRef::from_der(bytes) {
        decrypt(encrypted, passphrase)
    } else if rsa::pkcs1::RsaPrivateKeyRef::from_der(bytes).is_ok() {
        pkcs1(bytes)
    } else {
        sec1(bytes)
    }
}

pub(super) fn load(path: &Path, passphrase: Option<&str>) -> Result<(StoredKey, KeyInfo), String> {
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(file_error)?;
    let meta = file.metadata().map_err(file_error)?;
    if !meta.is_file() {
        return Err(UNSUPPORTED.into());
    }
    if meta.len() > MAX_FILE_SIZE {
        return Err(file_too_large("1 MiB"));
    }
    // Allocate once so growing the buffer cannot leave copies of the key on the heap.
    let mut bytes = Zeroizing::new(Vec::with_capacity(MAX_FILE_SIZE as usize + 1));
    (&file)
        .take(MAX_FILE_SIZE + 1)
        .read_to_end(&mut bytes)
        .map_err(file_error)?;
    if bytes.len() as u64 > MAX_FILE_SIZE {
        return Err(file_too_large("1 MiB"));
    }
    decode(&bytes, passphrase)
}

pub(super) fn save(
    key: &StoredKey,
    path: &Path,
    passphrase: Option<&str>,
    overwrite: bool,
) -> Result<(), String> {
    let pem = if let Some(passphrase) = passphrase {
        if passphrase.is_empty() {
            return Err(INVALID_INPUT.into());
        }
        let mut salt = [0; 16];
        let mut iv = [0; 16];
        OsRandom.try_fill_bytes(&mut salt).map_err(|_| FAILED)?;
        OsRandom.try_fill_bytes(&mut iv).map_err(|_| FAILED)?;
        let params = pbes2::Parameters::generate_pbkdf2_sha256_aes256cbc(600_000, &salt, iv)
            .map_err(|_| FAILED)?;
        PrivateKeyInfoRef::from_der(&key.der)
            .map_err(|_| FAILED)?
            .encrypt_with_params(params, passphrase)
            .map_err(|_| FAILED)?
            .to_pem("ENCRYPTED PRIVATE KEY", LineEnding::LF)
            .map_err(|_| FAILED)?
    } else {
        let label = "PRIVATE KEY";
        let size = pem::encoded_len(label, LineEnding::LF, &key.der).map_err(|_| FAILED)?;
        let mut buffer = Zeroizing::new(vec![0; size]);
        let encoded =
            pem::encode(label, LineEnding::LF, &key.der, &mut buffer).map_err(|_| FAILED)?;
        return write_atomic(path, encoded.as_bytes(), true, overwrite);
    };
    write_atomic(path, pem.as_bytes(), true, overwrite)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use pkcs8::{
        der::{
            Document, Encode,
            asn1::{OctetStringRef, UintRef},
        },
        pkcs5::{EncryptionScheme, pbes1},
    };
    use rsa::pkcs1::EncodeRsaPrivateKey;
    use std::fs;

    #[test]
    fn pkcs8_round_trips() {
        let dir = tempfile::tempdir_in(std::env::temp_dir()).unwrap();
        let path = dir.path().join("key.pem");
        let (key, info) = generate("ed25519", None).unwrap();

        assert!(!info.encrypted);
        save(&key, &path, None, false).unwrap();
        let plain = Zeroizing::new(fs::read_to_string(&path).unwrap());
        assert!(plain.starts_with("-----BEGIN PRIVATE KEY-----\n"));
        assert!(!plain.contains('\r'));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let (loaded, meta) = load(&path, None).unwrap();
        assert!(*loaded.der == *key.der);
        assert!(!meta.encrypted);
        assert_eq!(meta.spki_sha256, info.spki_sha256);
        let (label, spki) = Document::from_pem(&meta.public_key_pem).unwrap();
        assert_eq!(label, "PUBLIC KEY");
        assert_eq!(meta.spki_sha256.split(':').count(), 32);
        assert_eq!(Sha256::digest(spki.as_bytes()).len(), 32);

        fs::write(&path, &*key.der).unwrap();
        assert!(*load(&path, None).unwrap().0.der == *key.der);
        save(&key, &path, Some("passphrase"), true).unwrap();
        let encrypted = fs::read_to_string(&path).unwrap();
        let (label, der) = Document::from_pem(&encrypted).unwrap();
        assert_eq!(label, "ENCRYPTED PRIVATE KEY");
        let encrypted = EncryptedPrivateKeyInfoRef::from_der(der.as_bytes()).unwrap();
        let params = encrypted.encryption_algorithm.pbes2().unwrap();
        let Kdf::Pbkdf2(kdf) = &params.kdf else {
            panic!("expected PBKDF2")
        };
        assert_eq!(kdf.iteration_count, 600_000);
        assert_eq!(kdf.prf, pbes2::Pbkdf2Prf::HmacWithSha256);
        assert_eq!(kdf.salt.as_ref().len(), 16);
        assert!(matches!(
            params.encryption,
            pbes2::EncryptionScheme::Aes256Cbc { .. }
        ));
        for _ in 0..2 {
            assert_eq!(load(&path, None).err().unwrap(), REQUIRED);
            assert_eq!(load(&path, Some("wrong")).err().unwrap(), WRONG);
            let (loaded, info) = load(&path, Some("passphrase")).unwrap();
            assert!(*loaded.der == *key.der);
            assert!(info.encrypted);
            fs::write(&path, der.as_bytes()).unwrap();
        }
    }

    #[test]
    fn rejects_empty_save_passphrase_and_requires_nonempty_load_passphrase() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("key.pem");
        let (key, _) = generate("ed25519", None).unwrap();
        assert_eq!(
            save(&key, &path, Some(""), false).unwrap_err(),
            INVALID_INPUT
        );
        assert!(!path.exists());
        save(&key, &path, Some("passphrase"), false).unwrap();
        assert_eq!(load(&path, Some("")).err().unwrap(), REQUIRED);
    }

    fn encrypted_fixture(encryption_algorithm: EncryptionScheme) -> Vec<u8> {
        EncryptedPrivateKeyInfoRef {
            encryption_algorithm,
            encrypted_data: OctetStringRef::new(&[0; 16]).unwrap(),
        }
        .to_der()
        .unwrap()
    }

    fn scrypt_params(n: u64, r: u16, p: u16) -> pbes2::Parameters {
        pbes2::Parameters {
            kdf: Kdf::Scrypt(pbes2::ScryptParams {
                salt: [0; 16].as_slice().try_into().unwrap(),
                cost_parameter: n,
                block_size: r,
                parallelization: p,
                key_length: None,
            }),
            encryption: pbes2::EncryptionScheme::Aes256Cbc { iv: [0; 16] },
        }
    }

    #[test]
    fn rejects_expensive_kdfs_before_decrypting() {
        let pbkdf2 =
            pbes2::Parameters::generate_pbkdf2_sha256_aes256cbc(10_000_001, &[0; 16], [0; 16])
                .unwrap();
        for params in [
            pbkdf2,
            scrypt_params(0, 1, 1),
            scrypt_params(1 << 21, 1, 1),
            scrypt_params(16, 33, 1),
            scrypt_params(16, 1, 17),
            scrypt_params(1 << 20, 9, 1),
        ] {
            let der = encrypted_fixture(EncryptionScheme::Pbes2(params));
            assert_eq!(decode(&der, None).err().unwrap(), UNSUPPORTED);
        }
    }

    #[test]
    fn loads_scrypt_and_rejects_pbes1() {
        let (key, _) = generate("ed25519", None).unwrap();
        let encrypted = PrivateKeyInfoRef::from_der(&key.der)
            .unwrap()
            .encrypt_with_params(scrypt_params(16, 1, 1), "passphrase")
            .unwrap();
        let (loaded, info) = decode(encrypted.as_bytes(), Some("passphrase")).unwrap();
        assert!(*loaded.der == *key.der);
        assert!(info.encrypted);
        let legacy = encrypted_fixture(EncryptionScheme::Pbes1(pbes1::Algorithm {
            encryption: pbes1::EncryptionScheme::PbeWithSha1AndDesCbc,
            parameters: pbes1::Parameters {
                salt: [0; 8],
                iteration_count: 100,
            },
        }));
        assert_eq!(decode(&legacy, Some("passphrase")).err().unwrap(), LEGACY);
    }

    #[test]
    fn rejects_large_rsa_modulus_and_small_exponent_before_rsa_parsing() {
        for (modulus, exponent) in [(vec![0x80; 256], &[3][..]), (vec![1; 513], &[1, 0, 1][..])] {
            let placeholder = UintRef::new(&[1]).unwrap();
            let der = rsa::pkcs1::RsaPrivateKeyRef {
                modulus: UintRef::new(&modulus).unwrap(),
                public_exponent: UintRef::new(exponent).unwrap(),
                private_exponent: placeholder,
                prime1: placeholder,
                prime2: placeholder,
                exponent1: placeholder,
                exponent2: placeholder,
                coefficient: placeholder,
                other_prime_infos: None,
            }
            .to_der()
            .unwrap();
            assert_eq!(decode(&der, None).err().unwrap(), RSA_UNSUPPORTED);
        }
    }

    #[test]
    fn loads_first_private_key_from_pem_bundles() {
        let (key, _) = generate("ecdsa-p256", None).unwrap();
        let sec1 = p256::SecretKey::from_pkcs8_der(&key.der)
            .unwrap()
            .to_sec1_der()
            .unwrap();
        let sec1_pem = SecretDocument::try_from(sec1.as_slice())
            .unwrap()
            .to_pem("EC PRIVATE KEY", LineEnding::LF)
            .unwrap();
        let pkcs8_pem = SecretDocument::try_from(key.der.as_slice())
            .unwrap()
            .to_pem("PRIVATE KEY", LineEnding::LF)
            .unwrap();
        let sec1_pem = sec1_pem.as_str();
        let pkcs8_pem = pkcs8_pem.as_str();
        let cert_key = rcgen::KeyPair::generate().unwrap();
        let certificate = rcgen::CertificateParams::default()
            .self_signed(&cert_key)
            .unwrap();
        for bundle in [
            format!("-----BEGIN EC PARAMETERS-----\nBggqhkjOPQMBBw==\n-----END EC PARAMETERS-----\n{sec1_pem}"),
            format!("Bag Attributes\n    friendlyName: test\n{pkcs8_pem}"),
            format!("{}{pkcs8_pem}-----BEGIN OPENSSH PRIVATE KEY-----\n-----END OPENSSH PRIVATE KEY-----\n", certificate.pem()),
            format!("-----BEGIN PUBLIC KEY-----\nProc-Type: 4,ENCRYPTED\n-----END PUBLIC KEY-----\n{pkcs8_pem}"),
        ].map(Zeroizing::new) {
            assert!(*decode(bundle.as_bytes(), None).unwrap().0.der == *key.der);
        }
    }

    #[test]
    fn rejects_sec1_keys_on_unsupported_curves() {
        let mut scalar = [0; 32];
        scalar[31] = 1;
        let der = sec1::EcPrivateKey {
            private_key: &scalar,
            parameters: Some(sec1::EcParameters::NamedCurve(
                pkcs8::ObjectIdentifier::new_unwrap("1.3.132.0.10"),
            )),
            public_key: None,
        }
        .to_der()
        .unwrap();
        assert_eq!(decode(&der, None).err().unwrap(), UNSUPPORTED);
    }

    pub(in crate::certs) fn check_rsa_fixture(key: &StoredKey) {
        let rsa = PrivateKey::from_pkcs8_der(&key.der).unwrap();
        let der = rsa.to_pkcs1_der().unwrap();
        let pem = der.to_pem("RSA PRIVATE KEY", LineEnding::LF).unwrap();
        for bytes in [der.as_bytes(), pem.as_bytes()] {
            let (loaded, info) = decode(bytes, None).unwrap();
            assert!(*loaded.der == *key.der);
            assert_eq!(info.bits, 2048);
        }
    }

    #[test]
    fn sec1_fixtures() {
        let (p256, _) = generate("ecdsa-p256", None).unwrap();
        let (p384, _) = generate("ecdsa-p384", None).unwrap();
        let p256_der = p256::SecretKey::from_pkcs8_der(&p256.der)
            .unwrap()
            .to_sec1_der()
            .unwrap();
        let p384_der = p384::SecretKey::from_pkcs8_der(&p384.der)
            .unwrap()
            .to_sec1_der()
            .unwrap();
        for (original, der) in [(p256, p256_der), (p384, p384_der)] {
            let secret = SecretDocument::try_from(der.as_slice()).unwrap();
            let pem = secret.to_pem("EC PRIVATE KEY", LineEnding::LF).unwrap();
            for bytes in [der.as_slice(), pem.as_bytes()] {
                assert!(*decode(bytes, None).unwrap().0.der == *original.der);
            }
        }
    }

    #[test]
    fn rejects_legacy_openssh_weak_and_oversized_keys() {
        assert_eq!(
            decode(b"-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\n-----END RSA PRIVATE KEY-----\n", None).err().unwrap(),
            LEGACY
        );
        assert_eq!(
            decode(
                b"-----BEGIN OPENSSH PRIVATE KEY-----\n-----END OPENSSH PRIVATE KEY-----\n",
                None
            )
            .err()
            .unwrap(),
            UNSUPPORTED
        );
        let key = PrivateKey::new(&mut OsRandom, 1024).unwrap();
        let der = key.to_pkcs8_der().unwrap();
        assert_eq!(decode(der.as_bytes(), None).err().unwrap(), TOO_WEAK);

        let dir = tempfile::tempdir_in(std::env::temp_dir()).unwrap();
        let path = dir.path().join("large");
        File::create(&path)
            .unwrap()
            .set_len(MAX_FILE_SIZE + 1)
            .unwrap();
        assert_eq!(load(&path, None).err().unwrap(), file_too_large("1 MiB"));
    }

    #[test]
    fn overwrite_requires_consent() {
        let dir = tempfile::tempdir_in(std::env::temp_dir()).unwrap();
        let path = dir.path().join("key.pem");
        fs::write(&path, b"old").unwrap();
        let (key, _) = generate("ed25519", None).unwrap();
        let error = save(&key, &path, None, false).unwrap_err();
        assert_eq!(
            error,
            r#"EXISTS: {"args":{"name":"key.pem"},"detail":"AlreadyExists"}"#
        );
        assert_eq!(fs::read(&path).unwrap(), b"old");
    }
}
