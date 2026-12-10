//! The per-request pipeline: admit the request through the gate, route
//! it, authenticate its principal from the verified TLS peer or bearer
//! credential, refuse malformed branch headers, then hand it to its route
//! kind. Every refusal before a handler is a problem response; the home
//! is not touched until the principal and branch selection are settled.

use std::sync::Arc;

use http::Request;
use hyper::body::Incoming;
use worth_query_host::{EntityId, Error as HostError, Home, Session};

use super::{handlers, uploads, Found, HttpRouter, Route};
use crate::admission::{AdmissionKind, AdmissionPermit, HttpAdmissionGate};
use crate::branch::BranchSelection;
use crate::config::HttpServerConfig;
use crate::message::{HttpResponse, RequestHead, ResponseBody};
use crate::problem::{ProblemDetails, ProblemKind};

/// What every connection of one server shares.
pub(crate) struct Shared<P> {
    pub(crate) home: Home<P>,
    pub(crate) router: HttpRouter<P>,
    pub(crate) config: HttpServerConfig,
    pub(crate) gate: HttpAdmissionGate,
}

pub(crate) type Reply = http::Response<ResponseBody>;

/// One admitted, authenticated request bound for a handler.
pub(super) struct Call<P> {
    pub(super) shared: Arc<Shared<P>>,
    pub(super) head: RequestHead,
    pub(super) selection: BranchSelection,
    pub(super) permit: AdmissionPermit,
}

pub(super) fn refuse(problem: impl Into<ProblemDetails>) -> Reply {
    HttpResponse::problem(&problem.into()).into_http()
}

pub(super) fn host(error: &HostError) -> ProblemDetails {
    ProblemDetails::from_host(error)
}

/// Runs `work` on a blocking thread: every home call blocks.
pub(super) async fn blocking<T, F>(work: F) -> Result<T, ProblemDetails>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, ProblemDetails> + Send + 'static,
{
    match tokio::task::spawn_blocking(work).await {
        Ok(done) => done,
        Err(_) => Err(ProblemKind::Internal.into()),
    }
}

/// A session of `principal` standing on the selected branch.
pub(super) fn enter<P>(
    home: &Home<P>,
    principal: EntityId,
    selection: &BranchSelection,
) -> Result<Session<P>, ProblemDetails> {
    let session = home.session(principal).map_err(|e| host(&e))?;
    selection.enter(&session).map_err(|e| host(&e))?;
    Ok(session)
}

/// Answers `request` from `peer` (its verified SPIFFE id, empty for a
/// verified certificate that names none).
pub(crate) async fn dispatch<P: 'static>(
    shared: Arc<Shared<P>>,
    peer: Option<Arc<str>>,
    request: Request<Incoming>,
) -> Reply {
    let Ok(permit) = shared.gate.admit(AdmissionKind::Request) else {
        return refuse(
            ProblemDetails::new(ProblemKind::Unavailable).with_detail("the server is draining"),
        );
    };
    let (parts, body) = request.into_parts();
    let path = parts.uri.path().to_owned();
    let (route, params) = match shared.router.find(&parts.method, &path) {
        Found::Matched(route, params) => (route, params),
        Found::WrongMethod => return refuse(ProblemKind::MethodNotAllowed),
        Found::Unmatched => return refuse(ProblemKind::NotFound),
    };
    if let Route::Webhook(webhook) = &route {
        let class = route.class();
        if let Err(problem) = shared.config.branches.select(&parts.headers, class) {
            return refuse(problem);
        }
        return handlers::webhook(
            shared.clone(),
            webhook.clone(),
            (path, parts.headers),
            body,
            permit,
        )
        .await;
    }
    let principal = match shared
        .config
        .auth
        .authenticate(peer.as_deref(), &parts.headers)
    {
        Ok(principal) => principal,
        Err(kind) => return refuse(kind),
    };
    let selection = match shared.config.branches.select(&parts.headers, route.class()) {
        Ok(selection) => selection,
        Err(problem) => return refuse(problem),
    };
    let head = RequestHead {
        method: parts.method,
        path,
        query: parts.uri.query().map(str::to_owned),
        headers: parts.headers,
        params,
        principal,
    };
    let call = Call {
        shared,
        head,
        selection,
        permit,
    };
    match route {
        Route::Query(handler) => handlers::query(call, handler, body).await,
        Route::Action(handler) => handlers::action(call, handler, body).await,
        Route::Stream => handlers::stream(call).await,
        Route::Download(open) => handlers::download(call, &open).await,
        Route::Upload(op, family) => uploads::upload(call, op, family, body).await,
        Route::Webhook(_) => refuse(ProblemKind::Internal),
    }
}
