//! A webhook delivery is authenticated, by its algorithm-tagged signature
//! over every signed field and by its signed window, strictly before its
//! message id is admitted: a refused delivery leaves the id unused, so a
//! later valid delivery of that id runs for the first time.

use std::time::Duration;

use http::StatusCode;
use worth_http::{PqTlsPolicy, WebhookSignature, WebhookTenant};

use super::fixture::{ledger_hook, router, world, World, NOW};
use super::signing::{post, Delivery, Signer};
use super::wire::{serve, Client, Served};

const SECRET: &[u8] = b"a webhook secret of thirty-two bytes!!";

async fn desk(world: &World, tenants: &[(&str, &Signer)]) -> Served {
    let mut hook = ledger_hook();
    for (audience, signer) in tenants {
        hook = hook
            .tenant(
                audience,
                WebhookTenant::new(world.bob).key(1, signer.verifier()),
            )
            .unwrap();
    }
    serve(world, router(hook), PqTlsPolicy::HybridPreferred).await
}

/// `refused` answers 401, and afterwards `valid`, of the same message id,
/// runs for the first time.
async fn refused_then_first_run(client: &mut Client, refused: &Delivery, valid: &Delivery) {
    let answer = post(client, refused).await;
    assert_eq!(answer.status, StatusCode::UNAUTHORIZED, "{}", answer.text());
    assert_eq!(answer.header("worth-webhook-replayed"), None);
    let answer = post(client, valid).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.text());
    assert_eq!(answer.header("worth-webhook-replayed"), Some("false"));
}

#[tokio::test]
async fn a_forged_delivery_is_refused_before_its_key_so_a_valid_one_then_runs() {
    let world = world();
    let signer = Signer::hmac(SECRET);
    let served = desk(&world, &[("acme", &signer)]).await;
    let mut client = served.connect(None).await;
    let valid = Delivery::signed(&signer, "acme", "msg-1", "rent 10");
    let mut forged = Delivery::signed(&signer, "acme", "msg-1", "rent 10");
    forged.body = b"rent 99".to_vec();
    refused_then_first_run(&mut client, &forged, &valid).await;
}

