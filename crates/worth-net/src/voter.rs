//! Fixed membership has a separate mutually authenticated listener so a
//! stalled application stream cannot block an election. One bounded request
//! per fresh TLS session. A peer is the SHA-256 pin of its leaf public key.
use crate::{Error, Identity, WorthNetDaemon};
use mio::{Events, Interest, Poll, Token, Waker};
use rustls::{
    pki_types::ServerName, ClientConfig, ClientConnection, ServerConfig, ServerConnection,
    StreamOwned,
};
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use worth_http::WorthProgram;
use worth_query_host::{DirectoryMode, MemberKey, VoterDeployment, VoterPort, VotingHome};

mod connections;
use connections::{Connections, Deadline};

const TIMEOUT: Duration = Duration::from_secs(2);
type Peer = (MemberKey, SocketAddr, ServerName<'static>);

pub struct VoterDriver {
    shutdown: Arc<AtomicBool>,
    wake: Arc<Waker>,
    worker: Option<std::thread::JoinHandle<()>>,
    online: Arc<AtomicBool>,
}
impl VoterDriver {
    /// SHA-256 of DER SubjectPublicKeyInfo. TLS still validates the current
    /// certificate chain, lifetime, name and possession of the private key.
    pub fn pin(cert: &[u8]) -> Result<MemberKey, Error> {
        let der = rustls::pki_types::CertificateDer::from(cert);
        let parsed =
            rustls::server::ParsedCertificate::try_from(&der).map_err(|_| Error::Configuration)?;
        let spki = parsed.subject_public_key_info();
        let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, spki.as_ref());
        let mut pin = [0; 32];
        pin.copy_from_slice(hash.as_ref());
        Ok(pin)
    }
    /// Pause both directions during operator maintenance. No authority
    /// changes until Store observes a new term or a failed quorum.
    pub fn online(&self, enabled: bool) {
        self.online.store(enabled, Ordering::Release);
    }
}
impl Drop for VoterDriver {
    fn drop(&mut self) {
        self.online(false);
        self.shutdown.store(true, Ordering::Release);
        let _wake = self.wake.wake();
        if let Some(worker) = self.worker.take() {
            let _done = worker.join();
        }
    }
}
fn send(stream: &mut impl Write, data: &[u8]) -> Result<(), Error> {
    if data.len() > VoterPort::MAX_PACKET {
        return Err(Error::TooLarge);
    }
    let n = u32::try_from(data.len()).map_err(|_| Error::TooLarge)?;
    stream
        .write_all(&n.to_be_bytes())
        .and_then(|()| stream.write_all(data))
        .and_then(|()| stream.flush())
        .map_err(|_| Error::Transport)
}
fn read(stream: &mut impl Read) -> Result<Vec<u8>, Error> {
    let mut len = [0; 4];
    stream.read_exact(&mut len).map_err(|_| Error::Transport)?;
    let n = usize::try_from(u32::from_be_bytes(len)).map_err(|_| Error::TooLarge)?;
    if n > VoterPort::MAX_PACKET {
        return Err(Error::TooLarge);
    }
    let mut bytes = vec![0; n];
    stream
        .read_exact(&mut bytes)
        .map_err(|_| Error::Transport)?;
    Ok(bytes)
}
fn request(config: Arc<ClientConfig>, peer: &Peer, bytes: &[u8]) -> Result<Vec<u8>, Error> {
    let start = worth_query_host::SystemClock::new();
    let socket = TcpStream::connect_timeout(&peer.1, TIMEOUT).map_err(|_| Error::Transport)?;
    let mut socket = Deadline::new(socket, start)?;
    let mut client =
        ClientConnection::new(config, peer.2.clone()).map_err(|_| Error::Configuration)?;
    client
        .complete_io(&mut socket)
        .map_err(|_| Error::Transport)?;
    let cert = client
        .peer_certificates()
        .and_then(|c| c.first())
        .ok_or(Error::Unauthorized)?;
    if VoterDriver::pin(cert)? != peer.0 || client.alpn_protocol() != Some(crate::tls::ALPN) {
        return Err(Error::Unauthorized);
    }
    let mut stream = StreamOwned::new(client, socket);
    send(&mut stream, bytes)?;
    stream.sock.awaiting_durability();
    read(&mut stream)
}
fn serve(
    config: Arc<ServerConfig>,
    mut socket: Deadline,
    port: &VoterPort,
    peers: &[Peer; 2],
) -> Result<(), Error> {
    let mut server = ServerConnection::new(config).map_err(|_| Error::Configuration)?;
    server
        .complete_io(&mut socket)
        .map_err(|_| Error::Transport)?;
    let cert = server
        .peer_certificates()
        .and_then(|c| c.first())
        .ok_or(Error::Unauthorized)?;
    let member = VoterDriver::pin(cert)?;
    if !peers.iter().any(|p| p.0 == member) || server.alpn_protocol() != Some(crate::tls::ALPN) {
        return Err(Error::Unauthorized);
    }
    let mut stream = StreamOwned::new(server, socket);
    let bytes = read(&mut stream)?;
    stream.sock.awaiting_durability();
    let response = port.receive(member, &bytes).ok_or(Error::Invalid)?;
    send(&mut stream, &response)
}

