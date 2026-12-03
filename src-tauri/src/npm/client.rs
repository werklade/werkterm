use super::{
    NpmCertificate, NpmConnection, NpmSnapshot, Pem, ProxyHost,
    transport::{self, SshTransport},
};
use crate::{
    certs::{
        store::listed_fingerprints,
        view::{escape_ui, now_unix, view_bytes},
    },
    ui_error::{code_of, ui_err},
};
use http::{Method, Request, StatusCode, header};
use http_body_util::{BodyExt, Full};
use hyper::{
    body::{Body, Bytes},
    client::conn::http1,
};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{collections::HashMap, future::Future, io, time::Duration};
use time::{
    OffsetDateTime, PrimitiveDateTime,
    format_description::{
        self,
        well_known::{Rfc2822, Rfc3339},
    },
};
use zeroize::Zeroizing;

const MAX_BODY: usize = 8 * 1024 * 1024;
const MAX_CERTIFICATES: usize = 2000;
const MAX_PEM: usize = 64 * 1024;
const CERTIFICATES: &str = "/api/nginx/certificates?expand=proxy_hosts";

pub(super) struct Token {
    value: Zeroizing<String>,
    expires: i64,
}

impl Token {
    pub(super) fn usable(&self) -> bool {
        self.expires > now_unix() + 60
    }
}

struct Response {
    status: StatusCode,
    retry_after: Option<u64>,
    body: Zeroizing<Vec<u8>>,
}

impl Response {
    fn json<T: DeserializeOwned>(&self) -> Result<T, String> {
        if self.status == StatusCode::TOO_MANY_REQUESTS {
            let mut error = ui_err("NPM_RATE_LIMITED");
            if let Some(seconds) = self.retry_after {
                error = error.arg("retryAfter", seconds.to_string());
            }
            return Err(error.into());
        }
        if !self.status.is_success() {
            return Err(ui_err("NPM_BAD_STATUS")
                .arg("status", self.status.as_u16().to_string())
                .into());
        }
        serde_json::from_slice(&self.body).map_err(|_| ui_err("NPM_BAD_RESPONSE").into())
    }
}

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(super) struct Client<'a> {
    pub(super) connection: &'a NpmConnection,
    pub(super) ssh: Option<&'a SshTransport>,
}

