mod backpressure;
mod retained;
mod wire;

use std::{future::Future, time::Duration};

use http_body_util::BodyExt;
use worth_http::facade::streaming::{BackpressurePolicy, LiveStreamPolicy};
use worth_query_host::facade::{observed::ObservedPublication, WorthQueryOwnedSession};

use crate::world::{
    self, ChangeDocument, DocumentSchema, DocumentStatus, Documents, Server, SetGrant,
    SetPrivateRevision,
};
use wire::Peer;

type Writer = WorthQueryOwnedSession<DocumentSchema, Documents>;

fn policy(backpressure: BackpressurePolicy) -> LiveStreamPolicy {
    LiveStreamPolicy {
        backpressure,
        heartbeat_interval: Duration::from_secs(30),
        max_connection_lifetime: None,
    }
}

fn coalescing() -> LiveStreamPolicy {
    policy(BackpressurePolicy::CoalesceLatest {
        max_buffered_frames: 1,
    })
}

async fn court(test: impl Future<Output = ()>) {
    tokio::time::timeout(Duration::from_secs(20), test)
        .await
        .expect("wire court stalled");
}

fn change(writer: &Writer, document: u64, revision: u64) {
    writer
        .with_session(|session| session.run(ChangeDocument { document, revision }))
        .unwrap()
        .unwrap();
}

async fn socket(server: &Server) -> Peer {
    let (peer, headers) = Peer::websocket(server, "writer").await;
    assert!(headers.starts_with("HTTP/1.1 101 "), "{headers}");
    assert!(headers.contains("sec-websocket-accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n"));
    assert!(headers.contains("sec-websocket-protocol: worth.reactive.v1\r\n"));
    peer
}

async fn sse(server: &Server, cursor: Option<&str>) -> Peer {
    let (peer, headers) = Peer::sse(server, "writer", cursor).await;
    assert!(headers.starts_with("HTTP/1.1 200 "), "{headers}");
    assert!(headers.contains("content-type: text/event-stream\r\n"));
    assert!(headers.contains("cache-control: no-cache\r\n"));
    peer
}

fn event_id(event: &[u8]) -> &str {
    std::str::from_utf8(event)
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .strip_prefix("id: ")
        .unwrap()
}

fn ws_snapshot(id: u32, data: &str) -> (u8, Vec<u8>) {
    (
        0x81,
        format!("{{\"type\":\"snapshot\",\"id\":{id},\"data\":{data}}}").into_bytes(),
    )
}

fn closed(code: u16) -> (u8, Vec<u8>) {
    (0x88, code.to_be_bytes().to_vec())
}

#[tokio::test]
async fn live_wire_is_identical_with_hidden_commits_using_the_same_resume_cursor() {
    court(async {
        let (left, left_writer) = world::streaming(coalescing());
        let (right, right_writer) = world::streaming(coalescing());
        let mut original = sse(&left, None).await;
        let initial = original.chunk().await.unwrap();
        assert!(initial.ends_with(b"\ndata: [{\"revision\":0}]\n\n"));
        let cursor = event_id(&initial);
        drop(original);

        let mut left_sse = sse(&left, Some(cursor)).await;
        let mut right_sse = sse(&right, Some(cursor)).await;
        let resume = left_sse.chunk().await.unwrap();
        assert_ne!(event_id(&resume), cursor);
        assert_eq!(right_sse.chunk().await.unwrap(), resume);
        let mut left_ws = socket(&left).await;
        let mut right_ws = socket(&right).await;
        for peer in [&mut left_ws, &mut right_ws] {
            peer.subscribe(1, "documents", "{\"document\":1}").await;
            assert_eq!(peer.frame().await, ws_snapshot(1, "[{\"revision\":0}]"));
        }

        // Park Tokio time so the periodic authority recheck cannot substitute
        // for Query's field-scoped wake. The blocking watchdog also prevents
        // Tokio from auto-advancing its parked clock while waiting for reads.
        let (done, wait) = std::sync::mpsc::channel::<()>();
        let watchdog =
            tokio::task::spawn_blocking(move || wait.recv_timeout(Duration::from_secs(5)));
        tokio::time::pause();
        let parked = tokio::time::Instant::now();
        tokio::join!(
            left_sse.idle(),
            right_sse.idle(),
            left_ws.idle(),
            right_ws.idle()
        );
        let before_hidden = right.handle().opened_sessions();
        right_writer
            .with_session(|session| {
                session.run(SetPrivateRevision {
                    document: 1,
                    value: 7,
                })
            })
            .unwrap()
            .unwrap();
        change(&right_writer, 2, 13);
        tokio::join!(
            left_sse.idle(),
            right_sse.idle(),
            left_ws.idle(),
            right_ws.idle()
        );
        assert_eq!(
            right.handle().opened_sessions(),
            before_hidden,
            "hidden commits triggered refresh work"
        );
        tokio::select! {
            biased;
            () = async {
                change(&left_writer, 1, 2);
                change(&right_writer, 1, 2);
                let update = left_sse.chunk().await.unwrap();
                assert!(update.ends_with(b"\ndata: [{\"revision\":2}]\n\n"));
                assert_eq!(right_sse.chunk().await.unwrap(), update);
                let update = ws_snapshot(1, "[{\"revision\":2}]");
                assert_eq!(left_ws.frame().await, update);
                assert_eq!(right_ws.frame().await, update);
            } => {}
            _ = watchdog => panic!("watched commits did not wake the streams"),
        }
        assert_eq!(tokio::time::Instant::now(), parked);
        tokio::time::resume();
        done.send(()).unwrap();
    })
    .await;
}