impl<P: WorthProgram> WorthNetDaemon<P> {
    /// Register the voter on an independent managed listener, including
    /// during follower recovery when no application sessions exist.
    pub fn register_voter(
        listener: TcpListener,
        identity: Identity,
        peers: [Peer; 2],
        cluster: [u8; 32],
        mode: DirectoryMode,
        open: impl FnOnce(VoterDeployment) -> Result<VotingHome<P>, worth_query_host::Error>,
    ) -> Result<(VotingHome<P>, VoterDriver), Error> {
        let (deployment, driver) = listen(listener, identity, peers, cluster, mode)?;
        let home = open(deployment)?;
        Ok((home, driver))
    }
}
fn listen(
    listener: TcpListener,
    identity: Identity,
    peers: [Peer; 2],
    cluster: [u8; 32],
    mode: DirectoryMode,
) -> Result<(VoterDeployment, VoterDriver), Error> {
    let local = VoterDriver::pin(identity.chain.first().ok_or(Error::Configuration)?)?;
    let [(a, _, _), (b, _, _)] = &peers;
    let mut members = [local, *a, *b];
    members.sort();
    let client = identity.client_copy()?;
    let server = identity.server()?;
    let online = Arc::new(AtomicBool::new(true));
    let outbound = online.clone();
    let destinations = peers.clone();
    let (deployment, port) =
        VoterDeployment::new(cluster, members, local, mode, move |peer, data| {
            if !outbound.load(Ordering::Acquire) {
                return None;
            }
            let target = destinations.iter().find(|d| d.0 == peer)?;
            request(client.clone(), target, data).ok()
        });
    let mut poll = Poll::new().map_err(|_| Error::Transport)?;
    let wake = Arc::new(Waker::new(poll.registry(), Token(0)).map_err(|_| Error::Transport)?);
    listener
        .set_nonblocking(true)
        .map_err(|_| Error::Transport)?;
    let mut listener = mio::net::TcpListener::from_std(listener);
    poll.registry()
        .register(&mut listener, Token(1), Interest::READABLE)
        .map_err(|_| Error::Transport)?;
    let shutdown = Arc::new(AtomicBool::new(false));
    let stop = shutdown.clone();
    let inbound = online.clone();
    let worker = crate::daemon::worker::launch_worker("worth-net-voter", move || {
        let mut events = Events::with_capacity(2);
        let mut workers = Connections::default();
        let port = Arc::new(port);
        while !stop.load(Ordering::Acquire) && poll.poll(&mut events, None).is_ok() {
            while !stop.load(Ordering::Acquire) {
                let Ok((socket, _)) = listener.accept() else {
                    break;
                };
                let socket: TcpStream = socket.into();
                if inbound.load(Ordering::Acquire) {
                    workers.accept(socket, server.clone(), port.clone(), peers.clone());
                }
            }
        }
    })?;
    Ok((
        deployment,
        VoterDriver {
            shutdown,
            wake,
            worker: Some(worker),
            online,
        },
    ))
}
