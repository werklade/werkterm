use super::{
    FAILED,
    csr::OrgInput,
    invalid,
    request::{
        KeyChoice, RequestResult, create_request_with_names, deserialize_passphrase, local_date,
        request_base, request_stem, reserve_folder, validate_names,
    },
    server::parse::validate_remote_path,
    store::read_file_with_limit,
    view::escape_ui,
    write_atomic,
};
use crate::ui_error::ui_code;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};
use tauri::async_runtime::spawn_blocking;
use time::OffsetDateTime;
use zeroize::Zeroizing;

pub(super) const FILE_NAME: &str = "werkterm-renewal.json";
const MAX_BYTES: u64 = 64 * 1024;
const INVALID: &str = ui_code("CERT_RENEWAL_RECORD_INVALID");

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    Server,
    Local,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Layout {
    Nested,
    Flat,
    None,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Period {
    pub name: String,
    pub from: (u16, u8),
    pub to: (u16, u8),
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreviousFiles {
    pub certificate: Option<String>,
    pub key: Option<String>,
    pub chain: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Remote {
    pub key_path: Option<String>,
    pub csr_path: Option<String>,
    pub cert_folder: Option<String>,
    pub previous_files: PreviousFiles,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecordDetails {
    pub server_id: String,
    pub server_name: String,
    pub certificate_path: String,
    pub previous_fingerprint_sha256: String,
    pub layout: Layout,
    pub domain_folder: Option<String>,
    pub period: Option<Period>,
    pub remote: Remote,
    pub names: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Record {
    pub version: u8,
    pub mode: Mode,
    pub created_at: i64,
    #[serde(flatten)]
    pub details: RecordDetails,
}

fn valid_text(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 4096
        && !value.contains('\u{061c}')
        && escape_ui(value) == value
}

fn valid_fingerprint(value: &str) -> bool {
    match value.len() {
        64 => value.bytes().all(|byte| byte.is_ascii_hexdigit()),
        95 => value
            .split(':')
            .all(|pair| pair.len() == 2 && pair.bytes().all(|byte| byte.is_ascii_hexdigit())),
        _ => false,
    }
}

impl Record {
    fn validate(&self) -> Result<(), String> {
        let details = &self.details;
        let remote = &details.remote;
        let paths = [
            Some(details.certificate_path.as_str()),
            details.domain_folder.as_deref(),
            remote.key_path.as_deref(),
            remote.csr_path.as_deref(),
            remote.cert_folder.as_deref(),
            remote.previous_files.certificate.as_deref(),
            remote.previous_files.key.as_deref(),
            remote.previous_files.chain.as_deref(),
        ];
        if self.version != 1
            || !valid_text(&details.server_id)
            || !valid_text(&details.server_name)
            || !valid_fingerprint(&details.previous_fingerprint_sha256)
            || paths
                .into_iter()
                .flatten()
                .any(|path| !valid_text(path) || validate_remote_path(path).is_err())
            || details.period.as_ref().is_some_and(|period| {
                !valid_text(&period.name)
                    || !(1..=12).contains(&period.from.1)
                    || !(1..=12).contains(&period.to.1)
                    || period.from > period.to
            })
            || validate_names(&details.names).is_err()
        {
            return Err(INVALID.into());
        }
        Ok(())
    }
}

fn serialize_record(record: &Record) -> Result<Vec<u8>, String> {
    record.validate()?;
    let bytes = serde_json::to_vec_pretty(record).map_err(|_| INVALID)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(INVALID.into());
    }
    Ok(bytes)
}

pub fn read_record(folder: &Path) -> Result<Option<Record>, String> {
    let path = folder.join(FILE_NAME);
    match fs::symlink_metadata(&path) {
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(INVALID.into()),
    }
    let bytes = read_file_with_limit(&path, MAX_BYTES, "64 KiB").map_err(|_| INVALID)?;
    let record: Record = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
    record.validate()?;
    Ok(Some(record))
}

// The server renewal workflow calls this after retrieving the generated CSR.
#[allow(dead_code)]
pub fn create_server_record_folder(
    base: &str,
    project: Option<&str>,
    stem: &str,
    csr_pem: &str,
    record: &Record,
) -> Result<PathBuf, String> {
    let bytes = serialize_record(record)?;
    if record.mode != Mode::Server || stem != request_stem(&record.details.names[0]) {
        return Err(INVALID.into());
    }
    let base = request_base(base, project)?;
    let now = OffsetDateTime::now_utc();
    let folder = reserve_folder(&base, stem, local_date(now).unwrap_or_else(|| now.date()))?;
    let csr_path = folder.join(format!("{stem}.csr"));
    let result = write_atomic(&csr_path, csr_pem.as_bytes(), false, false)
        .and_then(|()| write_atomic(&folder.join(FILE_NAME), &bytes, false, false));
    if result.is_err() {
        let _ = fs::remove_file(csr_path);
        let _ = fs::remove_dir(&folder);
    }
    result.map(|()| folder)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalRenewalInput {
    base_dir: String,
    project: Option<String>,
    names: Vec<String>,
    organization: Option<OrgInput>,
    key: KeyChoice,
    #[serde(default, deserialize_with = "deserialize_passphrase")]
    passphrase: Option<Zeroizing<String>>,
    renewal: RecordDetails,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalRenewalResult {
    #[serde(flatten)]
    request: RequestResult,
    record_file: String,
}

fn create_local(
    request: LocalRenewalInput,
    now: OffsetDateTime,
) -> Result<LocalRenewalResult, String> {
    validate_names(&request.names)?;
    if request.names != request.renewal.names {
        return Err(invalid("sans").into());
    }
    let stem = request_stem(&request.names[0]);
    let record = Record {
        version: 1,
        mode: Mode::Local,
        created_at: now.unix_timestamp(),
        details: request.renewal,
    };
    let bytes = serialize_record(&record)?;
    let result = create_request_with_names(
        &request.base_dir,
        request.project.as_deref(),
        &stem,
        request.names,
        request.organization,
        request.key,
        request.passphrase.as_deref().map(String::as_str),
        local_date(now).unwrap_or_else(|| now.date()),
    )?;
    let folder = Path::new(&result.folder);
    if let Err(error) = write_atomic(&folder.join(FILE_NAME), &bytes, false, false) {
        let _ = fs::remove_file(&result.key_path);
        let _ = fs::remove_file(&result.csr_path);
        let _ = fs::remove_dir(folder);
        return Err(error);
    }
    Ok(LocalRenewalResult {
        record_file: folder.join(FILE_NAME).to_string_lossy().into_owned(),
        request: result,
    })
}

#[tauri::command]
pub async fn cert_renewal_create_local(
    request: LocalRenewalInput,
) -> Result<LocalRenewalResult, String> {
    spawn_blocking(move || create_local(request, OffsetDateTime::now_utc()))
        .await
        .map_err(|_| FAILED)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn details() -> Value {
        json!({
            "serverId": "server.example.test",
            "serverName": "server.example.test",
            "certificatePath": "/etc/ssl/a.example.test.crt",
            "previousFingerprintSha256": "ab:".repeat(31) + "ab",
            "layout": "nested",
            "domainFolder": "/etc/ssl/a.example.test",
            "period": {"name": "2026.12-2027.12", "from": [2026, 12], "to": [2027, 12]},
            "remote": {
                "keyPath": "/etc/ssl/a.example.test.key",
                "csrPath": "/etc/ssl/a.example.test.csr",
                "certFolder": "/etc/ssl/a.example.test",
                "previousFiles": {"certificate": "/etc/ssl/a.example.test.crt", "key": null, "chain": null}
            },
            "names": ["*.a.example.test", "b.example.test"]
        })
    }

    fn server_record() -> Record {
        Record {
            version: 1,
            mode: Mode::Server,
            details: serde_json::from_value(details()).unwrap(),
            created_at: 1_796_515_200,
        }
    }

    fn local_input(base: &Path) -> Value {
        let renewal = details();
        json!({
            "baseDir": base,
            "names": renewal["names"],
            "key": {"kind": "p256"},
            "renewal": renewal
        })
    }

    #[test]
    fn record_round_trip() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path();
        assert_eq!(read_record(folder).unwrap(), None);
        let record = server_record();
        fs::write(folder.join(FILE_NAME), serialize_record(&record).unwrap()).unwrap();
        assert_eq!(read_record(folder).unwrap(), Some(record));
        let stored: Value =
            serde_json::from_slice(&fs::read(folder.join(FILE_NAME)).unwrap()).unwrap();
        let mut expected = details();
        expected["version"] = json!(1);
        expected["mode"] = json!("server");
        expected["createdAt"] = json!(1_796_515_200);
        assert_eq!(stored, expected);
    }

    #[test]
    fn rejects_unknown_fields_at_each_level() {
        let temp = tempfile::tempdir().unwrap();
        let mut record = serde_json::to_value(server_record()).unwrap();
        for pointer in ["", "/period", "/remote", "/remote/previousFiles"] {
            record.pointer_mut(pointer).unwrap()["unknown"] = json!(true);
            fs::write(
                temp.path().join(FILE_NAME),
                serde_json::to_vec(&record).unwrap(),
            )
            .unwrap();
            assert_eq!(read_record(temp.path()).unwrap_err(), INVALID, "{pointer}");
            record
                .pointer_mut(pointer)
                .unwrap()
                .as_object_mut()
                .unwrap()
                .remove("unknown");
        }
    }

    #[test]
    fn rejects_oversize_and_invalid_records_on_read_and_serialization() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path();
        let path = folder.join(FILE_NAME);
        let check = |record: Record| {
            assert_eq!(serialize_record(&record).unwrap_err(), INVALID);
            fs::write(&path, serde_json::to_vec_pretty(&record).unwrap()).unwrap();
            assert_eq!(read_record(folder).unwrap_err(), INVALID);
            fs::remove_file(&path).unwrap();
        };
        let mut record = server_record();
        record.version = 2;
        check(record);
        let mut record = server_record();
        record.details.remote.previous_files.chain = Some("relative/a.example.test.pem".into());
        check(record);
        let mut record = server_record();
        record.details.server_name.push('\u{061c}');
        check(record);
        let mut record = server_record();
        record.details.names = vec!["a.example.test".to_owned(); 101];
        check(record);
        let mut record = server_record();
        record.details.certificate_path = format!("/{}", "a".repeat(4096));
        check(record);
        fs::write(&path, b"{").unwrap();
        assert_eq!(read_record(folder).unwrap_err(), INVALID);
    }

    fn max_length_names() -> Vec<String> {
        let label = "a".repeat(63);
        (0..100)
            .map(|index| format!("{label}.{label}.{label}.{}-{index:02}", "b".repeat(58)))
            .collect()
    }

    #[test]
    fn record_accepts_100_max_length_names() {
        let temp = tempfile::tempdir().unwrap();
        let mut record = server_record();
        record.details.names = max_length_names();
        assert_eq!(record.details.names.len(), 100);
        assert!(record.details.names.iter().all(|name| name.len() == 253));
        let bytes = serialize_record(&record).unwrap();
        fs::write(temp.path().join(FILE_NAME), bytes).unwrap();
        assert_eq!(read_record(temp.path()).unwrap(), Some(record));
    }

    #[test]
    fn oversized_record_is_rejected_before_request_creation() {
        let temp = tempfile::tempdir().unwrap();
        let mut record = server_record();
        let details = &mut record.details;
        details.names = max_length_names();
        details.names[0] = "example.com".into();
        let escaped = "\"".repeat(4096);
        let path = format!("/{}", &escaped[..4095]);
        details.server_id = escaped.clone();
        details.server_name = escaped;
        details.certificate_path.clone_from(&path);
        details.domain_folder = Some(path.clone());
        details.remote.key_path = Some(path.clone());
        details.remote.csr_path = Some(path.clone());
        details.remote.cert_folder = Some(path);
        record.validate().unwrap();
        let bytes = serde_json::to_vec_pretty(&record).unwrap();
        assert!(bytes.len() as u64 > MAX_BYTES);

        // A missing base proves the size error precedes request folder setup.
        let missing_base = temp.path().join("missing");
        assert_eq!(
            create_server_record_folder(
                missing_base.to_str().unwrap(),
                None,
                "example.com",
                "",
                &record,
            )
            .unwrap_err(),
            INVALID,
        );
        let input = serde_json::from_value(json!({
            "baseDir": missing_base,
            "names": record.details.names,
            "key": {"kind": "p256"},
            "renewal": record.details,
        }))
        .unwrap();
        assert_eq!(
            create_local(input, OffsetDateTime::now_utc()).unwrap_err(),
            INVALID
        );

        fs::write(temp.path().join(FILE_NAME), bytes).unwrap();
        assert_eq!(read_record(temp.path()).unwrap_err(), INVALID);
    }

    #[test]
    fn server_folder_has_only_csr_and_record() {
        let temp = tempfile::tempdir().unwrap();
        let record = server_record();
        let (key, _) = super::super::keys::generate("p256", None).unwrap();
        let (params, _) =
            super::super::csr::prepare(&record.details.names, OrgInput::default()).unwrap();
        let pem = super::super::csr::create(&key, &params).unwrap();
        let folder = create_server_record_folder(
            temp.path().to_str().unwrap(),
            None,
            "wildcard.a.example.test",
            &pem,
            &record,
        )
        .unwrap();
        let mut names: Vec<_> = fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        assert_eq!(
            names,
            ["werkterm-renewal.json", "wildcard.a.example.test.csr"]
        );
        assert_eq!(
            fs::read_to_string(folder.join("wildcard.a.example.test.csr")).unwrap(),
            pem
        );
        assert_eq!(read_record(&folder).unwrap(), Some(record));

        let list = || {
            let entries = tauri::async_runtime::block_on(super::super::store::cert_store_list(
                temp.path().to_str().unwrap().to_owned(),
            ))
            .unwrap();
            serde_json::to_value(entries).unwrap()
        };
        let listed = list();
        let entry = &listed["entries"][0];
        assert_eq!(
            entry["renewal"],
            json!({
                "mode": "server", "serverName": "server.example.test",
                "period": "2026.12-2027.12", "keyOnServer": true
            })
        );
        assert!(entry["key"].is_null());
        assert_eq!(entry["errors"], json!([]));

        fs::write(folder.join(FILE_NAME), b"{}").unwrap();
        let listed = list();
        let entry = &listed["entries"][0];
        assert!(entry.get("renewal").is_none());
        assert_eq!(
            entry["errors"],
            json!([{"file": FILE_NAME, "code": INVALID}])
        );
    }

    #[test]
    fn local_renewal_uses_arbitrary_sans_and_wildcard_stem() {
        let temp = tempfile::tempdir().unwrap();
        let input = serde_json::from_value(local_input(temp.path())).unwrap();
        let now = OffsetDateTime::from_unix_timestamp(1_796_515_200).unwrap();
        let result = create_local(input, now).unwrap();
        let folder = Path::new(&result.request.folder);
        assert!(Path::new(&result.request.key_path).ends_with("wildcard.a.example.test.key"));
        let csr = fs::read(&result.request.csr_path).unwrap();
        let view = super::super::view::view_store_bytes(&csr, now.unix_timestamp()).unwrap();
        assert_eq!(
            view.csr.unwrap().sans,
            ["DNS:*.a.example.test", "DNS:b.example.test"]
        );
        let record = read_record(folder).unwrap().unwrap();
        assert_eq!(record.mode, Mode::Local);
        assert_eq!(record.created_at, now.unix_timestamp());
        let wire = serde_json::to_value(&result).unwrap();
        assert_eq!(wire["names"], details()["names"]);
        assert_eq!(wire["recordFile"], folder.join(FILE_NAME).to_str().unwrap());
        assert_eq!(wire["folder"], result.request.folder);
    }

    #[test]
    fn local_renewal_rejects_invalid_record_before_creating_request() {
        let temp = tempfile::tempdir().unwrap();
        let mut input = local_input(temp.path());
        input["renewal"]["certificatePath"] = json!("relative/a.example.test.crt");
        let input = serde_json::from_value(input).unwrap();
        assert_eq!(
            create_local(input, OffsetDateTime::now_utc()).unwrap_err(),
            INVALID
        );
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
    }
}
