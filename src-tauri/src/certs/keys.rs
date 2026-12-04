use super::{FAILED, INVALID_INPUT, write_atomic};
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
use russh::keys::ssh_key::rand_core::TryRng;
use serde::Serialize;
use std::{
    path::Path,
    sync::{Mutex, PoisonError},
};
use zeroize::Zeroizing;

const UNSUPPORTED: &str = ui_code("CERT_KEY_UNSUPPORTED");
const REQUIRED: &str = ui_code("CERT_KEY_PASSPHRASE_REQUIRED");
const WRONG: &str = ui_code("CERT_KEY_PASSPHRASE_WRONG");
const LEGACY: &str = ui_code("CERT_KEY_LEGACY_ENCRYPTED");
const TOO_WEAK: &str = ui_code("CERT_KEY_TOO_WEAK");
const RSA_UNSUPPORTED: &str = ui_code("CERT_KEY_RSA_UNSUPPORTED");

static DECRYPTING: Mutex<()> = Mutex::new(());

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

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyInfo {
    algorithm: &'static str,
    bits: u32,
    pub(super) encrypted: bool,
    pub(super) public_key_pem: String,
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

pub(super) fn generate(kind: &str, bits: Option<u32>) -> Result<(StoredKey, KeyInfo), String> {
    match kind {
        "rsa" => {
            let bits = bits.unwrap_or(3072);
            if !matches!(bits, 2048 | 3072 | 4096) {
                return Err(INVALID_INPUT.into());
            }
            let key = PrivateKey::new(&mut OsRandom, bits as usize).map_err(|_| FAILED)?;
            let bits = key.n().bit_width_vartime();
            describe(&key, &key.to_public_key(), Kind::Rsa, bits)
        }
        "p256" => {
            let key = p256::SecretKey::try_generate_from_rng(&mut OsRandom).map_err(|_| FAILED)?;
            describe(&key, &key.public_key(), Kind::P256, 256)
        }
        "p384" => {
            let key = p384::SecretKey::try_generate_from_rng(&mut OsRandom).map_err(|_| FAILED)?;
            describe(&key, &key.public_key(), Kind::P384, 384)
        }
        _ => Err(INVALID_INPUT.into()),
    }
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
        return write_atomic(path, &private_key_pem(key)?, true, overwrite);
    };
    write_atomic(path, pem.as_bytes(), true, overwrite)
}

pub(super) fn private_key_pem(key: &StoredKey) -> Result<Zeroizing<Vec<u8>>, String> {
    let label = "PRIVATE KEY";
    let size = pem::encoded_len(label, LineEnding::LF, &key.der).map_err(|_| FAILED)?;
    let mut buffer = Zeroizing::new(vec![0; size]);
    pem::encode(label, LineEnding::LF, &key.der, &mut buffer).map_err(|_| FAILED)?;
    Ok(buffer)
}

fn describe_rsa(key: PrivateKey) -> Result<(StoredKey, KeyInfo), String> {
    let bits = key.n().bit_width_vartime();
    if bits < 2048 {
        return Err(TOO_WEAK.into());
    }
    describe(&key, &key.to_public_key(), Kind::Rsa, bits)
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
    let der = {
        // One key derivation at a time bounds the memory and CPU that parallel requests can
        // take; key parsing below runs outside the lock.
        let _running = DECRYPTING.lock().unwrap_or_else(PoisonError::into_inner);
        params
            .decrypt_in_place(passphrase, &mut buffer)
            .map_err(|error| match error {
                pkcs8::pkcs5::Error::DecryptFailed => WRONG,
                _ => UNSUPPORTED,
            })?
    };
    // CBC can produce valid padding even under an incorrect passphrase.
    PrivateKeyInfoRef::from_der(der).map_err(|_| WRONG)?;
    let (key, mut info) = pkcs8(der)?;
    info.encrypted = true;
    Ok((key, info))
}

