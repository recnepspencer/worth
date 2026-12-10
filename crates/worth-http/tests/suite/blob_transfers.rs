//! Uploads resume at their offset and belong to the principal that began
//! them; an aborted upload leaves no staging lease. Downloads check that
//! the row and field are disclosed before reading any range, so a field
//! the reader may not see answers exactly as an absent row.

use http::{Method, StatusCode};
use worth_http::{entity_hex, PqTlsPolicy};

use super::fixture::{absent_ticket, ledger_hook, router, world};
use super::wire::{serve, Client, Reply};

const ALICE: (&str, &str) = ("authorization", "Bearer alice-token");
const PAGE: &[u8] = b"0123456789abcdefghij";

/// Uploads `PAGE` in two chunks and commits it; the filed ticket's id.
async fn upload_page(client: &mut Client) -> String {
    let begun = client
        .send(Method::POST, "/scans", &[ALICE], &PAGE[..8])
        .await;
    assert_eq!(begun.status, StatusCode::CREATED, "{}", begun.text());
    assert_eq!(begun.header("upload-offset"), Some("8"));
    let lease = begun.header("location").unwrap().to_owned();

    let misplaced = client
        .send(
            Method::PATCH,
            &lease,
            &[ALICE, ("upload-offset", "3")],
            &PAGE[8..],
        )
        .await;
    assert_eq!(misplaced.status, StatusCode::CONFLICT);
    assert_eq!(
        misplaced.header("upload-offset"),
        Some("8"),
        "a conflict reports the true offset"
    );

    let resumed = client
        .send(
            Method::PATCH,
            &lease,
            &[ALICE, ("upload-offset", "8")],
            &PAGE[8..],
        )
        .await;
    assert_eq!(resumed.status, StatusCode::NO_CONTENT, "{}", resumed.text());
    assert_eq!(resumed.header("upload-offset"), Some("20"));

    let committed = client
        .send(Method::POST, &format!("{lease}/commit"), &[ALICE], b"")
        .await;
    assert_eq!(committed.status, StatusCode::OK, "{}", committed.text());
    committed.text().split('"').nth(3).unwrap().to_owned()
}

async fn scan(client: &mut Client, id: &str, headers: &[(&str, &str)]) -> Reply {
    client
        .send(Method::GET, &format!("/tickets/{id}/scan"), headers, b"")
        .await
}

#[tokio::test]
async fn a_resumed_upload_downloads_whole_and_by_range() {
    let world = world();
    let served = serve(&world, router(ledger_hook()), PqTlsPolicy::default()).await;
    let mut client = served.connect(None).await;
    let id = upload_page(&mut client).await;

    let whole = scan(&mut client, &id, &[ALICE]).await;
    assert_eq!((whole.status, &whole.body[..]), (StatusCode::OK, PAGE));
    assert_eq!(whole.header("accept-ranges"), Some("bytes"));
    let part = scan(&mut client, &id, &[ALICE, ("range", "bytes=2-5")]).await;
    assert_eq!(
        (part.status, &part.body[..]),
        (StatusCode::PARTIAL_CONTENT, &b"2345"[..])
    );
    assert_eq!(part.header("content-range"), Some("bytes 2-5/20"));
    let tail = scan(&mut client, &id, &[ALICE, ("range", "bytes=-3")]).await;
    assert_eq!(&tail.body[..], b"hij");
    let beyond = scan(&mut client, &id, &[ALICE, ("range", "bytes=40-50")]).await;
    assert_eq!(beyond.status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(beyond.header("content-range"), Some("bytes */20"));
}

#[tokio::test]
async fn an_undisclosed_field_is_refused_before_its_range_as_if_absent() {
    let world = world();
    let served = serve(&world, router(ledger_hook()), PqTlsPolicy::default()).await;
    let mut client = served.connect(None).await;
    let id = upload_page(&mut client).await;
    let absent = entity_hex(absent_ticket(&world));

    // The viewer reads the row but not its sensitive scan; the stranger
    // reads neither. Each answer, with or without a range, is the absent one.
    for token in ["Bearer viewer-token", "Bearer stranger-token"] {
        for range in [None, Some("bytes=40-50"), Some("bytes=0-1")] {
            let mut headers = vec![("authorization", token)];
            headers.extend(range.map(|r| ("range", r)));
            let hidden = scan(&mut client, &id, &headers).await;
            let missing = scan(&mut client, &absent, &headers).await;
            assert_eq!(hidden.status, StatusCode::NOT_FOUND, "{token} {range:?}");
            assert_eq!(
                (&hidden.body, hidden.header("content-range")),
                (&missing.body, None)
            );
            assert_eq!(missing.status, StatusCode::NOT_FOUND);
        }
    }
}

#[tokio::test]
async fn an_upload_resumes_only_for_its_principal_and_abort_releases_its_lease() {
    let world = world();
    let served = serve(&world, router(ledger_hook()), PqTlsPolicy::default()).await;
    let mut client = served.connect(None).await;
    let begun = client
        .send(Method::POST, "/scans", &[ALICE], b"draft")
        .await;
    let lease = begun.header("location").unwrap().to_owned();
    assert_eq!(world.home.census().unwrap().blob_staging_leases, 1);

    let bob = [
        ("authorization", "Bearer bob-token"),
        ("upload-offset", "5"),
    ];
    assert_eq!(
        client.send(Method::PATCH, &lease, &bob, b"!").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        client
            .send(Method::DELETE, &lease, &bob[..1], b"")
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    assert_eq!(
        client
            .send(Method::DELETE, &lease, &[ALICE], b"")
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(world.home.census().unwrap().blob_staging_leases, 0);
    assert_eq!(served.handle.gate().snapshot().leases, 0);
    let gone = client
        .send(Method::POST, &format!("{lease}/commit"), &[ALICE], b"")
        .await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
}
