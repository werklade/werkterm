use super::{
    INVALID_INPUT,
    csr::dns_valid,
    view::{self, CertInfo},
};
use crate::ui_error::{UiError, ui_code, ui_err};
use rustls::{
    ClientConfig, ClientConnection, DigitallySignedStruct, Error, ProtocolVersion, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{self, WebPkiSupportedAlgorithms},
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use serde::Serialize;
use std::{
    io::{self, Read, Write},
    net::{IpAddr, SocketAddr, TcpStream},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use x509_parser::{
    oid_registry::OID_X509_EXT_SUBJECT_ALT_NAME,
    prelude::{GeneralName, X509Certificate},
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const FETCH_DEADLINE: Duration = Duration::from_secs(20);
const TIMEOUT: &str = ui_code("CERT_FETCH_TIMEOUT");
const RESOLVE: &str = ui_code("CERT_FETCH_RESOLVE");
const CONNECT: &str = ui_code("CERT_FETCH_CONNECT");
const NO_CERT: &str = ui_code("CERT_FETCH_NO_CERT");

/// Reports the peer's certificates and their hostname match. No root store or trust check is used.
#[derive(Debug, Serialize)]
pub struct FetchResult {
    host: String,
    port: u16,
    address: String,
    #[serde(flatten)]
    pub(crate) peer: Peer,
}

#[derive(Debug, Serialize)]
pub(crate) struct Peer {
    tls_version: Option<&'static str>,
    cipher_suite: Option<String>,
    pub(crate) handshake_error: Option<String>,
    pub(crate) certificates: Vec<CertInfo>,
    pub(crate) host_match: HostMatch,
    chain_ordered: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum HostMatch {
    San,
    CommonNameOnly,
    None,
}

#[derive(Debug)]
struct Recorder {
    certificates: Mutex<Vec<CertificateDer<'static>>>,
    algorithms: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for Recorder {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let mut certificates = self
            .certificates
            .lock()
            .map_err(|_| Error::General("certificate recorder unavailable".into()))?;
        certificates.clear();
        certificates.extend(
            std::iter::once(end_entity)
                .chain(intermediates)
                .map(|der| der.clone().into_owned()),
        );
        Ok(ServerCertVerified::assertion())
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

pub(crate) fn validate<'a>(
    host: &'a str,
    port: u16,
    server_name: Option<&str>,
) -> Result<(&'a str, ServerName<'static>), String> {
    for name in std::iter::once(host).chain(server_name) {
        if name.contains('%') {
            return Err(ui_err("CERT_INVALID_INPUT").detail("zone").into());
        }
        if !name.is_ascii() {
            return Err(ui_err("CERT_INVALID_INPUT").detail("punycode").into());
        }
    }
    let host = match host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
    {
        Some(ip) if ip.parse::<std::net::Ipv6Addr>().is_ok() => ip,
        _ => host,
    };
    let host = host
        .strip_suffix('.')
        .filter(|host| host.parse::<std::net::Ipv4Addr>().is_ok())
        .unwrap_or(host);
    let ip = host.parse::<IpAddr>();
    if port == 0 || (ip.is_err() && !dns_valid(without_root_dot(host), false)) {
        return Err(INVALID_INPUT.into());
    }
    if server_name.is_none()
        && let Ok(ip) = ip
    {
        return Ok((host, ServerName::IpAddress(ip.into())));
    }
    let dns = without_root_dot(server_name.unwrap_or(host));
    if !dns_valid(dns, false) || dns.parse::<IpAddr>().is_ok() {
        return Err(INVALID_INPUT.into());
    }
    let dns = rustls::pki_types::DnsName::try_from(dns.to_owned()).map_err(|_| INVALID_INPUT)?;
    Ok((host, ServerName::DnsName(dns)))
}

fn without_root_dot(name: &str) -> &str {
    name.strip_suffix('.').unwrap_or(name)
}

pub(super) fn dns_matches(pattern: &str, name: &str) -> bool {
    let pattern = without_root_dot(pattern);
    let name = without_root_dot(name);
    if !dns_valid(pattern, true) {
        return false;
    }
    if let Some(suffix) = pattern.strip_prefix("*.") {
        return name
            .split_once('.')
            .is_some_and(|(first, rest)| !first.is_empty() && suffix.eq_ignore_ascii_case(rest));
    }
    pattern.eq_ignore_ascii_case(name)
}

fn hostname_match(cert: &X509Certificate<'_>, name: &ServerName<'_>) -> HostMatch {
    match cert.get_extension_unique(&OID_X509_EXT_SUBJECT_ALT_NAME) {
        Ok(Some(extension)) => {
            use x509_parser::prelude::ParsedExtension;
            let ParsedExtension::SubjectAlternativeName(san) = extension.parsed_extension() else {
                return HostMatch::None;
            };
            let mut has_host_san = false;
            for entry in &san.general_names {
                has_host_san |=
                    matches!(entry, GeneralName::DNSName(_) | GeneralName::IPAddress(_));
                let matched = match (name, entry) {
                    (ServerName::DnsName(name), GeneralName::DNSName(pattern)) => {
                        dns_matches(pattern, name.as_ref())
                    }
                    (ServerName::IpAddress(ip), GeneralName::IPAddress(bytes)) => {
                        view::san_ip(bytes) == Some(IpAddr::from(*ip))
                    }
                    _ => false,
                };
                if matched {
                    return HostMatch::San;
                }
            }
            if has_host_san {
                return HostMatch::None;
            }
        }
        Ok(None) => {}
        Err(_) => return HostMatch::None,
    }
    if let ServerName::DnsName(name) = name
        && cert.subject().iter_common_name().any(|cn| {
            cn.as_str()
                .is_ok_and(|pattern| dns_matches(pattern, name.as_ref()))
        })
    {
        return HostMatch::CommonNameOnly;
    }
    HostMatch::None
}

fn tls_error(detail: &'static str) -> UiError {
    ui_err("CERT_FETCH_TLS").detail(detail)
}

fn is_timeout(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    )
}

fn handshake_error(error: io::Error) -> UiError {
    if is_timeout(&error) {
        return UiError::new(TIMEOUT);
    }
    let tls = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<Error>());
    match tls {
        Some(Error::NoCertificatesPresented) => UiError::new(NO_CERT),
        Some(Error::AlertReceived(_)) => tls_error("AlertReceived"),
        Some(Error::InvalidCertificate(_)) => tls_error("InvalidCertificate"),
        Some(Error::InvalidMessage(_)) => tls_error("InvalidMessage"),
        Some(Error::PeerIncompatible(_)) => tls_error("PeerIncompatible"),
        Some(Error::PeerMisbehaved(_)) => tls_error("PeerMisbehaved"),
        Some(_) => tls_error("HandshakeError"),
        None if error.kind() == io::ErrorKind::UnexpectedEof => tls_error("UnexpectedEof"),
        None => UiError::new(CONNECT),
    }
}

fn inspection_client(
    name: ServerName<'static>,
) -> Result<(ClientConnection, Arc<Recorder>), String> {
    let provider = Arc::new(crypto::ring::default_provider());
    let recorder = Arc::new(Recorder {
        certificates: Mutex::new(Vec::new()),
        algorithms: provider.signature_verification_algorithms,
    });
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| tls_error("ProtocolConfiguration"))?
        .dangerous()
        .with_custom_certificate_verifier(recorder.clone())
        .with_no_client_auth();
    let connection = ClientConnection::new(Arc::new(config), name)
        .map_err(|_| tls_error("ClientConfiguration"))?;
    Ok((connection, recorder))
}

fn remaining(deadline: Instant) -> io::Result<Duration> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(io::ErrorKind::TimedOut.into());
    }
    Ok(remaining)
}

