//! HTTP/1.1 as the desk's clients speak it: over a server's in-memory
//! reactor, or over real loopback TCP wrapped in TLS 1.3 whose key
//! exchange is the X25519MLKEM768 hybrid and nothing weaker.
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ClientConfig, ClientConnection, NamedGroup, RootCertStore, StreamOwned};
use worth_http::{TlsConfig, WorthHttpServer, WorthProgram};
use worth_query_decl::WorthBinaryValue;
use worth_query_host::{decode_admitted, DecodeBudget};

use super::desk_world::Test;

/// Only a defect waits this long.
pub const PATIENCE: Duration = Duration::from_secs(10);

/// One response: its status, head and body.
pub struct Reply {
    pub status: u16,
    pub head: String,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        let prefix = format!("{}: ", name.to_ascii_lowercase());
        self.head.lines().find_map(|line| {
            let lower = line.to_ascii_lowercase();
            lower
                .starts_with(&prefix)
                .then(|| line.get(prefix.len()..))
                .flatten()
        })
    }

    /// The `worth_sso` cookie the response sets.
    pub fn cookie(&self) -> Test<String> {
        let set = self.header("Set-Cookie").ok_or("no cookie set")?;
        let value = set.strip_prefix("worth_sso=").ok_or("another cookie")?;
        Ok(value.split(';').next().unwrap_or_default().to_owned())
    }

    pub fn decode<T: WorthBinaryValue>(&self) -> Test<T> {
        if self.status != 200 {
            return Err(format!("{}: {}", self.status, self.head).into());
        }
        Ok(decode_admitted(&self.body, DecodeBudget::STORED)?)
    }

    pub fn text(&self) -> Test<&str> {
        Ok(std::str::from_utf8(&self.body)?)
    }
}

/// A request's bytes: `headers` are whole lines, each ending in CRLF.
pub fn request(method: &str, path: &str, headers: &str, body: &[u8]) -> Vec<u8> {
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: app.example.com\r\n{headers}Content-Length: {}\r\n\r\n",
        body.len()
    );
    [head.as_bytes(), body].concat()
}

/// Whether `out` holds a whole response: its head, and the body its
/// `Content-Length` promises.
fn answered(out: &[u8]) -> bool {
    let Some(at) = out.windows(4).position(|s| s == b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(out.get(..at).unwrap_or_default()).to_ascii_lowercase();
    let length = head
        .lines()
        .find_map(|l| l.strip_prefix("content-length: "));
    let length = length
        .and_then(|l| l.trim().parse::<usize>().ok())
        .unwrap_or(0);
    out.len() >= at + 4 + length
}

fn parse(out: &[u8]) -> Test<Reply> {
    let at = out
        .windows(4)
        .position(|s| s == b"\r\n\r\n")
        .ok_or("no head")?;
    let head = String::from_utf8(out.get(..at).ok_or("head")?.to_vec())?;
    let status = head.split(' ').nth(1).ok_or("no status")?.parse()?;
    let body = out.get(at + 4..).ok_or("body")?.to_vec();
    Ok(Reply { status, head, body })
}

/// The response to `request` on a connection of its own over `server`'s
/// in-memory reactor, waiting while a handler answers off the reactor.
pub fn exchange<P: WorthProgram>(server: &WorthHttpServer<P>, request: &[u8]) -> Test<Reply> {
    let mut r = server.reactor()?;
    let id = r.connect(None)?;
    let (mut out, mut rest) = (Vec::new(), request);
    for _ in 0..2048 {
        let p = r.step(id, rest, &mut out)?;
        rest = rest.split_at(p.consumed).1;
        let idle = rest.is_empty() && !p.wants_write && !p.needs_step;
        if p.closed || (idle && answered(&out)) {
            r.disconnect(id);
            return parse(&out);
        }
        if idle && !r.wait(Some(PATIENCE))? {
            return Err("the answer never came".into());
        }
    }
    Err("the exchange did not finish".into())
}

/// A server listening on loopback TCP for the length of one closure.
pub struct Loopback {
    addr: SocketAddr,
    client: Arc<ClientConfig>,
}

impl Loopback {
    /// Serves `server` on an ephemeral loopback port under a TLS listener
    /// that accepts only the X25519MLKEM768 hybrid, while `clients` runs.
    pub fn serve<P: WorthProgram, T>(
        server: &WorthHttpServer<P>,
        clients: impl FnOnce(&Loopback) -> Test<T>,
    ) -> Test<T> {
        let issued = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])?;
        let cert: CertificateDer<'static> = issued.cert.der().clone();
        let key = PrivatePkcs8KeyDer::from(issued.signing_key.serialize_der());
        let mut roots = RootCertStore::empty();
        roots.add(cert.clone())?;
        let tls = TlsConfig::post_quantum_only(vec![cert], PrivateKeyDer::from(key))?;
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let mut client = ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_root_certificates(roots)
            .with_no_client_auth();
        client.alpn_protocols = vec![b"http/1.1".to_vec()];
        let listener = mio::net::TcpListener::bind("127.0.0.1:0".parse()?)?;
        let loopback = Loopback {
            addr: listener.local_addr()?,
            client: Arc::new(client),
        };
        let reactor = server.reactor()?;
        std::thread::scope(|scope| -> Test<T> {
            let listening = scope.spawn(move || reactor.serve(listener, &tls));
            let result = clients(&loopback);
            server.begin_drain();
            listening.join().map_err(|_| "the listener panicked")??;
            result
        })
    }

    /// The response to `request` over a TLS connection of its own, whose
    /// handshake must have settled on the post-quantum hybrid.
    pub fn send(&self, request: &[u8]) -> Test<Reply> {
        let socket = TcpStream::connect_timeout(&self.addr, PATIENCE)?;
        socket.set_read_timeout(Some(PATIENCE))?;
        let conn = ClientConnection::new(self.client.clone(), "localhost".try_into()?)?;
        let mut stream = StreamOwned::new(conn, socket);
        stream.write_all(request)?;
        stream.flush()?;
        let mut out = Vec::new();
        while !answered(&out) {
            let mut chunk = [0; 4096];
            let n = stream.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            out.extend_from_slice(chunk.get(..n).ok_or("chunk")?);
        }
        let group = stream
            .conn
            .negotiated_key_exchange_group()
            .ok_or("no key exchange")?;
        if group.name() != NamedGroup::X25519MLKEM768 {
            return Err(format!("negotiated {:?}", group.name()).into());
        }
        parse(&out)
    }
}
