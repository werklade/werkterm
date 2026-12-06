use super::{
    FAILED, base_directory,
    csr::{self, OrgInput},
    file_error, invalid,
    keys::{self, KeyInfo},
    project::project_dir,
    secure::{restrict_error, restrict_to_user},
    view::escape_ui,
    write_atomic,
};
use serde::{Deserialize, Deserializer, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::ErrorKind,
    net::IpAddr,
    path::{Path, PathBuf},
};
use tauri::async_runtime::spawn_blocking;
use time::{Date, Month, OffsetDateTime};
use zeroize::Zeroizing;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestInput {
    base_dir: String,
    /// Project folder in `base_dir`; None creates the request folder directly in it.
    #[serde(default)]
    project: Option<String>,
    kind: String,
    domain: String,
    include_www: bool,
    extra_names: Vec<String>,
    organization: Option<OrgInput>,
    key: KeyChoice,
    #[serde(default, deserialize_with = "deserialize_passphrase")]
    passphrase: Option<Zeroizing<String>>,
}

pub(crate) fn deserialize_passphrase<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Zeroizing<String>>, D::Error> {
    Ok(Option::<String>::deserialize(deserializer)?.map(Zeroizing::new))
}

#[derive(Deserialize)]
pub struct KeyChoice {
    kind: String,
    bits: Option<u32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestResult {
    pub(super) folder: String,
    pub(super) key_path: String,
    pub(super) csr_path: String,
    csr_pem: String,
    subject: String,
    names: Vec<String>,
    key_description: KeyInfo,
}

fn request_names(input: &RequestInput) -> Result<(String, Vec<String>), String> {
    let domain = input.domain.trim().to_ascii_lowercase();
    let domain = if input.kind == "wildcard" {
        domain.strip_prefix("*.").unwrap_or(&domain)
    } else {
        &domain
    };
    if !domain.is_ascii() {
        return Err(invalid("punycode").into());
    }
    if !csr::dns_valid(domain, false) || domain.parse::<IpAddr>().is_ok() {
        return Err(invalid("domain").into());
    }
    let mut names = vec![domain.to_owned()];
    let stem = match input.kind.as_str() {
        "single" => {
            if input.include_www && !domain.starts_with("www.") {
                names.push(format!("www.{domain}"));
            }
            domain.to_owned()
        }
        "multi" => {
            let mut seen = HashSet::from([domain.to_owned()]);
            for (index, extra) in input.extra_names.iter().enumerate() {
                let name = extra.trim().to_ascii_lowercase();
                if name.is_empty() {
                    continue;
                }
                if !csr::dns_valid(&name, true) || name.parse::<IpAddr>().is_ok() {
                    return Err(invalid("sans").arg("index", index.to_string()).into());
                }
                if seen.insert(name.clone()) {
                    if names.len() == csr::MAX_NAMES {
                        return Err(invalid("sans").arg("index", index.to_string()).into());
                    }
                    names.push(name);
                }
            }
            domain.to_owned()
        }
        "wildcard" => {
            let wildcard = format!("*.{domain}");
            if !csr::dns_valid(&wildcard, true) {
                return Err(invalid("domain").into());
            }
            names.insert(0, wildcard);
            format!("wildcard.{domain}")
        }
        _ => return Err(invalid("kind").into()),
    };
    Ok((stem, names))
}

// time's now_local requires its local-offset feature, which this crate does not enable.
pub(super) fn local_date(now: OffsetDateTime) -> Option<Date> {
    #[cfg(unix)]
    {
        let timestamp = i128::from(now.unix_timestamp()).try_into().ok()?;
        let mut local = std::mem::MaybeUninit::<libc::tm>::uninit();
        // localtime_r initializes the output on success and uses caller-owned storage.
        let local = unsafe {
            if libc::localtime_r(&timestamp, local.as_mut_ptr()).is_null() {
                return None;
            }
            local.assume_init()
        };
        let month = Month::try_from(u8::try_from(local.tm_mon + 1).ok()?).ok()?;
        Date::from_calendar_date(local.tm_year + 1900, month, local.tm_mday.try_into().ok()?).ok()
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::{Foundation::SYSTEMTIME, System::SystemInformation::GetLocalTime};
        let _ = now;
        let mut local = SYSTEMTIME::default();
        // GetLocalTime writes a SYSTEMTIME to the supplied pointer.
        unsafe { GetLocalTime(&mut local) };
        let month = Month::try_from(u8::try_from(local.wMonth).ok()?).ok()?;
        Date::from_calendar_date(local.wYear.into(), month, local.wDay.try_into().ok()?).ok()
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = now;
        None
    }
}

pub(super) fn reserve_folder(base_dir: &Path, stem: &str, date: Date) -> Result<PathBuf, String> {
    let name = format!("{stem}-{date}");
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    for suffix in 1..=99 {
        let folder = if suffix == 1 {
            base_dir.join(&name)
        } else {
            base_dir.join(format!("{name}-{suffix}"))
        };
        match builder.create(&folder) {
            Ok(()) => {
                // Windows: replace the inherited DACL before any key material is written.
                return match secure_folder(&folder) {
                    Ok(()) => Ok(folder),
                    Err(error) => {
                        let _ = fs::remove_dir(&folder);
                        Err(error)
                    }
                };
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(file_error(error)),
        }
    }
    Err(invalid("folder_exhausted").into())
}

fn secure_folder(folder: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).map_err(file_error)?;
    }
    restrict_to_user(folder, true).map_err(restrict_error)
}