impl Client<'_> {
    async fn request(
        &self,
        path: &'static str,
        body: Option<Zeroizing<Vec<u8>>>,
        token: Option<&Token>,
    ) -> Result<Response, String> {
        tokio::time::timeout(Duration::from_secs(20), self.exchange(path, body, token))
            .await
            .map_err(transport::unreachable)?
    }

    async fn exchange(
        &self,
        path: &'static str,
        body: Option<Zeroizing<Vec<u8>>>,
        token: Option<&Token>,
    ) -> Result<Response, String> {
        let mut request = Request::builder()
            .method(if body.is_some() {
                Method::POST
            } else {
                Method::GET
            })
            .uri(path)
            .header(header::HOST, self.connection.authority())
            .header(header::ACCEPT, "application/json")
            .header(header::CONNECTION, "close");
        if body.is_some() {
            request = request.header(header::CONTENT_TYPE, "application/json");
        }
        if let Some(token) = token {
            let bytes = Zeroizing::new(format!("Bearer {}", token.value.as_str()).into_bytes());
            let mut value = header::HeaderValue::from_maybe_shared(Bytes::from_owner(bytes))
                .map_err(|_| ui_err("NPM_BAD_RESPONSE"))?;
            value.set_sensitive(true);
            request = request.header(header::AUTHORIZATION, value);
        }
        let request = request
            .body(Full::new(body.map_or_else(Bytes::new, Bytes::from_owner)))
            .map_err(|_| ui_err("NPM_INVALID_CONNECTION"))?;
        let stream = transport::open(self.connection, self.ssh).await?;
        let (mut sender, driver) = http1::handshake(TokioIo::new(stream))
            .await
            .map_err(transport::unreachable)?;
        let _driver = AbortOnDrop(tokio::spawn(async move {
            let _ = driver.await;
        }));
        let response = sender.send_request(request).await.map_err(http_error)?;
        let (parts, mut incoming) = response.into_parts();
        let size_hint = incoming.size_hint();
        if size_hint.lower() > MAX_BODY as u64 {
            return Err(ui_err("NPM_TOO_LARGE").into());
        }
        let expected = size_hint.upper().or_else(|| {
            parts
                .headers
                .get(header::CONTENT_LENGTH)?
                .to_str()
                .ok()?
                .parse()
                .ok()
        });
        let capacity = expected.unwrap_or(0).min(MAX_BODY as u64) as usize;
        let mut body = Zeroizing::new(Vec::with_capacity(capacity));
        while let Some(frame) = incoming.frame().await {
            if let Ok(data) = frame.map_err(http_error)?.into_data() {
                if data.len() > MAX_BODY - body.len() {
                    return Err(ui_err("NPM_TOO_LARGE").into());
                }
                let required = body.len() + data.len();
                if required > body.capacity() {
                    let capacity = (body.capacity() * 2).max(required).min(MAX_BODY);
                    // Replacing the buffer wipes the previous allocation before freeing it.
                    let mut larger = Zeroizing::new(Vec::with_capacity(capacity));
                    larger.extend_from_slice(&body);
                    body = larger;
                }
                body.extend_from_slice(&data);
            }
        }
        Ok(Response {
            status: parts.status,
            retry_after: parts
                .headers
                .get(header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(retry_after_seconds),
            body,
        })
    }

    pub(super) async fn fetch<F: Future<Output = Result<Zeroizing<String>, String>>>(
        &self,
        token: &mut Option<Token>,
        code: Option<Zeroizing<String>>,
        store_base_dir: Option<String>,
        password: impl Fn() -> F,
    ) -> Result<NpmSnapshot, String> {
        let VersionResponse { version } = self.request("/api/", None, None).await?.json()?;
        let used_cached_token = token.as_ref().is_some_and(Token::usable);
        if !used_cached_token {
            *token = None;
            *token = Some(
                self.login(password().await?, code.as_deref().map(String::as_str))
                    .await?,
            );
        }
        let mut response = self.request(CERTIFICATES, None, token.as_ref()).await?;
        if used_cached_token && response.status == StatusCode::UNAUTHORIZED {
            *token = None;
            *token = Some(
                self.login(password().await?, code.as_deref().map(String::as_str))
                    .await?,
            );
            response = self.request(CERTIFICATES, None, token.as_ref()).await?;
        }
        match response.status {
            StatusCode::UNAUTHORIZED => {
                *token = None;
                return Err(ui_err("NPM_AUTH_FAILED").into());
            }
            StatusCode::FORBIDDEN => return Err(ui_err("NPM_FORBIDDEN").into()),
            _ => {}
        }
        tokio::task::spawn_blocking(move || snapshot(response, version, store_base_dir.as_deref()))
            .await
            .map_err(|_| ui_err("NPM_BAD_RESPONSE"))?
    }

    async fn login(
        &self,
        password: Zeroizing<String>,
        code: Option<&str>,
    ) -> Result<Token, String> {
        #[derive(Serialize)]
        struct Credentials<'a> {
            identity: &'a str,
            secret: &'a str,
        }
        #[derive(Serialize)]
        struct TwoFactor<'a> {
            challenge_token: &'a str,
            code: &'a str,
        }
        let body = encode(&Credentials {
            identity: &self.connection.email,
            secret: &password,
        })?;
        drop(password);
        let response = self.request("/api/tokens", Some(body), None).await?;
        if matches!(
            response.status,
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ) {
            return Err(ui_err("NPM_AUTH_FAILED").into());
        }
        let login: Login = response.json()?;
        if !login.requires_2fa {
            return login.token();
        }
        let challenge = login
            .challenge_token
            .filter(|value| !value.is_empty())
            .ok_or_else(|| ui_err("NPM_BAD_RESPONSE"))?;
        let code = code.ok_or_else(|| ui_err("NPM_2FA_REQUIRED"))?;
        let body = encode(&TwoFactor {
            challenge_token: &challenge,
            code,
        })?;
        let response = self.request("/api/tokens/2fa", Some(body), None).await?;
        if matches!(
            response.status,
            StatusCode::BAD_REQUEST
                | StatusCode::UNAUTHORIZED
                | StatusCode::FORBIDDEN
                | StatusCode::UNPROCESSABLE_ENTITY
        ) {
            return Err(ui_err("NPM_2FA_FAILED").into());
        }
        response.json::<Login>()?.token()
    }
}

