use super::{
    Level, NpmCertificate, NpmConnection, NpmHostSummary, NpmPermissions, NpmSnapshot, Pem,
    ProxyHost, Visibility,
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
pub(super) const CERTIFICATES: &str = "/api/nginx/certificates";
const CERTIFICATE_LIST: &str = "/api/nginx/certificates?expand=proxy_hosts";
const PROXY_HOST_LIST: &str = "/api/nginx/proxy-hosts?expand=certificate";
const ME: &str = "/api/users/me?expand=permissions";

#[derive(Clone, Copy)]
pub(super) enum Timeout {
    Default,
    LetsEncrypt,
}

impl Timeout {
    pub(super) const fn duration(self) -> Duration {
        match self {
            Self::Default => Duration::from_secs(20),
            Self::LetsEncrypt => Duration::from_secs(15 * 60),
        }
    }
}

#[derive(Clone)]
pub(super) struct Payload {
    pub(super) content_type: String,
    pub(super) bytes: Bytes,
    pub(super) sensitive: bool,
}

impl Payload {
    fn json(value: &impl Serialize, sensitive: bool) -> Result<Self, String> {
        Ok(Self {
            content_type: "application/json".into(),
            bytes: Bytes::from_owner(encode(value)?),
            sensitive,
        })
    }
}

pub(super) struct Call {
    method: Method,
    path: String,
    payload: Option<Payload>,
    timeout: Timeout,
}

impl Call {
    pub(super) fn new(method: Method, path: impl Into<String>) -> Self {
        Self {
            method,
            path: path.into(),
            payload: None,
            timeout: Timeout::Default,
        }
    }

    pub(super) fn json(mut self, value: &impl Serialize) -> Result<Self, String> {
        self.payload = Some(Payload::json(value, false)?);
        Ok(self)
    }

    pub(super) fn with_payload(mut self, payload: Payload) -> Self {
        self.payload = Some(payload);
        self
    }

    #[cfg(test)]
    pub(super) fn timeout(&self) -> Duration {
        self.timeout.duration()
    }

    pub(super) fn letsencrypt(mut self) -> Self {
        self.timeout = Timeout::LetsEncrypt;
        self
    }
}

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
    sensitive: bool,
}

impl Response {
    fn check(&self, token: Option<&Token>) -> Result<(), String> {
        match self.status {
            StatusCode::BAD_REQUEST => {
                // Responses to login and multipart requests can echo submitted secrets.
                let message = if self.sensitive {
                    String::new()
                } else {
                    self.rejection_message(token)
                };
                return Err(ui_err("NPM_REJECTED").arg("message", message).into());
            }
            StatusCode::FORBIDDEN => return Err(ui_err("NPM_FORBIDDEN").into()),
            StatusCode::NOT_FOUND => return Err(ui_err("NPM_NOT_FOUND").into()),
            _ => {}
        }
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
        Ok(())
    }

    fn rejection_message(&self, token: Option<&Token>) -> String {
        #[derive(Deserialize)]
        struct Rejection {
            error: RejectionError,
        }
        #[derive(Deserialize)]
        struct RejectionError {
            #[serde(default, deserialize_with = "secret")]
            message: Option<Zeroizing<String>>,
        }
        let Some(message) = serde_json::from_slice::<Rejection>(&self.body)
            .ok()
            .and_then(|value| value.error.message)
        else {
            return String::new();
        };
        if message.contains("PRIVATE KEY")
            || token.is_some_and(|token| message.contains(token.value.as_str()))
        {
            return String::new();
        }
        escape_ui(
            &message
                .chars()
                .filter(|ch| !ch.is_control())
                .take(300)
                .collect::<String>(),
        )
    }

