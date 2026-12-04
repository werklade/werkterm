use super::*;
use crate::{certs::view::now_unix, sessions::SavedSession, ui_error::code_of};
use rustls::{ServerConfig, crypto, pki_types::PrivatePkcs8KeyDer};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
};
use tokio_rustls::TlsAcceptor;

const VERSION: &str = "/api/";
const LOGIN: &str = "/api/tokens";
const SECOND_FACTOR: &str = "/api/tokens/2fa";
const ME: &str = "/api/users/me?expand=permissions";
const HOSTS: &str = "/api/nginx/proxy-hosts?expand=certificate";
const CERTS: &str = "/api/nginx/certificates?expand=proxy_hosts";

struct Step {
    path: &'static str,
    status: u16,
    headers: &'static str,
    body: String,
    method: &'static str,
    request_body: Option<Value>,
    multipart: Option<MultipartExpectation>,
    block_response: Option<tokio::sync::oneshot::Sender<()>>,
    delay_response: Option<tokio::sync::oneshot::Receiver<()>>,
    drop_response: bool,
}

fn step(path: &'static str, status: u16, body: Value) -> Step {
    Step {
        path,
        status,
        headers: "",
        body: body.to_string(),
        method: if matches!(path, LOGIN | SECOND_FACTOR) {
            "POST"
        } else {
            "GET"
        },
        request_body: None,
        multipart: None,
        block_response: None,
        delay_response: None,
        drop_response: false,
    }
}

fn version() -> Step {
    version_at(17, 1)
}

fn version_at(minor: u32, revision: u32) -> Step {
    step(
        VERSION,
        200,
        json!({"version":{"major":2,"minor":minor,"revision":revision}}),
    )
}

fn login(path: &'static str) -> Step {
    let expires = time::OffsetDateTime::now_utc() + time::Duration::hours(1);
    step(
        path,
        200,
        json!({
            "token":"test-token",
            "expires":expires.format(&time::format_description::well_known::Rfc3339).unwrap()
        }),
    )
}

fn empty() -> Step {
    step(CERTS, 200, json!([]))
}

enum Listener {
    Tcp(TcpListener),
    InMemory(tokio::sync::mpsc::Receiver<tokio::io::DuplexStream>),
}

impl Listener {
    async fn accept(&mut self) -> Box<dyn transport::Stream> {
        match self {
            Self::Tcp(listener) => Box::new(listener.accept().await.unwrap().0),
            Self::InMemory(streams) => Box::new(streams.recv().await.unwrap()),
        }
    }
}

fn hidden_user() -> Step {
    step(ME, 200, json!({"id": 7, "roles": [], "permissions": null}))
}

async fn serve(
    steps: Vec<Step>,
    tls: Option<TlsAcceptor>,
    rejected_handshakes: usize,
) -> (NpmConnection, JoinHandle<()>) {
    let steps = steps
        .into_iter()
        .flat_map(|step| {
            let me = (step.path == CERTS && step.status == 200 && step.body.starts_with('['))
                .then(hidden_user);
            std::iter::once(step).chain(me)
        })
        .collect();
    serve_exact(steps, tls, rejected_handshakes).await
}

