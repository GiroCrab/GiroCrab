use std::cell::Cell;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use rustls::client::WebPkiServerVerifier;
use rustls::crypto::aws_lc_rs::{self, kx_group};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
use rustls::{
    ClientConfig, NamedGroup, RootCertStore, ServerConfig, ServerConnection, StreamOwned,
};
use tokio::net::TcpListener;
use tokio_tungstenite::connect_async_tls_with_config;
use tokio_tungstenite::tungstenite::{self, Message};

use crate::connectors::{client_builder, read_text_limited};

const TIMEOUT: Duration = Duration::from_secs(5);

thread_local! {
    static TRUST_LOOPBACK_CA: Cell<bool> = const { Cell::new(false) };
}

fn trusting_loopback_ca<T>(build: impl FnOnce() -> T) -> T {
    TRUST_LOOPBACK_CA.set(true);
    let result = build();
    TRUST_LOOPBACK_CA.set(false);
    result
}

/// Allow the loopback fixture in a copy of the active TLS config. Keep its
/// actual provider and leave the cached config and system trust store alone.
pub(super) fn with_loopback_ca(config: Arc<ClientConfig>) -> Arc<ClientConfig> {
    if !TRUST_LOOPBACK_CA.get() {
        return config;
    }

    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from_pem_slice(LOOPBACK_CA).unwrap())
        .unwrap();
    let verifier = WebPkiServerVerifier::builder_with_provider(
        Arc::new(roots),
        Arc::clone(config.crypto_provider()),
    )
    .build()
    .unwrap();
    let mut config = (*config).clone();
    config.dangerous().set_certificate_verifier(verifier);
    Arc::new(config)
}

#[derive(Clone, Copy, Debug)]
enum Transport {
    Http,
    WebSocket,
}

impl Transport {
    async fn connect(self, address: SocketAddr) {
        match self {
            Self::Http => {
                let client =
                    trusting_loopback_ca(|| client_builder(TIMEOUT).no_proxy().build()).unwrap();
                let response = client
                    .get(format!("https://{address}/"))
                    .send()
                    .await
                    .unwrap()
                    .error_for_status()
                    .unwrap();
                let body = read_text_limited(response).await.unwrap();
                assert_eq!(body, "ok");
            }
            Self::WebSocket => {
                let connector = trusting_loopback_ca(super::ws_connector).unwrap();
                let (mut socket, _) = connect_async_tls_with_config(
                    format!("wss://{address}/"),
                    None,
                    false,
                    connector,
                )
                .await
                .unwrap();
                assert_eq!(socket.next().await.unwrap().unwrap(), Message::text("ok"));
            }
        }
    }

    fn serve(self, mut stream: StreamOwned<ServerConnection, TcpStream>) {
        match self {
            Self::Http => {
                let mut reader = BufReader::new(&mut stream);
                let mut line = String::new();
                loop {
                    line.clear();
                    assert_ne!(
                        reader.read_line(&mut line).unwrap(),
                        0,
                        "incomplete HTTP request"
                    );
                    if line == "\r\n" {
                        break;
                    }
                }
                stream
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                    )
                    .unwrap();
                stream.flush().unwrap();
            }
            Self::WebSocket => {
                let mut socket = tungstenite::accept(stream).unwrap();
                socket.send(Message::text("ok")).unwrap();
            }
        }
    }
}

async fn assert_handshakes(transport: Transport) {
    use kx_group::{X25519, X25519MLKEM768};

    // Let the client preference decide between both groups on the modern server.
    for (groups, expected) in [
        (vec![X25519, X25519MLKEM768], NamedGroup::X25519MLKEM768),
        (vec![X25519], NamedGroup::X25519),
    ] {
        let mut provider = aws_lc_rs::default_provider();
        provider.kx_groups = groups;
        let config = ServerConfig::builder_with_provider(Arc::new(provider))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from_pem_slice(LOOPBACK_CERT).unwrap()],
                PrivateKeyDer::from_pem_slice(LOOPBACK_KEY).unwrap(),
            )
            .unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let serve = async {
            let (socket, _) = listener.accept().await.unwrap();
            let mut socket = socket.into_std().unwrap();
            socket.set_nonblocking(false).unwrap();
            socket.set_read_timeout(Some(TIMEOUT)).unwrap();
            socket.set_write_timeout(Some(TIMEOUT)).unwrap();
            tokio::task::spawn_blocking(move || {
                let mut connection = ServerConnection::new(Arc::new(config)).unwrap();
                connection.complete_io(&mut socket).unwrap();
                let group = connection.negotiated_key_exchange_group().unwrap().name();
                transport.serve(StreamOwned::new(connection, socket));
                group
            })
            .await
            .unwrap()
        };

        let (actual, ()) = tokio::time::timeout(TIMEOUT, async {
            tokio::join!(serve, transport.connect(address))
        })
        .await
        .unwrap_or_else(|_| panic!("{transport:?} connection timed out with {expected:?}"));
        assert_eq!(
            actual, expected,
            "{transport:?} negotiated an unexpected TLS group"
        );
    }
}

