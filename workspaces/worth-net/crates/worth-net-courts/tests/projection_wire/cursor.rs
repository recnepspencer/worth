use super::*;

#[tokio::test]
async fn resume_requires_the_same_principal_and_current_disclosed_view() {
    let authority = CertificateAuthority::new();
    let signer = signer();
    let home = ProjectionHome::new(
        1,
        &authority,
        signer.clone(),
        BackpressurePolicy::CoalesceLatest,
    );
    let (writer, writer_server) = home.connect(&authority, "writer", 43).await;
    let (visitor, visitor_server) = home.connect(&authority, "visitor", 43).await;
    let policy = ProjectionClientPolicy {
        signer: signer.public_key(),
        maximum_ttl: LEASE_TTL,
    };
    let mut stream = writer
        .open_projection::<DocumentView>(
            PATH.parse().unwrap(),
            ReadRestricted { document: 1 },
            ProjectionFreshnessPolicy::FreshSnapshot,
            policy,
            deadline(),
        )
        .await
        .unwrap();
    stream.next_frame(deadline()).await.unwrap().unwrap();
    home.change(1, 99);
    assert!(matches!(
        stream.next_frame(deadline()).await.unwrap(),
        Some(ProjectionFrame::Delta { peer_seq: 1, .. })
    ));
    let cursor = stream.cursor().unwrap().clone();
    stream.close().await;

    let resume = |cursor| ProjectionFreshnessPolicy::ResumeFrom(cursor);
    let mut renewed = writer
        .open_projection::<DocumentView>(
            PATH.parse().unwrap(),
            ReadRestricted { document: 1 },
            resume(cursor.clone()),
            policy,
            deadline(),
        )
        .await
        .unwrap();
    let Some(ProjectionFrame::Snapshot {
        rows,
        cursor: accepted,
        ..
    }) = renewed.next_frame(deadline()).await.unwrap()
    else {
        panic!("the current cursor resumes")
    };
    assert_eq!(accepted, cursor);
    assert_eq!(rows["document"].revision, 99);
    renewed.close().await;

    for (client, stale_view) in [(&visitor, false), (&writer, true)] {
        if stale_view {
            home.change(1, 100);
        }
        let mut denied = client
            .open_projection::<DocumentView>(
                PATH.parse().unwrap(),
                ReadRestricted { document: 1 },
                resume(cursor.clone()),
                policy,
                deadline(),
            )
            .await
            .unwrap();
        assert!(matches!(
            denied.next_frame(deadline()).await.unwrap(),
            Some(ProjectionFrame::Lagged {
                resume_required: true
            })
        ));
        denied.close().await;
    }
    close(writer, writer_server).await;
    close(visitor, visitor_server).await;
    home.shutdown().await;
}