#[tokio::test]
async fn an_expired_or_overlong_delivery_is_refused_before_its_key() {
    let world = world();
    let signer = Signer::hmac(SECRET);
    let served = desk(&world, &[("acme", &signer)]).await;
    let mut client = served.connect(None).await;
    let fields = ("acme", "msg-2", "rent 10");
    let minute = 60_000_000;
    let expired = Delivery::window(&signer, fields, NOW - 2 * minute, NOW - minute);
    let overlong = Delivery::window(&signer, fields, NOW, NOW + 60 * minute);
    let future = Delivery::window(&signer, fields, NOW + minute, NOW + 2 * minute);
    let valid = Delivery::signed(&signer, "acme", "msg-2", "rent 10");
    for refused in [&expired, &overlong, &future] {
        let answer = post(&mut client, refused).await;
        assert_eq!(answer.status, StatusCode::UNAUTHORIZED, "{}", answer.text());
    }
    refused_then_first_run(&mut client, &expired, &valid).await;
    // Once the home clock passes its expiry, even its replay is refused.
    world.clock.advance(Duration::from_secs(120)).unwrap();
    assert_eq!(
        post(&mut client, &valid).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn tenants_are_isolated_by_audience_key_and_message_id() {
    let world = world();
    let acme = Signer::hmac(SECRET);
    let globex = Signer::ml_dsa_65();
    let served = desk(&world, &[("acme", &acme), ("globex", &globex)]).await;
    let mut client = served.connect(None).await;

    // Acme's key signs nothing for globex, even a well-formed envelope.
    let crossed = Delivery::signed(&acme, "globex", "msg-1", "rent 10");
    let globex_first = Delivery::signed(&globex, "globex", "msg-1", "rent 10");
    refused_then_first_run(&mut client, &crossed, &globex_first).await;

    // The same message id under acme is acme's own first run.
    let acme_first = post(
        &mut client,
        &Delivery::signed(&acme, "acme", "msg-1", "rent 10"),
    )
    .await;
    assert_eq!(acme_first.status, StatusCode::OK);
    assert_eq!(acme_first.header("worth-webhook-replayed"), Some("false"));

    // An unknown audience or key epoch is unauthenticated too.
    let mut unknown = Delivery::signed(&acme, "initech", "msg-9", "rent 10");
    assert_eq!(
        post(&mut client, &unknown).await.status,
        StatusCode::UNAUTHORIZED
    );
    unknown = Delivery::signed(&acme, "acme", "msg-9", "rent 10");
    unknown.key_epoch = 2;
    unknown.signature = acme.sign(&unknown.input());
    assert_eq!(
        post(&mut client, &unknown).await.status,
        StatusCode::UNAUTHORIZED
    );
}

/// Each algorithm verifies its own signature and refuses a tampered one
/// before the key; `tamper` corrupts one signature.
async fn algorithm_round_trip(signer: Signer, tamper: fn(&mut WebhookSignature)) {
    let world = world();
    let served = desk(&world, &[("acme", &signer)]).await;
    let mut client = served.connect(None).await;
    let valid = Delivery::signed(&signer, "acme", "msg-1", "rent 10");
    let mut forged = Delivery::signed(&signer, "acme", "msg-1", "rent 10");
    tamper(&mut forged.signature);
    refused_then_first_run(&mut client, &forged, &valid).await;
}

fn flip(bytes: &mut [u8]) {
    bytes[7] ^= 0x01;
}

#[tokio::test]
async fn hmac_sha256_signatures_verify_and_tampering_is_refused() {
    algorithm_round_trip(Signer::hmac(SECRET), |s| {
        let WebhookSignature::HmacSha256(tag) = s else {
            panic!("not an hmac signature");
        };
        flip(tag);
    })
    .await;
}

#[tokio::test]
async fn ml_dsa_65_signatures_verify_and_tampering_is_refused() {
    algorithm_round_trip(Signer::ml_dsa_65(), |s| {
        let WebhookSignature::MlDsa65(signature) = s else {
            panic!("not an ML-DSA-65 signature");
        };
        flip(signature);
    })
    .await;
}

#[tokio::test]
async fn a_hybrid_signature_needs_both_halves_to_verify() {
    algorithm_round_trip(Signer::hybrid(), |s| {
        let WebhookSignature::HybridEd25519MlDsa65 { ed25519, .. } = s else {
            panic!("not a hybrid signature");
        };
        flip(ed25519);
    })
    .await;
    algorithm_round_trip(Signer::hybrid(), |s| {
        let WebhookSignature::HybridEd25519MlDsa65 { ml_dsa_65, .. } = s else {
            panic!("not a hybrid signature");
        };
        flip(ml_dsa_65);
    })
    .await;
}

#[tokio::test]
async fn a_signature_of_another_algorithm_than_the_key_is_refused() {
    let world = world();
    let hybrid = Signer::hybrid();
    let served = desk(&world, &[("acme", &hybrid)]).await;
    let mut client = served.connect(None).await;
    // The hybrid tenant refuses its own Ed25519 half presented alone.
    let mut downgraded = Delivery::signed(&hybrid, "acme", "msg-1", "rent 10");
    let WebhookSignature::HybridEd25519MlDsa65 { ed25519, .. } = downgraded.signature.clone()
    else {
        panic!("a hybrid signature");
    };
    downgraded.signature = WebhookSignature::Ed25519Legacy(ed25519);
    refused_then_first_run(
        &mut client,
        &downgraded,
        &Delivery::signed(&hybrid, "acme", "msg-1", "rent 10"),
    )
    .await;
}

#[tokio::test]
async fn ed25519_legacy_verifies_only_for_a_tenant_that_opted_in() {
    let world = world();
    let legacy = Signer::ed25519_legacy();
    let served = desk(&world, &[("legacy", &legacy)]).await;
    let mut client = served.connect(None).await;
    let answer = post(
        &mut client,
        &Delivery::signed(&legacy, "legacy", "msg-1", "rent 10"),
    )
    .await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.text());
}