#[tokio::test]
async fn revoked_streams_close_without_delivering_the_following_sensitive_commit() {
    court(async {
        let (server, writer) = world::streaming(coalescing());
        let mut live = sse(&server, None).await;
        let initial = live.chunk().await.unwrap();
        let cursor = event_id(&initial);
        let (_, denied) = Peer::sse(&server, "visitor", Some(cursor)).await;
        assert!(denied.starts_with("HTTP/1.1 404 "), "{denied}");
        let mut forged = cursor.to_owned();
        let altered = if forged.starts_with('A') { "B" } else { "A" };
        forged.replace_range(..1, altered);
        let (_, invalid) = Peer::sse(&server, "writer", Some(&forged)).await;
        assert!(invalid.starts_with("HTTP/1.1 400 "), "{invalid}");
        let mut socket = socket(&server).await;
        socket.subscribe(1, "documents", "{\"document\":1}").await;
        assert_eq!(socket.frame().await, ws_snapshot(1, "[{\"revision\":0}]"));
        writer
            .with_session(|session| {
                session.run(SetGrant {
                    document: 1,
                    writer: 1,
                    enabled: false,
                })
            })
            .unwrap()
            .unwrap();
        change(&writer, 1, 913);

        assert_eq!(live.chunk().await.unwrap(), b"event: revoked\ndata: {}\n\n");
        assert_eq!(socket.frame().await, closed(4003));
        assert!(live.chunk().await.is_none());
        socket.ended().await;
    })
    .await;
}

#[tokio::test]
async fn global_principal_disable_closes_idle_streams() {
    court(async {
        let (server, writer) = world::streaming(coalescing());
        let mut live = sse(&server, None).await;
        live.chunk().await.unwrap();
        let mut socket = socket(&server).await;
        socket.subscribe(1, "documents", "{\"document\":1}").await;
        assert_eq!(socket.frame().await, ws_snapshot(1, "[{\"revision\":0}]"));

        world::disable_writer(&writer);

        assert_eq!(live.chunk().await.unwrap(), b"event: revoked\ndata: {}\n\n");
        assert_eq!(socket.frame().await, closed(4003));
        assert!(live.chunk().await.is_none());
        socket.ended().await;
    })
    .await;
}

#[tokio::test]
async fn heartbeats_use_sse_comments_and_websocket_control_frames() {
    court(async {
        let mut policy = coalescing();
        policy.heartbeat_interval = Duration::from_millis(250);
        let (server, _) = world::streaming(policy);
        let mut live = sse(&server, None).await;
        live.chunk().await.unwrap();
        let mut socket = socket(&server).await;
        socket.send(0x89, b"challenge").await;
        assert_eq!(socket.frame().await, (0x8a, b"challenge".to_vec()));
        assert_eq!(live.chunk().await.unwrap(), b": keepalive\n\n");
        assert_eq!(socket.frame().await, (0x89, Vec::new()));
        socket.send(0x88, &1000_u16.to_be_bytes()).await;
        assert_eq!(socket.frame().await, closed(1000));
        socket.ended().await;
    })
    .await;
}

