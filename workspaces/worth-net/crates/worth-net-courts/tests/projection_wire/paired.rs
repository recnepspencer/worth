use bytes::{Buf, BytesMut};
use http::{header, HeaderValue};
use http_body_util::BodyExt;
use hyper::body::Incoming;
use tokio::time::timeout_at;
use tokio_rustls::TlsConnector;

use super::*;
use crate::wire::{request, Client};

#[tokio::test]
async fn hidden_commit_after_a_visible_commit_does_not_lag_a_capacity_one_peer() {
    let authority = CertificateAuthority::new();
    let signer = signer();
    let policy = BackpressurePolicy::Lagged {
        capacity: std::num::NonZeroUsize::MIN,
    };
    let left = ProjectionHome::new(1, &authority, signer.clone(), policy);
    let right = ProjectionHome::new(2, &authority, signer, policy);
    let mut left_peer = CapturedProjection::open(&left, &authority).await;
    let mut right_peer = CapturedProjection::open(&right, &authority).await;
    assert_eq!(left_peer.next().await, right_peer.next().await);

    left.change(1, 1);
    right.change(1, 1);
    right.change(2, 1);
    let delta = left_peer.next().await;
    assert_eq!(right_peer.next().await, delta);
    let ProjectionFrame::Delta {
        peer_seq,
        upserts,
        cursor,
        ..
    } = serde_json::from_slice::<ProjectionFrame<DocumentView>>(&delta).unwrap()
    else {
        panic!("a hidden commit cannot overflow a pending visible change");
    };
    assert_eq!(peer_seq, 1);
    assert_eq!(
        left_peer.capture.server_bytes(),
        right_peer.capture.server_bytes()
    );
    let mut trace = Vec::new();
    trace_step(&mut trace, "start", 0, 0, 0);
    trace_step(&mut trace, "observe", 1, 0, 0);
    trace_step(&mut trace, "observe", 1, 0, 0);
    trace_step(
        &mut trace,
        "deliver",
        upserts["document"].revision,
        peer_seq,
        cursor.peer_seq(),
    );
    write_trace("capacity-one-projection.itf.json", trace);

    left_peer.close().await;
    right_peer.close().await;
    left.shutdown().await;
    right.shutdown().await;
}

#[tokio::test]
async fn hidden_tenant_commits_leave_the_decrypted_http2_transcript_identical() {
    let authority = CertificateAuthority::new();
    let signer = signer();
    let left = ProjectionHome::new(
        1,
        &authority,
        signer.clone(),
        BackpressurePolicy::CoalesceLatest,
    );
    let right = ProjectionHome::new(501, &authority, signer, BackpressurePolicy::CoalesceLatest);
    let tenant_branches: Vec<_> = (0..10).map(|branch| right.cut_branch(branch)).collect();
    let mut left_peer = CapturedProjection::open(&left, &authority).await;
    let mut right_peer = CapturedProjection::open(&right, &authority).await;
    assert_eq!(left_peer.next().await, right_peer.next().await);
    let mut trace = Vec::new();
    trace_step(&mut trace, "start", 0, 0, 0);

    for revision in 1..=25 {
        if revision % 2 == 0 {
            right.change(1 + revision, revision);
        } else {
            right.change_on(
                tenant_branches[revision as usize % 10],
                1 + revision,
                revision,
            );
        }
        trace_step(
            &mut trace,
            "observe",
            revision - 1,
            revision - 1,
            revision - 1,
        );
        right.change(1, revision);
        left.change(1, revision);
        trace_step(&mut trace, "observe", revision, revision - 1, revision - 1);
        let expected = left_peer.next().await;
        assert_eq!(right_peer.next().await, expected);
        let ProjectionFrame::Delta {
            peer_seq,
            upserts,
            withdraws,
            cursor,
            ..
        } = serde_json::from_slice::<ProjectionFrame<DocumentView>>(&expected).unwrap()
        else {
            panic!("a visible mutation must publish one delta");
        };
        assert_eq!(peer_seq, revision);
        assert_eq!(cursor.peer_seq(), revision);
        assert_eq!(upserts["document"].revision, revision);
        assert!(withdraws.is_empty());
        trace_step(
            &mut trace,
            "deliver",
            upserts["document"].revision,
            peer_seq,
            cursor.peer_seq(),
        );
    }
    assert_eq!(
        left_peer.capture.server_bytes(),
        right_peer.capture.server_bytes()
    );
    write_trace("paired-projection.itf.json", trace);
    left_peer.close().await;
    right_peer.close().await;
    left.shutdown().await;
    right.shutdown().await;
}

