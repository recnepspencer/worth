use std::time::Duration;

use crate::world;

use super::{change, closed, coalescing, court, retained, socket, sse, ws_snapshot, Peer};

#[test]
fn stalled_transports_coalesce_or_report_lag_after_ten_thousand_commits() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .thread_stack_size(16 * 1024 * 1024)
        .build()
        .unwrap()
        .block_on(backpressure());
}

async fn backpressure() {
    let (server, writer) = world::streaming(coalescing());
    let mut live = sse(&server, None).await;
    let (mut lagged_live, headers) = Peer::sse_at(&server, "/lag/1", "writer", None).await;
    assert!(headers.starts_with("HTTP/1.1 200 "), "{headers}");
    let mut socket = socket(&server).await;
    let (mut lagged_socket, headers) = Peer::websocket_at(&server, "/v1/lag", "writer").await;
    assert!(headers.starts_with("HTTP/1.1 101 "), "{headers}");
    for stream in [&mut live, &mut lagged_live] {
        assert!(stream
            .chunk()
            .await
            .unwrap()
            .ends_with(b"\ndata: [{\"revision\":0}]\n\n"));
        stream.stall();
    }
    for stream in [&mut socket, &mut lagged_socket] {
        stream.subscribe(1, "documents", "{\"document\":1}").await;
        assert_eq!(stream.frame().await, ws_snapshot(1, "[{\"revision\":0}]"));
        stream.stall();
    }
    change(&writer, 1, 1);
    court(async {
        tokio::join!(
            live.write_is_stalled(),
            lagged_live.write_is_stalled(),
            socket.write_is_stalled(),
            lagged_socket.write_is_stalled()
        );
    })
    .await;
    let stalled_bytes = tokio::task::spawn_blocking(move || {
        retained::during_burst(|| {
            for revision in 2..=10_000 {
                change(&writer, 1, revision);
            }
        })
    })
    .await
    .unwrap();
    for stream in [&live, &lagged_live, &socket, &lagged_socket] {
        stream.resume();
    }
    court(async {
        for stream in [&mut live, &mut lagged_live] {
            assert!(stream
                .chunk()
                .await
                .unwrap()
                .ends_with(b"\ndata: [{\"revision\":1}]\n\n"));
        }
        for stream in [&mut socket, &mut lagged_socket] {
            assert_eq!(stream.frame().await, ws_snapshot(1, "[{\"revision\":1}]"));
        }
        assert_eq!(
            lagged_live.chunk().await.unwrap(),
            b"event: lagged\ndata: {}\n\n"
        );
        assert_eq!(lagged_socket.frame().await, closed(4008));
        assert!(lagged_live.chunk().await.is_none());
        lagged_socket.ended().await;
        assert!(live
            .chunk()
            .await
            .unwrap()
            .ends_with(b"\ndata: [{\"revision\":10000}]\n\n"));
        assert_eq!(
            socket.frame().await,
            ws_snapshot(1, "[{\"revision\":10000}]")
        );
    })
    .await;
    drop((live, lagged_live, socket, lagged_socket));
    let handle = server.handle();
    court(async {
        while handle.in_flight() != 0 {
            tokio::task::yield_now().await;
        }
    })
    .await;
    let delta = stalled_bytes - retained::retained_bytes();
    assert!(
        delta <= 1024 * 1024,
        "stalled peer allocation delta {delta} bytes"
    );
    assert_eq!(
        handle
            .graceful_shutdown(Duration::from_secs(30))
            .await
            .unwrap()
            .in_flight,
        0,
    );
}
