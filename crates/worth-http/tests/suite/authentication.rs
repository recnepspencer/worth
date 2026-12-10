//! A request's principal comes from its verified SPIFFE certificate or its
//! bearer token, never from a header the caller chose; refusals are RFC
//! 9457 problems, and a row the principal may not see answers exactly as
//! a row that does not exist.

use http::{Method, StatusCode};
use worth_http::{entity_hex, PqTlsPolicy};

use super::fixture::{absent_ticket, ledger_hook, router, world};
use super::wire::{serve, ALICE_SPIFFE, MALLORY_SPIFFE};

const ALICE: (&str, &str) = ("authorization", "Bearer alice-token");

fn id_of(body: &str) -> String {
    body.split('"').nth(3).unwrap().to_owned()
}

#[tokio::test]
async fn a_spiffe_certificate_authenticates_its_mapped_principal() {
    let world = world();
    let served = serve(&world, router(ledger_hook()), PqTlsPolicy::default()).await;
    let mut alice = served.connect(Some(ALICE_SPIFFE)).await;
    let filed = alice.send(Method::POST, "/tickets", &[], b"rent 10").await;
    assert_eq!(filed.status, StatusCode::OK, "{}", filed.text());
    let read = alice
        .send(
            Method::GET,
            &format!("/tickets/{}", id_of(filed.text())),
            &[],
            b"",
        )
        .await;
    assert_eq!(read.text(), "{\"title\":\"rent\",\"amount\":10}");
}

#[tokio::test]
async fn credentials_that_are_unmapped_or_disagree_are_unauthenticated() {
    let world = world();
    let served = serve(&world, router(ledger_hook()), PqTlsPolicy::default()).await;
    // A CA-issued certificate no authenticator maps refuses even a valid token.
    let mut mallory = served.connect(Some(MALLORY_SPIFFE)).await;
    assert_eq!(
        mallory
            .send(Method::POST, "/tickets", &[ALICE], b"x 1")
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    // A certificate and a token naming different principals refuse.
    let mut alice = served.connect(Some(ALICE_SPIFFE)).await;
    let viewer = ("authorization", "Bearer viewer-token");
    assert_eq!(
        alice
            .send(Method::POST, "/tickets", &[viewer], b"x 1")
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    // An unknown token, a malformed one and a repeated header refuse.
    let mut anonymous = served.connect(None).await;
    for headers in [
        vec![("authorization", "Bearer nobody-token")],
        vec![("authorization", "Basic YWxpY2U6eA==")],
        vec![ALICE, ALICE],
    ] {
        let refused = anonymous
            .send(Method::POST, "/tickets", &headers, b"x 1")
            .await;
        assert_eq!(refused.status, StatusCode::UNAUTHORIZED, "{headers:?}");
    }
}

#[tokio::test]
async fn a_caller_chosen_identity_header_authenticates_nobody() {
    let world = world();
    let served = serve(&world, router(ledger_hook()), PqTlsPolicy::default()).await;
    let mut anonymous = served.connect(None).await;
    let alice = entity_hex(world.alice);
    let spoofed = [
        ("x-worth-principal", alice.as_str()),
        ("x-forwarded-client-cert", ALICE_SPIFFE),
    ];
    let refused = anonymous
        .send(Method::POST, "/tickets", &spoofed, b"x 1")
        .await;
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        refused.header("content-type"),
        Some("application/problem+json")
    );
    assert!(
        refused.text().contains("\"status\":401"),
        "{}",
        refused.text()
    );
}

#[tokio::test]
async fn a_hidden_row_answers_exactly_as_an_absent_row() {
    let world = world();
    let served = serve(&world, router(ledger_hook()), PqTlsPolicy::default()).await;
    let mut alice = served.connect(None).await;
    let filed = alice
        .send(Method::POST, "/tickets", &[ALICE], b"rent 10")
        .await;
    let stranger = ("authorization", "Bearer stranger-token");
    let hidden = alice
        .send(
            Method::GET,
            &format!("/tickets/{}", id_of(filed.text())),
            &[stranger],
            b"",
        )
        .await;
    let absent_id = entity_hex(absent_ticket(&world));
    let absent = alice
        .send(
            Method::GET,
            &format!("/tickets/{absent_id}"),
            &[stranger],
            b"",
        )
        .await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND);
    assert_eq!((hidden.status, &hidden.body), (absent.status, &absent.body));
    // A malformed id and an unknown route are problems too.
    let malformed = alice.send(Method::GET, "/tickets/zz", &[ALICE], b"").await;
    assert_eq!(
        malformed.header("content-type"),
        Some("application/problem+json")
    );
    let missing = alice.send(Method::GET, "/nowhere", &[ALICE], b"").await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    let wrong = alice.send(Method::DELETE, "/tickets", &[ALICE], b"").await;
    assert_eq!(wrong.status, StatusCode::METHOD_NOT_ALLOWED);
}
