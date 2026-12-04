use super::{NpmConnection, Transport};
use crate::{
    sessions::{SavedSession, resolve_jump_chain},
    ssh::{Prompter, SetupSocket, TunnelHandle, ssh_error, tunnel_transport},
    ui_error::ui_err,
};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, Error, RootCertStore, SignatureScheme,
    client::WebPkiServerVerifier,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{self, WebPkiSupportedAlgorithms},
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use sha1::Digest;
use std::{
    hash::{BuildHasher, RandomState},
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
    sync::watch,
    time::Instant,
};
use tokio_rustls::TlsConnector;

pub(super) fn unreachable(error: impl std::fmt::Display) -> String {
    // Socket diagnostics stay out of the command response.
    eprintln!("NPM_UNREACHABLE: {error}");
    ui_err("NPM_UNREACHABLE").into()
}

pub(super) fn sha256(der: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut fingerprint = String::with_capacity(64);
    for byte in rsa::sha2::Sha256::digest(der) {
        write!(fingerprint, "{byte:02x}").expect("writing to a String");
    }
    fingerprint
}

#[derive(Debug)]
struct Verifier {
    pin: Option<String>,
    webpki: Option<Arc<WebPkiServerVerifier>>,
    algorithms: WebPkiSupportedAlgorithms,
    rejection: Mutex<Option<String>>,
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        leaf: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if self.pin.is_none() {
            let result = match &self.webpki {
                Some(verifier) => verifier.verify_server_cert(leaf, chain, name, ocsp, now),
                None => Err(Error::InvalidCertificate(CertificateError::UnknownIssuer)),
            };
            if let Err(Error::InvalidCertificate(error)) = &result {
                let reason = match error {
                    CertificateError::UnknownIssuer => Some("unknownIssuer"),
                    CertificateError::NotValidForName
                    | CertificateError::NotValidForNameContext { .. } => Some("nameMismatch"),
                    _ => None,
                };
                if let Some(reason) = reason {
                    *self.rejection.lock().unwrap() = Some(
                        ui_err("NPM_TLS_UNTRUSTED")
                            .arg("sha256", sha256(leaf.as_ref()))
                            .arg("reason", reason)
                            .into(),
                    );
                }
            }
            return result;
        }
        let fingerprint = sha256(leaf.as_ref());
        if self.pin.as_deref() == Some(fingerprint.as_str()) {
            return Ok(ServerCertVerified::assertion());
        }
        *self.rejection.lock().unwrap() =
            Some(ui_err("NPM_TLS_CHANGED").arg("sha256", fingerprint).into());
        Err(Error::InvalidCertificate(
            CertificateError::ApplicationVerificationFailure,
        ))
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        crypto::verify_tls12_signature(message, cert, signature, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        crypto::verify_tls13_signature(message, cert, signature, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

async fn native_roots() -> Option<Arc<RootCertStore>> {
    static ROOTS: OnceLock<Arc<RootCertStore>> = OnceLock::new();
    if let Some(roots) = ROOTS.get() {
        return Some(roots.clone());
    }
    tokio::task::spawn_blocking(|| {
        let result = rustls_native_certs::load_native_certs();
        if !result.errors.is_empty() {
            eprintln!("NPM TLS native root load errors: {}", result.errors.len());
        }
        let mut roots = RootCertStore::empty();
        roots.add_parsable_certificates(result.certs);
        if roots.is_empty() {
            return None;
        }
        Some(ROOTS.get_or_init(|| Arc::new(roots)).clone())
    })
    .await
    .ok()
    .flatten()
}

async fn tls(
    connection: &NpmConnection,
    stream: Box<dyn Stream>,
) -> Result<Box<dyn Stream>, String> {
    let provider = Arc::new(crypto::ring::default_provider());
    let verifier = Arc::new(Verifier {
        pin: connection.pinned_sha256.clone(),
        webpki: if connection.pinned_sha256.is_none() {
            native_roots().await.and_then(|roots| {
                // Certificate verification is offline, without revocation checks.
                WebPkiServerVerifier::builder_with_provider(roots, provider.clone())
                    .build()
                    .ok()
            })
        } else {
            None
        },
        algorithms: provider.signature_verification_algorithms,
        rejection: Mutex::new(None),
    });
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(unreachable)?
        .dangerous()
        .with_custom_certificate_verifier(verifier.clone())
        .with_no_client_auth();
    let name = ServerName::try_from(connection.address().to_owned())
        .map_err(|_| ui_err("NPM_INVALID_CONNECTION"))?;
    let stream = TlsConnector::from(Arc::new(config))
        .connect(name, stream)
        .await;
    match stream {
        Ok(stream) => Ok(Box::new(stream)),
        Err(error) => Err(verifier
            .rejection
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(|| {
                if error.kind() == std::io::ErrorKind::InvalidData {
                    ui_err("NPM_TLS_FAILED").into()
                } else {
                    unreachable(error)
                }
            })),
    }
}

pub(super) trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

pub(super) async fn open(
    connection: &NpmConnection,
    ssh: Option<&SshTransport>,
) -> Result<Box<dyn Stream>, String> {
    if connection.transport == Transport::Ssh {
        return ssh
            .ok_or_else(|| ui_err("NPM_SESSION_MISSING"))?
            .open(connection)
            .await;
    }
    let stream = tcp(connection).await?;
    if connection.transport == Transport::Https {
        tls(connection, stream).await
    } else {
        Ok(stream)
    }
}

async fn tcp(connection: &NpmConnection) -> Result<Box<dyn Stream>, String> {
    #[cfg(test)]
    if let Some(streams) = &connection.test_streams {
        let (client, server) = tokio::io::duplex(16 * 1024);
        streams.send(server).await.map_err(unreachable)?;
        return Ok(Box::new(client));
    }
    let stream = TcpStream::connect((connection.address(), connection.port))
        .await
        .map_err(unreachable)?;
    Ok(Box::new(stream))
}

pub(crate) struct Route<'a> {
    session: &'a SavedSession,
    jumps: Vec<&'a SavedSession>,
}

impl<'a> Route<'a> {
    pub(crate) fn lookup(id: Option<&str>, sessions: &'a [SavedSession]) -> Result<Self, String> {
        let session = sessions
            .iter()
            .find(|session| Some(session.id.as_str()) == id && session.kind == "ssh")
            .ok_or_else(|| String::from(ui_err("NPM_SESSION_MISSING")))?;
        let jumps = resolve_jump_chain(session, sessions).map_err(|error| {
            if crate::ui_error::code_of(&error) == Some("JUMP_NOT_FOUND") {
                ui_err("NPM_SESSION_MISSING").into()
            } else {
                error
            }
        })?;
        Ok(Self { session, jumps })
    }

    pub(crate) fn fingerprint(&self, hasher: &RandomState) -> u64 {
        // SavedSession is the existing serialized settings representation and contains no passwords.
        hasher.hash_one(
            serde_json::to_vec(&(self.session, &self.jumps)).expect("serializable session"),
        )
    }

    pub(crate) async fn connect(
        self,
        prompter: Arc<dyn Prompter>,
        cancel: watch::Receiver<bool>,
    ) -> Result<SshTransport, String> {
        let (handle, jumps, socket) = tunnel_transport(
            self.session.clone(),
            self.jumps.into_iter().cloned().collect(),
            prompter,
            cancel,
            None,
        )
        .await?;
        Ok(SshTransport {
            handle: Arc::new(handle),
            _jumps: jumps,
            _socket: socket,
        })
    }
}

pub(crate) struct SshTransport {
    handle: Arc<TunnelHandle>,
    _jumps: Vec<TunnelHandle>,
    _socket: SetupSocket,
}

impl SshTransport {
    pub(crate) fn is_closed(&self) -> bool {
        self.handle.is_closed()
    }

    pub(crate) async fn open_session(&self) -> Result<russh::Channel<russh::client::Msg>, String> {
        let handle = self.handle.clone();
        let (send, receive) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            if let Err(Ok(channel)) = send.send(handle.channel_open_session().await) {
                let _ = tokio::time::timeout(Duration::from_secs(30), channel.close()).await;
            }
        });
        receive.await.map_err(ssh_error)?.map_err(ssh_error)
    }

    async fn open(&self, connection: &NpmConnection) -> Result<Box<dyn Stream>, String> {
        let handle = self.handle.clone();
        let host = connection.address().to_owned();
        let port = u32::from(connection.port);
        // Keep polling a pending open on timeout so russh can dispose of the channel.
        let (send, receive) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let opened = handle
                .channel_open_direct_tcpip(host, port, "127.0.0.1", 0)
                .await;
            let _ = send.send(opened.map(|channel| channel.into_stream()));
        });
        let stream = receive.await.map_err(ssh_error)?.map_err(ssh_error)?;
        Ok(Box::new(stream))
    }
}

pub(crate) struct IdleDeadline(Instant);

impl IdleDeadline {
    pub(crate) fn after_use(now: Instant) -> Self {
        Self(now + Duration::from_secs(600))
    }

    pub(crate) fn remaining(&self, now: Instant) -> Duration {
        self.0.saturating_duration_since(now)
    }
}
