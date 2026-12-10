//! A live stream sends a server-sent event per change its principal may
//! see, nothing for a commit that only touches hidden rows, and ends
//! (`event: end`) when the principal loses the branch.

use http::{Method, StatusCode};
use worth_http::PqTlsPolicy;

use super::fixture::{ledger_hook, revoke_branch, router, world};
use super::wire::{next_event, serve};

const ALICE: (&str, &str) = ("authorization", "Bearer alice-token");
const VIEWER: (&str, &str) = ("authorization", "Bearer viewer-token");

fn id_of(body: &str) -> String {
    body.split('"').nth(3).unwrap().to_owned()
}

#[tokio::test]
async fn a_stream_sends_disclosed_changes_and_nothing_for_hidden_edits() {
    let world = world();
    let served = serve(&world, router(ledger_hook()), PqTlsPolicy::default()).await;
    let mut watcher = served.connect(None).await;
    let mut alice = served.connect(None).await;
    let live = watcher.open(Method::GET, "/live", &[VIEWER], b"").await;
    assert_eq!(live.status(), StatusCode::OK);
    assert_eq!(live.headers()["content-type"], "text/event-stream");
    let mut body = live.into_body();
    let mut buffered = String::new();

    let hidden = alice
        .send(Method::POST, "/tickets/private", &[ALICE], b"audit 1")
        .await;
    assert_eq!(hidden.status, StatusCode::OK, "{}", hidden.text());
    let shown = alice
        .send(Method::POST, "/tickets", &[ALICE], b"rent 10")
        .await;

    // The first event is the shared ticket's: the hidden commit sent none.
    let (name, data) = next_event(&mut body, &mut buffered).await.unwrap();
    assert_eq!(name, "change");
    assert!(data.contains(&id_of(shown.text())), "{data}");
    assert!(data.contains("\"kind\":\"inserted\""), "{data}");
    assert!(!buffered.contains(&id_of(hidden.text())));
}

#[tokio::test]
async fn a_stream_ends_when_its_principal_loses_the_branch() {
    let world = world();
    let served = serve(&world, router(ledger_hook()), PqTlsPolicy::default()).await;
    let mut watcher = served.connect(None).await;
    let mut alice = served.connect(None).await;
    let bob = ("authorization", "Bearer bob-token");
    let mut body = watcher
        .open(Method::GET, "/live", &[bob], b"")
        .await
        .into_body();
    let mut buffered = String::new();
    alice
        .send(Method::POST, "/tickets", &[ALICE], b"rent 10")
        .await;
    assert_eq!(
        next_event(&mut body, &mut buffered).await.unwrap().0,
        "change"
    );

    revoke_branch(&world, "bob");
    let after = alice
        .send(Method::POST, "/tickets", &[ALICE], b"rent 11")
        .await;
    assert_eq!(after.status, StatusCode::OK);
    let (name, data) = next_event(&mut body, &mut buffered).await.unwrap();
    assert_eq!(
        (name.as_str(), data.as_str()),
        ("end", "{\"reason\":\"revoked\"}")
    );
    assert!(
        next_event(&mut body, &mut buffered).await.is_none(),
        "the stream closes"
    );
    served
        .handle
        .gate()
        .wait_for(|gate| gate.streams == 0)
        .await;
    assert_eq!(world.home.census().unwrap().live_subscriptions, 0);
}
