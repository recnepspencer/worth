use std::{
    collections::BTreeSet,
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};

use http::{header, StatusCode};
use serde_json::json;
use tokio::sync::{mpsc, Notify};
use worth_http::facade::{
    AsyncHttpAuthenticator, HttpAuthFuture, HttpAuthParts, HttpAuthentication, HttpDrainError,
    HttpExtract, HttpInput, HttpLimits, HttpServerError, JsonBodyExtractor, PathExtractor,
    ProblemDetails, WorthHttpRouter,
};
use worth_query_host::facade::admission::authenticated_principal::{
    WorthQueryAuthenticationAudience, WorthQueryAuthenticationMethod, WorthQueryRequestScope,
};

use super::{
    protocol::write,
    wire::{request, Client, Protocol, PEER, PROTOCOLS},
    world::{self, ChangeDocument},
};

const WAIT: Duration = Duration::from_secs(10);

#[tokio::test]
async fn forced_h2_drain_releases_a_pending_async_verifier() {
    let entered = Arc::new(Notify::new());
    let router = WorthHttpRouter::builder()
        .route_query::<world::ReadDocument, _>(
            http::Method::GET,
            "/documents/{document}",
            PathExtractor,
        )
        .build()
        .unwrap();
    let server = world::Server::builder(world::home(None, false), router)
        .with_authentication(HttpAuthentication::new_async(
            PendingVerifier(entered.clone()),
            WorthQueryAuthenticationAudience::of(world::Audience),
            WorthQueryAuthenticationMethod::of(world::MethodIdentity),
        ))
        .build()
        .unwrap();
    let handle = server.handle();
    let (mut client, _) = Client::duplex(&server, Protocol::H2, 41).await;
    let exchange = tokio::spawn(async move {
        client
            .send(request("GET", "/documents/1", Some("writer"), ""))
            .await
    });
    tokio::time::timeout(WAIT, entered.notified())
        .await
        .unwrap();
    assert_eq!(handle.in_flight(), 1);
    assert!(matches!(
        handle.graceful_shutdown(Duration::ZERO).await,
        Err(HttpDrainError::GraceElapsed(_)),
    ));
    let drained = handle
        .graceful_shutdown(Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(drained.in_flight, 0);
    assert_eq!(handle.opened_sessions(), 0);
    let _ = tokio::time::timeout(WAIT, exchange).await.unwrap().unwrap();
}

struct PendingVerifier(Arc<Notify>);

impl AsyncHttpAuthenticator<world::DocumentSchema> for PendingVerifier {
    fn configuration_identity(&self) -> &str {
        "worth.court.http.pending-token.v1"
    }

    fn authenticate<'a>(
        &'a self,
        _: HttpAuthParts<'a>,
        _: &'a WorthQueryRequestScope,
    ) -> HttpAuthFuture<'a> {
        self.0.notify_one();
        Box::pin(std::future::pending())
    }
}

