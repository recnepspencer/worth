//! `X-Worth-Branch` and `If-Match` are checked before any handler runs:
//! a malformed, repeated or out-of-policy branch is refused, a named
//! branch isolates its writes from main, and a read whose `If-Match` names
//! another head than the one it would read is refused `412`.

use http::{Method, StatusCode};
use worth_http::{entity_hex, BranchHeaderPolicy, PqTlsPolicy, BRANCH_HEADER};
use worth_query_host::{Grant, GrantTarget, ReadAccess, Rights};

use super::fixture::{ledger_hook, principal, router, world, EDITOR, SHARED};
use super::wire::serve_with;

const ALICE: (&str, &str) = ("authorization", "Bearer alice-token");

fn id_of(body: &str) -> String {
    body.split('"').nth(3).unwrap().to_owned()
}

#[tokio::test]
async fn malformed_repeated_or_disallowed_branch_headers_are_refused_before_handlers() {
    let world = world();
    let policy = BranchHeaderPolicy::named(&["feature/"]).unwrap();
    let served = serve_with(
        &world,
        router(ledger_hook()),
        PqTlsPolicy::default(),
        policy,
    )
    .await;
    let mut client = served.connect(None).await;
    let head = || {
        world
            .home
            .session(world.alice)
            .unwrap()
            .pin()
            .unwrap()
            .commit()
    };
    let before = head();
    for (headers, status) in [
        (
            vec![ALICE, (BRANCH_HEADER, "feature//x")],
            StatusCode::BAD_REQUEST,
        ),
        (
            vec![
                ALICE,
                (BRANCH_HEADER, "feature/x"),
                (BRANCH_HEADER, "feature/y"),
            ],
            StatusCode::BAD_REQUEST,
        ),
        (
            vec![ALICE, (BRANCH_HEADER, "release/1")],
            StatusCode::FORBIDDEN,
        ),
        (
            vec![ALICE, ("if-match", "\"not-a-head\"")],
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let refused = client
            .send(Method::POST, "/tickets", &headers, b"rent 10")
            .await;
        assert_eq!(refused.status, status, "{headers:?}: {}", refused.text());
        assert_eq!(
            refused.header("content-type"),
            Some("application/problem+json")
        );
    }
    assert_eq!(head(), before, "no refused request committed");
}

#[tokio::test]
async fn a_named_branch_isolates_its_writes_from_main() {
    let world = world();
    let session = world.home.session(world.alice).unwrap();
    let feature = session.branches().create("feature/x").unwrap();
    let governance = world.home.governance();
    let grant = Grant::allow(
        governance.grant_id(b"alice@feature"),
        world.alice,
        Rights::of(EDITOR),
        GrantTarget::Branch(feature),
    );
    governance.grant(&grant).unwrap();
    let policy = BranchHeaderPolicy::named(&["feature/"]).unwrap();
    let served = serve_with(
        &world,
        router(ledger_hook()),
        PqTlsPolicy::default(),
        policy,
    )
    .await;
    let mut client = served.connect(None).await;
    let on_feature = [ALICE, (BRANCH_HEADER, "feature/x")];

    let filed = client
        .send(Method::POST, "/tickets", &on_feature, b"draft 3")
        .await;
    assert_eq!(filed.status, StatusCode::OK, "{}", filed.text());
    let path = format!("/tickets/{}", id_of(filed.text()));
    assert_eq!(
        client
            .send(Method::GET, &path, &on_feature, b"")
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        client.send(Method::GET, &path, &[ALICE], b"").await.status,
        StatusCode::NOT_FOUND
    );
    // A branch the principal may not read answers as an absent one: bob
    // read main when the branch forked, so the fork carries his read;
    // dave arrives after it.
    let bob = [
        ("authorization", "Bearer bob-token"),
        (BRANCH_HEADER, "feature/x"),
    ];
    assert_eq!(
        client.send(Method::GET, &path, &bob, b"").await.status,
        StatusCode::OK
    );
    let dave = format!(
        "Bearer id.{}",
        entity_hex(principal(&world.home, "dave", EDITOR, &[SHARED], false))
    );
    let absent = [
        ("authorization", dave.as_str()),
        (BRANCH_HEADER, "feature/none"),
    ];
    let dave = [
        ("authorization", dave.as_str()),
        (BRANCH_HEADER, "feature/x"),
    ];
    let hidden = client.send(Method::GET, &path, &dave, b"").await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND, "{}", hidden.text());
    let missing = client.send(Method::GET, &path, &absent, b"").await;
    assert_eq!(
        (hidden.status, &hidden.body),
        (missing.status, &missing.body)
    );
}

#[tokio::test]
async fn a_read_answers_its_head_and_refuses_an_if_match_of_another_head() {
    let world = world();
    let served = serve_with(
        &world,
        router(ledger_hook()),
        PqTlsPolicy::default(),
        BranchHeaderPolicy::main_only(),
    )
    .await;
    let mut client = served.connect(None).await;
    let filed = client
        .send(Method::POST, "/tickets", &[ALICE], b"rent 10")
        .await;
    let path = format!("/tickets/{}", id_of(filed.text()));
    let read = client.send(Method::GET, &path, &[ALICE], b"").await;
    let head = read.header("etag").unwrap().to_owned();
    assert_eq!(head.len(), 66, "a strong tag of a 32-byte head: {head}");

    let current = client
        .send(
            Method::GET,
            &path,
            &[ALICE, ("if-match", head.as_str())],
            b"",
        )
        .await;
    assert_eq!(current.status, StatusCode::OK);
    client
        .send(Method::POST, "/tickets", &[ALICE], b"rent 11")
        .await;
    let stale = client
        .send(
            Method::GET,
            &path,
            &[ALICE, ("if-match", head.as_str())],
            b"",
        )
        .await;
    assert_eq!(
        stale.status,
        StatusCode::PRECONDITION_FAILED,
        "{}",
        stale.text()
    );
    // An action states its preconditions per row, never by If-Match.
    let action = client
        .send(
            Method::POST,
            "/tickets",
            &[ALICE, ("if-match", head.as_str())],
            b"rent 12",
        )
        .await;
    assert_eq!(action.status, StatusCode::BAD_REQUEST);
}
