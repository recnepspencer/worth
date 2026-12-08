use std::{
    convert::Infallible,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};

use bytes::Bytes;
use http::{header, HeaderValue, StatusCode};
use http_body::{Body as HttpBody, Frame, SizeHint};
use http_body_util::BodyExt;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use worth_http::facade::{
    AsyncHttpAuthenticator, HttpAuthFuture, HttpAuthParts, HttpAuthentication, HttpAuthenticator,
    HttpDisclosurePosture, HttpLimits, HttpRouteBuildError, JsonBodyExtractor, PathExtractor,
    WorthHttpRouter,
};
use worth_query_host::facade::{
    admission::authenticated_principal::{
        WorthQueryAuthenticationAudience, WorthQueryAuthenticationMethod, WorthQueryRequestScope,
    },
    WorthQueryHomeCloseOptions,
};

use super::{
    wire::{request, Client, Protocol, FRAGMENTATION_SEEDS, PEER, PROTOCOLS},
    world,
};

#[tokio::test]
async fn paired_worlds_conceal_existence_across_transport_fragmentations() {
    let absent = world::memory();
    let hidden = world::config(
        world::home(None, true),
        HttpLimits::default(),
        JsonBodyExtractor,
    )
    .build()
    .unwrap();

    let reveal = world::config(
        world::home(None, true),
        HttpLimits::default(),
        JsonBodyExtractor,
    )
    .with_disclosure(HttpDisclosurePosture::RevealDenials)
    .build()
    .unwrap();
    for protocol in PROTOCOLS {
        let (mut client, _) = Client::duplex(&reveal, protocol, 0).await;
        let existing = client
            .send(request("GET", "/documents/2", Some("writer"), ""))
            .await
            .unwrap();
        assert_eq!(existing.code, StatusCode::OK, "{existing:?}");
        let denied = client
            .send(request("GET", "/restricted/2", Some("visitor"), ""))
            .await
            .unwrap();
        assert_eq!(denied.code, StatusCode::FORBIDDEN, "{denied:?}");
    }

    let mut reference = None;
    for seed in 0..FRAGMENTATION_SEEDS {
        for protocol in PROTOCOLS {
            for server in [&absent, &hidden] {
                let (mut client, _) = Client::duplex(server, protocol, seed).await;
                let response = client
                    .send(request("GET", "/restricted/2", Some("visitor"), ""))
                    .await
                    .unwrap();
                assert_eq!(
                    response.code,
                    StatusCode::NOT_FOUND,
                    "{seed} {protocol:?} {response:?}"
                );
                assert_eq!(
                    response.headers[header::CONTENT_TYPE],
                    "application/problem+json"
                );
                if let Some(expected) = &reference {
                    assert_eq!(&response, expected, "{seed} {protocol:?}");
                } else {
                    reference = Some(response);
                }
            }
        }
    }

    for server in [&absent, &hidden, &reveal] {
        let handle = server.handle();
        handle
            .graceful_shutdown(Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(handle.in_flight(), 0);
    }
}

#[test]
fn equivalent_templates_for_one_method_are_duplicate_routes() {
    let routes = WorthHttpRouter::<world::DocumentSchema, world::Documents>::builder()
        .route_query::<world::ReadDocument, _>(
            http::Method::GET,
            "/documents/{document}",
            worth_http::facade::PathExtractor,
        )
        .route_query::<world::ReadDocument, _>(
            http::Method::GET,
            "/documents/{name}",
            worth_http::facade::PathExtractor,
        );
    assert!(matches!(
        routes.build(),
        Err(HttpRouteBuildError::DuplicateRoute)
    ));
}

#[tokio::test]
async fn keyed_action_replays_and_validates_expected_head_on_both_protocols() {
    for protocol in PROTOCOLS {
        let directory = tempfile::tempdir().unwrap();
        let server = world::config(
            world::home(Some(directory.path()), false),
            HttpLimits::default(),
            JsonBodyExtractor,
        )
        .build()
        .unwrap();
        let (mut client, _) = Client::duplex(&server, protocol, 73).await;
        let first = client.send(write(1, 11, None)).await.unwrap();
        assert_eq!(first.code, StatusCode::CREATED, "{first:?}");
        let tag = first.headers[header::ETAG].clone();
        let replay = client.send(write(1, 11, None)).await.unwrap();
        assert_eq!(replay.code, StatusCode::OK, "{replay:?}");
        assert_eq!(replay.headers["x-worth-idempotency-replayed"], "true");
        assert_eq!(replay.headers[header::ETAG], tag);
        assert_eq!(
            client.send(write(1, 12, None)).await.unwrap().code,
            StatusCode::CONFLICT
        );
        assert_eq!(
            client.send(write(2, 12, Some(&tag))).await.unwrap().code,
            StatusCode::CREATED
        );
        assert_eq!(
            client.send(write(3, 13, Some(&tag))).await.unwrap().code,
            StatusCode::PRECONDITION_FAILED
        );

        let read = client
            .send(request(
                "GET",
                "/rpc/read-document?document=1",
                Some("writer"),
                "",
            ))
            .await
            .unwrap();
        assert_eq!(read.code, StatusCode::OK, "{read:?}");
        assert_eq!(&read.body[..], br#"[{"revision":12}]"#);
        let mut historical = request("GET", "/documents/1", Some("writer"), "");
        historical
            .headers_mut()
            .insert("x-worth-as-of", first.headers["x-worth-commit"].clone());
        let historical = client.send(historical).await.unwrap();
        assert_eq!(historical.code, StatusCode::OK, "{historical:?}");
        assert_eq!(&historical.body[..], br#"[{"revision":11}]"#);
        drop(client);
        server
            .handle()
            .graceful_shutdown(Duration::from_secs(10))
            .await
            .unwrap();
    }
}

pub(super) fn write(
    key: u64,
    revision: u64,
    head: Option<&HeaderValue>,
) -> http::Request<super::wire::Body> {
    let mut req = request(
        "POST",
        "/documents",
        Some("writer"),
        format!(r#"{{"document":1,"revision":{revision}}}"#),
    );
    req.headers_mut()
        .insert("idempotency-key", HeaderValue::from(key));
    if let Some(head) = head {
        req.headers_mut().insert(header::IF_MATCH, head.clone());
    }
    req
}

#[tokio::test]
async fn refusal_precedes_body_on_h1_and_h2() {
    let limits = HttpLimits {
        max_json_body_bytes: 64,
        ..HttpLimits::default()
    };
    let server = world::config(world::home(None, false), limits, JsonBodyExtractor)
        .build()
        .unwrap();
    assert_refusal_precedes_body(&server).await;
    server
        .handle()
        .graceful_shutdown(Duration::from_secs(5))
        .await
        .unwrap();
}

#[tokio::test]
async fn async_authentication_precedes_body_and_shared_shutdown_returns_home_custody() {
    let home = Arc::new(world::home(None, false));
    let router = WorthHttpRouter::builder()
        .route_action::<world::ChangeDocument, _>(
            http::Method::POST,
            "/documents",
            JsonBodyExtractor,
        )
        .route_query::<world::ReadDocument, _>(
            http::Method::GET,
            "/documents/{document}",
            PathExtractor,
        )
        .build()
        .unwrap();
    let server = world::Server::builder_shared(home.clone(), router)
        .with_limits(HttpLimits {
            max_json_body_bytes: 64,
            ..HttpLimits::default()
        })
        .with_authentication(HttpAuthentication::new_async(
            YieldingVerifier,
            WorthQueryAuthenticationAudience::of(world::Audience),
            WorthQueryAuthenticationMethod::of(world::MethodIdentity),
        ))
        .build()
        .unwrap();

    assert_refusal_precedes_body(&server).await;
    let (mut client, _) = Client::duplex(&server, Protocol::H1, 5).await;
    let response = client
        .send(request("GET", "/documents/1", Some("writer"), ""))
        .await
        .unwrap();
    assert_eq!(response.code, StatusCode::OK);
    let listener = tokio::net::TcpListener::bind((PEER.ip(), 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    let active = server.listen_on(listener).unwrap();
    assert_eq!(active.local_addr(), address);

    server
        .handle()
        .graceful_shutdown(Duration::from_secs(5))
        .await
        .unwrap();
    active.wait().await.unwrap();
    let home = Arc::into_inner(home).expect("shutdown released its share of the Home");
    let session = home
        .local_session(world::local_principal(), home.clock())
        .unwrap();
    assert_eq!(
        session
            .query(world::ReadDocument { document: 1 })
            .unwrap()
            .len(),
        1
    );
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();
}

struct YieldingVerifier;

impl AsyncHttpAuthenticator<world::DocumentSchema> for YieldingVerifier {
    fn configuration_identity(&self) -> &str {
        "worth.court.http.async-token.v1"
    }

    fn authenticate<'a>(
        &'a self,
        parts: HttpAuthParts<'a>,
        _: &'a WorthQueryRequestScope,
    ) -> HttpAuthFuture<'a> {
        Box::pin(async move {
            tokio::task::yield_now().await;
            world::TokenVerifier.authenticate(parts)
        })
    }
}

async fn assert_refusal_precedes_body(server: &world::Server) {
    for (declared, token, expected) in [
        (64, "invalid", StatusCode::UNAUTHORIZED),
        (65, "writer", StatusCode::PAYLOAD_TOO_LARGE),
    ] {
        let (mut client, wire) = tokio::io::duplex(512);
        let service = server.clone();
        tokio::spawn(async move {
            let _outcome = service.serve_io(wire, PEER).await;
        });
        client.write_all(format!(
            "POST /documents HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nContent-Length: {declared}\r\nExpect: 100-continue\r\n\r\n"
        ).as_bytes()).await.unwrap();
        let mut head = Vec::new();
        tokio::time::timeout(Duration::from_secs(3), async {
            while !head.ends_with(b"\r\n\r\n") {
                head.push(client.read_u8().await.unwrap());
            }
        })
        .await
        .expect("H1 sends a final response before asking for the body");
        assert!(
            head.starts_with(format!("HTTP/1.1 {} ", expected.as_u16()).as_bytes()),
            "{head:?}"
        );

        let (mut client, capture) = Client::duplex(server, Protocol::H2, 5).await;
        let (parts, _) = request("POST", "/documents", Some(token), "").into_parts();
        let mut request = http::Request::from_parts(parts, WithheldBody(declared).boxed());
        request
            .headers_mut()
            .insert(header::CONTENT_LENGTH, HeaderValue::from(declared));
        let response = tokio::time::timeout(Duration::from_secs(3), client.send(request))
            .await
            .expect("H2 sends a final response without any DATA")
            .unwrap();
        assert_eq!(response.code, expected, "{response:?}");
        assert!(!capture.client_frame(0), "client sent no DATA frames");
        assert_eq!(server.handle().in_flight(), 0);
        assert_eq!(server.handle().opened_sessions(), 0);
    }
}

struct WithheldBody(u64);
impl HttpBody for WithheldBody {
    type Data = Bytes;
    type Error = Infallible;
    fn poll_frame(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        Poll::Pending
    }
    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.0)
    }
}
