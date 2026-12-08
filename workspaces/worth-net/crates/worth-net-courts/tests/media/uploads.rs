use std::time::Duration;

use bytes::Bytes;
use http::{header, Request, StatusCode};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{
    media::{connect, listen, settled},
    wire::{request, Body, Protocol},
    world::media::{self, ChangeAsset},
};

const PATCH_BYTES: usize = 4 << 20;

#[tokio::test]
async fn durable_append_survives_disconnect_and_cold_home_reopen() {
    let directory = tempfile::tempdir().unwrap();
    let open = || media::server(media::open(Some(directory.path())), Default::default());
    let server = open();
    let listener = listen(&server).await;
    let mut client = connect(&listener, Protocol::H1).await;
    let mut req = request("POST", "/uploads", Some("writer"), "");
    req.headers_mut().insert(
        "upload-length",
        (2 * PATCH_BYTES).to_string().parse().unwrap(),
    );
    let created = client.send(req).await.unwrap();
    assert_eq!(created.code, StatusCode::CREATED);
    let id = created.headers[header::LOCATION].to_str().unwrap();
    let token = created.headers["upload-token"].to_str().unwrap();
    let first = client
        .send(patch(id, token, 0, Bytes::from(vec![b'a'; PATCH_BYTES])))
        .await
        .unwrap();
    assert_eq!(first.code, StatusCode::NO_CONTENT);
    assert_eq!(first.headers["upload-offset"], PATCH_BYTES.to_string());
    drop(client);

    let mut interrupted = tokio::net::TcpStream::connect(listener.local_addr())
        .await
        .unwrap();
    interrupted.write_all(format!("PATCH {id} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer writer\r\nUpload-Token: {token}\r\nUpload-Offset: {PATCH_BYTES}\r\nContent-Length: {PATCH_BYTES}\r\nExpect: 100-continue\r\n\r\n").as_bytes()).await.unwrap();
    let mut interim = [0; b"HTTP/1.1 100 Continue\r\n\r\n".len()];
    interrupted.read_exact(&mut interim).await.unwrap();
    assert_eq!(&interim, b"HTTP/1.1 100 Continue\r\n\r\n");
    interrupted.write_all(&[b'x'; 4096]).await.unwrap();
    interrupted.shutdown().await.unwrap();
    drop(interrupted);
    settled(&server).await;

    server
        .handle()
        .graceful_shutdown(Duration::from_secs(10))
        .await
        .unwrap();
    drop(listener);

    let reopened = open();
    let listener = listen(&reopened).await;
    let mut client = connect(&listener, Protocol::H1).await;
    let finish = format!("{id}/finish");
    for (method, path) in [
        ("HEAD", id),
        ("PATCH", id),
        ("DELETE", id),
        ("POST", finish.as_str()),
    ] {
        let mut foreign = authorized(method, path, "visitor", token, "");
        foreign
            .headers_mut()
            .insert("upload-offset", PATCH_BYTES.to_string().parse().unwrap());
        assert_eq!(
            client.send(foreign).await.unwrap().code,
            StatusCode::NOT_FOUND
        );
    }

    let head = client
        .send(authorized("HEAD", id, "writer", token, ""))
        .await
        .unwrap();
    assert_eq!(head.code, StatusCode::OK);
    assert_eq!(head.headers["upload-offset"], "4194304");
    let conflict = client
        .send(patch(id, token, 0, Bytes::from_static(b"no")))
        .await
        .unwrap();
    assert_eq!(conflict.code, StatusCode::CONFLICT);
    assert_eq!(conflict.headers["upload-offset"], "4194304");
    let second = client
        .send(patch(
            id,
            token,
            PATCH_BYTES,
            Bytes::from(vec![b'b'; PATCH_BYTES]),
        ))
        .await
        .unwrap();
    assert_eq!(second.code, StatusCode::NO_CONTENT);
    assert_eq!(second.headers["upload-offset"], "8388608");

    let response = client
        .send(authorized("POST", &finish, "writer", token, ""))
        .await
        .unwrap();
    assert_eq!(response.code, StatusCode::OK);
    let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    let staging = serde_json::from_value(body["staged_blob_id"].clone()).unwrap();
    let action = ChangeAsset {
        document: 1,
        revision: 8,
        staging: Some(staging),
        refuse: false,
    };
    let attached = client
        .send(request(
            "POST",
            "/attach",
            Some("writer"),
            serde_json::to_vec(&action).unwrap(),
        ))
        .await
        .unwrap();
    assert_eq!(attached.code, StatusCode::CREATED);
    let received = client
        .send(request("GET", "/assets/1", Some("writer"), ""))
        .await
        .unwrap();
    assert_eq!(
        received.headers[header::ETAG],
        "\"3507837af12a45840a31abfc8b5e56aa7ba306911741e2e01585b30ffe3cb16a\""
    );
    assert_eq!(received.body.len(), 2 * PATCH_BYTES);
    assert!(received.body[..PATCH_BYTES]
        .iter()
        .all(|&byte| byte == b'a'));
    assert!(received.body[PATCH_BYTES..]
        .iter()
        .all(|&byte| byte == b'b'));
    assert_eq!(
        client
            .send(authorized("HEAD", id, "writer", token, ""))
            .await
            .unwrap()
            .code,
        StatusCode::NOT_FOUND
    );
    settled(&reopened).await;
}

fn patch(id: &str, token: &str, offset: usize, bytes: Bytes) -> Request<Body> {
    let mut req = authorized("PATCH", id, "writer", token, bytes);
    req.headers_mut()
        .insert("upload-offset", offset.to_string().parse().unwrap());
    req
}

fn authorized(
    method: &str,
    id: &str,
    principal: &str,
    token: &str,
    body: impl Into<Bytes>,
) -> Request<Body> {
    let mut req = request(method, id, Some(principal), body);
    req.headers_mut()
        .insert("upload-token", token.parse().unwrap());
    req
}