#[tokio::test]
async fn https_prefers_hybrid_and_connects_to_classical_server() {
    assert_handshakes(Transport::Http).await;
}

#[tokio::test]
async fn wss_prefers_hybrid_and_connects_to_classical_server() {
    assert_handshakes(Transport::WebSocket).await;
}

// Public loopback-only fixtures. The CA's signing key is not retained.
const LOOPBACK_CA: &[u8] = b"-----BEGIN CERTIFICATE-----
MIIBYTCCAQigAwIBAgIUIfp84YD1W4hPbNaZMNC+RKU2F70wCgYIKoZIzj0EAwIw
JDEiMCAGA1UEAwwZR2lyb0NyYWIgTG9vcGJhY2sgVGVzdCBDQTAgFw0yMDAxMDEw
MDAwMDBaGA8yMTIwMDEwMTAwMDAwMFowJDEiMCAGA1UEAwwZR2lyb0NyYWIgTG9v
cGJhY2sgVGVzdCBDQTBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IABKa4NPTmjUSX
t4LUntzK33Vaay+JGHLxGUp0vvN+1MOAokbcgK/pIDsb1I/O5b1/rV4SPFCCbo1F
mUJRGdWwbhejFjAUMBIGA1UdEwEB/wQIMAYBAf8CAQAwCgYIKoZIzj0EAwIDRwAw
RAIgJoZvIw3Kc88cmY8MSPEbgEm7IF/VDpDghH6+dPVJZUUCIFuxoUKGIHl4CKe8
SHni8mF6mzVS7iKOTB+0p1m08+5c
-----END CERTIFICATE-----
";

const LOOPBACK_CERT: &[u8] = b"-----BEGIN CERTIFICATE-----
MIIBhjCCASygAwIBAgIUPU2ZB3IBekuCHhsNGQdf14ecWc8wCgYIKoZIzj0EAwIw
JDEiMCAGA1UEAwwZR2lyb0NyYWIgTG9vcGJhY2sgVGVzdCBDQTAgFw0yMDAxMDEw
MDAwMDBaGA8yMTIwMDEwMTAwMDAwMFowKDEmMCQGA1UEAwwdR2lyb0NyYWIgTG9v
cGJhY2sgVGVzdCBTZXJ2ZXIwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAAQ4UJEi
h+06yeypHOCEYRpJHdkT0lV7EaIofSeYscd7T3SWgswbw8RU6GCqi4Pnl1gZyodS
mfEmel75yVHb3PkKozYwNDAMBgNVHRMBAf8EAjAAMA8GA1UdEQQIMAaHBH8AAAEw
EwYDVR0lBAwwCgYIKwYBBQUHAwEwCgYIKoZIzj0EAwIDSAAwRQIgS7pxUCTsFcIG
Oe1kjmJyjyx3IKRq2mbfJ9iTXhnPVaoCIQD1OK/GCVMTZwnMgvrA6AJyH4NGCQqj
9uIS6e3LXRlGHQ==
-----END CERTIFICATE-----
";

const LOOPBACK_KEY: &[u8] = b"-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg013Avbw+AHFnX5QM
hCC0ZO7FgPQ4Yt4EwCzWRdLDCwqhRANCAAQ4UJEih+06yeypHOCEYRpJHdkT0lV7
EaIofSeYscd7T3SWgswbw8RU6GCqi4Pnl1gZyodSmfEmel75yVHb3PkK
-----END PRIVATE KEY-----
";
