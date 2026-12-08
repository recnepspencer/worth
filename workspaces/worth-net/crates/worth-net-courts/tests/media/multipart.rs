use std::time::Duration;

use http::StatusCode;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpSocket,
};
use worth_http::facade::MultipartPartLimits;

use crate::{
    media::{connect, content_type, listen, settled},
    wire::{request, Protocol},
    world::media,
};

pub(super) const START_FILE: &[u8] = b"--worth-court\r\nContent-Disposition: form-data; name=\"asset\"; filename=\"example.bin\"\r\n\r\n";
pub(super) const START_COMMAND: &[u8] = b"\r\n--worth-court\r\nContent-Disposition: form-data; name=\"command\"\r\nContent-Type: application/json\r\n\r\n";
pub(super) const END: &[u8] = b"\r\n--worth-court--\r\n";

fn form(bytes: &[u8], refuse: bool) -> Vec<u8> {
    let mut body = START_FILE.to_vec();
    body.extend_from_slice(bytes);
    body.extend_from_slice(START_COMMAND);
    body.extend_from_slice(command(refuse).as_bytes());
    body.extend_from_slice(END);
    body
}

pub(super) fn command(refuse: bool) -> String {
    format!(r#"{{"document":1,"revision":41,"refuse":{refuse}}}"#)
}

#[tokio::test]
async fn files_and_command_commit_once_and_limits_refuse_before_publication() {
    let server = media::server(
        media::open(None),
        MultipartPartLimits {
            max_file_bytes: 32,
            max_total_file_bytes: 32,
            ..Default::default()
        },
    );
    let listener = listen(&server).await;
    let mut client = connect(&listener, Protocol::H1).await;
    let mut too_large = request("POST", "/assets", Some("writer"), form(&[b'x'; 33], false));
    content_type(&mut too_large);
    assert_eq!(
        client.send(too_large).await.unwrap().code,
        StatusCode::PAYLOAD_TOO_LARGE
    );
    let bytes = b"line one\r\n--worth-court--fake";
    let mut accepted = request("POST", "/assets", Some("writer"), form(bytes, false));
    content_type(&mut accepted);
    assert_eq!(
        client.send(accepted).await.unwrap().code,
        StatusCode::CREATED
    );
    let asset = client
        .send(request("GET", "/assets/1", Some("writer"), ""))
        .await
        .unwrap();
    assert_eq!(&asset.body[..], bytes);
    let document = client
        .send(request("GET", "/documents/1", Some("writer"), ""))
        .await
        .unwrap();
    assert_eq!(&document.body[..], br#"[{"revision":41}]"#);
}

#[tokio::test]
async fn refusal_and_broken_body_release_unattached_completed_parts() {
    let directory = tempfile::tempdir().unwrap();
    let home = media::open(Some(directory.path()));
    let store = home.storage().media_counter_observer().unwrap();
    let owner = media::owner(&home);
    let server = media::server(home, Default::default());
    let listener = listen(&server).await;
    let mut client = connect(&listener, Protocol::H1).await;
    let first = b"completed before the refused action";
    let mut rejected = request("POST", "/assets", Some("writer"), form(first, true));
    content_type(&mut rejected);
    let response = client.send(rejected).await.unwrap();
    assert_eq!(response.code, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        client
            .send(request("GET", "/assets/1", Some("writer"), ""))
            .await
            .unwrap()
            .code,
        StatusCode::NOT_FOUND
    );
    let unchanged = client
        .send(request("GET", "/documents/1", Some("writer"), ""))
        .await
        .unwrap();
    assert_eq!(&unchanged.body[..], br#"[{"revision":0}]"#);
    settled(&server).await;
    assert_eq!(reclaimed(&owner), first.len() as u64);

    for reset in [false, true] {
        let peer = TcpSocket::new_v4().unwrap();
        if reset {
            #[expect(
                deprecated,
                reason = "zero linger sends the TCP reset without waiting on drop"
            )]
            peer.set_linger(Some(Duration::ZERO)).unwrap();
        }
        let mut socket = peer.connect(listener.local_addr()).await.unwrap();
        send_headers(&mut socket, "worth-court").await;
        let mut interim = [0; b"HTTP/1.1 100 Continue\r\n\r\n".len()];
        socket.read_exact(&mut interim).await.unwrap();
        assert_eq!(&interim, b"HTTP/1.1 100 Continue\r\n\r\n");
        let flushes = store.snapshot().full_syncs();
        let completed = if reset {
            &b"staged before reset"[..]
        } else {
            &b"staged before FIN"[..]
        };
        socket.write_all(START_FILE).await.unwrap();
        socket.write_all(completed).await.unwrap();
        socket.write_all(b"\r\n").await.unwrap();
        socket.write_all(START_FILE).await.unwrap();
        socket.write_all(b"partially received file").await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), async {
            while store.snapshot().full_syncs() == flushes {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        if !reset {
            socket.shutdown().await.unwrap();
        }
        drop(socket);
        settled(&server).await;
        assert_eq!(reclaimed(&owner), completed.len() as u64);
        assert_eq!(reclaimed(&owner), 0);
    }

    drop(client);
    drop(owner);
    server
        .handle()
        .graceful_shutdown(Duration::from_secs(10))
        .await
        .unwrap();
}

#[tokio::test]
async fn invalid_boundary_is_refused_without_polling_the_body() {
    for (home, boundary, status) in [
        (media::open(None), "illegal!", b"HTTP/1.1 400"),
        (
            crate::world::home(None, false),
            "worth-court",
            b"HTTP/1.1 404",
        ),
    ] {
        let server = media::server(home, Default::default());
        let listener = listen(&server).await;
        let mut socket = tokio::net::TcpStream::connect(listener.local_addr())
            .await
            .unwrap();
        send_headers(&mut socket, boundary).await;
        let mut first = [0; 12];
        socket.read_exact(&mut first).await.unwrap();
        assert_eq!(&first, status);
    }
}

async fn send_headers(socket: &mut tokio::net::TcpStream, boundary: &str) {
    socket.write_all(format!("POST /assets HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer writer\r\nContent-Type: multipart/form-data; boundary=\"{boundary}\"\r\nContent-Length: 500000\r\nExpect: 100-continue\r\n\r\n").as_bytes()).await.unwrap();
}

fn reclaimed(
    owner: &worth_query_host::facade::WorthQueryOwnedSession<
        crate::world::DocumentSchema,
        crate::world::Documents,
    >,
) -> u64 {
    owner
        .with_session(|session| {
            session
                .blobs()
                .reclaim_unreferenced(4096)
                .unwrap()
                .reclaimed_bytes
        })
        .unwrap()
}