fn trace_step(
    trace: &mut Vec<serde_json::Value>,
    event: &str,
    disclosed: u64,
    peer_seq: u64,
    cursor: u64,
) {
    trace.push(serde_json::json!({
        "event": event,
        "disclosed": disclosed,
        "peerSeq": peer_seq,
        "cursor": cursor,
    }));
}

fn write_trace(name: &str, states: Vec<serde_json::Value>) {
    if let Some(directory) = std::env::var_os("WORTH_PROJECTION_TRACE_DIR") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(
            directory.join(name),
            serde_json::to_vec(&serde_json::json!({ "states": states })).unwrap(),
        )
        .unwrap();
    }
}

pub(super) struct CapturedProjection {
    client: Client,
    body: Incoming,
    capture: Capture,
    buffered: BytesMut,
    server: JoinHandle<Result<(), HttpServerError>>,
}

impl CapturedProjection {
    async fn open(home: &ProjectionHome, authority: &CertificateAuthority) -> Self {
        Self::with_window(home, authority, None).await
    }

    pub(super) async fn with_window(
        home: &ProjectionHome,
        authority: &CertificateAuthority,
        stream_window: Option<u32>,
    ) -> Self {
        let (socket, wire) = tokio::io::duplex(2048);
        let server = home.server.clone();
        let server = tokio::spawn(async move { server.serve_io(wire, PEER).await });
        let tls = TlsConnector::from(authority.client("writer").into_rustls())
            .connect("localhost".try_into().unwrap(), socket)
            .await
            .unwrap();
        assert_eq!(tls.get_ref().1.alpn_protocol(), Some(b"h2".as_slice()));
        let capture = Capture::default();
        let io = Fragmented::new(tls, capture.clone(), 7);
        let mut client = Client::handshake_h2(io, stream_window).await.unwrap();
        let mut rpc = request("POST", PATH, None, framed_request());
        *rpc.uri_mut() = format!("https://localhost{PATH}").parse().unwrap();
        rpc.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/vnd.worth.rpc.v1"),
        );
        let response = timeout_at(deadline(), client.exchange(rpc))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        Self {
            client,
            body: response.into_body(),
            capture,
            buffered: BytesMut::new(),
            server,
        }
    }

    async fn next(&mut self) -> Bytes {
        self.next_or_end().await.expect("HTTP/2 projection frame")
    }

    pub(super) async fn next_or_end(&mut self) -> Option<Bytes> {
        timeout_at(deadline(), async {
            loop {
                if self.buffered.len() >= 4 {
                    let size = (&self.buffered[..4]).get_u32() as usize;
                    if self.buffered.len() >= 4 + size {
                        self.buffered.advance(4);
                        return Some(self.buffered.split_to(size).freeze());
                    }
                }
                let Some(frame) = self.body.frame().await else {
                    assert!(self.buffered.is_empty());
                    return None;
                };
                self.buffered
                    .extend_from_slice(&frame.unwrap().into_data().unwrap());
            }
        })
        .await
        .unwrap()
    }

    pub(super) async fn close(self) {
        drop(self.body);
        drop(self.client);
        let disconnected = timeout_at(deadline(), self.server).await.unwrap().unwrap();
        assert!(matches!(
            disconnected,
            Ok(()) | Err(HttpServerError::Connection)
        ));
    }
}

fn framed_request() -> Vec<u8> {
    let payload = serde_json::to_vec(&serde_json::json!({
        "query": {"document": 1},
        "freshness": "fresh_snapshot",
        "challenge": vec![42_u8; 32],
    }))
    .unwrap();
    let mut frame = (payload.len() as u32).to_be_bytes().to_vec();
    frame.extend_from_slice(&payload);
    frame
}
