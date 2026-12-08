use std::{net::SocketAddr, sync::Arc, time::Duration};

use http::StatusCode;
use rustls::{
    pki_types::PrivatePkcs8KeyDer, version::TLS13, ClientConfig, RootCertStore, ServerConfig,
};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use worth_http::facade::{HttpLimits, HttpServerError, HttpTlsPolicy, JsonBodyExtractor};

use super::{
    wire::{request, Client, Protocol, PROTOCOLS},
    world,
};

#[tokio::test]
async fn non_loopback_requires_tls_and_localhost_negotiates_tls_13_and_both_protocols() {
    let plaintext = world::memory();
    assert!(matches!(
        plaintext.listen("0.0.0.0:8443".parse().unwrap()).await,
        Err(HttpServerError::PlaintextNonLoopbackRefused)
    ));
    let loopback: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let listener = plaintext.listen(loopback).await.unwrap();
    plaintext
        .handle()
        .graceful_shutdown(Duration::from_secs(5))
        .await
        .unwrap();
    listener.wait().await.unwrap();

    let cert = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    let der = cert.cert.der().clone();
    let tls = ServerConfig::builder_with_protocol_versions(&[&TLS13])
        .with_no_client_auth()
        .with_single_cert(
            vec![der.clone()],
            PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der()).into(),
        )
        .unwrap();
    let server = world::config(
        world::home(None, false),
        HttpLimits::default(),
        JsonBodyExtractor,
    )
    .with_tls(HttpTlsPolicy::Tls13(Arc::new(tls)))
    .build()
    .unwrap();
    let listener = server.listen(loopback).await.unwrap();
    let mut roots = RootCertStore::empty();
    roots.add(der).unwrap();
    for protocol in PROTOCOLS {
        let mut config = ClientConfig::builder_with_protocol_versions(&[&TLS13])
            .with_root_certificates(roots.clone())
            .with_no_client_auth();
        let alpn = match protocol {
            Protocol::H1 => b"http/1.1".as_slice(),
            Protocol::H2 => b"h2",
        };
        config.alpn_protocols = vec![alpn.to_vec()];
        let tcp = TcpStream::connect(listener.local_addr()).await.unwrap();
        let io = TlsConnector::from(Arc::new(config))
            .connect("localhost".try_into().unwrap(), tcp)
            .await
            .unwrap();
        assert_eq!(
            io.get_ref().1.protocol_version(),
            Some(rustls::ProtocolVersion::TLSv1_3)
        );
        assert_eq!(io.get_ref().1.alpn_protocol(), Some(alpn));
        let mut client = Client::handshake(io, protocol).await.unwrap();
        let response = client
            .send(request("GET", "/readyz", None, ""))
            .await
            .unwrap();
        assert_eq!(response.code, StatusCode::OK);
    }
    server
        .handle()
        .graceful_shutdown(Duration::from_secs(5))
        .await
        .unwrap();
    listener.wait().await.unwrap();
}
