//! The live wire: a test CA with SPIFFE client certificates, a server over
//! TLS 1.3 on loopback, and an HTTP/2 client that sends requests and reads
//! responses and server-sent events.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http::{Method, Request, Response, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::client::conn::http2;
use hyper_util::rt::{TokioExecutor, TokioIo};
use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, IsCa, KeyPair, SanType};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName};
use rustls::{ClientConfig, RootCertStore};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use worth_http::{
    parse_entity_hex, Authenticator, BranchHeaderPolicy, HttpRouter, HttpServer, HttpServerConfig,
    HttpServerHandle, PqTlsPolicy, TlsConfig,
};
use worth_query_host::EntityId;

use super::fixture::{Desk, World};

/// A test CA and the certificates it issued.
pub struct Pki {
    ca: String,
    server: (String, String),
    clients: Vec<(String, String, String)>,
}

impl Pki {
    /// A CA, a `localhost` server certificate and one client certificate
    /// per SPIFFE id in `spiffe`.
    pub fn issue(spiffe: &[&str]) -> Self {
        let mut ca = CertificateParams::new(Vec::<String>::new()).unwrap();
        ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let ca = CertifiedIssuer::self_signed(ca, KeyPair::generate().unwrap()).unwrap();
        let leaf = |params: CertificateParams| {
            let key = KeyPair::generate().unwrap();
            (
                params.signed_by(&key, &ca).unwrap().pem(),
                key.serialize_pem(),
            )
        };
        let server = leaf(CertificateParams::new(vec!["localhost".to_owned()]).unwrap());
        let clients = spiffe
            .iter()
            .map(|id| {
                let mut params = CertificateParams::new(Vec::<String>::new()).unwrap();
                params.subject_alt_names = vec![SanType::URI(id.to_string().try_into().unwrap())];
                let (chain, key) = leaf(params);
                (id.to_string(), chain, key)
            })
            .collect();
        Self {
            ca: ca.pem(),
            server,
            clients,
        }
    }

    /// The server's TLS settings: the `localhost` certificate under
    /// `policy`, verifying (optional) client certificates against the CA.
    pub fn server_tls(&self, policy: PqTlsPolicy) -> TlsConfig {
        TlsConfig::from_pem(self.server.0.as_bytes(), self.server.1.as_bytes())
            .unwrap()
            .post_quantum(policy)
            .verify_clients(self.ca.as_bytes(), false)
            .unwrap()
    }

    /// A TLS 1.3, `h2` client trusting the CA, presenting the certificate
    /// of `spiffe` when one is named.
    pub fn client(&self, provider: CryptoProvider, spiffe: Option<&str>) -> ClientConfig {
        let mut roots = RootCertStore::empty();
        roots
            .add(CertificateDer::from_pem_slice(self.ca.as_bytes()).unwrap())
            .unwrap();
        let builder = ClientConfig::builder_with_provider(Arc::new(provider))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_root_certificates(roots);
        let mut config = match spiffe {
            None => builder.with_no_client_auth(),
            Some(spiffe) => {
                let (_, chain, key) = self.clients.iter().find(|(id, _, _)| id == spiffe).unwrap();
                let chain = CertificateDer::pem_slice_iter(chain.as_bytes())
                    .map(Result::unwrap)
                    .collect();
                builder
                    .with_client_auth_cert(
                        chain,
                        PrivateKeyDer::from_pem_slice(key.as_bytes()).unwrap(),
                    )
                    .unwrap()
            }
        };
        config.alpn_protocols = vec![b"h2".to_vec()];
        config
    }
}

pub const ALICE_SPIFFE: &str = "spiffe://desk.test/alice";
/// A certificate the CA issued to an id no authenticator maps.
pub const MALLORY_SPIFFE: &str = "spiffe://desk.test/mallory";

/// The authenticator every suite serves with: bearer tokens `<name>-token`
/// for the world's principals, `id.<hex>` for any principal registered
/// later, and alice's SPIFFE id.
pub fn authenticator(world: &World) -> Authenticator {
    let tokens: Vec<(String, EntityId)> = [
        ("alice", world.alice),
        ("bob", world.bob),
        ("viewer", world.viewer),
        ("stranger", world.stranger),
    ]
    .iter()
    .map(|(name, who)| (format!("{name}-token"), *who))
    .collect();
    Authenticator::new()
        .spiffe(ALICE_SPIFFE, world.alice)
        .unwrap()
        .bearer(move |token| match token.strip_prefix("id.") {
            Some(hex) => parse_entity_hex(hex),
            None => tokens.iter().find(|(t, _)| t == token).map(|(_, who)| *who),
        })
}