pub(super) fn normalize_names(names: &mut Vec<String>) {
    let mut seen = HashSet::new();
    names.retain_mut(|name| {
        *name = name.trim().to_ascii_lowercase();
        seen.insert(name.clone())
    });
}

pub(super) fn validate_names(names: &[String]) -> Result<(), String> {
    if names.is_empty() || names.len() > csr::MAX_NAMES {
        return Err(invalid("sans").into());
    }
    for (index, name) in names.iter().enumerate() {
        if !csr::dns_valid(name, true) || name.parse::<IpAddr>().is_ok() {
            return Err(invalid("sans").arg("index", index.to_string()).into());
        }
    }
    Ok(())
}

pub(super) fn request_stem(name: &str) -> String {
    name.strip_prefix("*.")
        .map_or_else(|| name.to_owned(), |domain| format!("wildcard.{domain}"))
}

fn write_request(
    folder: &Path,
    key_path: &Path,
    key: &keys::StoredKey,
    passphrase: Option<&str>,
    write_csr: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let result = (|| {
        keys::save(key, key_path, passphrase, false)?;
        if let Err(error) = write_csr() {
            let _ = fs::remove_file(key_path);
            return Err(error);
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir(folder);
    }
    result
}

pub(super) fn request_base(base: &str, project: Option<&str>) -> Result<PathBuf, String> {
    let base = base_directory(base)?;
    match project {
        Some(project) => project_dir(&base, project),
        None => Ok(base),
    }
}

fn create_request(request: RequestInput, date: Date) -> Result<RequestResult, String> {
    let (stem, names) = match request_names(&request) {
        Ok(value) => value,
        Err(error) => {
            request_base(&request.base_dir, request.project.as_deref())?;
            return Err(error);
        }
    };
    create_request_with_names(
        &request.base_dir,
        request.project.as_deref(),
        &stem,
        names,
        request.organization,
        request.key,
        request.passphrase.as_deref().map(String::as_str),
        date,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn create_request_with_names(
    base: &str,
    project: Option<&str>,
    stem: &str,
    names: Vec<String>,
    org: Option<OrgInput>,
    key: KeyChoice,
    passphrase: Option<&str>,
    date: Date,
) -> Result<RequestResult, String> {
    let base_dir = request_base(base, project)?;
    let (params, subject) = csr::prepare(&names, org.unwrap_or_default())?;
    if !matches!(
        (key.kind.as_str(), key.bits),
        ("rsa", None | Some(2048 | 3072 | 4096)) | ("p256" | "p384", None)
    ) {
        return Err(invalid("key").into());
    }
    if passphrase.is_some_and(|text| text.len() > 4096) {
        return Err(invalid("passphrase").into());
    }
    validate_names(&names)?;
    if stem != request_stem(&names[0]) {
        return Err(invalid("domain").into());
    }
    let passphrase = passphrase.filter(|text| !text.is_empty());
    let (key, mut key_description) = keys::generate(&key.kind, key.bits)?;
    key_description.encrypted = passphrase.is_some();
    let csr_pem = csr::create(&key, &params)?;
    let folder = reserve_folder(&base_dir, stem, date)?;
    let key_path = folder.join(format!("{stem}.key"));
    let csr_path = folder.join(format!("{stem}.csr"));
    write_request(&folder, &key_path, &key, passphrase, || {
        write_atomic(&csr_path, csr_pem.as_bytes(), false, false)
    })?;
    Ok(RequestResult {
        folder: folder.to_string_lossy().into_owned(),
        key_path: key_path.to_string_lossy().into_owned(),
        csr_path: csr_path.to_string_lossy().into_owned(),
        csr_pem,
        subject: escape_ui(&subject),
        names,
        key_description,
    })
}

#[tauri::command]
pub async fn cert_request_create(request: RequestInput) -> Result<RequestResult, String> {
    spawn_blocking(move || {
        let now = OffsetDateTime::now_utc();
        create_request(request, local_date(now).unwrap_or_else(|| now.date()))
    })
    .await
    .map_err(|_| FAILED)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use pkcs8::{
        EncryptedPrivateKeyInfoRef,
        der::{Decode, Document},
        pkcs5::pbes2,
    };
    use serde_json::json;

    fn input(path: &Path) -> serde_json::Value {
        json!({
            "baseDir": path,
            "kind": "single",
            "domain": " Example.COM  ",
            "includeWww": false,
            "extraNames": [],
            "key": {"kind": "p256"}
        })
    }

    fn date() -> Date {
        Date::from_calendar_date(2026, Month::December, 3).unwrap()
    }

    fn decode(value: serde_json::Value) -> RequestInput {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn normalizes_names_for_each_kind() {
        let mut value = input(Path::new("/"));
        assert_eq!(
            request_names(&decode(value.clone())).unwrap().1,
            ["example.com"]
        );
        value["includeWww"] = json!(true);
        assert_eq!(
            request_names(&decode(value.clone())).unwrap().1,
            ["example.com", "www.example.com"]
        );
        value["domain"] = json!("WWW.Example.com");
        assert_eq!(
            request_names(&decode(value.clone())).unwrap().1,
            ["www.example.com"]
        );
        value["kind"] = json!("wildcard");
        value["domain"] = json!(" *.Example.COM ");
        assert_eq!(
            request_names(&decode(value.clone())).unwrap(),
            (
                "wildcard.example.com".into(),
                vec!["*.example.com".into(), "example.com".into()]
            )
        );
        value["kind"] = json!("multi");
        value["domain"] = json!("example.com");
        value["extraNames"] = json!([
            " EXAMPLE.COM",
            " ",
            " *.b.Example.COM ",
            "a.example.com",
            "A.example.com"
        ]);
        assert_eq!(
            request_names(&decode(value.clone())).unwrap().1,
            ["example.com", "*.b.example.com", "a.example.com"]
        );
        value["extraNames"] = json!(
            (0..99)
                .map(|i| format!("name{i}.example.com"))
                .collect::<Vec<_>>()
        );
        assert_eq!(request_names(&decode(value.clone())).unwrap().1.len(), 100);
        value["extraNames"]
            .as_array_mut()
            .unwrap()
            .push(json!("overflow.example.com"));
        assert_eq!(
            request_names(&decode(value)).unwrap_err(),
            String::from(invalid("sans").arg("index", "99"))
        );
    }

    #[test]
    fn rejects_invalid_request_fields_before_writing_files() {
        let temp = tempfile::tempdir().unwrap();
        for (field, invalid_value, detail) in [
            ("baseDir", json!("relative"), "base_dir"),
            ("baseDir", json!(temp.path().join("missing")), "base_dir"),
            ("domain", json!("../bad.example"), "domain"),
            ("domain", json!("*.example.com"), "domain"),
            ("domain", json!("127.0.0.1"), "domain"),
            ("domain", json!("münchen.example"), "punycode"),
            (
                "domain",
                json!(format!("{}.com", "a".repeat(61))),
                "common_name",
            ),
            ("organization", json!({"country": "D1"}), "country"),
            (
                "organization",
                json!({"organization": "bad\u{202e}"}),
                "organization",
            ),
            ("key", json!({"kind": "ed25519"}), "key"),
            ("key", json!({"kind": "rsa", "bits": 1024}), "key"),
            ("key", json!({"kind": "p384", "bits": 2048}), "key"),
        ] {
            let mut value = input(temp.path());
            value[field] = invalid_value;
            assert_eq!(
                create_request(decode(value), date()).unwrap_err(),
                String::from(invalid(detail))
            );
        }
        let mut value = input(temp.path());
        value["kind"] = json!("multi");
        value["extraNames"] = json!(["", "bad_name.com"]);
        assert_eq!(
            create_request(decode(value), date()).unwrap_err(),
            String::from(invalid("sans").arg("index", "1"))
        );
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
    }

    #[test]
    fn long_domain_with_www_reports_common_name_error() {
        let temp = tempfile::tempdir().unwrap();
        let label = "a".repeat(63);
        let domain = format!("{label}.{label}.{label}.{}", "b".repeat(58));
        assert_eq!(domain.len(), 250);
        let mut value = input(temp.path());
        value["domain"] = json!(domain);
        value["includeWww"] = json!(true);
        assert_eq!(
            create_request(decode(value), date()).unwrap_err(),
            String::from(invalid("common_name"))
        );
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
    }

    #[test]
    fn creates_dated_requests_with_expected_modes_and_encryption() {
        let temp = tempfile::tempdir().unwrap();
        let mut value = input(temp.path());
        value["organization"] =
            json!({"country": " de ", "organization": " Example, Inc. ", "locality": ""});
        for (passphrase, folder_name) in [
            (None, "example.com-2026-12-03"),
            (Some(""), "example.com-2026-12-03-2"),
            (Some("secret"), "example.com-2026-12-03-3"),
        ] {
            value["passphrase"] = json!(passphrase);
            let result = create_request(decode(value.clone()), date()).unwrap();
            let folder = temp.path().join(folder_name);
            assert_eq!(Path::new(&result.folder), folder);
            assert_eq!(Path::new(&result.key_path), folder.join("example.com.key"));
            assert_eq!(Path::new(&result.csr_path), folder.join("example.com.csr"));
            assert_eq!(
                fs::read_to_string(&result.csr_path).unwrap(),
                result.csr_pem
            );
            assert_eq!(result.subject, r"CN=example.com,O=Example\, Inc.,C=DE");
            let pem = Zeroizing::new(fs::read_to_string(&result.key_path).unwrap());
            let encrypted = passphrase.is_some_and(|text| !text.is_empty());
            let label = if encrypted {
                "ENCRYPTED PRIVATE KEY"
            } else {
                "PRIVATE KEY"
            };
            assert!(pem.starts_with(&format!("-----BEGIN {label}-----")));
            assert_eq!(result.key_description.encrypted, encrypted);
            if encrypted {
                let (_, der) = Document::from_pem(&pem).unwrap();
                let info = EncryptedPrivateKeyInfoRef::from_der(der.as_bytes()).unwrap();
                let params = info.encryption_algorithm.pbes2().unwrap();
                let pbes2::Kdf::Pbkdf2(kdf) = &params.kdf else {
                    panic!("expected PBKDF2")
                };
                assert_eq!(kdf.iteration_count, 600_000);
                assert_eq!(kdf.prf, pbes2::Pbkdf2Prf::HmacWithSha256);
                assert!(matches!(
                    params.encryption,
                    pbes2::EncryptionScheme::Aes256Cbc { .. }
                ));
            }
            #[cfg(windows)]
            {
                use super::super::secure::tests::assert_owner_only;
                use windows_sys::Win32::Security::{CONTAINER_INHERIT_ACE, OBJECT_INHERIT_ACE};
                assert_owner_only(&folder, OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE);
                assert_owner_only(Path::new(&result.key_path), 0);
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                for (path, mode) in [
                    (folder, 0o700),
                    (result.key_path.into(), 0o600),
                    (result.csr_path.into(), 0o644),
                ] {
                    assert_eq!(
                        fs::metadata(path).unwrap().permissions().mode() & 0o777,
                        mode
                    );
                }
            }
        }
        value["kind"] = json!("wildcard");
        value["passphrase"] = json!(null);
        let result = create_request(decode(value), date()).unwrap();
        assert!(Path::new(&result.folder).ends_with("wildcard.example.com-2026-12-03"));
        assert!(Path::new(&result.key_path).ends_with("wildcard.example.com.key"));
        assert!(Path::new(&result.csr_path).ends_with("wildcard.example.com.csr"));
    }

    #[test]
    fn creates_requests_inside_an_existing_project_folder() {
        let temp = tempfile::tempdir().unwrap();
        let mut value = input(temp.path());
        value["project"] = json!("customer");
        assert_eq!(
            create_request(decode(value.clone()), date()).unwrap_err(),
            String::from(invalid("project_missing"))
        );
        for project in ["..", "con", "a/b"] {
            value["project"] = json!(project);
            assert_eq!(
                create_request(decode(value.clone()), date()).unwrap_err(),
                String::from(invalid("project"))
            );
        }
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);

        fs::create_dir(temp.path().join("customer")).unwrap();
        value["project"] = json!(" customer ");
        let result = create_request(decode(value.clone()), date()).unwrap();
        let folder = temp.path().join("customer").join("example.com-2026-12-03");
        assert_eq!(Path::new(&result.folder), folder);
        assert!(folder.join("example.com.key").is_file());
        #[cfg(windows)]
        {
            use super::super::secure::tests::assert_owner_only;
            use windows_sys::Win32::Security::{CONTAINER_INHERIT_ACE, OBJECT_INHERIT_ACE};
            assert_owner_only(&folder, OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE);
        }
        // A request folder is no project folder.
        let base = temp.path().join("customer");
        let mut nested = input(&base);
        nested["project"] = json!("example.com-2026-12-03");
        assert_eq!(
            create_request(decode(nested), date()).unwrap_err(),
            String::from(invalid("project_missing"))
        );
        // Null or a missing field: directly in the base folder.
        value["project"] = json!(null);
        let result = create_request(decode(value), date()).unwrap();
        assert_eq!(
            Path::new(&result.folder),
            temp.path().join("example.com-2026-12-03")
        );
    }

    #[test]
    fn cleans_up_when_csr_write_fails_after_key_write() {
        let temp = tempfile::tempdir().unwrap();
        let folder = reserve_folder(temp.path(), "example.com", date()).unwrap();
        let key_path = folder.join("example.com.key");
        let (key, _) = keys::generate("p256", None).unwrap();
        let result = write_request(&folder, &key_path, &key, None, || {
            assert!(key_path.is_file());
            write_atomic(
                &folder.join("missing").join("example.com.csr"),
                b"csr",
                false,
                false,
            )
        });
        assert!(result.is_err());
        assert!(!folder.exists());
    }

    #[test]
    fn generates_and_serializes_csrs_with_each_supported_algorithm() {
        let temp = tempfile::tempdir().unwrap();
        for (kind, bits, description) in [
            ("p256", None, "ECDSA P-256"),
            ("p384", None, "ECDSA P-384"),
            ("rsa", Some(2048), "RSA 2048"),
        ] {
            let mut value = input(temp.path());
            value["key"] = json!({"kind": kind, "bits": bits});
            let result = create_request(decode(value), date()).unwrap();
            let summary =
                super::super::view::view_store_bytes(result.csr_pem.as_bytes(), 0).unwrap();
            assert_eq!(summary.csr.unwrap().public_key, description);
            let wire = serde_json::to_value(result).unwrap();
            assert!(
                wire["keyDescription"]["publicKeyPem"]
                    .as_str()
                    .unwrap()
                    .starts_with("-----BEGIN PUBLIC KEY-----")
            );
            assert!(wire["keyDescription"]["spkiSha256"].is_string());
            assert!(wire["keyPath"].is_string());
            assert!(wire["csrPath"].is_string());
            assert!(wire["csrPem"].is_string());
        }
    }
}
