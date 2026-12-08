use worth_net::facade::{
    ProjectionCacheError, ProjectionSecret, ProjectionSecretRow, ProjectionStreamError,
};

use super::secret::{put_secret, TOKEN};
use super::*;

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
