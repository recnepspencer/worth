use worth_net::facade::{ProjectionSecret, ProjectionSecretRow};
use worth_query_decl::facade::application_schema::SecretInput;

use super::*;

pub(super) const TOKEN: &str = "fixture document token 7b01f9d4";

#[tokio::test]
async fn read_secret_admits_plaintext_only_for_the_authorized_certificate_principal() {
    let authority = CertificateAuthority::new();
    let home = ProjectionHome::new(1, &authority, signer(), BackpressurePolicy::CoalesceLatest);
    put_secret(&home);
    let ordinary = home
        .operator
        .try_with_session(|session| session.query(world::ReadPrivateDocument { document: 1 }))
        .unwrap();
    let expected_digest = ordinary[0].token.as_ref().unwrap().summary().digest;

    let (writer, writer_server) = home.connect(&authority, "writer", 61).await;
    let (visitor, visitor_server) = home.connect(&authority, "visitor", 61).await;
    let plaintext = snapshot(&writer).await;
    let redacted = snapshot(&visitor).await;
    assert!(plaintext
        .windows(TOKEN.len())
        .any(|bytes| bytes == TOKEN.as_bytes()));
    assert_eq!(
        redacted
            .windows(TOKEN.len())
            .filter(|bytes| *bytes == TOKEN.as_bytes())
            .count(),
        0
    );

    let authorized = disclosed_secret(&plaintext);
    let unauthorized = disclosed_secret(&redacted);
    assert!(matches!(authorized, ProjectionSecret::Plaintext(value) if value == TOKEN));
    assert!(matches!(unauthorized, ProjectionSecret::Digest(digest) if digest == expected_digest));
    close(writer, writer_server).await;
    close(visitor, visitor_server).await;
    home.shutdown().await;
}

pub(super) fn put_secret(home: &ProjectionHome) {
    home.operator
        .try_with_session(|session| {
            session.run(world::SetDocumentSecret {
                document: 1,
                token: SecretInput::new(TOKEN.to_owned()).unwrap(),
            })
        })
        .unwrap();
}

async fn snapshot(client: &WorthNetClient) -> Bytes {
    let payload = serde_json::to_vec(&serde_json::json!({
        "query": {"document": 1},
        "freshness": "fresh_snapshot",
        "challenge": vec![17_u8; 32],
    }))
    .unwrap();
    let mut stream = client
        .open_rpc(SECRET_PATH.parse().unwrap(), &payload, deadline())
        .await
        .unwrap();
    next(&mut stream).await
}

fn disclosed_secret(bytes: &[u8]) -> ProjectionSecret<String> {
    let frame: ProjectionFrame<ProjectionSecretRow<u64, String>> =
        serde_json::from_slice(bytes).unwrap();
    let ProjectionFrame::Snapshot { mut rows, .. } = frame else {
        panic!("secret projection must include a snapshot")
    };
    let row = rows.remove("1").unwrap();
    assert_eq!(row.public, 1);
    row.secret
}