    fn json<T: DeserializeOwned>(&self, token: Option<&Token>) -> Result<T, String> {
        self.check(token)?;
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
    async fn request(&self, call: &Call, token: Option<&Token>) -> Result<Response, String> {
        self.request_tracked(call, token, &mut false).await
    }

    async fn request_tracked(
        &self,
        call: &Call,
        token: Option<&Token>,
        dispatched: &mut bool,
    ) -> Result<Response, String> {
        let response = tokio::time::timeout(
            call.timeout.duration(),
            self.exchange(call, token, dispatched),
        )
        .await
        .map_err(transport::unreachable)??;
        *dispatched = false;
        Ok(response)
    }

    async fn exchange(
        &self,
        call: &Call,
        token: Option<&Token>,
        dispatched: &mut bool,
    ) -> Result<Response, String> {
        let mut request = Request::builder()
            .method(&call.method)
            .uri(&call.path)
            .header(header::HOST, self.connection.authority())
            .header(header::ACCEPT, "application/json")
            .header(header::CONNECTION, "close");
        if let Some(payload) = &call.payload {
            request = request.header(header::CONTENT_TYPE, &payload.content_type);
        }
        if let Some(token) = token {
            let bytes = Zeroizing::new(format!("Bearer {}", token.value.as_str()).into_bytes());
            let mut value = header::HeaderValue::from_maybe_shared(Bytes::from_owner(bytes))
                .map_err(|_| ui_err("NPM_BAD_RESPONSE"))?;
            value.set_sensitive(true);
            request = request.header(header::AUTHORIZATION, value);
        }
        let request = request
            .body(Full::new(
                call.payload
                    .as_ref()
                    .map_or_else(Bytes::new, |payload| payload.bytes.clone()),
            ))
            .map_err(|_| ui_err("NPM_INVALID_CONNECTION"))?;
        let stream = transport::open(self.connection, self.ssh).await?;
        let (mut sender, driver) = http1::handshake(TokioIo::new(stream))
            .await
            .map_err(transport::unreachable)?;
        let _driver = AbortOnDrop(tokio::spawn(async move {
            let _ = driver.await;
        }));
        *dispatched = true;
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
            sensitive: call
                .payload
                .as_ref()
                .is_some_and(|payload| payload.sensitive),
        })
    }

    pub(super) fn authenticated<'a, F>(
        &'a self,
        token: &'a mut Option<Token>,
        code: Option<Zeroizing<String>>,
        password: F,
    ) -> Authenticated<'a, F> {
        Authenticated {
            client: self,
            token,
            code,
            password,
            first_request: true,
        }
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
        let body = Payload::json(
            &Credentials {
                identity: &self.connection.email,
                secret: &password,
            },
            true,
        )?;
        drop(password);
        let response = self
            .request(
                &Call::new(Method::POST, "/api/tokens").with_payload(body),
                None,
            )
            .await?;
        if matches!(
            response.status,
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ) {
            return Err(ui_err("NPM_AUTH_FAILED").into());
        }
        let login: Login = response.json(None)?;
        if !login.requires_2fa {
            return login.token();
        }
        let challenge = login
            .challenge_token
            .filter(|value| !value.is_empty())
            .ok_or_else(|| ui_err("NPM_BAD_RESPONSE"))?;
        let code = code.ok_or_else(|| ui_err("NPM_2FA_REQUIRED"))?;
        let body = Payload::json(
            &TwoFactor {
                challenge_token: &challenge,
                code,
            },
            true,
        )?;
        let response = self
            .request(
                &Call::new(Method::POST, "/api/tokens/2fa").with_payload(body),
                None,
            )
            .await?;
        if matches!(
            response.status,
            StatusCode::BAD_REQUEST
                | StatusCode::UNAUTHORIZED
                | StatusCode::FORBIDDEN
                | StatusCode::UNPROCESSABLE_ENTITY
        ) {
            return Err(ui_err("NPM_2FA_FAILED").into());
        }
        response.json::<Login>(None)?.token()
    }
}

pub(super) struct Authenticated<'a, F> {
    client: &'a Client<'a>,
    token: &'a mut Option<Token>,
    code: Option<Zeroizing<String>>,
    password: F,
    first_request: bool,
}

