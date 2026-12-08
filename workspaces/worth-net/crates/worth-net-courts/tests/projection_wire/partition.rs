use worth_net::facade::{
    ProjectionCacheError, ProjectionSecret, ProjectionSecretRow, ProjectionStreamError,
};

use super::secret::{put_secret, TOKEN};
use super::*;

#[tokio::test]
async fn the_projection_lease_cannot_outlive_the_client_certificate() {
    let authority = CertificateAuthority::new();
    let validity = Duration::from_secs(8);
    let home = ProjectionHome::new(1, &authority, signer(), BackpressurePolicy::CoalesceLatest);
    let (client, server) = home
        .connect_tls(authority.client_valid_for("writer", validity), 71)
        .await;
    let mut stream = raw_projection(&client).await;
    let ProjectionFrame::Snapshot { lease, .. } =
        serde_json::from_slice::<ProjectionFrame<DocumentView>>(&next(&mut stream).await).unwrap()
    else {
        panic!("the short-lived certificate should admit an initial snapshot");
    };
    let signed_ttl = u64::from_be_bytes(lease.as_bytes()[32..40].try_into().unwrap());
    assert!((1..=8_000).contains(&signed_ttl));

    tokio::time::pause();
    tokio::time::advance(validity).await;
    let frame =
        serde_json::from_slice::<ProjectionFrame<DocumentView>>(&next(&mut stream).await).unwrap();
    assert!(matches!(
        frame,
        ProjectionFrame::Revoked {
            reason: ProjectionRevocationReason::LeaseExpired,
        }
    ));
    assert!(stream.next_frame(deadline()).await.unwrap().is_none());
    tokio::time::resume();
    close(client, server).await;
    home.shutdown().await;
}

#[tokio::test]
async fn partitioned_projection_cache_refuses_reads_after_its_signed_lease() {
    let authority = CertificateAuthority::new();
    let signer = signer();
    let ttl = Duration::from_secs(1);
    let home = ProjectionHome::with_policy(
        1,
        &authority,
        signer.clone(),
        ProjectionRoutePolicy {
            lease_ttl: ttl,
            backpressure: BackpressurePolicy::CoalesceLatest,
            allow_authorized_secret_reveal: false,
        },
    );
    put_secret(&home);
    let (client, server) = home.connect(&authority, "writer", 11).await;
    let mut stream = client
        .open_projection::<ProjectionSecretRow<u64, String>>(
            SECRET_PATH.parse().unwrap(),
            world::ReadPrivateDocument { document: 1 },
            ProjectionFreshnessPolicy::FreshSnapshot,
            ProjectionClientPolicy {
                signer: signer.public_key(),
                maximum_ttl: ttl,
            },
            deadline(),
        )
        .await
        .unwrap();
    assert!(matches!(
        stream.next_frame(deadline()).await.unwrap(),
        Some(ProjectionFrame::Snapshot { .. })
    ));

    server.abort();
    assert!(server.await.unwrap_err().is_cancelled());
    assert!(matches!(
        stream.read("1").unwrap().unwrap().secret,
        ProjectionSecret::Plaintext(value) if value == TOKEN
    ));
    tokio::time::sleep(ttl).await;
    assert!(matches!(
        stream.read("1"),
        Err(ProjectionStreamError::Cache(
            ProjectionCacheError::LeaseExpired
        ))
    ));
    stream.close().await;
    drop(client);
    home.shutdown().await;
}
