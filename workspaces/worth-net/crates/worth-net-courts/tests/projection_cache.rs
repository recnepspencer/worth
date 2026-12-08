use std::{collections::BTreeMap, time::Duration};

use ring::{rand::SystemRandom, signature::Ed25519KeyPair};
use worth_net::facade::{
    ProjectionCache, ProjectionCacheError, ProjectionLease, ProjectionLeaseError,
    ProjectionLeaseRequest, ProjectionLeaseSigner,
};
use zeroize::Zeroizing;

const TTL: Duration = Duration::from_millis(50);
const ROW: &[u8] = b"private row";

#[tokio::test(start_paused = true)]
async fn partition_expires_cached_rows_at_challenge_deadline() {
    let signer = signer();
    let cache = ProjectionCache::new(signer.public_key(), TTL);
    let challenge = ProjectionLeaseRequest::new().unwrap();
    let lease = signer.sign(challenge.challenge(), TTL).unwrap();
    tokio::time::advance(Duration::from_millis(40)).await;
    cache
        .replace_snapshot(challenge, &lease, snapshot())
        .unwrap();
    assert_eq!(cache.read(&1).unwrap().unwrap().as_slice(), ROW);

    tokio::time::advance(Duration::from_millis(10)).await;
    assert_eq!(cache.read(&1), Err(ProjectionCacheError::LeaseExpired));
    cache.close().await;
}

#[tokio::test(start_paused = true)]
async fn buffered_or_tampered_leases_cannot_restore_a_projection() {
    let signer = signer();
    let cache = ProjectionCache::new(signer.public_key(), TTL);
    let challenge = ProjectionLeaseRequest::new().unwrap();
    let lease = signer.sign(challenge.challenge(), TTL).unwrap();

    let mut changed = *lease.as_bytes();
    changed[changed.len() - 1] ^= 1;
    assert_eq!(
        cache.replace_snapshot(challenge, &ProjectionLease::from_bytes(changed), snapshot()),
        Err(ProjectionCacheError::Lease(
            ProjectionLeaseError::InvalidSignature
        ))
    );

    let challenge = ProjectionLeaseRequest::new().unwrap();
    let lease = signer.sign(challenge.challenge(), TTL).unwrap();
    tokio::time::advance(TTL).await;
    assert_eq!(
        cache.replace_snapshot(challenge, &lease, snapshot()),
        Err(ProjectionCacheError::LeaseExpired)
    );
    cache.close().await;
}

#[tokio::test(start_paused = true)]
async fn withdrawal_removes_one_row_and_revocation_ends_the_cache() {
    let signer = signer();
    let cache = ProjectionCache::new(signer.public_key(), TTL);
    let challenge = ProjectionLeaseRequest::new().unwrap();
    let lease = signer.sign(challenge.challenge(), TTL).unwrap();
    cache
        .replace_snapshot(challenge, &lease, snapshot())
        .unwrap();
    cache.withdraw([1]);
    assert!(cache.read(&1).unwrap().is_none());
    assert_eq!(cache.read(&2).unwrap().unwrap().as_slice(), b"second row");

    cache.revoke();
    let challenge = ProjectionLeaseRequest::new().unwrap();
    let lease = signer.sign(challenge.challenge(), TTL).unwrap();
    assert_eq!(
        cache.replace_snapshot(challenge, &lease, snapshot()),
        Err(ProjectionCacheError::Revoked)
    );
    assert_eq!(cache.read(&2), Err(ProjectionCacheError::Revoked));
    cache.close().await;
}

fn signer() -> ProjectionLeaseSigner {
    let key = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    ProjectionLeaseSigner::from_pkcs8(key.as_ref()).unwrap()
}

fn snapshot() -> BTreeMap<u8, Zeroizing<Vec<u8>>> {
    BTreeMap::from([
        (1, Zeroizing::new(ROW.to_vec())),
        (2, Zeroizing::new(b"second row".to_vec())),
    ])
}
