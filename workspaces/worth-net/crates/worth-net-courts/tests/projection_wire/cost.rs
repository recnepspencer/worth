use std::num::NonZeroUsize;

use super::*;

#[test]
fn stalled_projection_restarts_from_a_fresh_snapshot_after_bounded_overflow() {
    // Force idle generic blocking threads to retire during the burst. A
    // live Query basis must stay on its opening thread until it is released.
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .thread_keep_alive(Duration::from_millis(20))
        .build()
        .unwrap()
        .block_on(burst(128, true));
}

#[tokio::test]
#[ignore = "10,000-commit working-set court"]
async fn stalled_projection_ten_thousand_commit_working_set() {
    burst(
        10_000,
        std::env::var_os("WORTH_PROJECTION_RSS_CONTROL").is_none(),
    )
    .await;
}

async fn burst(updates: u64, stall: bool) {
    let authority = CertificateAuthority::new();
    let home = ProjectionHome::with_policy(
        1,
        &authority,
        signer(),
        ProjectionRoutePolicy {
            lease_ttl: Duration::from_secs(3600),
            backpressure: BackpressurePolicy::Lagged {
                capacity: NonZeroUsize::new(1).unwrap(),
            },
            allow_authorized_secret_reveal: false,
        },
    );
    let (client, server) = home.connect(&authority, "writer", 23).await;
    let mut stalled = raw_projection(&client).await;
    let snapshot = next(&mut stalled).await;
    assert!(matches!(
        serde_json::from_slice::<ProjectionFrame<DocumentView>>(&snapshot).unwrap(),
        ProjectionFrame::Snapshot { .. }
    ));

    let stalled = if stall {
        Some((stalled, client, server))
    } else {
        drop(stalled);
        close(client, server).await;
        // Disconnect queues thread-affine cleanup on the shared live worker.
        // Begin the control burst only after that lease has been released.
        let handle = home.server.handle();
        tokio::time::timeout_at(deadline(), async {
            while handle.in_flight() != 0 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .expect("control stream released its request lease");
        None
    };
    for revision in 1..=updates {
        home.change(1, revision);
    }
    if let Some((mut stream, client, server)) = stalled {
        let frame =
            serde_json::from_slice::<ProjectionFrame<DocumentView>>(&next(&mut stream).await)
                .unwrap();
        assert!(
            matches!(
                frame,
                ProjectionFrame::Lagged {
                    resume_required: true
                }
            ),
            "expected lag recovery after {updates} commits, received {frame:?}"
        );
        assert!(stream.next_frame(deadline()).await.unwrap().is_none());
        close(client, server).await;
    }

    let (client, server) = home.connect(&authority, "writer", 23).await;
    let mut fresh = raw_projection(&client).await;
    let snapshot = next(&mut fresh).await;
    let ProjectionFrame::Snapshot { rows, .. } =
        serde_json::from_slice::<ProjectionFrame<DocumentView>>(&snapshot).unwrap()
    else {
        panic!("lag recovery must start from a snapshot");
    };
    assert_eq!(rows["document"].revision, updates);
    drop(fresh);
    close(client, server).await;
    home.shutdown().await;
}
