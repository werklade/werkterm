use super::{FAILED, INVALID_INPUT, write_atomic};
use crate::{keygen::OsRandom, ui_error::ui_code};
use ed25519_dalek::SigningKey;
use p256::elliptic_curve::Generate;
use pkcs8::{
    DecodePrivateKey, EncodePrivateKey, EncodePublicKey, EncryptedPrivateKeyInfoRef, LineEnding,
    PrivateKeyInfoRef, SecretDocument,
    der::{Decode, pem},
};
use rsa::{
    PrivateKey,
    pkcs1::DecodeRsaPrivateKey,
    sha2::{Digest, Sha256},
    traits::PublicKeyParts,
};
use russh::keys::ssh_key::rand_core::UnwrapErr;
use serde::Serialize;
use std::{fs::File, io::Read, path::Path};
use zeroize::Zeroizing;

const UNSUPPORTED: &str = ui_code("CERT_KEY_UNSUPPORTED");
const TOO_LARGE: &str = ui_code("CERT_FILE_TOO_LARGE");
const REQUIRED: &str = ui_code("CERT_KEY_PASSPHRASE_REQUIRED");
const WRONG: &str = ui_code("CERT_KEY_PASSPHRASE_WRONG");
const LEGACY: &str = ui_code("CERT_KEY_LEGACY_ENCRYPTED");
const TOO_WEAK: &str = ui_code("CERT_KEY_TOO_WEAK");
const MAX_FILE_SIZE: u64 = 1024 * 1024;

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Rsa,
    P256,
    P384,
    Ed25519,
}

pub(super) struct StoredKey {
    pub(super) der: Zeroizing<Vec<u8>>,
    pub(super) kind: Kind,
}

#[derive(Serialize)]
pub struct KeyInfo {
    algorithm: &'static str,
    bits: u32,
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
    let params = encrypted.encryption_algorithm.pbes2().ok_or(UNSUPPORTED)?;
    let passphrase = passphrase.ok_or(REQUIRED)?;
    let mut buffer = Zeroizing::new(encrypted.encrypted_data.as_ref().to_vec());
    let der = params
        .decrypt_in_place(passphrase, &mut buffer)
        .map_err(|error| match error {
            pkcs8::pkcs5::Error::DecryptFailed => WRONG,
            _ => UNSUPPORTED,
        })?;
    // CBC can produce valid padding even under an incorrect passphrase.
    PrivateKeyInfoRef::from_der(der).map_err(|_| WRONG)?;
    pkcs8(der)
}

fn decode(bytes: &[u8], passphrase: Option<&str>) -> Result<(StoredKey, KeyInfo), String> {
    if let Ok(pem) = std::str::from_utf8(bytes)
        && pem.trim_start().starts_with("-----BEGIN ")
    {
        let pem = pem.trim();
        if pem.starts_with("-----BEGIN OPENSSH PRIVATE KEY-----") {
            return Err(UNSUPPORTED.into());
        }
        if pem
            .lines()
            .take_while(|line| !line.starts_with("-----END "))
            .any(|line| {
                line.split_once(':').is_some_and(|(header, value)| {
                    header.eq_ignore_ascii_case("Proc-Type")
                        && value.trim().eq_ignore_ascii_case("4,ENCRYPTED")
                })
            })
        {
            return Err(LEGACY.into());
        }
        let (label, der) = SecretDocument::from_pem(pem).map_err(|_| UNSUPPORTED)?;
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
    let file = options.open(path).map_err(|_| FAILED)?;
    let meta = file.metadata().map_err(|_| FAILED)?;
    if !meta.is_file() {
        return Err(UNSUPPORTED.into());
    }
    if meta.len() > MAX_FILE_SIZE {
        return Err(TOO_LARGE.into());
    }
    // Allocate once so growing the buffer cannot leave copies of the key on the heap.
    let mut bytes = Zeroizing::new(Vec::with_capacity(MAX_FILE_SIZE as usize));
    (&file)
        .take(MAX_FILE_SIZE)
        .read_to_end(&mut bytes)
        .map_err(|_| FAILED)?;
    if bytes.len() as u64 == MAX_FILE_SIZE
        && file.metadata().map_err(|_| FAILED)?.len() > MAX_FILE_SIZE
    {
        return Err(TOO_LARGE.into());
    }
    decode(&bytes, passphrase)
}

pub(super) fn save(
    key: &StoredKey,
    path: &Path,
    passphrase: Option<&str>,
    overwrite: bool,
) -> Result<(), String> {
    let pem = if let Some(passphrase) = passphrase.filter(|text| !text.is_empty()) {
        PrivateKeyInfoRef::from_der(&key.der)
            .map_err(|_| FAILED)?
            .encrypt_with_rng(&mut OsRandom, passphrase)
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
    use pkcs8::der::Document;
    use rsa::pkcs1::EncodeRsaPrivateKey;
    use std::fs;

    #[test]
    fn pkcs8_round_trips() {
        let dir = tempfile::tempdir_in(std::env::temp_dir()).unwrap();
        let path = dir.path().join("key.pem");
        let (key, info) = generate("ed25519", None).unwrap();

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
        for _ in 0..2 {
            assert_eq!(load(&path, None).err().unwrap(), REQUIRED);
            assert_eq!(load(&path, Some("wrong")).err().unwrap(), WRONG);
            assert!(*load(&path, Some("passphrase")).unwrap().0.der == *key.der);
            fs::write(&path, der.as_bytes()).unwrap();
        }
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
        assert_eq!(load(&path, None).err().unwrap(), TOO_LARGE);
    }

    #[test]
    fn overwrite_requires_consent() {
        let dir = tempfile::tempdir_in(std::env::temp_dir()).unwrap();
        let path = dir.path().join("key.pem");
        fs::write(&path, b"old").unwrap();
        let (key, _) = generate("ed25519", None).unwrap();
        let error = save(&key, &path, None, false).unwrap_err();
        assert_eq!(error, r#"EXISTS: {"args":{"name":"key.pem"}}"#);
        assert_eq!(fs::read(&path).unwrap(), b"old");
    }
}
