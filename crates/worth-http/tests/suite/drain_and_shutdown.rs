//! Draining stops admission: new requests answer `503`, every live stream
//! ends with `event: end` and every parked upload is aborted, so no
//! staging lease or subscription outlives the drain; shutdown then closes
//! the gate without waiting on any holder that drain released.

use http::{Method, StatusCode};
use worth_http::{AdmissionPhase, DrainReport, PqTlsPolicy};

use super::fixture::{ledger_hook, router, world};
use super::wire::{next_event, serve, shut_down, Client};

const ALICE: (&str, &str) = ("authorization", "Bearer alice-token");

#[tokio::test]
async fn draining_refuses_requests_and_releases_streams_and_uploads() {
    let world = world();
    let served = serve(&world, router(ledger_hook()), PqTlsPolicy::default()).await;
    let mut client = served.connect(None).await;
    let begun = client
        .send(Method::POST, "/scans", &[ALICE], b"draft")
        .await;
    assert_eq!(begun.status, StatusCode::CREATED);
    let lease = begun.header("location").unwrap().to_owned();
    let mut body = client
        .open(Method::GET, "/live", &[ALICE], b"")
        .await
        .into_body();
    let census = world.home.census().unwrap();
    assert_eq!(
        (census.blob_staging_leases, census.live_subscriptions),
        (1, 1)
    );

    let report = served.handle.drain().await;
    assert_eq!(report, DrainReport { aborted_uploads: 1 });
    let mut buffered = String::new();
    let (name, data) = next_event(&mut body, &mut buffered).await.unwrap();
    assert_eq!(
        (name.as_str(), data.as_str()),
        ("end", "{\"reason\":\"drained\"}")
    );
    assert!(next_event(&mut body, &mut buffered).await.is_none());

    let refused = client
        .send(Method::POST, "/tickets", &[ALICE], b"rent 10")
        .await;
    assert_eq!(refused.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(refused.header("retry-after"), Some("1"));
    let resumed = client
        .send(
            Method::PATCH,
            &lease,
            &[ALICE, ("upload-offset", "5")],
            b"!",
        )
        .await;
    assert_eq!(resumed.status, StatusCode::SERVICE_UNAVAILABLE);

    served.handle.gate().wait_for(|gate| gate.is_idle()).await;
    let census = world.home.census().unwrap();
    assert_eq!(
        (census.blob_staging_leases, census.live_subscriptions),
        (0, 0)
    );
}

#[tokio::test]
async fn shutdown_closes_the_gate_and_the_listener() {
    let world = world();
    let served = serve(&world, router(ledger_hook()), PqTlsPolicy::default()).await;
    let mut client = served.connect(None).await;
    client
        .send(Method::POST, "/scans", &[ALICE], b"draft")
        .await;
    let _stream = client.open(Method::GET, "/live", &[ALICE], b"").await;

    let report = shut_down(&served).await;
    assert_eq!(report.aborted_uploads, 1);
    let gate = served.handle.gate().snapshot();
    assert_eq!(gate.phase, AdmissionPhase::Closed);
    assert!(gate.is_idle());
    assert_eq!(world.home.census().unwrap().blob_staging_leases, 0);
    let config = served
        .pki
        .client(PqTlsPolicy::default().crypto_provider(), None);
    assert!(
        Client::connect(&served.handle, config).await.is_err(),
        "the listener is closed"
    );
}