fn connect(
    addresses: impl IntoIterator<Item = SocketAddr>,
    deadline: Instant,
) -> Result<(SocketAddr, TcpStream), String> {
    let mut failure = RESOLVE;
    for address in addresses {
        let timeout = remaining(deadline)
            .map_err(|_| TIMEOUT)?
            .min(CONNECT_TIMEOUT);
        match TcpStream::connect_timeout(&address, timeout) {
            Ok(socket) => return Ok((address, socket)),
            Err(error) if is_timeout(&error) => failure = TIMEOUT,
            Err(_) if failure != TIMEOUT => failure = CONNECT,
            Err(_) => {}
        }
    }
    remaining(deadline).map_err(|_| TIMEOUT)?;
    Err(failure.into())
}

// complete_io may read and write several times, including when a peer trickles
// data. Recompute timeouts at each operation to enforce the same deadline.
struct DeadlineSocket {
    socket: TcpStream,
    deadline: Instant,
}

impl Read for DeadlineSocket {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.socket
            .set_read_timeout(Some(remaining(self.deadline)?))?;
        self.socket.read(buf)
    }
}

impl Write for DeadlineSocket {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.socket
            .set_write_timeout(Some(remaining(self.deadline)?))?;
        self.socket.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.socket.flush()
    }
}

