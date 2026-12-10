//! A verified webhook message runs once: its acceptance or its domain
//! rejection is a receipt every retry of that message id replays, a race
//! records nothing so a retry runs it afresh, and a cached receipt answers
//! only while the tenant still reads the branch.

use http::StatusCode;
use worth_http::{entity_hex, PqTlsPolicy, WebhookTenant};
use worth_query_host::ReadAccess;

use super::fixture::{
    ledger_hook, reveal_private_to_bob, revoke_branch, router, ticket, world, World, PRIVATE,
};
use super::signing::{post, Delivery, Signer};
use super::wire::{serve, Served};

const SECRET: &[u8] = b"a webhook secret of thirty-two bytes!!";

async fn desk(world: &World, signer: &Signer) -> Served {
    let tenant = WebhookTenant::new(world.bob).key(1, signer.verifier());
    let hook = ledger_hook().tenant("acme", tenant).unwrap();
    serve(world, router(hook), PqTlsPolicy::HybridPreferred).await
}

#[tokio::test]
async fn an_accepted_message_replays_its_acceptance_without_running_again() {
    let world = world();
    let signer = Signer::hmac(SECRET);
    let served = desk(&world, &signer).await;
    let mut client = served.connect(None).await;
    let delivery = Delivery::signed(&signer, "acme", "msg-1", "rent 10");

    let first = post(&mut client, &delivery).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.text());
    assert_eq!(first.header("worth-webhook-replayed"), Some("false"));
    let head = world
        .home
        .session(world.bob)
        .unwrap()
        .pin()
        .unwrap()
        .commit();

    let again = post(&mut client, &delivery).await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(again.header("worth-webhook-replayed"), Some("true"));
    assert_eq!(again.body, first.body);
    let after = world
        .home
        .session(world.bob)
        .unwrap()
        .pin()
        .unwrap()
        .commit();
    assert_eq!(after, head, "a replay commits nothing");
}

#[tokio::test]
async fn a_domain_refusal_is_a_terminal_rejection_every_retry_replays() {
    let world = world();
    let signer = Signer::hmac(SECRET);
    let served = desk(&world, &signer).await;
    let mut client = served.connect(None).await;
    let refused = Delivery::signed(&signer, "acme", "msg-2", "debt -5");

    let first = post(&mut client, &refused).await;
    assert_eq!(
        first.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        first.text()
    );
    assert_eq!(first.header("worth-webhook-replayed"), Some("false"));
    assert_eq!(
        first.header("content-type"),
        Some("application/problem+json")
    );
    assert!(
        first.text().contains("urn:worth:problem:webhook-rejected"),
        "{}",
        first.text()
    );

    let again = post(&mut client, &refused).await;
    assert_eq!(again.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(again.header("worth-webhook-replayed"), Some("true"));

    // The id is settled: another payload under it is a conflict, not a run.
    let reused = Delivery::signed(&signer, "acme", "msg-2", "debt 5");
    assert_eq!(
        post(&mut client, &reused).await.status,
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn a_visibility_race_answers_retry_and_records_no_receipt() {
    let world = world();
    let signer = Signer::hmac(SECRET);
    let served = desk(&world, &signer).await;
    let mut client = served.connect(None).await;
    // Alice files a ticket bob's tenant may not yet see.
    let alice = world.home.session(world.alice).unwrap();
    let (hidden, _) = alice
        .batch()
        .unwrap()
        .run(|w| w.in_scope(PRIVATE).insert(ticket("audit", 1)))
        .unwrap();
    let credit = Delivery::signed(
        &signer,
        "acme",
        "msg-3",
        &format!("credit {} 1 7", entity_hex(hidden.id())),
    );

    let raced = post(&mut client, &credit).await;
    assert_eq!(
        raced.status,
        StatusCode::SERVICE_UNAVAILABLE,
        "{}",
        raced.text()
    );
    assert_eq!(raced.header("retry-after"), Some("1"));
    assert_eq!(raced.header("worth-webhook-replayed"), None);

    // Once the row is visible the same message runs for the first time.
    reveal_private_to_bob(&world);
    let settled = post(&mut client, &credit).await;
    assert_eq!(settled.status, StatusCode::OK, "{}", settled.text());
    assert_eq!(settled.header("worth-webhook-replayed"), Some("false"));
    assert_eq!(alice.get(hidden).unwrap().amount, 7);
}

#[tokio::test]
async fn a_cached_receipt_answers_only_while_the_tenant_reads_the_branch() {
    let world = world();
    let signer = Signer::hmac(SECRET);
    let served = desk(&world, &signer).await;
    let mut client = served.connect(None).await;
    let delivery = Delivery::signed(&signer, "acme", "msg-4", "rent 10");
    assert_eq!(post(&mut client, &delivery).await.status, StatusCode::OK);

    revoke_branch(&world, "bob");
    let replay = post(&mut client, &delivery).await;
    assert_eq!(replay.status, StatusCode::FORBIDDEN, "{}", replay.text());
    assert_eq!(
        replay.header("worth-webhook-replayed"),
        None,
        "no cached answer leaks"
    );
}
