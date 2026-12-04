use super::{
    Level, NpmVersion, NpmWriteResult, OperationCancellation,
    client::{Authenticated, CERTIFICATES, Call, Payload},
};
use crate::{
    certs::{
        deserialize_passphrase, dns_valid,
        export::{UploadMaterial, upload_material},
    },
    keygen::OsRandom,
    ui_error::ui_err,
};
use http::Method;
use hyper::body::Bytes;
use russh::keys::ssh_key::rand_core::TryRng;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{future::Future, net::IpAddr, sync::atomic::Ordering, time::Duration};
use zeroize::Zeroizing;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadInput {
    folder: String,
    cert_file: String,
    #[serde(default, deserialize_with = "deserialize_passphrase")]
    key_passphrase: Option<Zeroizing<String>>,
    target: UploadTarget,
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum UploadTarget {
    New { nice_name: String },
    Replace { certificate_id: i64 },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LetsEncryptInput {
    domains: Vec<String>,
    email: Option<String>,
    agree: bool,
    key_type: Option<KeyType>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum KeyType {
    Ecdsa,
    Rsa,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CertificateInput {
    certificate_id: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssignInput {
    host_id: i64,
    certificate_id: i64,
}

pub(super) enum Operation {
    Fetch,
    Upload(UploadInput),
    CreateLetsEncrypt(LetsEncryptInput),
    Renew(CertificateInput),
    Delete(CertificateInput),
    Assign(AssignInput),
}

fn positive_id(id: i64) -> Result<(), String> {
    if id <= 0 {
        return Err(ui_err("NPM_NOT_FOUND").into());
    }
    Ok(())
}

impl Operation {
    pub(super) fn validate(&self) -> Result<(), String> {
        match self {
            Self::Upload(UploadInput {
                target: UploadTarget::Replace { certificate_id },
                ..
            })
            | Self::Renew(CertificateInput { certificate_id })
            | Self::Delete(CertificateInput { certificate_id }) => positive_id(*certificate_id),
            Self::Assign(input) => {
                positive_id(input.host_id)?;
                positive_id(input.certificate_id)
            }
            Self::CreateLetsEncrypt(input) => input.validate(),
            _ => Ok(()),
        }
    }

    pub(super) async fn run<F, P>(
        self,
        auth: &mut Authenticated<'_, F>,
        store: Option<String>,
        cancellation: &OperationCancellation,
    ) -> Result<NpmWriteResult, String>
    where
        F: Fn() -> P,
        P: Future<Output = Result<Zeroizing<String>, String>>,
    {
        if matches!(self, Self::Fetch) {
            return Ok(NpmWriteResult {
                snapshot: Some(auth.fetch(store).await?),
                refresh_error: None,
            });
        }
        let user = auth.me().await?;
        let permissions = user.permissions();
        if !permissions.admin && permissions.certificates != Level::Manage {
            return Err(ui_err("NPM_FORBIDDEN").into());
        }

        match self {
            Self::Fetch => unreachable!(),
            Self::Upload(input) => upload(auth, store.as_deref(), input, cancellation).await?,
            Self::CreateLetsEncrypt(input) => {
                let version = auth.version().await?;
                auth.create(create_letsencrypt_call(&input, &version)?)
                    .await?;
            }
            Self::Renew(input) => {
                let id = input.certificate_id;
                if auth.certificate_provider(id).await?.as_deref() != Some("letsencrypt") {
                    return Err(ui_err("NPM_NOT_RENEWABLE").into());
                }
                auth.send(renew_call(id)).await?;
            }
            Self::Delete(input) => auth.send(delete_call(input.certificate_id)).await?,
            Self::Assign(input) => {
                let (hosts, _) = auth.hosts(&user, &permissions).await?;
                if !hosts
                    .iter()
                    .any(|host| host.id == input.host_id && host.editable)
                {
                    return Err(ui_err("NPM_FORBIDDEN").into());
                }
                if auth
                    .certificate_provider(input.certificate_id)
                    .await?
                    .is_none()
                {
                    return Err(ui_err("NPM_NOT_FOUND").into());
                }
                auth.send(
                    Call::new(
                        Method::PUT,
                        format!("/api/nginx/proxy-hosts/{}", input.host_id),
                    )
                    .json(&json!({"certificate_id": input.certificate_id}))?,
                )
                .await?;
            }
        }
        // Preserve the successful write if a disconnect interrupts the refresh.
        cancellation.finishing_write.store(true, Ordering::Relaxed);
        let mut cancel = cancellation.signal.clone();
        let refresh = tokio::select! {
            biased;
            _ = cancel.wait_for(|cancelled| *cancelled) => Err(ui_err("NPM_DISCONNECTED").into()),
            result = auth.fetch(store) => result,
        };
        Ok(match refresh {
            Ok(snapshot) => NpmWriteResult {
                snapshot: Some(snapshot),
                refresh_error: None,
            },
            Err(error) => NpmWriteResult {
                snapshot: None,
                refresh_error: Some(error),
            },
        })
    }
}

impl LetsEncryptInput {
    fn validate(&self) -> Result<(), String> {
        if !(1..=100).contains(&self.domains.len())
            || self.domains.iter().any(|domain| {
                !dns_valid(domain, false)
                    || domain.bytes().any(|byte| byte.is_ascii_uppercase())
                    || domain.parse::<IpAddr>().is_ok()
                    || !domain
                        .rsplit('.')
                        .next()
                        .is_some_and(|label| label.bytes().any(|byte| byte.is_ascii_alphabetic()))
            })
        {
            return Err(ui_err("NPM_INVALID_DOMAINS").into());
        }
        if !self.agree {
            return Err(ui_err("NPM_AGREEMENT_REQUIRED").into());
        }
        Ok(())
    }

    fn legacy_email(&self) -> Result<&str, String> {
        self.email
            .as_deref()
            .filter(|email| {
                email.len() <= 254
                    && !email
                        .chars()
                        .any(|ch| ch.is_whitespace() || ch.is_control())
                    && email.split_once('@').is_some_and(|(local, domain)| {
                        !local.is_empty() && dns_valid(domain, false)
                    })
            })
            .ok_or_else(|| ui_err("NPM_INVALID_EMAIL").into())
    }
}

fn create_letsencrypt_call(input: &LetsEncryptInput, version: &NpmVersion) -> Result<Call, String> {
    let mut meta = json!({"dns_challenge": false});
    if !version.at_least(2, 13) {
        meta["letsencrypt_email"] = json!(input.legacy_email()?);
        meta["letsencrypt_agree"] = json!(true);
    } else if version.at_least(2, 14) {
        meta["key_type"] = json!(input.key_type.as_ref().unwrap_or(&KeyType::Ecdsa));
    }
    Call::new(Method::POST, CERTIFICATES)
        .letsencrypt()
        .json(&json!({
            "provider": "letsencrypt",
            "domain_names": input.domains,
            "meta": meta,
        }))
}

fn renew_call(id: i64) -> Call {
    Call::new(Method::POST, format!("{CERTIFICATES}/{id}/renew")).letsencrypt()
}

fn delete_call(id: i64) -> Call {
    Call::new(Method::DELETE, format!("{CERTIFICATES}/{id}"))
}

async fn upload<F, P>(
    auth: &mut Authenticated<'_, F>,
    store: Option<&str>,
    input: UploadInput,
    cancellation: &OperationCancellation,
) -> Result<(), String>
where
    F: Fn() -> P,
    P: Future<Output = Result<Zeroizing<String>, String>>,
{
    let UploadInput {
        folder,
        cert_file,
        key_passphrase,
        target,
    } = input;
    if let UploadTarget::Replace { certificate_id } = &target
        && auth.certificate_provider(*certificate_id).await?.as_deref() != Some("other")
    {
        return Err(ui_err("NPM_NOT_REPLACEABLE").into());
    }
    let base = store
        .ok_or_else(|| ui_err("CERT_INVALID_INPUT").detail("base_dir"))?
        .to_owned();
    let material = tokio::task::spawn_blocking(move || {
        upload_material(
            &base,
            &folder,
            &cert_file,
            key_passphrase.as_ref().map(|p| p.as_str()),
        )
    })
    .await
    .map_err(|_| ui_err("CERT_FAILED"))??;
    let payload = multipart(&material)?;
    drop(material);
    auth.send(
        Call::new(Method::POST, format!("{CERTIFICATES}/validate")).with_payload(payload.clone()),
    )
    .await?;

    #[derive(Deserialize)]
    struct Created {
        id: i64,
    }

    let create = match target {
        UploadTarget::New { nice_name } => Call::new(Method::POST, CERTIFICATES).json(&json!({
            "provider": "other", "nice_name": nice_name
        }))?,
        UploadTarget::Replace { certificate_id } => {
            return auth.send(upload_call(certificate_id, payload)).await;
        }
    };

    // Slot::run keeps the slot locked through create, upload and any rollback.
    cancellation.finishing_write.store(true, Ordering::Relaxed);
    let Created { id } = auth.create_json(create).await?;
    if id <= 0 {
        return Err(ui_err("NPM_WRITE_UNCERTAIN").into());
    }
    let mut cancel = cancellation.signal.clone();
    let result = tokio::select! {
        biased;
        _ = cancel.wait_for(|cancelled| *cancelled) => Err(ui_err("NPM_DISCONNECTED").into()),
        result = tokio::time::timeout(Duration::from_secs(20), auth.send(upload_call(id, payload))) => {
            result.unwrap_or_else(|_| Err(ui_err("NPM_UNREACHABLE").into()))
        }
    };
    let disconnected = *cancel.borrow();
    if result.is_err() || disconnected {
        let _ = tokio::time::timeout(Duration::from_secs(10), auth.send(delete_call(id))).await;
    }
    if disconnected || *cancel.borrow() {
        return Err(ui_err("NPM_DISCONNECTED").into());
    }
    result
}

fn upload_call(id: i64, payload: Payload) -> Call {
    Call::new(Method::POST, format!("{CERTIFICATES}/{id}/upload")).with_payload(payload)
}

fn multipart(material: &UploadMaterial) -> Result<Payload, String> {
    let parts = [
        (
            "certificate",
            "certificate.pem",
            material.certificate.as_bytes(),
        ),
        (
            "certificate_key",
            "certificate_key.pem",
            material.key.as_slice(),
        ),
        (
            "intermediate_certificate",
            "intermediate_certificate.pem",
            material.intermediates.as_bytes(),
        ),
    ];
    let boundary = loop {
        use std::fmt::Write as _;
        let mut bytes = [0; 24];
        OsRandom
            .try_fill_bytes(&mut bytes)
            .map_err(|_| ui_err("NPM_BAD_RESPONSE"))?;
        let mut boundary = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            write!(boundary, "{byte:02x}").expect("writing to a String");
        }
        if !parts.iter().any(|(_, _, data)| {
            data.windows(boundary.len())
                .any(|window| window == boundary.as_bytes())
        }) {
            break boundary;
        }
    };
    let parts: Vec<_> = parts.into_iter().filter(|(_, _, data)| !data.is_empty())
        .map(|(name, filename, data)| {
            (format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\nContent-Type: application/x-pem-file\r\n\r\n"), data)
        }).collect();
    let end = format!("--{boundary}--\r\n");
    let capacity = end.len()
        + parts
            .iter()
            .map(|(header, data)| header.len() + data.len() + 2)
            .sum::<usize>();
    let mut bytes = Zeroizing::new(Vec::with_capacity(capacity));
    for (header, data) in parts {
        bytes.extend_from_slice(header.as_bytes());
        bytes.extend_from_slice(data);
        bytes.extend_from_slice(b"\r\n");
    }
    bytes.extend_from_slice(end.as_bytes());
    Ok(Payload {
        content_type: format!("multipart/form-data; boundary={boundary}"),
        bytes: Bytes::from_owner(bytes),
        sensitive: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn input(domain: &str, email: &str, agree: bool) -> LetsEncryptInput {
        LetsEncryptInput {
            domains: vec![domain.into()],
            email: Some(email.into()),
            agree,
            key_type: Some(KeyType::Ecdsa),
        }
    }

    #[test]
    fn validates_http01_inputs() {
        for domain in [
            "*.example.test",
            "127.0.0.1",
            "::1",
            "Example.test",
            "bad..test",
            "-bad.test",
            "a.123",
        ] {
            assert_eq!(
                input(domain, "mail@example.test", true)
                    .validate()
                    .unwrap_err(),
                "NPM_INVALID_DOMAINS"
            );
        }
        let good = || input("a-b.example.test", "mail@example.test", true);
        assert!(good().validate().is_ok());
        for len in [0, 101] {
            let mut invalid = good();
            invalid.domains.resize(len, "example.test".into());
            assert!(invalid.validate().is_err());
        }
        assert!(
            input("example.test", "bad@@example.test", true)
                .legacy_email()
                .is_err()
        );
        assert!(
            input("example.test", "mail@example.test", false)
                .validate()
                .is_err()
        );
        assert!(positive_id(0).is_err());
        assert!(positive_id(-1).is_err());
    }

    #[test]
    fn selects_timeouts_per_call() {
        let long = Duration::from_secs(900);
        assert_eq!(
            create_letsencrypt_call(
                &input("example.test", "me@example.test", true),
                &NpmVersion {
                    major: 2,
                    minor: 17,
                    revision: 1
                },
            )
            .unwrap()
            .timeout(),
            long
        );
        assert_eq!(renew_call(4).timeout(), long);
        assert_eq!(delete_call(4).timeout(), Duration::from_secs(20));
        assert_eq!(
            Call::new(Method::POST, "/api/nginx/certificates/validate").timeout(),
            Duration::from_secs(20)
        );
    }
}
