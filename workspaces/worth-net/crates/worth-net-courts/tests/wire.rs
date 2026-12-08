use std::{
    convert::Infallible,
    io,
    net::SocketAddr,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll, Waker},
};

use bytes::Bytes;
use http::{HeaderMap, Request, StatusCode};
use http_body_util::{combinators::BoxBody, BodyExt, Full};
use hyper::{
    body::Incoming,
    client::conn::{http1, http2},
};
use hyper_util::rt::{TokioExecutor, TokioIo};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    task::JoinHandle,
};

use super::world::Server;

pub(super) const PEER: SocketAddr =
    SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 12345);
pub(super) const PROTOCOLS: [Protocol; 2] = [Protocol::H1, Protocol::H2];
pub(super) const FRAGMENTATION_SEEDS: usize = 1_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Protocol {
    H1,
    H2,
}

pub(super) type Body = BoxBody<Bytes, Infallible>;

#[derive(Debug, Eq, PartialEq)]
pub(super) struct WireResponse {
    pub code: StatusCode,
    pub headers: HeaderMap,
    pub body: Bytes,
}

impl WireResponse {
    pub async fn read(response: http::Response<Incoming>) -> Self {
        let (parts, body) = response.into_parts();
        Self {
            code: parts.status,
            headers: parts.headers,
            body: body.collect().await.unwrap().to_bytes(),
        }
    }
}

pub(super) fn request(
    method: &str,
    path: &str,
    token: Option<&str>,
    bytes: impl Into<Bytes>,
) -> Request<Body> {
    let mut request = Request::builder()
        .method(method)
        .uri(format!("http://localhost{path}"))
        .header("host", "localhost");
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    request.body(Full::new(bytes.into()).boxed()).unwrap()
}

pub(super) struct Client {
    sender: Sender,
    driver: JoinHandle<()>,
}

enum Sender {
    H1(http1::SendRequest<Body>),
    H2(http2::SendRequest<Body>),
}

impl Client {
    pub(super) async fn duplex(
        server: &Server,
        protocol: Protocol,
        seed: usize,
    ) -> (Self, Capture) {
        let (client, wire) = tokio::io::duplex(2048 + seed % 17);
        let server = server.clone();
        tokio::spawn(async move {
            let _outcome = server.serve_io(wire, PEER).await;
        });
        let capture = Capture::default();
        let client = Self::handshake(Fragmented::new(client, capture.clone(), seed), protocol)
            .await
            .expect("duplex handshake");
        (client, capture)
    }

    pub(super) async fn gated_h2(server: &Server) -> (Self, Capture, ReadGate) {
        let (client, wire) = tokio::io::duplex(2048);
        let server = server.clone();
        let gate = ReadGate::default();
        let (read, write) = tokio::io::split(wire);
        let read = GatedRead {
            read,
            gate: gate.clone(),
        };
        tokio::spawn(async move {
            let wire = tokio::io::join(read, write);
            let _outcome = server.serve_io(wire, PEER).await;
        });
        let capture = Capture::default();
        let client = Self::handshake(Fragmented::new(client, capture.clone(), 73), Protocol::H2)
            .await
            .unwrap();
        (client, capture, gate)
    }

    pub(super) async fn handshake<I>(io: I, protocol: Protocol) -> Result<Self, hyper::Error>
    where
        I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        match protocol {
            Protocol::H1 => {
                let (sender, driver) = http1::handshake(TokioIo::new(io)).await?;
                let driver = tokio::spawn(async move {
                    let _outcome = driver.await;
                });
                Ok(Self {
                    sender: Sender::H1(sender),
                    driver,
                })
            }
            Protocol::H2 => {
                let (sender, driver) =
                    http2::handshake(TokioExecutor::new(), TokioIo::new(io)).await?;
                Ok(Self::run_h2(sender, driver))
            }
        }
    }

    pub(super) async fn handshake_h2<I>(
        io: I,
        stream_window: Option<u32>,
    ) -> Result<Self, hyper::Error>
    where
        I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let Some(window) = stream_window else {
            return Self::handshake(io, Protocol::H2).await;
        };
        let (sender, driver) = http2::Builder::new(TokioExecutor::new())
            .initial_stream_window_size(window)
            .handshake(TokioIo::new(io))
            .await?;
        Ok(Self::run_h2(sender, driver))
    }

    pub(super) async fn upload_h2<I>(io: I) -> Result<Self, hyper::Error>
    where
        I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        // The allocation court measures both ends in one process.
        let (sender, driver) = http2::Builder::new(TokioExecutor::new())
            .max_send_buf_size(32 << 10)
            .handshake(TokioIo::new(io))
            .await?;
        Ok(Self::run_h2(sender, driver))
    }

    fn run_h2(
        sender: http2::SendRequest<Body>,
        driver: impl Future<Output = Result<(), hyper::Error>> + Send + 'static,
    ) -> Self {
        Self {
            sender: Sender::H2(sender),
            driver: tokio::spawn(async move {
                let _outcome = driver.await;
            }),
        }
    }

    pub(super) async fn send(
        &mut self,
        request: Request<Body>,
    ) -> Result<WireResponse, hyper::Error> {
        let response = self.exchange(request).await?;
        Ok(WireResponse::read(response).await)
    }

    pub(super) async fn exchange(
        &mut self,
        request: Request<Body>,
    ) -> Result<http::Response<Incoming>, hyper::Error> {
        match &mut self.sender {
            Sender::H1(sender) => {
                sender.ready().await?;
                sender.send_request(request).await
            }
            Sender::H2(sender) => {
                sender.ready().await?;
                sender.send_request(request).await
            }
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.driver.abort();
    }
}