/// A running server and the PKI its clients trust.
pub struct Served {
    pub handle: HttpServerHandle,
    pub pki: Pki,
}

/// Serves `router` over `world`'s home on loopback TLS under `policy`.
pub async fn serve(world: &World, router: HttpRouter<Desk>, policy: PqTlsPolicy) -> Served {
    serve_with(world, router, policy, BranchHeaderPolicy::main_only()).await
}

/// As [`serve`], letting requests name the branches `branches` allows.
pub async fn serve_with(
    world: &World,
    router: HttpRouter<Desk>,
    policy: PqTlsPolicy,
    branches: BranchHeaderPolicy,
) -> Served {
    let pki = Pki::issue(&[ALICE_SPIFFE, MALLORY_SPIFFE]);
    let config =
        HttpServerConfig::tls(pki.server_tls(policy), authenticator(world)).branches(branches);
    let server = HttpServer::new(world.home.clone(), router, config).unwrap();
    let handle = server.bind("127.0.0.1:0".parse().unwrap()).await.unwrap();
    Served { handle, pki }
}

/// One HTTP/2 connection and the key exchange group it negotiated.
pub struct Client {
    sender: http2::SendRequest<Full<Bytes>>,
    pub group: Option<rustls::NamedGroup>,
}

/// A buffered response.
pub struct Reply {
    pub status: StatusCode,
    pub headers: http::HeaderMap,
    pub body: Bytes,
}

impl Reply {
    pub fn text(&self) -> &str {
        std::str::from_utf8(&self.body).unwrap()
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(|v| v.to_str().unwrap())
    }
}

impl Served {
    /// A connection with the default hybrid key exchange, presenting
    /// `spiffe`'s certificate when one is named.
    pub async fn connect(&self, spiffe: Option<&str>) -> Client {
        let config = self
            .pki
            .client(PqTlsPolicy::HybridPreferred.crypto_provider(), spiffe);
        Client::connect(&self.handle, config).await.unwrap()
    }
}

impl Client {
    pub async fn connect(handle: &HttpServerHandle, config: ClientConfig) -> std::io::Result<Self> {
        let tcp = TcpStream::connect(handle.local_addr()).await?;
        let name = ServerName::try_from("localhost").unwrap();
        let tls = TlsConnector::from(Arc::new(config))
            .connect(name, tcp)
            .await?;
        let group = tls
            .get_ref()
            .1
            .negotiated_key_exchange_group()
            .map(|g| g.name());
        let (sender, connection) = http2::handshake(TokioExecutor::new(), TokioIo::new(tls))
            .await
            .unwrap();
        tokio::spawn(connection);
        Ok(Self { sender, group })
    }

    /// Sends `method path` with `headers` and `body`, returning the head
    /// and the unread body.
    pub async fn open(
        &mut self,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Response<Incoming> {
        let mut request = Request::builder()
            .method(method)
            .uri(format!("https://localhost{path}"));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request
            .body(Full::new(Bytes::copy_from_slice(body)))
            .unwrap();
        self.sender.ready().await.unwrap();
        self.sender.send_request(request).await.unwrap()
    }

    /// Sends a request and reads its whole response.
    pub async fn send(
        &mut self,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Reply {
        let (head, body) = self.open(method, path, headers, body).await.into_parts();
        let body = body.collect().await.unwrap().to_bytes();
        Reply {
            status: head.status,
            headers: head.headers,
            body,
        }
    }
}

/// The next server-sent event `(name, data)` of `body`, or `None` once it
/// ends; fails the test after five seconds of silence.
pub async fn next_event(body: &mut Incoming, buffered: &mut String) -> Option<(String, String)> {
    loop {
        if let Some(end) = buffered.find("\n\n") {
            let event: String = buffered.drain(..end + 2).collect();
            let field = |name: &str| {
                event
                    .lines()
                    .find_map(|l| l.strip_prefix(name))
                    .unwrap_or_default()
                    .to_owned()
            };
            return Some((field("event: "), field("data: ")));
        }
        let frame = tokio::time::timeout(Duration::from_secs(5), body.frame())
            .await
            .expect("an event within 5s");
        match frame {
            None => return None,
            Some(frame) => {
                if let Ok(data) = frame.unwrap().into_data() {
                    buffered.push_str(std::str::from_utf8(&data).unwrap());
                }
            }
        }
    }
}

/// Shuts `served` down, failing the test after five seconds: a holder the
/// drain should have released would otherwise hang the suite.
pub async fn shut_down(served: &Served) -> worth_http::DrainReport {
    let shutdown = tokio::time::timeout(Duration::from_secs(5), served.handle.shutdown());
    shutdown.await.expect("shutdown within 5s").unwrap()
}