#[tokio::test]
async fn disconnect_cancels_the_token_and_keeps_admission_until_the_worker_leaves() {
    for protocol in PROTOCOLS {
        let (pause, mut entered) = PauseWrites::new();
        let server = world::config(
            world::home(None, false),
            HttpLimits::default(),
            pause.clone(),
        )
        .build()
        .unwrap();
        let handle = server.handle();
        let (mut client, capture) = Client::duplex(&server, protocol, 13).await;
        {
            let request = client.send(write(1, 37, None));
            tokio::pin!(request);
            tokio::select! {
                result = &mut request => panic!("write must still be in flight: {result:?}"),
                started = tokio::time::timeout(WAIT, entered.recv()) => assert_eq!(started.unwrap(), Some(37)),
            }
        }
        if protocol == Protocol::H1 {
            drop(client);
        } else {
            wait_until(|| capture.client_frame(3)).await;
        }
        wait_until(|| handle.cancelled_in_flight() == 1).await;
        assert_eq!(handle.in_flight(), 1);
        pause.release(37);
        wait_until(|| handle.in_flight() == 0).await;

        let (mut check, _) = Client::duplex(&server, protocol, 13).await;
        let read = check
            .send(request("GET", "/documents/1", Some("writer"), ""))
            .await
            .unwrap();
        assert_eq!(read.code, StatusCode::OK);
        assert_eq!(&read.body[..], br#"[{"revision":0}]"#);
        drop(check);
        handle.graceful_shutdown(WAIT).await.unwrap();
    }
}

#[tokio::test]
async fn fenced_drain_settles_16_admitted_calls_and_refuses_16_late_connections() {
    let directory = tempfile::tempdir().unwrap();
    let (pause, mut entered) = PauseWrites::new();
    let limits = HttpLimits {
        max_requests: 16,
        ..HttpLimits::default()
    };
    let server = world::config(
        world::home(Some(directory.path()), false),
        limits,
        pause.clone(),
    )
    .build()
    .unwrap();
    let handle = server.handle();
    let mut pending = Vec::new();
    let mut trace = DrainTrace { states: Vec::new() };
    trace.observe("init", 0, 0, handle.is_ready());
    for id in 1..=16_u64 {
        let protocol = PROTOCOLS[id as usize % 2];
        let (mut client, capture) = Client::duplex(&server, protocol, (id * 11) as usize).await;
        let task = tokio::spawn(async move { client.send(write(id, id, None)).await.unwrap() });
        assert_eq!(
            tokio::time::timeout(WAIT, entered.recv()).await.unwrap(),
            Some(id)
        );
        assert_eq!(handle.in_flight(), id as usize);
        trace.observe("admit", id, handle.in_flight(), handle.is_ready());
        pending.push((id, protocol, capture, task));
    }

    let (mut overflow, _) = Client::duplex(&server, Protocol::H2, 7).await;
    let refused = overflow.send(write(17, 17, None)).await.unwrap();
    assert_eq!(refused.code, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(refused.headers[header::RETRY_AFTER], "1");
    assert_eq!(handle.in_flight(), 16);
    assert!(entered.try_recv().is_err());
    drop(overflow);

    let mut shutdown = Box::pin(handle.graceful_shutdown(WAIT));
    tokio::select! {
        biased;
        result = &mut shutdown => panic!("graceful shutdown returned before the writes settled: {result:?}"),
        _ = tokio::task::yield_now() => {}
    }
    assert!(!handle.is_ready());
    trace.observe("fence", 0, handle.in_flight(), handle.is_ready());

    for id in 17..=32_u64 {
        assert_post_fence_refusal(&server, PROTOCOLS[id as usize % 2], id).await;
        trace.observe("refuse", id, handle.in_flight(), handle.is_ready());
    }

    let first_h2 = pending
        .iter()
        .find(|(_, protocol, _, _)| *protocol == Protocol::H2)
        .unwrap();
    wait_until(|| first_h2.2.server_frame(7)).await;
    trace.observe("goaway", 0, handle.in_flight(), handle.is_ready());
    let mut saw_close = false;
    for (id, protocol, _, task) in pending {
        pause.release(id);
        let response = tokio::time::timeout(WAIT, task).await.unwrap().unwrap();
        assert_eq!(response.code, StatusCode::CREATED, "{response:?}");
        wait_until(|| handle.in_flight() == 16 - id as usize).await;
        trace.observe("release", id, handle.in_flight(), handle.is_ready());
        if protocol == Protocol::H1 {
            assert_eq!(response.headers[header::CONNECTION], "close");
            if !saw_close {
                trace.observe("close", 0, handle.in_flight(), handle.is_ready());
                saw_close = true;
            }
        }
    }
    let report = shutdown.await.unwrap();
    assert_eq!(report.in_flight_at_fence, 16);
    assert_eq!(report.in_flight, 0);
    assert_eq!(report.cancelled_at_deadline, 0);
    trace.write();

    let reopened = world::home(Some(directory.path()), false);
    let reader = reopened
        .local_session(world::local_principal(), reopened.clock())
        .unwrap();
    let rows = reader
        .query(super::world::ReadDocument { document: 1 })
        .unwrap();
    assert_eq!(rows[0].revision, 16);
}

async fn assert_post_fence_refusal(server: &world::Server, protocol: Protocol, id: u64) {
    let (client, wire) = tokio::io::duplex(256);
    let server = server.clone();
    let serve = tokio::spawn(async move { server.serve_io(wire, PEER).await });
    let attempt = async {
        if let Ok(mut client) = Client::handshake(client, protocol).await {
            assert!(client.send(write(id, id, None)).await.is_err());
        }
    };
    tokio::time::timeout(WAIT, attempt).await.unwrap();
    assert!(matches!(
        serve.await.unwrap(),
        Err(HttpServerError::Draining)
    ));
}

#[tokio::test]
async fn readiness_crossing_h2_goaway_receives_retryable_503() {
    let server = world::memory();
    let handle = server.handle();
    let (mut client, capture, gate) = Client::gated_h2(&server).await;
    let ready = client
        .send(request("GET", "/readyz", None, ""))
        .await
        .unwrap();
    assert_eq!(ready.code, StatusCode::OK);
    let initial_headers = capture.client_frames(1);
    gate.pause();
    let mut shutdown = Box::pin(handle.graceful_shutdown(WAIT));
    {
        let probe = client.send(request("GET", "/readyz", None, ""));
        tokio::pin!(probe);
        tokio::select! {
            result = &mut probe => panic!("probe must still be queued on the wire: {result:?}"),
            _ = wait_until(|| capture.client_frames(1) > initial_headers) => {}
        }
        tokio::select! {
            result = &mut shutdown => panic!("HTTP/2 still has an in-flight HEADERS frame: {result:?}"),
            _ = wait_until(|| capture.server_frame(7)) => {}
        }
        assert!(!handle.is_ready());
        gate.resume();
        let refused = tokio::time::timeout(WAIT, &mut probe)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(refused.code, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(refused.headers[header::RETRY_AFTER], "1");
    }
    drop(client);
    assert_eq!(shutdown.await.unwrap().in_flight, 0);
}

#[tokio::test]
async fn elapsed_grace_cancels_admitted_work_and_can_be_settled() {
    let (pause, mut entered) = PauseWrites::new();
    let server = world::config(
        world::home(None, false),
        HttpLimits::default(),
        pause.clone(),
    )
    .build()
    .unwrap();
    let (mut client, _) = Client::duplex(&server, Protocol::H2, 1).await;
    let handle = server.handle();
    let request = tokio::spawn(async move { client.send(write(8, 9, None)).await });
    assert_eq!(
        tokio::time::timeout(WAIT, entered.recv()).await.unwrap(),
        Some(9)
    );
    let Err(worth_http::facade::HttpDrainError::GraceElapsed(report)) =
        handle.graceful_shutdown(Duration::ZERO).await
    else {
        panic!("held worker must outlive zero grace")
    };
    assert_eq!(report.cancelled_at_deadline, 1);
    assert_eq!(handle.cancelled_in_flight(), 1);
    pause.release(9);
    let _result = tokio::time::timeout(WAIT, request).await.unwrap().unwrap();
    assert_eq!(handle.graceful_shutdown(WAIT).await.unwrap().in_flight, 0);
}

async fn wait_until(ready: impl Fn() -> bool) {
    tokio::time::timeout(WAIT, async {
        while !ready() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("expected wire or admission event");
}

#[derive(Clone)]
struct PauseWrites {
    entered: mpsc::UnboundedSender<u64>,
    releases: Arc<(Mutex<BTreeSet<u64>>, Condvar)>,
}

impl PauseWrites {
    fn new() -> (Self, mpsc::UnboundedReceiver<u64>) {
        let (entered, receiver) = mpsc::unbounded_channel();
        (
            Self {
                entered,
                releases: Arc::default(),
            },
            receiver,
        )
    }

    fn release(&self, revision: u64) {
        let (releases, notified) = &*self.releases;
        releases.lock().unwrap().insert(revision);
        notified.notify_all();
    }
}

impl HttpExtract<ChangeDocument> for PauseWrites {
    const READS_BODY: bool = true;

    fn extract(&self, input: HttpInput<'_>) -> Result<ChangeDocument, ProblemDetails> {
        let action: ChangeDocument = JsonBodyExtractor.extract(input)?;
        self.entered.send(action.revision).unwrap();
        let (releases, notified) = &*self.releases;
        let (_held, expired) = notified
            .wait_timeout_while(releases.lock().unwrap(), WAIT, |releases| {
                !releases.contains(&action.revision)
            })
            .unwrap();
        assert!(
            !expired.timed_out(),
            "write {} was never released",
            action.revision
        );
        Ok(action)
    }
}

struct DrainTrace {
    states: Vec<serde_json::Value>,
}

impl DrainTrace {
    fn observe(&mut self, event: &str, id: u64, in_flight: usize, ready: bool) {
        self.states.push(json!({
            "event": event,
            "id": { "#bigint": id.to_string() },
            "inFlight": { "#bigint": in_flight.to_string() },
            "ready": ready,
        }));
    }

    fn write(self) {
        if let Some(directory) = std::env::var_os("WORTH_HTTP_TRACE_DIR") {
            let directory = std::path::PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            std::fs::write(
                directory.join("http-drain.itf.json"),
                serde_json::to_vec(&json!({ "states": self.states })).unwrap(),
            )
            .unwrap();
        }
    }
}