fn retry_after_seconds(value: &str) -> Option<u64> {
    value.parse().ok().or_else(|| {
        let retry = OffsetDateTime::parse(value, &Rfc2822)
            .ok()?
            .unix_timestamp();
        Some(retry.saturating_sub(now_unix()).max(0) as u64)
    })
}

fn http_error(error: hyper::Error) -> String {
    if error.is_parse() || error.is_incomplete_message() {
        ui_err("NPM_BAD_RESPONSE").into()
    } else {
        transport::unreachable(error)
    }
}

#[derive(Default)]
struct CountingWriter(usize);

impl io::Write for CountingWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self
            .0
            .checked_add(bytes.len())
            .ok_or_else(|| io::Error::other("JSON length exceeds usize"))?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn encode(value: &impl Serialize) -> Result<Zeroizing<Vec<u8>>, String> {
    let bad_response = |_| ui_err("NPM_BAD_RESPONSE");
    let mut count = CountingWriter::default();
    serde_json::to_writer(&mut count, value).map_err(bad_response)?;
    let mut buffer = Zeroizing::new(Vec::with_capacity(count.0));
    let capacity = buffer.capacity();
    serde_json::to_writer(&mut *buffer, value).map_err(bad_response)?;
    debug_assert_eq!(buffer.capacity(), capacity);
    Ok(buffer)
}

#[cfg(test)]
#[test]
fn encode_preserves_capacity() {
    let value = serde_json::json!({"secret": "\"\\\n\t🔑".repeat(100)});
    let expected = serde_json::to_vec(&value).unwrap();
    let initial_capacity = Vec::<u8>::with_capacity(expected.len()).capacity();
    let encoded = encode(&value).unwrap();
    assert_eq!(encoded.as_slice(), expected);
    assert_eq!(encoded.capacity(), initial_capacity);
}

fn secret<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Zeroizing<String>>, D::Error> {
    Option::<String>::deserialize(deserializer).map(|value| value.map(Zeroizing::new))
}

#[derive(Deserialize)]
struct Login {
    #[serde(default)]
    requires_2fa: bool,
    #[serde(default, deserialize_with = "secret")]
    challenge_token: Option<Zeroizing<String>>,
    #[serde(default, deserialize_with = "secret")]
    token: Option<Zeroizing<String>>,
    expires: Option<String>,
}

impl Login {
    fn token(self) -> Result<Token, String> {
        let bad = || ui_err("NPM_BAD_RESPONSE");
        let value = self
            .token
            .filter(|value| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_graphic()))
            .ok_or_else(bad)?;
        let expiry = self.expires.ok_or_else(bad)?;
        let expires = OffsetDateTime::parse(&expiry, &Rfc3339)
            .map_err(|_| bad())?
            .unix_timestamp();
        Ok(Token { value, expires })
    }
}

#[derive(Deserialize)]
struct VersionResponse {
    version: Version,
}

#[derive(Deserialize)]
struct Version {
    major: u32,
    minor: u32,
    revision: u32,
}

#[derive(Deserialize)]
struct RawCertificate {
    id: i64,
    nice_name: String,
    provider: String,
    domain_names: Vec<String>,
    expires_on: Option<String>,
    meta: Option<Meta>,
    #[serde(default)]
    proxy_hosts: Vec<RawProxyHost>,
}

#[derive(Default, Deserialize)]
struct Meta {
    #[serde(default, deserialize_with = "secret")]
    certificate: Option<Zeroizing<String>>,
    key_type: Option<String>,
    dns_provider: Option<String>,
}

#[derive(Deserialize)]
struct RawProxyHost {
    id: i64,
    domain_names: Vec<String>,
    enabled: SqlBool,
    ssl_forced: SqlBool,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SqlBool {
    Boolean(bool),
    Integer(Bit),
}

#[derive(Deserialize)]
#[serde(try_from = "u8")]
struct Bit(bool);

impl TryFrom<u8> for Bit {
    type Error = &'static str;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self(false)),
            1 => Ok(Self(true)),
            _ => Err("expected 0 or 1"),
        }
    }
}

