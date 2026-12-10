//! An action with an `Idempotency-Key` commits at most once per key,
//! principal and request: a retry replays, another request under the key
//! conflicts, and a malformed key is refused before the handler runs.

use http::{Method, StatusCode};
use worth_http::PqTlsPolicy;
use worth_query_host::ReadAccess;

use super::fixture::{ledger_hook, router, world};
use super::wire::serve;

const ALICE: (&str, &str) = ("authorization", "Bearer alice-token");

#[tokio::test]
async fn a_keyed_action_runs_once_and_its_retry_replays() {
    let world = world();
    let served = serve(&world, router(ledger_hook()), PqTlsPolicy::default()).await;
    let mut client = served.connect(None).await;
    let keyed = [ALICE, ("idempotency-key", "order-7")];

    let first = client
        .send(Method::POST, "/tickets", &keyed, b"rent 10")
        .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.text());
    assert_eq!(first.header("idempotency-replayed"), None);
    let head = world
        .home
        .session(world.alice)
        .unwrap()
        .pin()
        .unwrap()
        .commit();

    let retry = client
        .send(Method::POST, "/tickets", &keyed, b"rent 10")
        .await;
    assert_eq!(retry.status, StatusCode::OK);
    assert_eq!(retry.header("idempotency-replayed"), Some("true"));
    assert_eq!(
        world
            .home
            .session(world.alice)
            .unwrap()
            .pin()
            .unwrap()
            .commit(),
        head
    );

    let other = client
        .send(Method::POST, "/tickets", &keyed, b"rent 99")
        .await;
    assert_eq!(other.status, StatusCode::CONFLICT);
    // Bob's same key is his own.
    let bob = [
        ("authorization", "Bearer bob-token"),
        ("idempotency-key", "order-7"),
    ];
    let bobs = client
        .send(Method::POST, "/tickets", &bob, b"rent 10")
        .await;
    assert_eq!(
        (bobs.status, bobs.header("idempotency-replayed")),
        (StatusCode::OK, None)
    );
}

#[tokio::test]
async fn a_repeated_or_empty_idempotency_key_is_refused() {
    let world = world();
    let served = serve(&world, router(ledger_hook()), PqTlsPolicy::default()).await;
    let mut client = served.connect(None).await;
    let head = world
        .home
        .session(world.alice)
        .unwrap()
        .pin()
        .unwrap()
        .commit();
    for keys in [
        vec![("idempotency-key", "a"), ("idempotency-key", "b")],
        vec![("idempotency-key", "")],
    ] {
        let mut headers = vec![ALICE];
        headers.extend(keys);
        let refused = client
            .send(Method::POST, "/tickets", &headers, b"rent 10")
            .await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{headers:?}");
    }
    assert_eq!(
        world
            .home
            .session(world.alice)
            .unwrap()
            .pin()
            .unwrap()
            .commit(),
        head
    );
}
