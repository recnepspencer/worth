//! The read, write, stream, download and webhook route kinds. Each runs
//! its home work on a blocking thread as the request's principal on its
//! selected branch, and holds the request's admission permit until its
//! response (or its streamed body) is complete.

use std::sync::Arc;

use bytes::Bytes;
use http::header::{CACHE_CONTROL, CONTENT_TYPE, ETAG};
use http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use hyper::body::Incoming;
use tokio::sync::{mpsc, Notify};
use worth_query_host::{KeyedOutcome, ReadAccess};

use super::dispatch::{blocking, enter, host, refuse, Call, Reply, Shared};
use super::{ActionFn, QueryFn};
use crate::admission::{AdmissionKind, AdmissionPermit};
use crate::blobs::{download as open_download, Opener};
use crate::branch::BranchSelection;
use crate::live::{pump, LiveStream};
use crate::message::{
    entity_hex, hex, read_bounded, streamed, HttpResponse, ResponseBody, RouteRequest,
};
use crate::problem::{ProblemDetails, ProblemKind};
use crate::webhook::{deliver, ParsedEnvelope, Verified, WebhookRoute};

const IDEMPOTENCY_KEY: &str = "idempotency-key";

/// What a buffered route needs once its body is read.
struct Read<P> {
    shared: Arc<Shared<P>>,
    request: RouteRequest,
    selection: BranchSelection,
    permit: AdmissionPermit,
}

/// Splits `call` and reads its body up to the server's bound.
async fn read<P>(call: Call<P>, body: Incoming) -> Result<Read<P>, Reply> {
    let Call {
        shared,
        head,
        selection,
        permit,
    } = call;
    let body = read_bounded(body, shared.config.max_body)
        .await
        .map_err(refuse)?;
    Ok(Read {
        shared,
        request: RouteRequest::new(head, body),
        selection,
        permit,
    })
}

fn answer(done: Result<HttpResponse, ProblemDetails>) -> Reply {
    match done {
        Ok(response) => response.into_http(),
        Err(problem) => refuse(problem),
    }
}

pub(super) async fn query<P: 'static>(
    call: Call<P>,
    handler: Arc<QueryFn<P>>,
    body: Incoming,
) -> Reply {
    let Read {
        shared,
        request,
        selection,
        permit,
    } = match read(call, body).await {
        Ok(read) => read,
        Err(reply) => return reply,
    };
    let done = blocking(move || {
        let session = enter(&shared.home, request.principal(), &selection)?;
        let pinned = session.pin().map_err(|e| host(&e))?;
        if selection
            .expected
            .is_some_and(|head| head != pinned.commit())
        {
            return Err(ProblemKind::PreconditionFailed.into());
        }
        let response = handler(&request, &pinned).map_err(|e| host(&e))?;
        let tag = HeaderValue::from_str(&format!("\"{}\"", hex(&pinned.commit().to_bytes())))
            .map_err(|_| ProblemDetails::from(ProblemKind::Internal))?;
        Ok(response.with_header(ETAG, tag))
    })
    .await;
    drop(permit);
    answer(done)
}

/// The keyed-run digests of an action request: its key namespaced by the
/// principal and the route (keyed runs share one home-wide key space), and
/// its request digest over method, path and body.
fn keyed(request: &RouteRequest, key: &str) -> ([u8; 32], [u8; 32]) {
    use aws_lc_rs::digest::{digest, SHA256};
    let sha = |input: Vec<u8>| {
        let mut out = [0u8; 32];
        for (byte, from) in out.iter_mut().zip(digest(&SHA256, &input).as_ref()) {
            *byte = *from;
        }
        out
    };
    let namespaced = format!(
        "worth.http.action.key.v1\n{}\n{}\n{key}",
        entity_hex(request.principal()),
        request.path()
    )
    .into_bytes();
    let mut whole = format!(
        "worth.http.action.request.v1\n{}\n{}\n",
        request.method(),
        request.path()
    )
    .into_bytes();
    whole.extend_from_slice(request.body());
    (sha(namespaced), sha(whole))
}