/// Upper bounds for passphrase-protected keys from files: PBKDF2 at most 10 million
/// iterations. scrypt: N a power of two above 1; at most 256 MiB each for the N-block
/// working memory (128 * r * N bytes) and the p input blocks (128 * r * p bytes); at most
/// 2^22 block mixes (N * r * p).
fn check_kdf(params: &pbes2::Parameters) -> Result<(), String> {
    let allowed = match &params.kdf {
        Kdf::Pbkdf2(params) => params.iteration_count <= 10_000_000,
        Kdf::Scrypt(params) => {
            let n = u128::from(params.cost_parameter);
            let r = u128::from(params.block_size);
            let p = u128::from(params.parallelization);
            params.cost_parameter.is_power_of_two()
                && n > 1
                && r > 0
                && p > 0
                && 128 * r * n <= 256 * 1024 * 1024
                // Implied by the mix limit for N >= 2; kept explicit as a memory bound.
                && 128 * r * p <= 256 * 1024 * 1024
                && n * r * p <= 1 << 22
        }
        _ => false,
    };
    if allowed {
        Ok(())
    } else {
        Err(UNSUPPORTED.into())
    }
}

pub(super) fn decode(
    bytes: &[u8],
    passphrase: Option<&str>,
) -> Result<(StoredKey, KeyInfo), String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn scrypt(log_n: u32, r: u16, p: u16) -> pbes2::Parameters {
        pbes2::Parameters {
            kdf: Kdf::Scrypt(pbes2::ScryptParams {
                salt: [0; 16].as_slice().try_into().unwrap(),
                cost_parameter: 1 << log_n,
                block_size: r,
                parallelization: p,
                key_length: None,
            }),
            encryption: pbes2::EncryptionScheme::Aes256Cbc { iv: [0; 16] },
        }
    }

    fn pbkdf2(iterations: u32) -> pbes2::Parameters {
        pbes2::Parameters::generate_pbkdf2_sha256_aes256cbc(iterations, &[0; 16], [0; 16]).unwrap()
    }

    #[test]
    fn limits_kdf_memory_and_work() {
        for allowed in [
            pbkdf2(600_000),
            pbkdf2(10_000_000),
            scrypt(14, 8, 1),
            // 128 * 8 * 2^18 = 256 MiB, N * r * p = 2^21.
            scrypt(18, 8, 1),
            // N * r * p = 2^22 exactly.
            scrypt(14, 8, 32),
        ] {
            assert_eq!(check_kdf(&allowed), Ok(()));
        }
        for rejected in [
            pbkdf2(10_000_001),
            // 512 MiB.
            scrypt(19, 8, 1),
            scrypt(18, 16, 1),
            // N * r * p = 2^23 with only 16 MiB memory.
            scrypt(14, 8, 64),
            scrypt(0, 8, 1),
            scrypt(14, 0, 1),
            scrypt(14, 8, 0),
            // 128 * r * p just above 256 MiB (also above 2^22 mixes).
            scrypt(1, 64, (1 << 15) + 1),
        ] {
            assert_eq!(check_kdf(&rejected), Err(UNSUPPORTED.into()));
        }
        let mut odd = scrypt(14, 8, 1);
        if let Kdf::Scrypt(params) = &mut odd.kdf {
            params.cost_parameter = 3;
        }
        assert_eq!(check_kdf(&odd), Err(UNSUPPORTED.into()));
    }

    #[test]
    fn decrypts_one_key_at_a_time() {
        let (key, _) = generate("p256", None).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("encrypted.key");
        save(&key, &path, Some("secret"), false).unwrap();
        let pem = std::fs::read(&path).unwrap();
        // While another decryption holds the guard, a second one waits for it.
        let guard = DECRYPTING.lock().unwrap_or_else(PoisonError::into_inner);
        let worker = std::thread::spawn(move || decode(&pem, Some("secret")).map(|_| ()));
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(!worker.is_finished());
        drop(guard);
        assert_eq!(worker.join().unwrap(), Ok(()));
    }
}
