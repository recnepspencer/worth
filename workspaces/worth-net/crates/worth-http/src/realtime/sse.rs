use std::{marker::PhantomData, sync::Arc};

use bytes::{Bytes, BytesMut};
use http::{header, HeaderMap, Response};
use http_body::Frame;
use http_body_util::{BodyExt, StreamBody};
use ring::digest::{Context, SHA256};
use worth_query_decl::facade::{
    application_query::{ApplicationQueryBinding, ApplicationQueryScopeResolution},
    application_schema::ApplicationSchema,
};
use worth_query_host::{
    facade::{primary_graph::WorthQueryApplicationProjection, WorthQuerySessionQuery},
    InstallableProgram,
};

use super::{
    controller::{LiveSource, LiveStreamController, StreamSignal, StreamStop},
    cursor::EventCursor,
    source::{Binding, LiveQuery, Marker, Row, StreamEnd},
    LiveStreamPolicy, StreamContext, WireResponse,
};
use crate::{
    protocol::{HttpDisclosurePosture, ProblemDetails},
    router::{HttpExtract, HttpInput},
};

pub(crate) trait SseEndpoint<S: ApplicationSchema, P: InstallableProgram<Schema = S>>:
    Send + Sync
{
    fn reads_body(&self) -> bool;

    fn open(
        &self,
        context: StreamContext<S, P>,
        input: HttpInput<'_>,
        headers: &HeaderMap,
        disclosure: HttpDisclosurePosture,
    ) -> Result<WireResponse, ProblemDetails>;
}

pub(crate) struct SseRoute<Q, E> {
    pub(crate) extractor: E,
    pub(crate) policy: LiveStreamPolicy,
    pub(crate) query: PhantomData<fn() -> Q>,
}

impl<S, P, Q, E> SseEndpoint<S, P> for SseRoute<Q, E>
where
    S: ApplicationSchema + 'static,
    P: InstallableProgram<Schema = S> + 'static,
    Q: WorthQuerySessionQuery<S> + Clone + 'static,
    E: HttpExtract<Q>,
    <Binding<S, Q> as ApplicationQueryBinding<S>>::ScopeBinding: ApplicationQueryScopeResolution<
        S,
        <Binding<S, Q> as ApplicationQueryBinding<S>>::PrincipalIdentity,
    >,
    Row<S, Q>: WorthQueryApplicationProjection<S, Marker<S, Q>> + Send + serde::Serialize,
{
    fn reads_body(&self) -> bool {
        E::READS_BODY
    }

    fn open(
        &self,
        context: StreamContext<S, P>,
        input: HttpInput<'_>,
        headers: &HeaderMap,
        disclosure: HttpDisclosurePosture,
    ) -> Result<WireResponse, ProblemDetails> {
        let pattern = input.pattern;
        let query = self.extractor.extract(input)?;
        let digest = query
            .admitted_request_binding_digest(&context.session())
            .map_err(|denial| ProblemDetails::from_report(&denial, disclosure))?;
        let mut binding = Context::new(&SHA256);
        binding.update(&digest);
        binding.update(&context.branch.occurrence_ordinal().to_be_bytes());
        binding.update(pattern.as_bytes());

        let controller = LiveStreamController::open(&context, self.policy)?;
        let source = LiveQuery::open(
            &context,
            query,
            self.policy,
            controller.wake.clone(),
            disclosure,
        )?;
        let cursor = EventCursor::open(
            last_event_id(headers)?,
            binding.finish().as_ref().try_into().unwrap(),
        )?;
        let body = SseStream {
            source: LiveSource {
                source: Some(source),
                context: Arc::new(context),
            },
            controller,
            cursor,
        };
        Ok(Response::builder()
            .header(header::CONTENT_TYPE, "text/event-stream")
            .header(header::CACHE_CONTROL, "no-cache")
            .body(
                StreamBody::new(futures_util::stream::unfold(Some(body), |state| async {
                    let (frame, next) = state?.next().await?;
                    Some((Ok(Frame::data(frame)), next))
                }))
                .boxed_unsync(),
            )
            .expect("static SSE response"))
    }
}

fn last_event_id(headers: &HeaderMap) -> Result<Option<&str>, ProblemDetails> {
    let mut values = headers.get_all("last-event-id").iter();
    let first = values.next();
    if values.next().is_some() {
        return Err(ProblemDetails::bad_request());
    }
    first
        .map(|value| value.to_str().map_err(|_| ProblemDetails::bad_request()))
        .transpose()
        .map(|value| value.filter(|id| !id.is_empty()))
}

struct SseStream<P: InstallableProgram> {
    controller: LiveStreamController,
    source: LiveSource<P>,
    cursor: EventCursor,
}

impl<P> SseStream<P>
where
    P: InstallableProgram + 'static,
    P::Schema: 'static,
{
    async fn next(mut self) -> Option<(Bytes, Option<Self>)> {
        // The first poll also re-admits the proof from the HTTP open. Queued
        // work is pulled only when Hyper asks the body for another chunk.
        loop {
            let refreshed = tokio::select! {
                biased;
                stopped = self.controller.stopped() => return match stopped {
                    StreamStop::Revoked => Some((terminal(StreamEnd::Revoked), None)),
                    StreamStop::Shutdown => None,
                },
                result = self.source.refresh() => result,
            };
            let (source, update) = match refreshed {
                Ok(update) => update,
                Err(end) => return Some((terminal(end), None)),
            };
            self.source = source;
            if let Some(update) = update {
                let id = self.cursor.next()?;
                let mut event = BytesMut::with_capacity(update.len() + id.len() + 13);
                event.extend_from_slice(b"id: ");
                event.extend_from_slice(id.as_bytes());
                event.extend_from_slice(b"\ndata: ");
                event.extend_from_slice(&update);
                event.extend_from_slice(b"\n\n");
                return Some((event.freeze(), Some(self)));
            }
            match self.controller.next().await {
                StreamSignal::Refresh => {}
                StreamSignal::Heartbeat => {
                    return Some((Bytes::from_static(b": keepalive\n\n"), Some(self)))
                }
                StreamSignal::Stop(StreamStop::Shutdown) => return None,
                StreamSignal::Stop(StreamStop::Revoked) => {
                    return Some((terminal(StreamEnd::Revoked), None))
                }
            }
        }
    }
}

fn terminal(end: StreamEnd) -> Bytes {
    Bytes::from_static(match end {
        StreamEnd::Revoked => b"event: revoked\ndata: {}\n\n",
        StreamEnd::Lagged => b"event: lagged\ndata: {}\n\n",
        StreamEnd::Failed => b"event: error\ndata: {}\n\n",
    })
}