#[derive(Clone, Default)]
pub(super) struct Capture {
    down: Arc<Mutex<Vec<u8>>>,
    up: Arc<Mutex<Vec<u8>>>,
}

impl Capture {
    pub(super) fn server_bytes(&self) -> Vec<u8> {
        self.down.lock().unwrap().clone()
    }

    pub(super) fn server_frame(&self, want: u8) -> bool {
        count_frames(&self.down.lock().unwrap(), want) > 0
    }

    pub(super) fn client_frame(&self, want: u8) -> bool {
        self.client_frames(want) > 0
    }

    pub(super) fn client_frames(&self, want: u8) -> usize {
        const PREFACE: usize = 24;
        self.up
            .lock()
            .unwrap()
            .get(PREFACE..)
            .map_or(0, |data| count_frames(data, want))
    }
}

fn count_frames(mut bytes: &[u8], want: u8) -> usize {
    let mut matching = 0;
    while bytes.len() >= 9 {
        let len = u32::from_be_bytes([0, bytes[0], bytes[1], bytes[2]]) as usize;
        let Some(rest) = bytes.get(9 + len..) else {
            break;
        };
        if bytes[3] == want {
            matching += 1;
        }
        bytes = rest;
    }
    matching
}

#[derive(Clone, Default)]
pub(super) struct ReadGate(Arc<Mutex<ReadControl>>);

#[derive(Default)]
struct ReadControl {
    paused: bool,
    waiter: Option<Waker>,
}

impl ReadGate {
    pub(super) fn pause(&self) {
        self.0.lock().unwrap().paused = true;
    }

    pub(super) fn resume(&self) {
        let waiter = {
            let mut control = self.0.lock().unwrap();
            control.paused = false;
            control.waiter.take()
        };
        if let Some(waiter) = waiter {
            waiter.wake();
        }
    }
}

struct GatedRead<I> {
    read: I,
    gate: ReadGate,
}

impl<I: AsyncRead + Unpin> AsyncRead for GatedRead<I> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        {
            let mut control = self.gate.0.lock().unwrap();
            if control.paused {
                control.waiter = Some(cx.waker().clone());
                return Poll::Pending;
            }
        }
        Pin::new(&mut self.read).poll_read(cx, buf)
    }
}

pub(super) struct Fragmented<I> {
    inner: I,
    capture: Capture,
    read_sequence: u32,
    write_sequence: u32,
}

impl<I> Fragmented<I> {
    pub(super) fn new(inner: I, capture: Capture, seed: usize) -> Self {
        Self {
            inner,
            capture,
            read_sequence: seed as u32,
            write_sequence: !(seed as u32),
        }
    }
}

impl<I: AsyncRead + Unpin> AsyncRead for Fragmented<I> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        into: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let mut scratch = [0; 256];
        let next = next_fragment(self.read_sequence);
        let limit = into.remaining().min(fragment_size(next));
        let mut read = ReadBuf::new(&mut scratch[..limit]);
        std::task::ready!(Pin::new(&mut self.inner).poll_read(cx, &mut read))?;
        if !read.filled().is_empty() {
            self.read_sequence = next;
        }
        self.capture
            .down
            .lock()
            .unwrap()
            .extend_from_slice(read.filled());
        into.put_slice(read.filled());
        Poll::Ready(Ok(()))
    }
}

impl<I: AsyncWrite + Unpin> AsyncWrite for Fragmented<I> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let next = next_fragment(self.write_sequence);
        let bytes = &bytes[..bytes.len().min(fragment_size(next))];
        let written = std::task::ready!(Pin::new(&mut self.inner).poll_write(cx, bytes))?;
        if written != 0 {
            self.write_sequence = next;
        }
        self.capture
            .up
            .lock()
            .unwrap()
            .extend_from_slice(&bytes[..written]);
        Poll::Ready(Ok(written))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

// A wrapping sequence gives each seed a reproducible series of 1–256 byte
// fragments. Pending I/O leaves the current fragment choice in place.
fn next_fragment(sequence: u32) -> u32 {
    sequence.wrapping_mul(1_664_525).wrapping_add(1_013_904_223)
}

fn fragment_size(sequence: u32) -> usize {
    (sequence >> 24) as usize + 1
}