pub(super) async fn action<P: 'static>(
    call: Call<P>,
    handler: Arc<ActionFn<P>>,
    body: Incoming,
) -> Reply {
    let Read {
        shared,
        request,
        selection,
        permit,
    } = match read(call, body).await {
        Ok(read) => read,
        Err(reply) => return reply,
    };
    let key = match (
        request.header_count(IDEMPOTENCY_KEY),
        request.header(IDEMPOTENCY_KEY),
    ) {
        (0, _) => None,
        (1, Some(key)) if (1..=255).contains(&key.len()) => Some(keyed(&request, key)),
        _ => {
            let problem = ProblemDetails::new(ProblemKind::BadRequest);
            return refuse(
                problem.with_detail("send one Idempotency-Key of 1-255 visible characters"),
            );
        }
    };
    let done = blocking(move || {
        let session = enter(&shared.home, request.principal(), &selection)?;
        let write = |w: &mut worth_query_host::Write<'_, P>| handler(&request, w);
        let Some((key, digest)) = key else {
            let batch = session.batch().map_err(|e| host(&e))?;
            return batch
                .run(write)
                .map(|(response, _)| response)
                .map_err(|e| host(&e));
        };
        match session.run_with_key(key, digest, write) {
            Ok(KeyedOutcome::Executed(response, _)) => Ok(response),
            Ok(KeyedOutcome::Replayed { .. }) => {
                Ok(HttpResponse::json("{\"status\":\"replayed\"}").with_header(
                    HeaderName::from_static("idempotency-replayed"),
                    HeaderValue::from_static("true"),
                ))
            }
            Ok(KeyedOutcome::Conflict) => Err(ProblemDetails::new(ProblemKind::Conflict)
                .with_detail("the idempotency key was used for another request")),
            Ok(KeyedOutcome::InFlight) => Err(ProblemKind::RetryLater.into()),
            Ok(KeyedOutcome::Indeterminate(_)) => Err(ProblemKind::Unavailable.into()),
            Ok(KeyedOutcome::IdempotencyUnknown) => Err(ProblemKind::IdempotencyUnknown.into()),
            Err(error) => Err(host(&error)),
        }
    })
    .await;
    drop(permit);
    answer(done)
}

pub(super) async fn stream<P: 'static>(call: Call<P>) -> Reply {
    let Call {
        shared,
        head,
        selection,
        permit,
    } = call;
    let Ok(holding) = shared.gate.admit(AdmissionKind::Stream) else {
        return refuse(ProblemKind::Unavailable);
    };
    let wake = Arc::new(Notify::new());
    let woken = wake.clone();
    let opened = {
        let shared = shared.clone();
        blocking(move || {
            let session = enter(&shared.home, head.principal, &selection)?;
            LiveStream::open(session, selection.expected, &woken)
        })
        .await
    };
    let live = match opened {
        Ok(live) => live,
        Err(problem) => return refuse(problem),
    };
    let (frames, body) = mpsc::channel(64);
    tokio::spawn(pump(live, wake, shared.gate.watch(), frames, holding));
    drop(permit);
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/event-stream"));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    streamed(StatusCode::OK, headers, ResponseBody::Channel(body))
}

pub(super) async fn download<P: 'static>(call: Call<P>, open: &Arc<Opener<P>>) -> Reply {
    let Call {
        shared,
        head,
        selection,
        permit,
    } = call;
    let request = RouteRequest::new(head, Bytes::new());
    let entity = match request.entity("id") {
        Ok(entity) => entity,
        Err(error) => return refuse(host(&error)),
    };
    let open = open.clone();
    let opened = blocking(move || {
        let session = enter(&shared.home, request.principal(), &selection)?;
        let range = request
            .header("range")
            .and_then(|r| HeaderValue::from_str(r).ok());
        Ok(open_download(
            &session,
            open.as_ref(),
            entity,
            range.as_ref(),
        ))
    })
    .await;
    let selected = match opened {
        Ok(Ok(selected)) => selected,
        Ok(Err(response)) => return response.into_http(),
        Err(problem) => return refuse(problem),
    };
    let (frames, body) = mpsc::channel(4);
    let (status, headers) = (selected.status, selected.headers.clone());
    tokio::task::spawn_blocking(move || {
        selected.stream(&frames);
        drop(permit);
    });
    streamed(status, headers, ResponseBody::Channel(body))
}

pub(super) async fn webhook<P: 'static>(
    shared: Arc<Shared<P>>,
    route: Arc<WebhookRoute<P>>,
    (endpoint, headers): (String, HeaderMap),
    body: Incoming,
    permit: AdmissionPermit,
) -> Reply {
    // Unauthenticated until proven otherwise: nothing keyed is read before
    // the signature and the signed window are checked.
    let envelope = match ParsedEnvelope::parse(&headers) {
        Ok(envelope) => envelope,
        Err(kind) => return refuse(kind),
    };
    let body = match read_bounded(body, route.max_body_bytes()).await {
        Ok(body) => body,
        Err(kind) => return refuse(kind),
    };
    let done = blocking(move || {
        let now = shared.home.clock().map_err(|e| host(&e))?;
        let (principal, input) = route
            .verify(&endpoint, &envelope, &body, now)
            .map_err(ProblemDetails::from)?;
        let verified = Verified {
            principal,
            endpoint: &endpoint,
            envelope: &envelope,
            input: &input,
            body: &body,
        };
        Ok(deliver(&shared.home, &route, &verified))
    })
    .await;
    drop(permit);
    answer(done)
}