impl<F, P> Authenticated<'_, F>
where
    F: Fn() -> P,
    P: Future<Output = Result<Zeroizing<String>, String>>,
{
    async fn login(&mut self) -> Result<(), String> {
        *self.token = None;
        *self.token = Some(
            self.client
                .login(
                    (self.password)().await?,
                    self.code.as_ref().map(|code| code.as_str()),
                )
                .await?,
        );
        Ok(())
    }

    async fn request(&mut self, call: &Call, dispatched: &mut bool) -> Result<Response, String> {
        let first = std::mem::take(&mut self.first_request);
        if !self.token.as_ref().is_some_and(|token| {
            if first {
                token.usable()
            } else {
                token.expires > now_unix()
            }
        }) {
            self.login().await?;
        }
        let mut response = self
            .client
            .request_tracked(call, self.token.as_ref(), dispatched)
            .await?;
        if response.status == StatusCode::UNAUTHORIZED {
            self.login().await?;
            response = self
                .client
                .request_tracked(call, self.token.as_ref(), dispatched)
                .await?;
        }
        if response.status == StatusCode::UNAUTHORIZED {
            *self.token = None;
            return Err(ui_err("NPM_AUTH_FAILED").into());
        }
        Ok(response)
    }

    pub(super) async fn json<T: DeserializeOwned>(&mut self, call: Call) -> Result<T, String> {
        self.request(&call, &mut false)
            .await?
            .json(self.token.as_ref())
    }

    pub(super) async fn send(&mut self, call: Call) -> Result<(), String> {
        self.request(&call, &mut false)
            .await?
            .check(self.token.as_ref())
    }

    async fn create_response(&mut self, call: Call) -> Result<Response, String> {
        let mut dispatched = false;
        let result = tokio::time::timeout(
            call.timeout.duration(),
            self.request(&call, &mut dispatched),
        )
        .await
        .map_err(transport::unreachable)
        .and_then(|result| result);
        result.map_err(|error| {
            if dispatched {
                ui_err("NPM_WRITE_UNCERTAIN").into()
            } else {
                error
            }
        })
    }

    pub(super) async fn create(&mut self, call: Call) -> Result<(), String> {
        self.create_response(call).await?.check(self.token.as_ref())
    }

    pub(super) async fn create_json<T: DeserializeOwned>(
        &mut self,
        call: Call,
    ) -> Result<T, String> {
        let response = self.create_response(call).await?;
        response.check(self.token.as_ref())?;
        serde_json::from_slice(&response.body).map_err(|_| ui_err("NPM_WRITE_UNCERTAIN").into())
    }

    pub(super) async fn me(&mut self) -> Result<User, String> {
        self.json(Call::new(Method::GET, ME)).await
    }

    async fn certificates(&mut self) -> Result<Vec<RawCertificate>, String> {
        self.json(Call::new(Method::GET, CERTIFICATE_LIST)).await
    }

    pub(super) async fn certificate_provider(&mut self, id: i64) -> Result<Option<String>, String> {
        Ok(self
            .certificates()
            .await?
            .into_iter()
            .find(|cert| cert.id == id)
            .map(|cert| cert.provider))
    }

    pub(super) async fn hosts(
        &mut self,
        user: &User,
        permissions: &NpmPermissions,
    ) -> Result<(Vec<NpmHostSummary>, bool), String> {
        if permissions.proxy_hosts == Level::Hidden {
            return Ok((Vec::new(), false));
        }
        let raw: Vec<RawHostSummary> = self.json(Call::new(Method::GET, PROXY_HOST_LIST)).await?;
        let truncated = raw.len() > MAX_CERTIFICATES;
        let hosts = raw
            .into_iter()
            .take(MAX_CERTIFICATES)
            .map(|host| {
                let editable = permissions.admin
                    || (permissions.proxy_hosts == Level::Manage
                        && (permissions.visibility == Visibility::All
                            || host.owner_user_id == user.id
                            || permissions.proxy_host_ids.contains(&host.host.id)));
                NpmHostSummary {
                    id: host.host.id,
                    domain_names: domains(host.host.domain_names),
                    enabled: host.host.enabled.get(),
                    certificate_id: host.certificate_id,
                    ssl_forced: host.host.ssl_forced.get(),
                    http2: host.http2_support.get(),
                    hsts: host.hsts_enabled.get(),
                    editable,
                }
            })
            .collect();
        Ok((hosts, truncated))
    }

    pub(super) async fn fetch(&mut self, store: Option<String>) -> Result<NpmSnapshot, String> {
        let VersionResponse { version } = self
            .client
            .request(&Call::new(Method::GET, "/api/"), None)
            .await?
            .json(None)?;
        let certificates = self.certificates().await?;
        let user = self.me().await?;
        let permissions = user.permissions();
        let (proxy_hosts, hosts_truncated) = self.hosts(&user, &permissions).await?;
        tokio::task::spawn_blocking(move || {
            snapshot(
                certificates,
                version,
                store.as_deref(),
                permissions,
                proxy_hosts,
                hosts_truncated,
            )
        })
        .await
        .map_err(|_| ui_err("NPM_BAD_RESPONSE").into())
    }
}

#[derive(Deserialize)]
pub(super) struct User {
    id: i64,
    roles: Vec<String>,
    permissions: Option<RawPermissions>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawPermissions {
    visibility: Visibility,
    certificates: Level,
    proxy_hosts: Level,
    meta: Option<PermissionMeta>,
}

#[derive(Deserialize)]
struct PermissionMeta {
    #[serde(default)]
    proxy_host_ids: Vec<i64>,
}

impl User {
    pub(super) fn permissions(&self) -> NpmPermissions {
        let admin = self.roles.iter().any(|role| role == "admin");
        let raw = self.permissions.as_ref();
        NpmPermissions {
            admin,
            certificates: if admin {
                Level::Manage
            } else {
                raw.map_or(Level::Hidden, |raw| raw.certificates)
            },
            proxy_hosts: if admin {
                Level::Manage
            } else {
                raw.map_or(Level::Hidden, |raw| raw.proxy_hosts)
            },
            visibility: raw.map_or(Visibility::User, |raw| raw.visibility),
            proxy_host_ids: raw
                .and_then(|raw| raw.meta.as_ref())
                .map_or_else(Vec::new, |meta| meta.proxy_host_ids.clone()),
        }
    }
}

#[derive(Deserialize)]
struct RawHostSummary {
    #[serde(flatten)]
    host: RawProxyHost,
    owner_user_id: i64,
    certificate_id: i64,
    http2_support: SqlBool,
    hsts_enabled: SqlBool,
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
    raw: Vec<RawCertificate>,
    version: Version,
    store: Option<&str>,
    permissions: NpmPermissions,
    proxy_hosts: Vec<NpmHostSummary>,
    hosts_truncated: bool,
) -> NpmSnapshot {
    let now = now_unix();
    let truncated = raw.len() > MAX_CERTIFICATES || hosts_truncated;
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
    NpmSnapshot {
        version: format!("{}.{}.{}", version.major, version.minor, version.revision),
        fetched_at: now,
        certificates,
        truncated,
        permissions,
        proxy_hosts,
    }
}
