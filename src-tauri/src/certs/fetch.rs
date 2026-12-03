use super::{
    INVALID_INPUT,
    csr::dns_valid,
    view::{self, CertInfo},
};
use crate::ui_error::{ui_code, ui_err};
use rustls::{
    ClientConfig, ClientConnection, DigitallySignedStruct, Error, ProtocolVersion, SignatureScheme,
    Stream,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{self, WebPkiSupportedAlgorithms},
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use serde::Serialize;
use std::{
    io,
    net::{IpAddr, Shutdown, TcpStream, ToSocketAddrs},
    sync::{Arc, Mutex},
    time::Duration,
};
use x509_parser::{
    oid_registry::OID_X509_EXT_SUBJECT_ALT_NAME,
    prelude::{GeneralName, X509Certificate},
};

const TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT: &str = ui_code("CERT_FETCH_CONNECT");
const NO_CERT: &str = ui_code("CERT_FETCH_NO_CERT");

/// Reports the peer's certificates and their hostname match. No root store or trust check is used.
#[derive(Debug, Serialize)]
pub struct FetchResult {
    host: String,
    port: u16,
    address: String,
    tls_version: &'static str,
    cipher_suite: String,
    certificates: Vec<CertInfo>,
    hostname_matches: bool,
    chain_ordered: bool,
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

fn validate(
    host: &str,
    port: u16,
    server_name: Option<&str>,
) -> Result<ServerName<'static>, String> {
    if port == 0 || (host.parse::<IpAddr>().is_err() && !dns_valid(host, false)) {
        return Err(INVALID_INPUT.into());
    }
    if server_name.is_some_and(|name| !dns_valid(name, false) || name.parse::<IpAddr>().is_ok()) {
        return Err(INVALID_INPUT.into());
    }
    // Parse IPs first so they never become DNS names or get sent as SNI.
    let name = server_name.unwrap_or(host);
    if let Ok(ip) = name.parse::<IpAddr>() {
        return Ok(ServerName::IpAddress(ip.into()));
    }
    let dns = rustls::pki_types::DnsName::try_from(name.to_owned()).map_err(|_| INVALID_INPUT)?;
    Ok(ServerName::DnsName(dns))
}

fn dns_matches(pattern: &str, name: &str) -> bool {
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

fn hostname_matches(cert: &X509Certificate<'_>, name: &ServerName<'_>) -> bool {
    match cert.get_extension_unique(&OID_X509_EXT_SUBJECT_ALT_NAME) {
        Ok(Some(_)) => cert
            .subject_alternative_name()
            .ok()
            .flatten()
            .is_some_and(|san| {
                san.value
                    .general_names
                    .iter()
                    .any(|entry| match (name, entry) {
                        (ServerName::DnsName(name), GeneralName::DNSName(pattern)) => {
                            dns_matches(pattern, name.as_ref())
                        }
                        (ServerName::IpAddress(ip), GeneralName::IPAddress(bytes)) => {
                            view::san_ip(bytes) == Some(IpAddr::from(*ip))
                        }
                        _ => false,
                    })
            }),
        Ok(None) => match name {
            ServerName::DnsName(name) => cert.subject().iter_common_name().any(|cn| {
                cn.as_str()
                    .is_ok_and(|pattern| dns_matches(pattern, name.as_ref()))
            }),
            _ => false,
        },
        Err(_) => false,
    }
}

fn tls_error(detail: &'static str) -> String {
    ui_err("CERT_FETCH_TLS").detail(detail).into()
}

fn handshake_error(error: io::Error) -> String {
    let tls = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<Error>());
    match tls {
        Some(Error::NoCertificatesPresented) => NO_CERT.into(),
        Some(Error::AlertReceived(_)) => tls_error("AlertReceived"),
        Some(Error::InvalidCertificate(_)) => tls_error("InvalidCertificate"),
        Some(Error::InvalidMessage(_)) => tls_error("InvalidMessage"),
        Some(Error::PeerIncompatible(_)) => tls_error("PeerIncompatible"),
        Some(Error::PeerMisbehaved(_)) => tls_error("PeerMisbehaved"),
        Some(_) => tls_error("HandshakeError"),
        None if error.kind() == io::ErrorKind::UnexpectedEof => tls_error("UnexpectedEof"),
        None => CONNECT.into(),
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

fn fetch(host: String, port: u16, name: ServerName<'static>) -> Result<FetchResult, String> {
    let resolve = ui_code("CERT_FETCH_RESOLVE");
    let mut addresses = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|_| resolve)?
        .peekable();
    if addresses.peek().is_none() {
        return Err(resolve.into());
    }
    let (address, mut socket) = addresses
        .find_map(|address| {
            TcpStream::connect_timeout(&address, TIMEOUT)
                .ok()
                .map(|socket| (address, socket))
        })
        .ok_or(CONNECT)?;
    socket
        .set_read_timeout(Some(TIMEOUT))
        .map_err(|_| CONNECT)?;
    socket
        .set_write_timeout(Some(TIMEOUT))
        .map_err(|_| CONNECT)?;

    let (mut connection, recorder) = inspection_client(name.clone())?;
    let stream = Stream::new(&mut connection, &mut socket);
    while stream.conn.is_handshaking() {
        let progress = stream
            .conn
            .complete_io(stream.sock)
            .map_err(handshake_error)?;
        if progress == (0, 0) {
            return Err(tls_error("UnexpectedEof"));
        }
    }
    stream.conn.send_close_notify();
    let _ = stream.conn.complete_io(stream.sock);
    let _ = stream.sock.shutdown(Shutdown::Both);

    let tls_version = match connection.protocol_version() {
        Some(ProtocolVersion::TLSv1_2) => "TLSv1.2",
        Some(ProtocolVersion::TLSv1_3) => "TLSv1.3",
        _ => return Err(tls_error("ProtocolVersion")),
    };
    let cipher_suite = connection
        .negotiated_cipher_suite()
        .ok_or_else(|| tls_error("CipherSuite"))?
        .suite();
    let chain = recorder.certificates.lock().map_err(|_| super::FAILED)?;
    let leaf = chain.first().ok_or(NO_CERT)?;
    let leaf = view::parse_certificate(leaf).ok_or_else(|| tls_error("InvalidCertificate"))?;
    let certificates = view::inspect_chain(chain.iter().map(AsRef::as_ref), view::now_unix())
        .map_err(|error| {
            if error == view::UNRECOGNISED {
                tls_error("InvalidCertificate")
            } else {
                error
            }
        })?;
    Ok(FetchResult {
        host,
        port,
        address: address.to_string(),
        tls_version,
        cipher_suite: format!("{cipher_suite:?}"),
        hostname_matches: hostname_matches(&leaf, &name),
        chain_ordered: view::chain_ordered(&certificates),
        certificates,
    })
}

#[tauri::command]
pub async fn cert_fetch_chain(
    host: String,
    port: u16,
    server_name: Option<String>,
) -> Result<FetchResult, String> {
    let name = validate(&host, port, server_name.as_deref())?;
    tauri::async_runtime::spawn_blocking(move || fetch(host, port, name))
        .await
        .map_err(|_| super::FAILED)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{CertificateParams, DnType, KeyPair};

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
            ("[::1]", 443, None),
            ("localhost", 443, Some("::1")),
            ("localhost", 443, Some("127.0.0.1")),
            ("localhost", 443, Some("*.example.com")),
            ("localhost", 443, Some("")),
            (&"a".repeat(254), 443, None),
        ] {
            assert_eq!(validate(host, port, sni).unwrap_err(), INVALID_INPUT);
        }
        assert!(matches!(
            validate("::1", 443, None).unwrap(),
            ServerName::IpAddress(_)
        ));
        assert!(matches!(
            validate("127.0.0.1", 65535, None).unwrap(),
            ServerName::IpAddress(_)
        ));
        assert!(matches!(
            validate("localhost", 443, None).unwrap(),
            ServerName::DnsName(_)
        ));
        assert_eq!(
            validate("127.0.0.1", 443, Some("example.com"))
                .unwrap()
                .to_str(),
            "example.com"
        );
    }

    #[test]
    fn matches_sans_or_common_name_with_dns_and_ip_rules() {
        let key = KeyPair::generate().unwrap();
        for (sans, cn, host, expected) in [
            (vec!["example.com"], "other.com", "EXAMPLE.COM", true),
            (vec!["*.example.com"], "other.com", "www.example.com", true),
            (vec!["*.example.com"], "other.com", "a.b.example.com", false),
            (vec!["*.example.com"], "other.com", "example.com", false),
            (
                vec!["w*.example.com"],
                "other.com",
                "www.example.com",
                false,
            ),
            (vec!["example.com"], "other.com", "other.com", false),
            (vec![], "other.com", "other.com", true),
            (vec!["127.0.0.1"], "other.com", "127.0.0.1", true),
            (vec!["::1"], "other.com", "0:0:0:0:0:0:0:1", true),
            (vec!["127.0.0.1"], "other.com", "127.0.0.2", false),
            (vec!["127.0.0.1"], "other.com", "other.com", false),
            (vec![], "127.0.0.1", "127.0.0.1", false),
        ] {
            let mut params =
                CertificateParams::new(sans.into_iter().map(str::to_owned).collect::<Vec<_>>())
                    .unwrap();
            params.distinguished_name.push(DnType::CommonName, cn);
            let cert = params.self_signed(&key).unwrap();
            let cert = view::parse_certificate(cert.der()).unwrap();
            let name = validate(host, 443, None).unwrap();
            assert_eq!(
                hostname_matches(&cert, &name),
                expected,
                "{host} against {cn}, {:?}",
                cert.subject_alternative_name()
            );
        }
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
        let name = validate(&host, port, Some("example.com")).unwrap();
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
            socket.set_read_timeout(Some(TIMEOUT)).unwrap();
            socket.set_write_timeout(Some(TIMEOUT)).unwrap();
            let mut connection = ServerConnection::new(Arc::new(config)).unwrap();
            while connection.is_handshaking() {
                connection.complete_io(&mut socket).unwrap();
            }
            assert_eq!(connection.server_name(), Some("example.com"));
        });

        let result = fetch(host.clone(), port, name).unwrap();
        server.join().unwrap();
        assert_eq!(
            (result.host, result.port, result.address),
            (host, port, address.to_string())
        );
        assert!(result.hostname_matches && result.chain_ordered);
        assert!(matches!(result.tls_version, "TLSv1.2" | "TLSv1.3"));
        assert!(!result.cipher_suite.is_empty());
        assert_eq!(result.certificates.len(), 1);
        let reported = serde_json::to_value(&result.certificates[0]).unwrap();
        assert_eq!(reported["self_signed"], true);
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

        // Exchange TLS records in memory so the handshake works in network-disabled sandboxes.
        for version in [&rustls::version::TLS12, &rustls::version::TLS13] {
            let config =
                ServerConfig::builder_with_provider(Arc::new(crypto::ring::default_provider()))
                    .with_protocol_versions(&[version])
                    .unwrap()
                    .with_no_client_auth()
                    .with_single_cert(
                        expected.clone(),
                        PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
                    )
                    .unwrap();
            let mut server = ServerConnection::new(Arc::new(config)).unwrap();
            let name = validate("127.0.0.1", 443, Some("example.com")).unwrap();
            let (mut client, recorder) = inspection_client(name).unwrap();
            for _ in 0..8 {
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
                    client.process_new_packets().unwrap();
                }
                if !client.is_handshaking() && !server.is_handshaking() {
                    break;
                }
            }
            assert!(!client.is_handshaking() && !server.is_handshaking());
            assert_eq!(client.protocol_version(), Some(version.version));
            assert_eq!(server.server_name(), Some("example.com"));
            assert_eq!(*recorder.certificates.lock().unwrap(), expected);
        }
    }
}