impl SqlBool {
    fn get(self) -> bool {
        match self {
            Self::Boolean(value) | Self::Integer(Bit(value)) => value,
        }
    }
}

fn domains(names: Vec<String>) -> Vec<String> {
    names
        .into_iter()
        .take(100)
        .map(|name| escape_ui(&name))
        .collect()
}

fn parse_pem(pem: &str, now: i64) -> Result<Pem, String> {
    if pem.len() > MAX_PEM {
        return Err(ui_err("NPM_TOO_LARGE").into());
    }
    if !pem.contains("-----BEGIN CERTIFICATE-----") {
        return Err(ui_err("CERT_UNRECOGNISED").into());
    }
    let leaf = view_bytes(pem.as_bytes(), None, now)?
        .certificates
        .into_iter()
        .next()
        .filter(|cert| !cert.parse_error)
        .ok_or_else(|| ui_err("CERT_UNRECOGNISED"))?;
    Ok(Pem {
        subject: leaf.subject,
        issuer: leaf.issuer,
        not_before: leaf.not_before,
        not_after: leaf.not_after,
        sha256: leaf.sha256.replace(':', "").to_ascii_lowercase(),
        self_signed: leaf.self_signed,
    })
}

fn snapshot(
    response: Response,
    version: Version,
    store: Option<&str>,
) -> Result<NpmSnapshot, String> {
    let raw: Vec<RawCertificate> = response.json()?;
    let now = now_unix();
    let truncated = raw.len() > MAX_CERTIFICATES;
    let date_format =
        format_description::parse_borrowed::<2>("[year]-[month]-[day] [hour]:[minute]:[second]")
            .expect("valid NPM date format");
    let mut certificates: Vec<_> = raw
        .into_iter()
        .take(MAX_CERTIFICATES)
        .map(|raw| {
            let meta = raw.meta.unwrap_or_default();
            let (pem, pem_error) = match meta.certificate.as_deref().filter(|pem| !pem.is_empty()) {
                Some(data) => match parse_pem(data.as_str(), now) {
                    Ok(pem) => (Some(pem), None),
                    Err(error) => (None, code_of(&error).map(str::to_owned)),
                },
                None => (None, None),
            };
            NpmCertificate {
                id: raw.id,
                nice_name: escape_ui(&raw.nice_name),
                provider: escape_ui(&raw.provider),
                domain_names: domains(raw.domain_names),
                expires_on: raw.expires_on.and_then(|date| {
                    PrimitiveDateTime::parse(&date, &date_format)
                        .ok()
                        .map(|date| date.assume_utc().unix_timestamp())
                }),
                key_type: meta.key_type.map(|value| escape_ui(&value)),
                dns_provider: meta.dns_provider.map(|value| escape_ui(&value)),
                proxy_hosts: raw
                    .proxy_hosts
                    .into_iter()
                    .take(200)
                    .map(|host| ProxyHost {
                        id: host.id,
                        domain_names: domains(host.domain_names),
                        enabled: host.enabled.get(),
                        ssl_forced: host.ssl_forced.get(),
                    })
                    .collect(),
                pem,
                pem_error,
                local_match: None,
            }
        })
        .collect();
    if let Some(base) = store
        && certificates
            .iter()
            .any(|cert| cert.provider == "other" && cert.pem.is_some())
    {
        let mut local = HashMap::new();
        for (fingerprint, folder, project) in listed_fingerprints(base) {
            local
                .entry(fingerprint)
                .or_insert(super::LocalMatch { folder, project });
        }
        for cert in certificates
            .iter_mut()
            .filter(|cert| cert.provider == "other")
        {
            cert.local_match = cert
                .pem
                .as_ref()
                .and_then(|pem| local.get(&pem.sha256))
                .cloned();
        }
    }
    Ok(NpmSnapshot {
        version: format!("{}.{}.{}", version.major, version.minor, version.revision),
        fetched_at: now,
        certificates,
        truncated,
    })
}