fn handshake(
    connection: &mut ClientConnection,
    socket: &mut DeadlineSocket,
) -> Result<(), UiError> {
    while connection.is_handshaking() {
        if connection.complete_io(socket).map_err(handshake_error)? == (0, 0) {
            return Err(tls_error("UnexpectedEof"));
        }
    }
    remaining(socket.deadline).map_err(handshake_error)?;
    Ok(())
}

fn inspect_peer(
    connection: &ClientConnection,
    recorder: &Recorder,
    name: &ServerName<'_>,
    handshake: Result<(), UiError>,
) -> Result<Peer, String> {
    let chain = recorder.certificates.lock().map_err(|_| super::FAILED)?;
    let Some(leaf) = chain.first() else {
        return Err(handshake.err().map_or_else(|| NO_CERT.into(), String::from));
    };
    let certificates = view::inspect_chain(chain.iter().map(AsRef::as_ref), view::now_unix())?;
    Ok(Peer {
        tls_version: match connection.protocol_version() {
            Some(ProtocolVersion::TLSv1_2) => Some("TLSv1.2"),
            Some(ProtocolVersion::TLSv1_3) => Some("TLSv1.3"),
            _ => None,
        },
        cipher_suite: connection
            .negotiated_cipher_suite()
            .map(|suite| format!("{:?}", suite.suite())),
        handshake_error: handshake
            .err()
            .map(|error| error.detail.unwrap_or_else(|| error.code.into())),
        host_match: view::parse_certificate(leaf)
            .map_or(HostMatch::None, |leaf| hostname_match(&leaf, name)),
        chain_ordered: view::chain_ordered(&certificates),
        certificates,
    })
}

fn fetch(
    host: String,
    port: u16,
    name: ServerName<'static>,
    addresses: impl IntoIterator<Item = SocketAddr>,
    deadline: Instant,
) -> Result<FetchResult, String> {
    let (address, socket) = connect(addresses, deadline)?;
    let mut socket = DeadlineSocket { socket, deadline };
    let (mut connection, recorder) = inspection_client(name.clone())?;
    let result = handshake(&mut connection, &mut socket);
    let peer = inspect_peer(&connection, &recorder, &name, result)?;
    Ok(FetchResult {
        host,
        port,
        address: address.to_string(),
        peer,
    })
}

#[tauri::command]
pub async fn cert_fetch_chain(
    host: String,
    port: u16,
    server_name: Option<String>,
) -> Result<FetchResult, String> {
    let (lookup_host, name) = validate(&host, port, server_name.as_deref())?;
    fetch_chain(&host, lookup_host, port, name).await
}