#[tokio::test]
async fn observed_and_governed_subscriptions_share_a_socket_and_drain_with_sse() {
    court(async {
        let (server, writer) = world::streaming(coalescing());
        let mut live = sse(&server, None).await;
        live.chunk().await.unwrap();
        let mut socket = socket(&server).await;
        socket.subscribe(1, "documents", "{\"document\":1}").await;
        assert_eq!(socket.frame().await, ws_snapshot(1, "[{\"revision\":0}]"));
        socket.subscribe(2, "status", "1").await;
        assert_eq!(
            socket.frame().await,
            ws_snapshot(2, "{\"state\":\"absent\"}")
        );

        let basis = writer.committed_basis_version();
        writer
            .with_session(|session| {
                session
                    .observed()
                    .publish::<DocumentStatus>(ObservedPublication { key: 1, value: 42 })
            })
            .unwrap()
            .unwrap();
        let (kind, frame) = socket.frame().await;
        assert_eq!(kind, 0x81);
        let envelope: serde_json::Value = serde_json::from_slice(&frame).unwrap();
        assert_eq!(envelope["id"], 2);
        assert_eq!(envelope["data"]["state"], "fresh");
        assert_eq!(envelope["data"]["value"], 42);
        assert!(basis == writer.committed_basis_version());
        let handle = server.handle();
        assert_eq!(handle.in_flight(), 2);
        let (report, end, close) = tokio::join!(
            handle.graceful_shutdown(Duration::from_secs(5)),
            live.chunk(),
            socket.frame(),
        );
        assert_eq!(report.unwrap().in_flight, 0);
        assert_eq!(handle.in_flight(), 0);
        assert!(end.is_none());
        assert_eq!(close, closed(1001));
        assert!(!writer.is_attached());
    })
    .await;
}

#[tokio::test]
async fn h2_drains_an_active_sse_body_with_goaway() {
    court(async {
        use crate::wire::{request, Client, Protocol};
        let (server, _) = world::streaming(coalescing());
        let (mut client, capture) = Client::duplex(&server, Protocol::H2, 31).await;
        let response = client
            .exchange(request("GET", "/live/1", Some("writer"), ""))
            .await
            .unwrap();
        assert_eq!(response.status(), http::StatusCode::OK);
        assert_eq!(
            response.headers()[http::header::CONTENT_TYPE],
            "text/event-stream"
        );
        let mut body = response.into_body();
        let initial = body.frame().await.unwrap().unwrap().into_data().unwrap();
        assert!(initial.ends_with(b"\ndata: [{\"revision\":0}]\n\n"));

        let handle = server.handle();
        let (report, end) = tokio::join!(
            handle.graceful_shutdown(Duration::from_secs(5)),
            body.collect()
        );
        assert_eq!(report.unwrap().in_flight, 0);
        assert!(end.unwrap().to_bytes().is_empty());
        assert!(capture.server_frame(7), "HTTP/2 peer observed GOAWAY");
    })
    .await;
}

#[tokio::test]
async fn cancelling_peers_releases_stream_admission() {
    court(async {
        let (server, _) = world::streaming(coalescing());
        let mut live = sse(&server, None).await;
        live.chunk().await.unwrap();
        let mut socket = socket(&server).await;
        socket.subscribe(1, "documents", "{\"document\":1}").await;
        assert_eq!(socket.frame().await, ws_snapshot(1, "[{\"revision\":0}]"));
        let handle = server.handle();
        assert_eq!(handle.in_flight(), 2);
        drop(socket);
        drop(live);
        while handle.in_flight() != 0 {
            tokio::task::yield_now().await;
        }
        assert_eq!(
            handle
                .graceful_shutdown(Duration::from_secs(5))
                .await
                .unwrap()
                .in_flight,
            0
        );
    })
    .await;
}
