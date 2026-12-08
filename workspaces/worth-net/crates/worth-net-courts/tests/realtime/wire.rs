use std::{
    io,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll, Waker},
    time::Duration,
};

use tokio::io::{
    AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader, DuplexStream,
    ReadBuf,
};
use tokio::sync::Notify;

use crate::{wire::PEER, world::Server};

pub(super) struct Peer {
    wire: BufReader<DuplexStream>,
    gate: Arc<WriteGate>,
}

impl Peer {
    pub(super) async fn request(server: &Server, request: impl AsRef<[u8]>) -> (Self, String) {
        let (client, io) = tokio::io::duplex(256);
        let gate = Arc::new(WriteGate::default());
        let wire_gate = gate.clone();
        let server = server.clone();
        tokio::spawn(async move {
            let _outcome = server
                .serve_io(
                    GatedWire {
                        io,
                        gate: wire_gate,
                    },
                    PEER,
                )
                .await;
        });
        let mut wire = BufReader::new(client);
        wire.write_all(request.as_ref()).await.unwrap();
        let mut headers = String::new();
        loop {
            let before = headers.len();
            assert_ne!(wire.read_line(&mut headers).await.unwrap(), 0);
            if &headers[before..] == "\r\n" {
                return (Self { wire, gate }, headers);
            }
        }
    }

    pub(super) async fn sse(server: &Server, token: &str, cursor: Option<&str>) -> (Self, String) {
        Self::sse_at(server, "/live/1", token, cursor).await
    }

    pub(super) async fn sse_at(
        server: &Server,
        path: &str,
        token: &str,
        cursor: Option<&str>,
    ) -> (Self, String) {
        let mut request =
            format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\n");
        if let Some(cursor) = cursor {
            request.push_str(&format!("Last-Event-ID: {cursor}\r\n"));
        }
        request.push_str("\r\n");
        Self::request(server, request).await
    }

    pub(super) async fn websocket(server: &Server, token: &str) -> (Self, String) {
        Self::websocket_at(server, "/v1/ws", token).await
    }

    pub(super) async fn websocket_at(server: &Server, path: &str, token: &str) -> (Self, String) {
        Self::request(server, format!(
            "GET {path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\n\
             Connection: keep-alive, Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Protocol: worth.reactive.v1\r\n\r\n"
        )).await
    }

    pub(super) async fn chunk(&mut self) -> Option<Vec<u8>> {
        let mut line = String::new();
        assert_ne!(self.wire.read_line(&mut line).await.unwrap(), 0);
        let length = usize::from_str_radix(line.trim_end(), 16).unwrap();
        let mut data = vec![0; length];
        self.wire.read_exact(&mut data).await.unwrap();
        let mut end = [0; 2];
        self.wire.read_exact(&mut end).await.unwrap();
        assert_eq!(&end, b"\r\n");
        (length != 0).then_some(data)
    }

    pub(super) async fn send(&mut self, opcode: u8, payload: &[u8]) {
        assert!(payload.len() < 126);
        let key = *b"mask";
        let mut frame = vec![opcode, 0x80 | payload.len() as u8];
        frame.extend(key);
        frame.extend(
            payload
                .iter()
                .enumerate()
                .map(|(index, byte)| byte ^ key[index % 4]),
        );
        for fragment in frame.chunks(7) {
            self.wire.write_all(fragment).await.unwrap();
        }
    }

    pub(super) async fn subscribe(&mut self, id: u32, source: &str, input: &str) {
        let request = format!(
            "{{\"op\":\"subscribe\",\"id\":{id},\"source\":\"{source}\",\"input\":{input}}}"
        );
        self.send(0x81, request.as_bytes()).await;
    }

    pub(super) async fn frame(&mut self) -> (u8, Vec<u8>) {
        let first = self.wire.read_u8().await.unwrap();
        let length = self.wire.read_u8().await.unwrap();
        assert_eq!(length & 0x80, 0, "server frames are unmasked");
        let length = match length {
            126 => self.wire.read_u16().await.unwrap() as usize,
            127 => self.wire.read_u64().await.unwrap() as usize,
            literal => literal as usize,
        };
        let mut data = vec![0; length];
        self.wire.read_exact(&mut data).await.unwrap();
        (first, data)
    }

    pub(super) async fn idle(&mut self) {
        let quiet = tokio::task::spawn_blocking(|| std::thread::sleep(Duration::from_millis(150)));
        tokio::select! {
            biased;
            bytes = self.wire.fill_buf() => panic!("unexpected wire activity: {bytes:?}"),
            elapsed = quiet => elapsed.unwrap(),
        }
    }

    pub(super) async fn ended(&mut self) {
        assert!(self.wire.fill_buf().await.unwrap().is_empty());
    }

    pub(super) fn stall(&self) {
        self.gate.state.lock().unwrap().0 = true;
    }

    pub(super) async fn write_is_stalled(&self) {
        self.gate.blocked.notified().await;
    }

    pub(super) fn resume(&self) {
        let mut state = self.gate.state.lock().unwrap();
        state.0 = false;
        if let Some(waker) = state.1.take() {
            waker.wake();
        }
    }
}

#[derive(Default)]
struct WriteGate {
    state: Mutex<(bool, Option<Waker>)>,
    blocked: Notify,
}

struct GatedWire {
    io: DuplexStream,
    gate: Arc<WriteGate>,
}

impl AsyncRead for GatedWire {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_read(cx, buf)
    }
}

impl AsyncWrite for GatedWire {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        {
            let mut state = self.gate.state.lock().unwrap();
            if state.0 {
                state.1 = Some(cx.waker().clone());
                self.gate.blocked.notify_one();
                return Poll::Pending;
            }
        }
        Pin::new(&mut self.io).poll_write(cx, data)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(cx)
    }
}