pub(crate) async fn fetch_chain(
    host: &str,
    lookup_host: &str,
    port: u16,
    name: ServerName<'static>,
) -> Result<FetchResult, String> {
    let deadline = Instant::now() + FETCH_DEADLINE;
    // Tokio runs DNS resolution on its blocking pool. The system resolver may
    // finish later, but fetching stops at the deadline.
    let addresses: Vec<_> = tokio::time::timeout_at(
        deadline.into(),
        tokio::net::lookup_host((lookup_host, port)),
    )
    .await
    .map_err(|_| TIMEOUT)?
    .map_err(|_| RESOLVE)?
    .collect();
    let host = host.to_owned();
    tauri::async_runtime::spawn_blocking(move || fetch(host, port, name, addresses, deadline))
        .await
        .map_err(|_| super::FAILED)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{CertificateParams, DnType, KeyPair, SanType};

    #[test]
    fn validates_host_port_and_sni() {
        for (host, port, sni) in [
            ("", 443, None),
            ("example.com", 0, None),
            ("https://example.com", 443, None),
            ("example.com:443", 443, None),
            ("example.com\n", 443, None),
            ("example .com", 443, None),
            ("example\0.com", 443, None),
            ("*.example.com", 443, None),
            ("localhost", 443, Some("::1")),
            ("localhost", 443, Some("127.0.0.1")),
            ("localhost", 443, Some("*.example.com")),
            ("localhost", 443, Some("")),
            (&"a".repeat(254), 443, None),
        ] {
            assert_eq!(validate(host, port, sni).unwrap_err(), INVALID_INPUT);
        }
        assert!(matches!(
            validate("::1", 443, None).unwrap().1,
            ServerName::IpAddress(_)
        ));
        assert!(matches!(
            validate("127.0.0.1", 65535, None).unwrap().1,
            ServerName::IpAddress(_)
        ));
        assert!(matches!(
            validate("localhost", 443, None).unwrap().1,
            ServerName::DnsName(_)
        ));
        assert_eq!(
            validate("127.0.0.1", 443, Some("example.com"))
                .unwrap()
                .1
                .to_str(),
            "example.com"
        );
    }

    #[test]
    fn matches_sans_or_common_name_with_dns_and_ip_rules() {
        use HostMatch::{CommonNameOnly, None as NoMatch, San};
        let key = KeyPair::generate().unwrap();
        for (sans, cn, host, expected) in [
            (vec!["example.com."], "other.com", "EXAMPLE.COM.", San),
            (vec!["*.example.com."], "other.com", "www.example.com", San),
            (
                vec!["*.example.com"],
                "other.com",
                "a.b.example.com",
                NoMatch,
            ),
            (vec!["*.example.com"], "other.com", "example.com", NoMatch),
            (vec!["*.com"], "other.com", "example.com", NoMatch),
            (
                vec!["w*.example.com"],
                "other.com",
                "www.example.com",
                NoMatch,
            ),
            (vec!["example.com"], "other.com", "other.com", NoMatch),
            (vec![], "other.com.", "OTHER.COM", CommonNameOnly),
            (vec!["127.0.0.1"], "other.com", "127.0.0.1", San),
            (vec!["::1"], "other.com", "[0:0:0:0:0:0:0:1]", San),
            (vec!["127.0.0.1"], "other.com", "127.0.0.2", NoMatch),
            (vec!["127.0.0.1"], "other.com", "other.com", NoMatch),
            (vec![], "127.0.0.1", "127.0.0.1", NoMatch),
        ] {
            let mut params =
                CertificateParams::new(sans.into_iter().map(str::to_owned).collect::<Vec<_>>())
                    .unwrap();
            params.distinguished_name.push(DnType::CommonName, cn);
            params
                .subject_alt_names
                .push(SanType::Rfc822Name("admin@example.com".try_into().unwrap()));
            let cert = params.self_signed(&key).unwrap();
            let cert = view::parse_certificate(cert.der()).unwrap();
            let (_, name) = validate(host, 443, None).unwrap();
            assert_eq!(
                hostname_match(&cert, &name),
                expected,
                "{host} against {cn}"
            );
        }
    }

    #[test]
    fn normalizes_fully_qualified_hosts_and_bracketed_ipv6() {
        assert_eq!(validate("[::1]", 443, None).unwrap().0, "::1");
        assert_eq!(validate("127.0.0.1.", 443, None).unwrap().0, "127.0.0.1");
        assert_eq!(
            validate("example.com.", 443, None).unwrap().1.to_str(),
            "example.com"
        );
        assert_eq!(
            validate("localhost", 443, Some("example.com."))
                .unwrap()
                .1
                .to_str(),
            "example.com"
        );
        for (host, sni, detail) in [
            ("münchen.example", None, "punycode"),
            ("localhost", Some("münchen.example"), "punycode"),
            ("fe80::1%lo", None, "zone"),
            ("[fe80::1%lo]", None, "zone"),
        ] {
            assert_eq!(
                validate(host, 443, sni).unwrap_err(),
                ui_err("CERT_INVALID_INPUT").detail(detail).to_string()
            );
        }
    }

    #[test]
    fn times_out_when_peer_does_not_answer() {
        use std::{net::TcpListener, sync::mpsc, thread};
        for kind in [io::ErrorKind::TimedOut, io::ErrorKind::WouldBlock] {
            assert_eq!(handshake_error(kind.into()).code, TIMEOUT);
        }
        let Ok(listener) = TcpListener::bind("127.0.0.1:0") else {
            eprintln!("Loopback bind unavailable");
            return;
        };
        let address = listener.local_addr().unwrap();
        let host = address.ip().to_string();
        let port = address.port();
        let (_, name) = validate(&host, port, None).unwrap();
        let (done, wait) = mpsc::channel();
        let server = thread::spawn(move || {
            let (_socket, _) = listener.accept().unwrap();
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
        });
        let start = Instant::now();
        let result = fetch(host, port, name, [address], start + Duration::from_secs(1));
        done.send(()).unwrap();
        server.join().unwrap();
        assert_eq!(result.unwrap_err(), TIMEOUT);
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn fetches_self_signed_certificate_over_loopback() {
        use rustls::{ServerConfig, ServerConnection, pki_types::PrivatePkcs8KeyDer};
        use std::{net::TcpListener, thread};

        let listener = match TcpListener::bind("127.0.0.1:0") {
            Ok(listener) => listener,
            Err(error) => {
                eprintln!("Loopback bind unavailable: {}", error.kind());
                return;
            }
        };
        let address = listener.local_addr().unwrap();
        let host = address.ip().to_string();
        let port = address.port();
        let (_, name) = validate(&host, port, Some("example.com")).unwrap();
        let key = KeyPair::generate().unwrap();
        let cert = CertificateParams::new(vec!["example.com".into()])
            .unwrap()
            .self_signed(&key)
            .unwrap();
        let mut config =
            ServerConfig::builder_with_provider(Arc::new(crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(
                    vec![cert.der().clone()],
                    PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
                )
                .unwrap();
        config.send_tls13_tickets = 0;
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket.set_read_timeout(Some(CONNECT_TIMEOUT)).unwrap();
            socket.set_write_timeout(Some(CONNECT_TIMEOUT)).unwrap();
            let mut connection = ServerConnection::new(Arc::new(config)).unwrap();
            while connection.is_handshaking() {
                connection.complete_io(&mut socket).unwrap();
            }
            assert_eq!(connection.server_name(), Some("example.com"));
        });

        let result = fetch(
            host.clone(),
            port,
            name,
            [address],
            Instant::now() + FETCH_DEADLINE,
        )
        .unwrap();
        server.join().unwrap();
        assert_eq!(
            (result.host, result.port, result.address),
            (host, port, address.to_string())
        );
        assert_eq!(result.peer.host_match, HostMatch::San);
        assert!(result.peer.chain_ordered);
        assert_eq!(result.peer.handshake_error, None);
        assert!(matches!(
            result.peer.tls_version,
            Some("TLSv1.2" | "TLSv1.3")
        ));
        assert!(result.peer.cipher_suite.is_some());
        assert_eq!(result.peer.certificates.len(), 1);
        let reported = serde_json::to_value(&result.peer.certificates[0]).unwrap();
        assert_eq!(reported["self_signed"], "verified");
        assert_eq!(reported["sans"], serde_json::json!(["DNS:example.com"]));
    }

    #[test]
    fn records_the_chain_in_tls12_and_tls13_handshakes() {
        use rcgen::{BasicConstraints, CertifiedIssuer, IsCa};
        use rustls::{ServerConfig, ServerConnection, pki_types::PrivatePkcs8KeyDer};

        let mut ca_params = CertificateParams::default();
        ca_params
            .distinguished_name
            .push(DnType::CommonName, "Test CA");
        ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let ca = CertifiedIssuer::self_signed(ca_params, KeyPair::generate().unwrap()).unwrap();
        let key = KeyPair::generate().unwrap();
        let leaf = CertificateParams::new(vec!["example.com".into()])
            .unwrap()
            .signed_by(&key, &ca)
            .unwrap();
        let expected = vec![leaf.der().clone(), ca.der().clone()];

        // Exchange TLS records in memory so the tests also run without loopback access.
        for (version, fail_signature) in [
            (&rustls::version::TLS12, false),
            (&rustls::version::TLS13, false),
            (&rustls::version::TLS13, true),
        ] {
            use rustls::sign::{CertifiedKey, SingleCertAndKey};

            let provider = Arc::new(crypto::ring::default_provider());
            let wrong_key = KeyPair::generate().unwrap();
            let signing_key = if fail_signature { &wrong_key } else { &key };
            let signing_key = provider
                .key_provider
                .load_private_key(PrivatePkcs8KeyDer::from(signing_key.serialize_der()).into())
                .unwrap();
            let certified_key = CertifiedKey::new(expected.clone(), signing_key);
            let config = ServerConfig::builder_with_provider(provider)
                .with_protocol_versions(&[version])
                .unwrap()
                .with_no_client_auth()
                .with_cert_resolver(Arc::new(SingleCertAndKey::from(certified_key)));
            let mut server = ServerConnection::new(Arc::new(config)).unwrap();
            let (_, name) = validate("127.0.0.1", 443, Some("example.com")).unwrap();
            let (mut client, recorder) = inspection_client(name.clone()).unwrap();
            let mut result = Ok(());
            'exchange: for _ in 0..8 {
                let mut records = Vec::new();
                while client.wants_write() {
                    client.write_tls(&mut records).unwrap();
                }
                let mut input = records.as_slice();
                while !input.is_empty() {
                    server.read_tls(&mut input).unwrap();
                    server.process_new_packets().unwrap();
                }
                records.clear();
                while server.wants_write() {
                    server.write_tls(&mut records).unwrap();
                }
                let mut input = records.as_slice();
                while !input.is_empty() {
                    client.read_tls(&mut input).unwrap();
                    if let Err(error) = client.process_new_packets() {
                        result = Err(handshake_error(io::Error::new(
                            io::ErrorKind::InvalidData,
                            error,
                        )));
                        break 'exchange;
                    }
                }
                if !client.is_handshaking() && !server.is_handshaking() {
                    break;
                }
            }
            assert_eq!(result.is_err(), fail_signature);
            if !fail_signature {
                assert!(!client.is_handshaking() && !server.is_handshaking());
            }
            assert_eq!(client.protocol_version(), Some(version.version));
            assert_eq!(server.server_name(), Some("example.com"));
            assert_eq!(*recorder.certificates.lock().unwrap(), expected);
            let peer = inspect_peer(&client, &recorder, &name, result).unwrap();
            assert_eq!(peer.certificates.len(), 2);
            assert_eq!(
                peer.handshake_error.as_deref(),
                fail_signature.then_some("InvalidCertificate")
            );
        }
    }

    #[test]
    fn keeps_an_unparseable_certificate_as_a_fingerprinted_placeholder() {
        use sha1::{Digest, Sha1};
        let (_, name) = validate("example.com", 443, None).unwrap();
        let (client, recorder) = inspection_client(name.clone()).unwrap();
        let bad_der = b"invalid DER";
        let key = KeyPair::generate().unwrap();
        let cert = CertificateParams::default().self_signed(&key).unwrap();
        recorder
            .certificates
            .lock()
            .unwrap()
            .extend([CertificateDer::from(bad_der.to_vec()), cert.der().clone()]);
        let peer = inspect_peer(
            &client,
            &recorder,
            &name,
            Err(tls_error("InvalidCertificate")),
        )
        .unwrap();
        let json = serde_json::to_value(peer).unwrap();
        let placeholder = &json["certificates"][0];
        let fingerprint = |bytes: &[u8]| {
            bytes
                .iter()
                .map(|b| format!("{b:02X}"))
                .collect::<Vec<_>>()
                .join(":")
        };
        assert_eq!(placeholder["sha1"], fingerprint(&Sha1::digest(bad_der)));
        assert_eq!(
            placeholder["sha256"],
            fingerprint(&rsa::sha2::Sha256::digest(bad_der))
        );
        assert_eq!(placeholder["parse_error"], true);
        assert_eq!(placeholder["subject"], "");
        assert_eq!(placeholder["version"], 0);
        assert_eq!(json["certificates"][1]["parse_error"], false);
        assert_eq!(json["host_match"], "none");
        assert_eq!(json["chain_ordered"], false);
        assert_eq!(json["tls_version"], serde_json::Value::Null);
        assert_eq!(json["cipher_suite"], serde_json::Value::Null);
    }
}
