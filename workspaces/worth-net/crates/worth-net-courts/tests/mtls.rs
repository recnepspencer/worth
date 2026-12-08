use std::{
    collections::BTreeMap,
    time::{Duration, SystemTime},
};

use http::StatusCode;
use rcgen::{CertificateParams, ExtendedKeyUsagePurpose, KeyPair, SanType};
use rustls::{
    pki_types::PrivatePkcs8KeyDer, version::TLS13, ClientConfig, ProtocolVersion, RootCertStore,
};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use worth_http::facade::{HttpAuthentication, HttpLimits, JsonBodyExtractor};
use worth_net::facade::{MtlsClientConfig, MtlsPrincipalMapper, MtlsServerConfig};
use worth_query_host::facade::admission::authenticated_principal::{
    WorthQueryAuthenticationAudience, WorthQueryAuthenticationMethod,
};

use super::{
    wire::{request, Client, Protocol},
    world,
};

#[tokio::test]
async fn localhost_requires_client_certificate_and_maps_verified_spiffe_identity() {
    let authority = CertificateAuthority::new();
    let server = world::config(
        world::home(None, false),
        HttpLimits::default(),
        JsonBodyExtractor,
    )
    .with_tls(authority.server().into())
    .with_authentication(principals(&["writer"]))
    .build()
    .unwrap();
    let listener = server.listen("127.0.0.1:0".parse().unwrap()).await.unwrap();

    for (uri, expected) in [
        ("writer", StatusCode::OK),
        ("unmapped", StatusCode::UNAUTHORIZED),
    ] {
        let tls = authority.client(uri);
        let stream = TcpStream::connect(listener.local_addr()).await.unwrap();
        let stream = TlsConnector::from(tls.into_rustls())
            .connect("localhost".try_into().unwrap(), stream)
            .await
            .unwrap();
        assert_eq!(
            stream.get_ref().1.protocol_version(),
            Some(ProtocolVersion::TLSv1_3)
        );
        assert_eq!(stream.get_ref().1.alpn_protocol(), Some(b"h2".as_slice()));
        let mut client = Client::handshake(stream, Protocol::H2).await.unwrap();
        let response = client
            .send(request("GET", "/documents/1", None, ""))
            .await
            .unwrap();
        assert_eq!(response.code, expected);
    }
    assert_eq!(server.handle().opened_sessions(), 1);

    let mut anonymous = ClientConfig::builder_with_protocol_versions(&[&TLS13])
        .with_root_certificates(authority.roots)
        .with_no_client_auth();
    anonymous.alpn_protocols = vec![b"h2".to_vec()];
    let stream = TcpStream::connect(listener.local_addr()).await.unwrap();
    if let Ok(stream) = TlsConnector::from(std::sync::Arc::new(anonymous))
        .connect("localhost".try_into().unwrap(), stream)
        .await
        && let Ok(mut client) = Client::handshake(stream, Protocol::H2).await
    {
        assert!(client
            .send(request("GET", "/readyz", None, ""))
            .await
            .is_err());
    }
    server
        .handle()
        .graceful_shutdown(Duration::from_secs(5))
        .await
        .unwrap();
    listener.wait().await.unwrap();
}

pub(super) fn principals(subjects: &[&str]) -> HttpAuthentication<world::DocumentSchema> {
    let identities = subjects
        .iter()
        .map(|subject| (spiffe(subject), world::identity(subject)));
    let mapper = MtlsPrincipalMapper::new(
        "worth.court.mtls.v1".to_owned(),
        identities.collect::<BTreeMap<_, _>>(),
    );
    HttpAuthentication::new(
        mapper,
        WorthQueryAuthenticationAudience::of(world::Audience),
        WorthQueryAuthenticationMethod::of(world::MethodIdentity),
    )
}

pub(super) struct CertificateAuthority {
    ca: rcgen::CertifiedIssuer<'static, KeyPair>,
    roots: RootCertStore,
}

impl CertificateAuthority {
    pub(super) fn new() -> Self {
        let mut ca = CertificateParams::default();
        ca.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let ca = rcgen::CertifiedIssuer::self_signed(ca, KeyPair::generate().unwrap()).unwrap();
        let mut roots = RootCertStore::empty();
        roots.add(ca.der().clone()).unwrap();
        Self { ca, roots }
    }

    pub(super) fn server(&self) -> MtlsServerConfig {
        let key = KeyPair::generate().unwrap();
        let mut server = CertificateParams::new(vec!["localhost".to_owned()]).unwrap();
        server.not_after = rcgen::date_time_ymd(2100, 1, 1);
        server.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        let server = server.signed_by(&key, &self.ca).unwrap();
        MtlsServerConfig::new(
            self.roots.clone(),
            vec![server.der().clone()],
            key_der(&key),
        )
        .unwrap()
    }

    pub(super) fn client(&self, subject: &str) -> MtlsClientConfig {
        self.client_expiring(subject, None)
    }

    pub(super) fn client_valid_for(&self, subject: &str, validity: Duration) -> MtlsClientConfig {
        let expires = (SystemTime::now() + validity)
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap();
        self.client_expiring(subject, Some(expires))
    }

    fn client_expiring(&self, subject: &str, not_after: Option<Duration>) -> MtlsClientConfig {
        let key = KeyPair::generate().unwrap();
        let mut client = CertificateParams::default();
        client.not_after = match not_after {
            Some(expires) => rcgen::date_time_ymd(1970, 1, 1) + expires,
            None => rcgen::date_time_ymd(2100, 1, 1),
        };
        client
            .extended_key_usages
            .push(ExtendedKeyUsagePurpose::ClientAuth);
        client
            .subject_alt_names
            .push(SanType::URI(spiffe(subject).try_into().unwrap()));
        let client = client.signed_by(&key, &self.ca).unwrap();
        MtlsClientConfig::new(
            self.roots.clone(),
            vec![client.der().clone()],
            key_der(&key),
        )
        .unwrap()
    }
}

fn spiffe(subject: &str) -> String {
    format!("spiffe://test.example/{subject}")
}

fn key_der(key: &KeyPair) -> rustls::pki_types::PrivateKeyDer<'static> {
    PrivatePkcs8KeyDer::from(key.serialize_der()).into()
}
