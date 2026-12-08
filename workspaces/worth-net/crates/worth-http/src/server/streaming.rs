use std::{
    convert::Infallible,
    future::Future,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};

use bytes::Bytes;
use http::{header, Response};
use http_body::{Body, Frame};
use http_body_util::{combinators::UnsyncBoxBody, BodyExt};
use worth_query_decl::facade::application_schema::ApplicationSchema;
use worth_query_host::{
    facade::{
        admission::authenticated_principal::{
            WorthQueryCancellationSource, WorthQueryCancellationToken,
            WorthQueryLocalProcessPrincipal,
        },
        WorthQueryLocalSessionDenial, WorthQueryOwnedSession,
    },
    InstallableProgram,
};

use super::{
    admission::{Phase, RequestLease},
    HttpServerError, HttpServerHandle,
};
use crate::{
    realtime::{LiveWorker, StreamLease, WireResponse},
    router::HttpStreamResponse,
};

/// Keeps active work registered until the last loan settles.
#[derive(Clone)]
pub struct HttpWorkLease(WorkOwner);

#[derive(Clone)]
enum WorkOwner {
    Daemon(Arc<RequestLease>),
    Stream(Arc<StreamWork>),
}

struct StreamWork {
    lease: StreamLease,
    worker: LiveWorker,
}

impl HttpWorkLease {
    pub(super) fn for_stream(lease: StreamLease, worker: LiveWorker) -> Self {
        Self(WorkOwner::Stream(Arc::new(StreamWork { lease, worker })))
    }

    fn request(&self) -> &RequestLease {
        match &self.0 {
            WorkOwner::Daemon(request) => request,
            WorkOwner::Stream(stream) => &stream.lease.request,
        }
    }

    pub fn cancellation(&self) -> WorthQueryCancellationToken {
        self.request().cancellation.token()
    }

    pub fn cancellation_source(&self) -> WorthQueryCancellationSource {
        self.request().cancellation.clone()
    }

    pub async fn draining(&self) {
        let mut phase = match &self.0 {
            WorkOwner::Daemon(request) => request.gate().subscribe(),
            WorkOwner::Stream(stream) => stream.lease.phase.clone(),
        };
        let _ = phase.wait_for(|phase| *phase != Phase::Serving).await;
    }

    /// Run blocking work under this lease, including across requester drop.
    pub async fn run_blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Option<T> {
        let work = LeasedWork {
            work,
            lease: self.clone(),
        };
        let execute = move || work.execute();
        let mut result = match &self.0 {
            WorkOwner::Daemon(_) => tokio::task::spawn_blocking(execute).await.ok(),
            WorkOwner::Stream(stream) => stream.worker.run(execute).await.ok(),
        }?;
        result.value.take()
    }

    /// Release stream-owned state on the worker that opened it.
    pub fn release(&self, value: impl Send + 'static) {
        if let WorkOwner::Stream(stream) = &self.0 {
            let lease = self.clone();
            stream.worker.submit(move || {
                drop(value);
                drop(lease);
            });
        }
    }
}

// A skipped call releases its captures before it releases admission.
struct LeasedWork<F> {
    work: F,
    lease: HttpWorkLease,
}

impl<F> LeasedWork<F> {
    fn execute<T: Send + 'static>(self) -> LeasedResult<T>
    where
        F: FnOnce() -> T,
    {
        LeasedResult {
            value: Some((self.work)()),
            lease: self.lease,
        }
    }
}

struct LeasedResult<T: Send + 'static> {
    value: Option<T>,
    lease: HttpWorkLease,
}

impl<T: Send + 'static> Drop for LeasedResult<T> {
    fn drop(&mut self) {
        if let Some(value) = self.value.take() {
            self.lease.release(value);
        }
    }
}

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> HttpServerHandle<S, P> {
    /// Register an owned worker with the same deadline and drain accounting
    /// used by HTTP requests.
    pub fn admit_worker(
        &self,
        principal: WorthQueryLocalProcessPrincipal,
    ) -> Result<(HttpWorkLease, WorthQueryOwnedSession<S, P>), HttpWorkerAdmissionError> {
        let lease = self
            .inner
            .gate
            .request()
            .map_err(|error| HttpWorkerAdmissionError::Server(HttpServerError::from(error)))?;
        let home = self
            .inner
            .home()
            .ok_or(HttpWorkerAdmissionError::Server(HttpServerError::Draining))?;
        let session = home
            .local_session(principal, home.clock())
            .map_err(HttpWorkerAdmissionError::Session)?;
        Ok((
            HttpWorkLease(WorkOwner::Daemon(lease)),
            session.into_owned(),
        ))
    }
}

#[derive(Debug)]
pub enum HttpWorkerAdmissionError {
    Server(HttpServerError),
    Session(WorthQueryLocalSessionDenial),
}

pub(super) fn streaming(response: HttpStreamResponse, lease: HttpWorkLease) -> WireResponse {
    let drain_lease = lease.clone();
    let stop = Box::pin(async move { drain_lease.draining().await });
    Response::builder()
        .header(header::CONTENT_TYPE, response.content_type)
        .header(header::CACHE_CONTROL, "no-store")
        .body(
            LeasedBody {
                body: response.body,
                lease,
                stop,
            }
            .boxed_unsync(),
        )
        .expect("fixed streaming response headers")
}

struct LeasedBody {
    body: UnsyncBoxBody<Bytes, Infallible>,
    lease: HttpWorkLease,
    stop: Pin<Box<dyn Future<Output = ()> + Send>>,
}

impl Body for LeasedBody {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        if self.stop.as_mut().poll(cx).is_ready() {
            return Poll::Ready(None);
        }
        Pin::new(&mut self.body).poll_frame(cx)
    }
}

impl Drop for LeasedBody {
    fn drop(&mut self) {
        self.lease.cancellation_source().cancel();
    }
}