async fn serve_exact(
    steps: Vec<Step>,
    tls: Option<TlsAcceptor>,
    rejected_handshakes: usize,
) -> (NpmConnection, JoinHandle<()>) {
    let (mut listener, port, test_streams) = match TcpListener::bind("127.0.0.1:0").await {
        Ok(listener) => {
            let port = listener.local_addr().unwrap().port();
            (Listener::Tcp(listener), port, None)
        }
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            // Exercise the same HTTP and TLS code when loopback is blocked by the sandbox.
            let (send, receive) = tokio::sync::mpsc::channel(1);
            (Listener::InMemory(receive), 81, Some(send))
        }
        Err(error) => panic!("fixture could not bind loopback: {error}"),
    };
    let conn = NpmConnection {
        id: "fixture".into(),
        name: "Fixture".into(),
        transport: if tls.is_some() {
            Transport::Https
        } else {
            Transport::Http
        },
        session_id: None,
        host: "127.0.0.1".into(),
        port,
        email: "fixture@example.test".into(),
        pinned_sha256: None,
        allow_http: tls.is_none(),
        test_streams,
    };
    let task = tokio::spawn(async move {
        if let Some(tls) = &tls {
            for _ in 0..rejected_handshakes {
                let socket = listener.accept().await;
                assert!(tls.accept(socket).await.is_err());
            }
        }
        let mut _blocked_socket = None;
        for step in steps {
            let socket = listener.accept().await;
            let socket: Box<dyn transport::Stream> = if let Some(tls) = &tls {
                Box::new(tls.accept(socket).await.unwrap())
            } else {
                socket
            };
            let mut socket = BufReader::new(socket);
            let mut line = String::new();
            socket.read_line(&mut line).await.unwrap();
            let post = matches!(step.path, LOGIN | SECOND_FACTOR);
            let method = step.method;
            assert_eq!(line.trim_end(), format!("{method} {} HTTP/1.1", step.path));
            let mut length = 0;
            let mut authorized = false;
            let mut accepts_json = false;
            let mut closes = false;
            let mut content_type = String::new();
            loop {
                line.clear();
                assert_ne!(socket.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                let (name, value) = line.trim_end().split_once(':').unwrap();
                match name.to_ascii_lowercase().as_str() {
                    "content-length" => length = value.trim().parse().unwrap(),
                    "authorization" => {
                        assert_eq!(value.trim(), "Bearer test-token");
                        authorized = true;
                    }
                    "accept" => accepts_json = value.trim() == "application/json",
                    "content-type" => content_type = value.trim().to_owned(),
                    "connection" => closes = value.trim() == "close",
                    "host" => assert_eq!(value.trim(), format!("127.0.0.1:{port}")),
                    _ => {}
                }
            }
            assert!(accepts_json && closes);
            assert_eq!(
                authorized,
                !matches!(step.path, VERSION | LOGIN | SECOND_FACTOR)
            );
            let mut body = Zeroizing::new(vec![0; length]);
            socket.read_exact(&mut body).await.unwrap();
            if let Some(expected) = &step.multipart {
                expected.check(&content_type, &body);
            } else if let Some(expected) = &step.request_body {
                assert_eq!(content_type, "application/json");
                assert_eq!(&serde_json::from_slice::<Value>(&body).unwrap(), expected);
            } else if !post {
                assert_eq!(length, 0);
            }
            if post {
                let body: Value = serde_json::from_slice(&body).unwrap();
                if step.path == LOGIN {
                    assert_eq!(
                        body,
                        json!({"identity":"fixture@example.test","secret":"test-password"})
                    );
                } else {
                    assert_eq!(body["challenge_token"], "challenge");
                    assert!(matches!(body["code"].as_str(), Some("123456" | "000000")));
                }
            }
            let mut socket = socket.into_inner();
            if step.drop_response {
                continue;
            }
            if let Some(release) = step.delay_response {
                step.block_response.unwrap().send(()).unwrap();
                release.await.unwrap();
            } else if let Some(started) = step.block_response {
                _blocked_socket = Some(socket);
                started.send(()).unwrap();
                continue;
            }
            let chunked = step.headers.contains("Transfer-Encoding");
            let framing = if chunked {
                String::new()
            } else {
                format!("Content-Length: {}\r\n", step.body.len())
            };
            socket
                .write_all(
                    format!(
                        "HTTP/1.1 {} Fixture\r\n{framing}{}Connection: close\r\n\r\n",
                        step.status, step.headers
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
            if chunked {
                for chunk in step.body.as_bytes().chunks(4096) {
                    if socket
                        .write_all(format!("{:x}\r\n", chunk.len()).as_bytes())
                        .await
                        .is_err()
                        || socket.write_all(chunk).await.is_err()
                        || socket.write_all(b"\r\n").await.is_err()
                    {
                        break;
                    }
                }
                let _ = socket.write_all(b"0\r\n\r\n").await;
            } else {
                // A client enforcing its header/body limit may close while a large body is sent.
                let _ = socket.write_all(step.body.as_bytes()).await;
            }
            let _ = socket.shutdown().await;
        }
    });
    (conn, task)
}

async fn fetch(
    manager: &NpmManager,
    conn: &NpmConnection,
    code: Option<&str>,
    store: Option<String>,
) -> Result<NpmSnapshot, String> {
    run(manager, conn, code, store, write::Operation::Fetch)
        .await?
        .into_snapshot()
}

async fn run(
    manager: &NpmManager,
    conn: &NpmConnection,
    code: Option<&str>,
    store: Option<String>,
    operation: write::Operation,
) -> Result<NpmWriteResult, String> {
    conn.validate()?;
    operation.validate()?;
    manager
        .slot(&conn.id)
        .run(
            manager,
            None,
            conn.clone(),
            async move |client, token, cancellation| {
                let code = code.map(|code| Zeroizing::new(code.to_owned()));
                let mut auth = client.authenticated(token, code, || async {
                    Ok(Zeroizing::new("test-password".into()))
                });
                operation.run(&mut auth, store, cancellation).await
            },
        )
        .await
}

async fn finish(server: JoinHandle<()>) {
    tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap();
}

async fn expect_error(steps: Vec<Step>, code: Option<&str>, expected: &str) -> String {
    let (conn, server) = serve(steps, None, 0).await;
    let err = fetch(&NpmManager::default(), &conn, code, None)
        .await
        .unwrap_err();
    assert_eq!(code_of(&err), Some(expected), "{err}");
    finish(server).await;
    err
}

#[tokio::test]
async fn version_and_login_token_reuse_and_disconnect() {
    let (conn, server) = serve(
        vec![
            version(),
            login(LOGIN),
            empty(),
            version(),
            empty(),
            version(),
            login(LOGIN),
            empty(),
            version(),
            login(LOGIN),
            empty(),
        ],
        None,
        0,
    )
    .await;
    let manager = NpmManager::default();
    let (first, second) = tokio::join!(
        fetch(&manager, &conn, None, None),
        fetch(&manager, &conn, None, None),
    );
    for snapshot in [first.unwrap(), second.unwrap()] {
        assert_eq!(
            serde_json::to_value(snapshot.version).unwrap(),
            json!({"major": 2, "minor": 17, "revision": 1})
        );
        assert!(snapshot.certificates.is_empty());
        assert!(!snapshot.truncated);
        assert!(snapshot.fetched_at <= now_unix());
    }
    manager.disconnect(&conn.id).await;
    fetch(&manager, &conn, None, None).await.unwrap();
    manager.disconnect_all().await;
    fetch(&manager, &conn, None, None).await.unwrap();
    finish(server).await;
}

#[tokio::test]
async fn disconnect_signals_cancellation_before_waiting_for_connection_lock() {
    let manager = NpmManager::default();
    let slot = manager.slot("fixture");
    let guard = slot.state.lock().await;
    let disconnect = manager.disconnect("fixture");
    tokio::pin!(disconnect);

    tokio::select! {
        biased;
        () = &mut disconnect => panic!("disconnect returned while the connection lock was held"),
        () = std::future::ready(()) => {}
    }
    assert!(*slot.cancel.borrow());

    drop(guard);
    disconnect.await;
}

#[test]
fn password_commands_validate_npm_account_ids() {
    for id in ["", "npm:fixture", "a/b", "a b", "ä", &"a".repeat(65)] {
        let error = password_account(id).unwrap_err();
        assert_eq!(code_of(&error), Some("NPM_INVALID_CONNECTION"));
    }
    for id in ["a", "Npm_test-123", &"a".repeat(64)] {
        assert_eq!(password_account(id).unwrap(), format!("npm:{id}"));
    }
}

#[tokio::test]
async fn setting_password_invalidates_cached_token() {
    let (conn, server) = serve(
        vec![
            version(),
            login(LOGIN),
            empty(),
            version(),
            login(LOGIN),
            empty(),
        ],
        None,
        0,
    )
    .await;
    let manager = NpmManager::default();
    fetch(&manager, &conn, None, None).await.unwrap();
    let slot = manager.slot(&conn.id);
    assert!(slot.state.lock().await.token.is_some());

    let error = manager
        .set_password(&conn.id, Zeroizing::new(String::new()), async |_, _| {
            panic!("empty password reached the store")
        })
        .await
        .unwrap_err();
    assert_eq!(
        error,
        String::from(ui_err("NPM_INVALID_CONNECTION").detail("password"))
    );
    assert!(slot.state.lock().await.token.is_some());

    manager
        .set_password(
            &conn.id,
            Zeroizing::new("new-password".into()),
            async |account, password| {
                assert_eq!(account, format!("npm:{}", conn.id));
                assert_eq!(password.as_str(), "new-password");
                Ok(())
            },
        )
        .await
        .unwrap();
    assert!(slot.state.lock().await.token.is_none());
    fetch(&manager, &conn, None, None).await.unwrap();
    finish(server).await;
}

#[tokio::test]
async fn two_factor_required_correct_and_wrong() {
    let challenge = || {
        step(
            LOGIN,
            200,
            json!({"requires_2fa":true,"challenge_token":"challenge"}),
        )
    };
    expect_error(vec![version(), challenge()], None, "NPM_2FA_REQUIRED").await;
    let (conn, server) = serve(
        vec![version(), challenge(), login(SECOND_FACTOR), empty()],
        None,
        0,
    )
    .await;
    fetch(&NpmManager::default(), &conn, Some("123456"), None)
        .await
        .unwrap();
    finish(server).await;
    expect_error(
        vec![version(), challenge(), step(SECOND_FACTOR, 401, json!({}))],
        Some("000000"),
        "NPM_2FA_FAILED",
    )
    .await;
    expect_error(
        vec![
            version(),
            challenge(),
            login(SECOND_FACTOR),
            step(CERTS, 401, json!({})),
            challenge(),
            login(SECOND_FACTOR),
            step(CERTS, 401, json!({})),
        ],
        Some("123456"),
        "NPM_AUTH_FAILED",
    )
    .await;
}

#[tokio::test]
async fn auth_failure_and_single_relogin() {
    for status in [401, 403] {
        expect_error(
            vec![version(), step(LOGIN, status, json!({}))],
            None,
            "NPM_AUTH_FAILED",
        )
        .await;
    }
    let rejected = || step(CERTS, 401, json!({}));
    expect_error(
        vec![
            version(),
            login(LOGIN),
            rejected(),
            login(LOGIN),
            rejected(),
        ],
        None,
        "NPM_AUTH_FAILED",
    )
    .await;
    for retry_succeeds in [true, false] {
        let (conn, server) = serve(
            vec![
                version(),
                login(LOGIN),
                empty(),
                version(),
                rejected(),
                login(LOGIN),
                if retry_succeeds { empty() } else { rejected() },
            ],
            None,
            0,
        )
        .await;
        let manager = NpmManager::default();
        fetch(&manager, &conn, None, None).await.unwrap();
        let result = fetch(&manager, &conn, None, None).await;
        if retry_succeeds {
            result.unwrap();
        } else {
            assert_eq!(code_of(&result.unwrap_err()), Some("NPM_AUTH_FAILED"));
            assert!(manager.slot(&conn.id).state.lock().await.token.is_none());
        }
        finish(server).await;
    }
}

#[tokio::test]
async fn forbidden_rate_limit_server_error_and_redirect() {
    expect_error(
        vec![version(), login(LOGIN), step(CERTS, 403, json!({}))],
        None,
        "NPM_FORBIDDEN",
    )
    .await;
    let mut rate = step(CERTS, 429, json!({}));
    rate.headers = "Retry-After: 23\r\n";
    let err = expect_error(
        vec![version(), login(LOGIN), rate],
        None,
        "NPM_RATE_LIMITED",
    )
    .await;
    assert!(err.contains(r#""retryAfter":"23""#));
    for status in [302, 500] {
        let mut response = step(VERSION, status, json!({}));
        response.headers = "Location: /must-not-follow\r\n";
        let err = expect_error(vec![response], None, "NPM_BAD_STATUS").await;
        assert!(err.contains(&format!(r#""status":"{status}""#)));
    }
}

#[tokio::test]
async fn malformed_json_shape_and_body_limits() {
    let mut malformed = version();
    malformed.body = "{broken".into();
    expect_error(vec![malformed], None, "NPM_BAD_RESPONSE").await;
    expect_error(
        vec![version(), login(LOGIN), step(CERTS, 200, json!({}))],
        None,
        "NPM_BAD_RESPONSE",
    )
    .await;
    for headers in ["", "Transfer-Encoding: chunked\r\n"] {
        expect_error(
            vec![Step {
                headers,
                body: "x".repeat(8 * 1024 * 1024 + 1),
                ..version()
            }],
            None,
            "NPM_TOO_LARGE",
        )
        .await;
    }
}

fn certificate(id: i64, provider: &str, expires: &str) -> Value {
    json!({"id":id,"provider":provider,"nice_name":"example\n","domain_names":["example.test"],"expires_on":expires})
}

#[tokio::test]
async fn truncated_certificates_and_nested_limits() {
    let mut certificates: Vec<_> = (0..2001)
        .map(|id| certificate(id, "letsencrypt", "invalid"))
        .collect();
    certificates[0]["domain_names"] = json!(vec!["example.test"; 101]);
    certificates[0]["proxy_hosts"] = json!(vec![
        json!({
            "id": 9, "domain_names": vec!["alias.test"; 101], "enabled": 1, "ssl_forced": false
        });
        201
    ]);
    let (conn, server) = serve(
        vec![
            version(),
            login(LOGIN),
            step(CERTS, 200, json!(certificates)),
        ],
        None,
        0,
    )
    .await;
    let snapshot = fetch(&NpmManager::default(), &conn, None, None)
        .await
        .unwrap();
    assert!(snapshot.truncated);
    assert_eq!(snapshot.certificates.len(), 2000);
    let first = &snapshot.certificates[0];
    assert_eq!(first.domain_names.len(), 100);
    assert_eq!(first.proxy_hosts.len(), 200);
    assert_eq!(first.proxy_hosts[0].domain_names.len(), 100);
    assert!(first.proxy_hosts[0].enabled);
    assert!(!first.proxy_hosts[0].ssl_forced);
    finish(server).await;
}

#[tokio::test]
async fn custom_pem_dates_local_store_and_letsencrypt() {
    let rcgen::CertifiedKey { cert, .. } =
        rcgen::generate_simple_self_signed(vec!["example.test".into()]).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let request = folder.path().join("example.test");
    std::fs::create_dir(&request).unwrap();
    std::fs::write(request.join("example.crt"), cert.pem()).unwrap();
    let mut custom = certificate(1, "other", "2030-01-02 03:04:05");
    custom["meta"] =
        json!({"certificate":cert.pem(), "intermediate_certificate":"invalid", "key_type":"ecdsa"});
    let mut invalid = certificate(2, "other", "");
    invalid["meta"] = json!({"certificate":"-----BEGIN CERTIFICATE-----\ninvalid"});
    let mut oversized = certificate(3, "other", "");
    oversized["meta"] = json!({"certificate":"x".repeat(65537)});
    let (conn, server) = serve(
        vec![
            version(),
            login(LOGIN),
            step(
                CERTS,
                200,
                json!([
                    custom,
                    invalid,
                    oversized,
                    certificate(4, "letsencrypt", "invalid")
                ]),
            ),
        ],
        None,
        0,
    )
    .await;
    let snapshot = fetch(
        &NpmManager::default(),
        &conn,
        None,
        Some(folder.path().to_str().unwrap().into()),
    )
    .await
    .unwrap();
    let custom = &snapshot.certificates[0];
    assert_eq!(custom.nice_name, r"example\u{000A}");
    assert_eq!(custom.expires_on, Some(1_893_553_445));
    assert_eq!(custom.key_type.as_deref(), Some("ecdsa"));
    let pem = custom.pem.as_ref().unwrap();
    assert_eq!(pem.sha256, transport::sha256(cert.der().as_ref()));
    assert_eq!(pem.self_signed, "verified");
    assert!(!pem.subject.is_empty());
    assert_eq!(pem.subject, pem.issuer);
    assert!(pem.not_before < pem.not_after);
    assert_eq!(custom.local_match.as_ref().unwrap().folder, "example.test");
    assert!(custom.local_match.as_ref().unwrap().project.is_none());
    assert_eq!(
        snapshot.certificates[1].pem_error.as_deref(),
        Some("CERT_UNRECOGNISED")
    );
    assert_eq!(
        snapshot.certificates[2].pem_error.as_deref(),
        Some("NPM_TOO_LARGE")
    );
    let le = &snapshot.certificates[3];
    assert!(le.pem.is_none() && le.pem_error.is_none() && le.expires_on.is_none());
    finish(server).await;
}

#[tokio::test]
async fn http_requires_confirmation() {
    let (mut conn, listener) = serve(vec![], None, 0).await;
    conn.allow_http = false;
    let err = fetch(&NpmManager::default(), &conn, None, None)
        .await
        .unwrap_err();
    assert_eq!(code_of(&err), Some("NPM_HTTP_NOT_ALLOWED"));
    finish(listener).await;
}

#[tokio::test]
async fn tls_self_signed_matching_pin_and_changed_pin() {
    let rcgen::CertifiedKey { cert, signing_key } =
        rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
    let fingerprint = transport::sha256(cert.der().as_ref());
    let config = ServerConfig::builder_with_provider(Arc::new(crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.der().clone()],
            PrivatePkcs8KeyDer::from(signing_key.serialize_der()).into(),
        )
        .unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let manager = NpmManager::default();
    let (mut conn, first) = serve(
        vec![version(), login(LOGIN), empty()],
        Some(acceptor.clone()),
        1,
    )
    .await;
    let err = fetch(&manager, &conn, None, None).await.unwrap_err();
    assert_eq!(code_of(&err), Some("NPM_TLS_UNTRUSTED"));
    assert!(err.contains("unknownIssuer"));
    assert!(err.contains(&fingerprint));
    conn.pinned_sha256 = Some(fingerprint.clone());
    fetch(&manager, &conn, None, None).await.unwrap();
    finish(first).await;

    let (mut conn, second) = serve(vec![], Some(acceptor), 1).await;
    conn.pinned_sha256 = Some("0".repeat(64));
    let err = fetch(&manager, &conn, None, None).await.unwrap_err();
    assert_eq!(code_of(&err), Some("NPM_TLS_CHANGED"));
    assert!(err.contains(&fingerprint));
    finish(second).await;
}

#[test]
fn ssh_lookup_fingerprint_and_idle_deadline() {
    let session = |id, jump| {
        serde_json::from_value::<SavedSession>(json!({
            "id":id,"name":id,"folder":"","host":"localhost","jumpSessionId":jump
        }))
        .unwrap()
    };
    let mut sessions = vec![session("target", Some("jump")), session("jump", None)];
    let hasher = RandomState::new();
    let fingerprint = |sessions| {
        Route::lookup(Some("target"), sessions)
            .unwrap()
            .fingerprint(&hasher)
    };
    let before = fingerprint(&sessions);
    sessions[1].host = "example.test".into();
    assert_ne!(
        before,
        Route::lookup(Some("target"), &sessions)
            .unwrap()
            .fingerprint(&hasher)
    );
    assert!(Route::lookup(None, &sessions).is_err());
    assert!(Route::lookup(Some("unknown"), &sessions).is_err());
    assert!(Route::lookup(Some("target"), &sessions[..1]).is_err());
    let start = Instant::now();
    let deadline = IdleDeadline::after_use(start);
    assert_eq!(
        deadline.remaining(start + Duration::from_secs(599)),
        Duration::from_secs(1)
    );
    assert!(
        deadline
            .remaining(start + Duration::from_secs(600))
            .is_zero()
    );
    assert!(
        deadline
            .remaining(start + Duration::from_secs(601))
            .is_zero()
    );
}

#[tokio::test]
async fn expiring_token_refresh_and_missing_password() {
    let expires = time::OffsetDateTime::now_utc() + time::Duration::seconds(30);
    let expiring = step(
        LOGIN,
        200,
        json!({
            "token":"test-token",
            "expires":expires.format(&time::format_description::well_known::Rfc3339).unwrap()
        }),
    );
    let (conn, server) = serve(
        vec![
            version(),
            expiring,
            empty(),
            version(),
            login(LOGIN),
            empty(),
        ],
        None,
        0,
    )
    .await;
    let manager = NpmManager::default();
    fetch(&manager, &conn, None, None).await.unwrap();
    fetch(&manager, &conn, None, None).await.unwrap();
    finish(server).await;

    let (conn, server) = serve(vec![version()], None, 0).await;
    let manager = NpmManager::default();
    let err = manager
        .slot(&conn.id)
        .run(&manager, None, conn, async |client, token, _| {
            client
                .authenticated(token, None, || async { Err("NPM_PASSWORD_MISSING".into()) })
                .fetch(None)
                .await
        })
        .await
        .unwrap_err();
    assert_eq!(code_of(&err), Some("NPM_PASSWORD_MISSING"));
    finish(server).await;
}

#[test]
fn connection_validation_and_ipv6_host_header() {
    let ssh: NpmConnection = serde_json::from_value(json!({
        "id":"a-Z_9","name":"Fixture","transport":"ssh","sessionId":"saved",
        "email":"fixture@example.test"
    }))
    .unwrap();
    ssh.validate().unwrap();
    assert_eq!(ssh.authority(), "localhost:81");
    let mut conn: NpmConnection = serde_json::from_value(json!({
        "id":"a-Z_9","name":"Fixture","transport":"https","host":"::1",
        "port":443,"email":"fixture@example.test"
    }))
    .unwrap();
    conn.validate().unwrap();
    assert_eq!(conn.authority(), "[::1]:443");
    conn.host = "[::1]".into();
    conn.validate().unwrap();
    assert_eq!(conn.authority(), "[::1]:443");
    for host in ["", "a\tb", "a/b", "a:443", "[example.test]"] {
        conn.host = host.into();
        assert!(conn.validate().is_err(), "{host}");
    }
    conn.host = "localhost".into();
    conn.id = "invalid:account".into();
    assert!(conn.validate().is_err());
}

struct MultipartExpectation {
    leaf: String,
    intermediate: Option<String>,
    key_der_hash: String,
}

impl MultipartExpectation {
    fn check(&self, content_type: &str, body: &[u8]) {
        let boundary = content_type
            .strip_prefix("multipart/form-data; boundary=")
            .unwrap();
        assert_eq!(boundary.len(), 48);
        assert!(boundary.bytes().all(|byte| byte.is_ascii_hexdigit()));
        let delimiter = format!("--{boundary}");
        let mut sections = std::str::from_utf8(body).unwrap().split(&delimiter);
        assert_eq!(sections.next(), Some(""));
        for (field, filename, certificate) in [
            ("certificate", "certificate.pem", Some(self.leaf.as_str())),
            ("certificate_key", "certificate_key.pem", None),
        ]
        .into_iter()
        .chain(self.intermediate.as_deref().map(|pem| {
            (
                "intermediate_certificate",
                "intermediate_certificate.pem",
                Some(pem),
            )
        })) {
            let header = format!(
                "\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{filename}\"\r\nContent-Type: application/x-pem-file\r\n\r\n"
            );
            let part = sections
                .next()
                .unwrap()
                .strip_prefix(&header)
                .unwrap()
                .strip_suffix("\r\n")
                .unwrap();
            assert!(!part.contains(boundary));
            if let Some(cert) = certificate {
                // rcgen writes CRLF on Windows; the upload always sends LF PEM.
                assert_eq!(part, cert.replace("\r\n", "\n"));
            } else {
                let (label, key) = pkcs8::SecretDocument::from_pem(part).unwrap();
                assert_eq!(label, "PRIVATE KEY");
                assert_eq!(transport::sha256(key.as_bytes()), self.key_der_hash);
            }
        }
        assert_eq!(sections.next(), Some("--\r\n"));
        assert_eq!(sections.next(), None);
    }
}

fn action(
    method: &'static str,
    path: &'static str,
    expected: Option<Value>,
    status: u16,
    result: Value,
) -> Step {
    let mut step = step(path, status, result);
    step.method = method;
    step.request_body = expected;
    step
}

fn user(admin: bool, certificates: &str, proxy_hosts: &str, visibility: &str) -> Step {
    step(
        ME,
        200,
        json!({
            "id": 7,
            "roles": if admin { vec!["admin"] } else { vec![] },
            "permissions": {
                "visibility": visibility, "certificates": certificates, "proxy_hosts": proxy_hosts,
                "meta": { "proxy_host_ids": [2] }
            }
        }),
    )
}

fn hosts(raw: Vec<Value>) -> Step {
    step(HOSTS, 200, json!(raw))
}

fn host(id: i64, owner: i64) -> Value {
    json!({
        "id": id, "owner_user_id": owner, "certificate_id": 4,
        "enabled": 1, "ssl_forced": true, "http2_support": true, "hsts_enabled": false,
        "domain_names": ["host.example.test"]
    })
}

fn certs(provider: &str) -> Step {
    step(
        CERTS,
        200,
        json!([certificate(4, provider, "2035-01-01 00:00:00")]),
    )
}

fn refreshed(provider: &str) -> [Step; 3] {
    [version(), certs(provider), hidden_user()]
}

async fn execute(
    steps: Vec<Step>,
    operation: write::Operation,
    store: Option<String>,
) -> Result<NpmWriteResult, String> {
    let (conn, server) = serve_exact(steps, None, 0).await;
    let result = run(&NpmManager::default(), &conn, None, store, operation).await;
    finish(server).await;
    result
}

#[tokio::test]
async fn snapshot_permissions_and_host_editability() {
    for (me, expected, editable) in [
        (
            user(false, "unknown", "manage", "user"),
            Level::Hidden,
            [true, true, false],
        ),
        (
            user(false, "view", "manage", "all"),
            Level::View,
            [true, true, true],
        ),
        (
            user(false, "manage", "view", "all"),
            Level::Manage,
            [false, false, false],
        ),
        (
            user(true, "hidden", "hidden", "unexpected"),
            Level::Manage,
            [true, true, true],
        ),
    ] {
        let snapshot = execute(
            vec![
                version(),
                login(LOGIN),
                empty(),
                me,
                hosts(vec![host(1, 7), host(2, 8), host(3, 8)]),
            ],
            write::Operation::Fetch,
            None,
        )
        .await
        .unwrap()
        .snapshot
        .unwrap();
        assert_eq!(snapshot.permissions.certificates, expected);
        if snapshot.permissions.admin {
            assert_eq!(snapshot.permissions.visibility, Visibility::User);
        }
        assert_eq!(snapshot.permissions.proxy_host_ids, [2]);
        assert_eq!(
            snapshot
                .proxy_hosts
                .iter()
                .map(|host| host.editable)
                .collect::<Vec<_>>(),
            editable
        );
        let host = &snapshot.proxy_hosts[0];
        assert_eq!(host.certificate_id, 4);
        assert!(host.enabled && host.ssl_forced && host.http2 && !host.hsts);
    }
    let snapshot = execute(
        vec![
            version(),
            login(LOGIN),
            empty(),
            user(false, "view", "unexpected", "user"),
        ],
        write::Operation::Fetch,
        None,
    )
    .await
    .unwrap()
    .snapshot
    .unwrap();
    assert_eq!(snapshot.permissions.proxy_hosts, Level::Hidden);
    assert!(snapshot.proxy_hosts.is_empty());

    let snapshot = execute(
        vec![
            version(),
            login(LOGIN),
            empty(),
            user(false, "view", "view", "user"),
            hosts((1..=2001).map(|id| host(id, 7)).collect()),
        ],
        write::Operation::Fetch,
        None,
    )
    .await
    .unwrap()
    .snapshot
    .unwrap();
    assert!(snapshot.truncated);
    assert_eq!(snapshot.proxy_hosts.len(), 2000);
}

fn certificate_input() -> CertificateInput {
    serde_json::from_value(json!({"certificateId": 4})).unwrap()
}

fn letsencrypt_input() -> LetsEncryptInput {
    serde_json::from_value(json!({
        "domains": ["host.example.test"], "email": "me@example.test", "agree": true, "keyType": "ecdsa"
    })).unwrap()
}

fn assign_input() -> AssignInput {
    serde_json::from_value(json!({"hostId": 2, "certificateId": 4})).unwrap()
}

#[tokio::test]
async fn letsencrypt_create_uses_version_specific_meta() {
    for (minor, revision, fields, meta) in [
        (
            12,
            6,
            json!({"email": "me@example.test", "keyType": "rsa"}),
            json!({"letsencrypt_email": "me@example.test", "letsencrypt_agree": true, "dns_challenge": false}),
        ),
        (
            13,
            0,
            json!({"email": "ignored", "keyType": "rsa"}),
            json!({"dns_challenge": false}),
        ),
        (
            17,
            1,
            json!({"keyType": "rsa"}),
            json!({"dns_challenge": false, "key_type": "rsa"}),
        ),
        (
            17,
            1,
            json!({}),
            json!({"dns_challenge": false, "key_type": "ecdsa"}),
        ),
    ] {
        let mut input = fields;
        input["domains"] = json!(["host.example.test"]);
        input["agree"] = json!(true);
        let create = action(
            "POST",
            client::CERTIFICATES,
            Some(json!({
                "provider": "letsencrypt",
                "domain_names": ["host.example.test"],
                "meta": meta,
            })),
            201,
            json!({"id": 4}),
        );
        let mut steps = vec![
            login(LOGIN),
            user(false, "manage", "manage", "user"),
            version_at(minor, revision),
            create,
        ];
        steps.extend(refreshed("letsencrypt"));
        let operation = write::Operation::CreateLetsEncrypt(serde_json::from_value(input).unwrap());
        assert!(
            execute(steps, operation, None)
                .await
                .unwrap()
                .snapshot
                .is_some()
        );
    }
}

#[tokio::test]
async fn letsencrypt_create_requires_legacy_email_before_posting() {
    let input = serde_json::from_value(json!({
        "domains": ["host.example.test"], "agree": true
    }))
    .unwrap();
    let error = execute(
        vec![
            login(LOGIN),
            user(false, "manage", "manage", "user"),
            version_at(12, 6),
        ],
        write::Operation::CreateLetsEncrypt(input),
        None,
    )
    .await
    .unwrap_err();
    assert_eq!(error, "NPM_INVALID_EMAIL");
}

#[tokio::test]
async fn letsencrypt_create_renew_delete_and_assign_requests() {
    use write::Operation;
    const CREATE: &str = "/api/nginx/certificates";
    const RENEW: &str = "/api/nginx/certificates/4/renew";
    const DELETE: &str = "/api/nginx/certificates/4";
    const ASSIGN: &str = "/api/nginx/proxy-hosts/2";
    let me = || user(false, "manage", "manage", "user");
    let create = || {
        action(
            "POST",
            CREATE,
            Some(json!({
                "provider": "letsencrypt", "domain_names": ["host.example.test"],
                "meta": {"dns_challenge": false, "key_type": "ecdsa"}
            })),
            201,
            json!({"id": 4}),
        )
    };
    for (operation, mut steps) in [
        (
            Operation::CreateLetsEncrypt(letsencrypt_input()),
            vec![login(LOGIN), me(), version(), create()],
        ),
        (
            Operation::Renew(certificate_input()),
            vec![
                login(LOGIN),
                me(),
                certs("letsencrypt"),
                action("POST", RENEW, None, 200, json!({})),
            ],
        ),
        (
            Operation::Delete(certificate_input()),
            vec![
                login(LOGIN),
                me(),
                action("DELETE", DELETE, None, 200, json!(true)),
            ],
        ),
        (
            Operation::Assign(assign_input()),
            vec![
                login(LOGIN),
                me(),
                hosts(vec![host(2, 8)]),
                certs("letsencrypt"),
                action(
                    "PUT",
                    ASSIGN,
                    Some(json!({"certificate_id": 4})),
                    200,
                    host(2, 8),
                ),
            ],
        ),
    ] {
        steps.extend(refreshed("letsencrypt"));
        let snapshot = execute(steps, operation, None)
            .await
            .unwrap()
            .snapshot
            .unwrap();
        assert_eq!(snapshot.certificates[0].provider, "letsencrypt");
    }

    let mut lost = create();
    lost.drop_response = true;
    let error = execute(
        vec![login(LOGIN), me(), version(), lost],
        Operation::CreateLetsEncrypt(letsencrypt_input()),
        None,
    )
    .await
    .unwrap_err();
    assert_eq!(error, "NPM_WRITE_UNCERTAIN");

    let result = execute(
        vec![
            login(LOGIN),
            me(),
            version(),
            create(),
            step(VERSION, 403, json!({})),
        ],
        Operation::CreateLetsEncrypt(letsencrypt_input()),
        None,
    )
    .await
    .unwrap();
    assert!(result.snapshot.is_none());
    assert_eq!(result.refresh_error.as_deref(), Some("NPM_FORBIDDEN"));

    for succeeds in [true, false] {
        let mut rejected = create();
        rejected.status = 401;
        let mut retry = create();
        if !succeeds {
            retry.status = 401;
        }
        let mut steps = vec![login(LOGIN), me(), version(), rejected, login(LOGIN), retry];
        if succeeds {
            steps.extend(refreshed("letsencrypt"));
        }
        let result = execute(
            steps,
            Operation::CreateLetsEncrypt(letsencrypt_input()),
            None,
        )
        .await;
        if succeeds {
            assert!(result.is_ok());
        } else {
            assert_eq!(code_of(&result.unwrap_err()), Some("NPM_AUTH_FAILED"));
        }
    }
}

fn upload_input(folder: &std::path::Path, target: Value) -> UploadInput {
    serde_json::from_value(json!({"folder": folder, "certFile": "cert.pem", "target": target}))
        .unwrap()
}

#[tokio::test]
async fn upload_new_replace_and_rollback_on_failure_or_disconnect() {
    use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
    let base = tempfile::tempdir().unwrap();
    let folder = base.path().join("request");
    std::fs::create_dir(&folder).unwrap();
    let mut issuer_params = CertificateParams::default();
    issuer_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let issuer_key = Zeroizing::new(KeyPair::generate().unwrap());
    let issuer = Issuer::from_params(&issuer_params, &*issuer_key);
    let intermediate = issuer_params.self_signed(&*issuer_key).unwrap().pem();
    let key = Zeroizing::new(KeyPair::generate().unwrap());
    let key_der_hash = transport::sha256(key.serialized_der());
    let leaf = CertificateParams::new(vec!["host.example.test".to_owned()])
        .unwrap()
        .signed_by(&*key, &issuer)
        .unwrap()
        .pem();
    std::fs::write(folder.join("cert.pem"), format!("{intermediate}{leaf}")).unwrap();
    let pem = Zeroizing::new(key.serialize_pem());
    std::fs::write(folder.join("private.key"), pem.as_bytes()).unwrap();
    let echoed_secret = pem.lines().nth(1).unwrap();
    let me = || user(true, "hidden", "hidden", "user");

    let multipart = |path, status, response| {
        let mut step = action("POST", path, None, status, response);
        step.multipart = Some(MultipartExpectation {
            leaf: leaf.clone(),
            intermediate: Some(intermediate.clone()),
            key_der_hash: key_der_hash.clone(),
        });
        step
    };
    for (replace, succeeds) in [(false, true), (true, true), (false, false), (true, false)] {
        let mut steps = vec![login(LOGIN), me()];
        if replace {
            steps.push(certs("other"));
        }
        steps.push(multipart(
            "/api/nginx/certificates/validate",
            200,
            json!({"certificate_key": echoed_secret}),
        ));
        if !replace {
            steps.push(action(
                "POST",
                "/api/nginx/certificates",
                Some(json!({"provider":"other","nice_name":"Custom"})),
                201,
                json!({"id":4}),
            ));
        }
        steps.push(multipart(
            "/api/nginx/certificates/4/upload",
            if succeeds { 200 } else { 400 },
            json!({"error":{"message": echoed_secret}}),
        ));
        if succeeds {
            steps.extend(refreshed("other"));
        } else if !replace {
            steps.push(action(
                "DELETE",
                "/api/nginx/certificates/4",
                None,
                500,
                json!({}),
            ));
        }
        let target = if replace {
            json!({"kind":"replace","certificateId":4})
        } else {
            json!({"kind":"new","niceName":"Custom"})
        };
        let result = execute(
            steps,
            write::Operation::Upload(upload_input(&folder, target)),
            Some(base.path().to_str().unwrap().into()),
        )
        .await;
        if succeeds {
            assert_eq!(result.unwrap().snapshot.unwrap().certificates[0].id, 4);
        } else {
            let error = result.unwrap_err();
            assert_eq!(code_of(&error), Some("NPM_REJECTED"));
            assert!(!error.contains(echoed_secret));
        }
    }

    let create = || {
        action(
            "POST",
            "/api/nginx/certificates",
            Some(json!({"provider":"other","nice_name":"Custom"})),
            201,
            json!({"id":4}),
        )
    };
    let prerequisites = || {
        vec![
            login(LOGIN),
            me(),
            multipart("/api/nginx/certificates/validate", 200, json!({})),
        ]
    };
    let upload_new = || {
        write::Operation::Upload(upload_input(
            &folder,
            json!({"kind":"new","niceName":"Custom"}),
        ))
    };
    let store = || Some(base.path().to_str().unwrap().into());

    let mut lost = create();
    lost.drop_response = true;
    let mut steps = prerequisites();
    steps.push(lost);
    let error = execute(steps, upload_new(), store()).await.unwrap_err();
    assert_eq!(error, "NPM_WRITE_UNCERTAIN");

    for disconnect_during_create in [false, true] {
        let (request_started, started) = tokio::sync::oneshot::channel();
        let mut steps = prerequisites();
        let release = if disconnect_during_create {
            let (release, delayed) = tokio::sync::oneshot::channel();
            let mut create = create();
            create.block_response = Some(request_started);
            create.delay_response = Some(delayed);
            steps.push(create);
            Some(release)
        } else {
            steps.push(create());
            let mut upload = multipart("/api/nginx/certificates/4/upload", 200, json!({}));
            upload.block_response = Some(request_started);
            steps.push(upload);
            None
        };
        steps.push(action(
            "DELETE",
            "/api/nginx/certificates/4",
            None,
            200,
            json!({}),
        ));
        let (conn, server) = serve(steps, None, 0).await;
        let manager = NpmManager::default();
        let mut cancel = manager.slot(&conn.id).cancel.subscribe();
        let request = run(&manager, &conn, None, store(), upload_new());
        let disconnect = async {
            started.await.unwrap();
            manager.disconnect(&conn.id).await;
        };
        let respond = async {
            if let Some(release) = release {
                drop(cancel.wait_for(|cancelled| *cancelled).await.unwrap());
                release.send(()).unwrap();
            }
        };
        let (result, (), ()) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(request, disconnect, respond)
        })
        .await
        .unwrap();
        assert_eq!(code_of(&result.unwrap_err()), Some("NPM_DISCONNECTED"));
        finish(server).await;
    }
}

#[tokio::test]
async fn permissions_and_eligibility_refuse_writes() {
    use write::Operation;
    for operation in [
        Operation::Upload(upload_input(
            std::path::Path::new("unused"),
            json!({"kind":"new","niceName":"Custom"}),
        )),
        Operation::CreateLetsEncrypt(letsencrypt_input()),
        Operation::Renew(certificate_input()),
        Operation::Delete(certificate_input()),
        Operation::Assign(assign_input()),
    ] {
        let error = execute(
            vec![login(LOGIN), user(false, "view", "manage", "all")],
            operation,
            None,
        )
        .await
        .unwrap_err();
        assert_eq!(code_of(&error), Some("NPM_FORBIDDEN"));
    }

    for (operation, prerequisites, expected) in [
        (
            Operation::Upload(upload_input(
                std::path::Path::new("unused"),
                json!({"kind":"replace","certificateId":4}),
            )),
            vec![certs("letsencrypt")],
            "NPM_NOT_REPLACEABLE",
        ),
        (
            Operation::Renew(certificate_input()),
            vec![certs("other")],
            "NPM_NOT_RENEWABLE",
        ),
        (
            Operation::Assign(assign_input()),
            vec![hosts(vec![host(2, 10)]), empty()],
            "NPM_NOT_FOUND",
        ),
        (
            Operation::Assign(assign_input()),
            vec![hosts(vec![host(3, 10)])],
            "NPM_FORBIDDEN",
        ),
    ] {
        let mut steps = vec![login(LOGIN), user(false, "manage", "manage", "user")];
        steps.extend(prerequisites);
        let error = execute(steps, operation, None).await.unwrap_err();
        assert_eq!(code_of(&error), Some(expected));
    }
}

#[tokio::test]
async fn write_error_mapping_sanitizes_server_text() {
    for (status, expected) in [
        (400, "NPM_REJECTED"),
        (403, "NPM_FORBIDDEN"),
        (404, "NPM_NOT_FOUND"),
        (500, "NPM_BAD_STATUS"),
    ] {
        let message = format!("In\nuse\u{0007}\u{202e}{}ignored", "ä".repeat(294));
        let error = execute(
            vec![
                login(LOGIN),
                user(false, "manage", "hidden", "user"),
                action(
                    "DELETE",
                    "/api/nginx/certificates/4",
                    None,
                    status,
                    json!({"error":{"code": status,"message": message}}),
                ),
            ],
            write::Operation::Delete(certificate_input()),
            None,
        )
        .await
        .unwrap_err();
        assert_eq!(code_of(&error), Some(expected));
        if status == 400 {
            let args: Value = serde_json::from_str(error.split_once(": ").unwrap().1).unwrap();
            assert_eq!(
                args["args"]["message"],
                format!("Inuse\\u{{202E}}{}", "ä".repeat(294))
            );
        }
    }
}
