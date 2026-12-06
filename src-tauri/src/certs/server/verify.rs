use super::{error, renewal::install::public_pem};
use crate::{
    certs::{
        fetch::{self, HostMatch},
        view::{inspect_chain, now_unix},
    },
    sessions::SavedSession,
    ui_error::log_line,
};
use serde::Serialize;
use x509_parser::pem::parse_x509_pem;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyServed {
    served: bool,
    expected_sha256: String,
    served_sha256: Option<String>,
    served_serial: Option<String>,
    expected_serial: String,
    host_match: HostMatch,
    handshake_error: Option<String>,
}

pub(super) async fn verify_served(
    sessions: &[SavedSession],
    session_id: &str,
    port: u16,
    server_name: &str,
    certificate_pem: &str,
) -> Result<VerifyServed, String> {
    let host = &sessions
        .iter()
        .find(|session| session.id == session_id && session.kind == "ssh")
        .ok_or_else(|| error("SERVER_CERTS_SESSION_MISSING"))?
        .host;
    let (lookup_host, name) = fetch::validate(host, port, Some(server_name))?;
    let pem = public_pem(certificate_pem, true)?;
    let (_, leaf) = parse_x509_pem(pem.as_bytes())
        .map_err(|_| error("SERVER_CERTS_INSTALL_INVALID_CERTIFICATE"))?;
    let expected = inspect_chain([leaf.contents.as_slice()], now_unix())?.remove(0);
    let mut result = VerifyServed {
        served: false,
        expected_sha256: expected.sha256,
        served_sha256: None,
        served_serial: None,
        expected_serial: expected.serial,
        host_match: HostMatch::None,
        handshake_error: None,
    };
    match fetch::fetch_chain(host, lookup_host, port, name).await {
        Ok(fetched) => {
            let peer = fetched.peer;
            result.host_match = peer.host_match;
            result.handshake_error = peer.handshake_error;
            if let Some(leaf) = peer.certificates.into_iter().next() {
                result.served =
                    result.handshake_error.is_none() && leaf.sha256 == result.expected_sha256;
                result.served_sha256 = Some(leaf.sha256);
                result.served_serial = Some(leaf.serial);
            }
        }
        Err(cause) => {
            result.handshake_error = Some(log_line(&cause));
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{CertificateParams, KeyPair};
    use rustls::{ServerConfig, ServerConnection, pki_types::PrivatePkcs8KeyDer};
    use std::{net::TcpListener, sync::Arc, thread, time::Duration};

    #[tokio::test]
    async fn verifies_matching_and_different_leaves_at_the_saved_session_host() {
        let Ok(listener) = TcpListener::bind("127.0.0.1:0") else {
            eprintln!("Loopback bind unavailable");
            return;
        };
        let address = listener.local_addr().unwrap();
        let server_name = "vhost.example.test";
        let key = KeyPair::generate().unwrap();
        let certificate = |serial: u64| {
            let mut params = CertificateParams::new(vec![server_name.into()]).unwrap();
            params.serial_number = Some(serial.into());
            params.self_signed(&key).unwrap()
        };
        let leaf = certificate(11);
        let other = certificate(22);
        let config = Arc::new(
            ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(
                    vec![leaf.der().clone()],
                    PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
                )
                .unwrap(),
        );
        let session: SavedSession = serde_json::from_value(serde_json::json!({
            "id": "saved-test", "name": "SSH target", "folder": "", "host": address.ip()
        }))
        .unwrap();
        let sessions = [session];
        assert_eq!(
            verify_served(
                &sessions,
                "127.0.0.1",
                address.port(),
                server_name,
                &leaf.pem()
            )
            .await
            .unwrap_err(),
            "SERVER_CERTS_SESSION_MISSING"
        );
        let server = thread::spawn(move || {
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                socket
                    .set_write_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut tls = ServerConnection::new(config.clone()).unwrap();
                while tls.is_handshaking() {
                    tls.complete_io(&mut socket).unwrap();
                }
                assert_eq!(tls.server_name(), Some(server_name));
            }
        });
        for (expected, matching) in [(&leaf, true), (&other, false)] {
            let result = verify_served(
                &sessions,
                "saved-test",
                address.port(),
                server_name,
                &expected.pem(),
            )
            .await
            .unwrap();
            assert_eq!(result.served, matching);
            assert_eq!(result.host_match, HostMatch::San);
            assert_eq!(result.handshake_error, None);
            assert_eq!(result.served_serial.as_deref(), Some("0B"));
            assert_eq!(result.expected_serial, if matching { "0B" } else { "16" });
            assert_eq!(
                result.served_sha256.as_deref() == Some(&result.expected_sha256),
                matching
            );
        }
        server.join().unwrap();
    }
}
