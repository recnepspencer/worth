use http::{header, StatusCode};
use http_body_util::BodyExt;
use worth_query_host::facade::blobs::BlobPutOptions;

use crate::{
    media::{connect, listen, settled},
    wire::{request, Protocol, PROTOCOLS},
    world::media::{self, ChangeAsset},
};

#[tokio::test]
async fn validators_and_ranges_follow_the_authorized_representation() {
    let home = media::open(None);
    let owner = media::owner(&home);
    let server = media::server(home, Default::default());
    let listener = listen(&server).await;
    upload(&owner, b"0123456789");
    for protocol in PROTOCOLS {
        let mut client = connect(&listener, protocol).await;
        let full = client
            .send(request("GET", "/assets/1", Some("writer"), ""))
            .await
            .unwrap();
        assert_eq!(full.code, StatusCode::OK);
        assert_eq!(&full.body[..], b"0123456789");
        let etag = &full.headers[header::ETAG];

        for (range, body, content_range) in [
            ("bytes=2-4", &b"234"[..], "bytes 2-4/10"),
            ("bytes=7-", &b"789"[..], "bytes 7-9/10"),
            ("bytes=-3", &b"789"[..], "bytes 7-9/10"),
            ("bytes=8-100", &b"89"[..], "bytes 8-9/10"),
        ] {
            let mut req = request("GET", "/assets/1", Some("writer"), "");
            req.headers_mut()
                .insert(header::RANGE, range.parse().unwrap());
            req.headers_mut().insert(header::IF_RANGE, etag.clone());
            let partial = client.send(req).await.unwrap();
            assert_eq!(partial.code, StatusCode::PARTIAL_CONTENT);
            assert_eq!(&partial.body[..], body);
            assert_eq!(partial.headers[header::CONTENT_RANGE], content_range);
            assert_eq!(partial.headers[header::ACCEPT_RANGES], "bytes");
            assert_eq!(
                partial.headers[header::CONTENT_TYPE],
                "application/octet-stream"
            );
            assert_eq!(&partial.headers[header::ETAG], etag);
        }

        let mut req = request("GET", "/assets/1", Some("writer"), "");
        req.headers_mut()
            .insert(header::RANGE, "bytes=10-".parse().unwrap());
        let unsatisfiable = client.send(req).await.unwrap();
        assert_eq!(unsatisfiable.code, StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(unsatisfiable.headers[header::CONTENT_RANGE], "bytes */10");
        assert!(unsatisfiable.body.is_empty());

        let mut req = request("GET", "/assets/1", Some("writer"), "");
        req.headers_mut()
            .insert(header::RANGE, "bytes=10-".parse().unwrap());
        req.headers_mut().insert(
            header::IF_NONE_MATCH,
            format!("\"other,tag\", W/{}", etag.to_str().unwrap())
                .parse()
                .unwrap(),
        );
        let cached = client.send(req).await.unwrap();
        assert_eq!(cached.code, StatusCode::NOT_MODIFIED);
        assert_eq!(&cached.headers[header::ETAG], etag);
        assert!(!cached.headers.contains_key(header::CONTENT_RANGE));
        assert!(cached.body.is_empty());

        let mut req = request("GET", "/assets/1", Some("writer"), "");
        req.headers_mut()
            .insert(header::RANGE, "bytes=10-".parse().unwrap());
        req.headers_mut().insert(
            header::IF_RANGE,
            format!("W/{}", etag.to_str().unwrap()).parse().unwrap(),
        );
        assert_eq!(client.send(req).await.unwrap(), full);
    }
}

#[tokio::test]
async fn concealed_field_requests_are_identical_and_open_no_store_reader() {
    for protocol in PROTOCOLS {
        let mut replies = Vec::new();
        for with_asset in [false, true] {
            let path = tempfile::tempdir().unwrap();
            let home = media::open(Some(path.path()));
            let opens = home.storage().blob_reader_open_observer();
            let owner = media::owner(&home);
            if with_asset {
                upload(&owner, b"concealed bytes");
            }
            let server = media::server(home, Default::default());
            let listener = listen(&server).await;
            let mut client = connect(&listener, protocol).await;
            let mut req = request("GET", "/assets/1", Some("visitor"), "");
            req.headers_mut()
                .insert(header::RANGE, "bytes=900-".parse().unwrap());
            req.headers_mut()
                .insert(header::IF_NONE_MATCH, "*".parse().unwrap());
            let response = client.send(req).await.unwrap();
            assert_eq!(response.code, StatusCode::NOT_FOUND);
            assert_eq!(opens(), 0);
            replies.push(response);
            drop(owner);
            drop(client);
            server
                .handle()
                .graceful_shutdown(std::time::Duration::from_secs(10))
                .await
                .unwrap();
        }
        assert_eq!(replies[0], replies[1]);
    }
}

#[tokio::test]
async fn a_stalled_partial_read_holds_the_deleted_bytes_until_delivery_ends() {
    let path = tempfile::tempdir().unwrap();
    let home = media::open(Some(path.path()));
    let owner = media::owner(&home);
    let length = 3 * 1024 * 1024;
    let bytes: Vec<_> = (0..length)
        .map(|offset| ((offset ^ (offset >> 17)) % 251) as u8)
        .collect();
    upload(&owner, &bytes);
    let server = media::server(home, Default::default());
    let listener = listen(&server).await;
    let mut client = connect(&listener, Protocol::H2).await;
    let mut req = request("GET", "/assets/1", Some("writer"), "");
    req.headers_mut()
        .insert(header::RANGE, "bytes=17-".parse().unwrap());
    let response = client.exchange(req).await.unwrap();
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    let mut body = response.into_body();
    let first = body.frame().await.unwrap().unwrap().into_data().unwrap();
    assert_eq!(&first[..], &bytes[17..17 + first.len()]);
    assert_eq!(server.handle().in_flight(), 1);
    owner
        .with_session(|session| {
            session
                .run(ChangeAsset {
                    document: 1,
                    revision: 2,
                    staging: None,
                    refuse: false,
                })
                .unwrap();
            assert_eq!(
                session
                    .blobs()
                    .reclaim_unreferenced(4096)
                    .unwrap()
                    .reclaimed_bytes,
                0
            );
        })
        .unwrap();
    let remainder = body.collect().await.unwrap().to_bytes();
    assert_eq!(&remainder[..], &bytes[17 + first.len()..]);
    settled(&server).await;
    owner
        .with_session(|session| {
            assert_eq!(
                session
                    .blobs()
                    .reclaim_unreferenced(4096)
                    .unwrap()
                    .reclaimed_bytes,
                length as u64
            );
        })
        .unwrap();
}

fn upload(
    owner: &worth_query_host::facade::WorthQueryOwnedSession<
        crate::world::DocumentSchema,
        crate::world::Documents,
    >,
    bytes: &[u8],
) {
    owner
        .with_session(|session| {
            let blobs = session.blobs();
            let mut upload = blobs.begin_stage(BlobPutOptions::default()).unwrap();
            for chunk in bytes.chunks(256 * 1024) {
                upload.write_chunk(chunk).unwrap();
            }
            let staged = upload.finish().unwrap();
            let commit = session
                .run(ChangeAsset {
                    document: 1,
                    revision: 1,
                    staging: Some(staged.id().object_bytes()),
                    refuse: false,
                })
                .unwrap();
            assert_eq!(commit.receipt().attached_blobs().len(), 1);
        })
        .unwrap();
}
