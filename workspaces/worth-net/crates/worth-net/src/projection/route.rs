use std::{marker::PhantomData, sync::Arc};

use serde::{de::DeserializeOwned, Serialize};
use tokio::sync::Notify;
use worth_http::facade::{
    HttpInput, HttpStreamResponse, HttpStreamRoute, HttpWorkLease, ProblemDetails,
};
use worth_query_decl::facade::{
    application_query::{
        ApplicationQueryBinding, ApplicationQueryIntent, ApplicationQueryScopeResolution,
    },
    application_schema::ApplicationStructuredValueBinding,
};
use worth_query_host::{
    facade::{
        primary_graph::{
            BackpressurePosture, BridgeLiveSubscriptionWake, DeliveryCoalescing,
            WorthQueryApplicationProjection,
        },
        WorthQuerySessionQuery,
    },
    InstallableProgram, Session,
};

use super::{
    protocol::ProjectionRequest,
    secrets::SecretRowEncoder,
    source::{canonical_row, disclosed_view, ProjectionRefresh, SourceClosed},
    stream::{PeerStream, PeerStreamAdmission},
    BackpressurePolicy, ProjectionLeaseSigner, ProjectionRoutePolicy,
};
use crate::wire::{decode_framed_json, CONTENT_TYPE};

type Binding<S, Q> = <Q as ApplicationQueryIntent<S>>::Binding;

/// An installed live query and a fixed admission query for its framed route.
/// The admission query runs with the certificate principal before any RPC
/// argument is decoded.
pub struct ProjectionRoute<P: InstallableProgram, Q, Admission, Row> {
    admission: Admission,
    pub(super) policy: ProjectionRoutePolicy,
    signer: Arc<ProjectionLeaseSigner>,
    row_key: fn(&Row) -> String,
    pub(super) secret_encoder: Option<SecretRowEncoder<P, Row>>,
    intent: PhantomData<fn() -> Q>,
}

impl<P: InstallableProgram, Q, Admission, Row> ProjectionRoute<P, Q, Admission, Row> {
    pub fn new(
        admission: Admission,
        policy: ProjectionRoutePolicy,
        signer: Arc<ProjectionLeaseSigner>,
        row_key: fn(&Row) -> String,
    ) -> Self {
        Self {
            admission,
            policy,
            signer,
            row_key,
            secret_encoder: None,
            intent: PhantomData,
        }
    }
}

impl<P, Q, Admission, Row> HttpStreamRoute<P> for ProjectionRoute<P, Q, Admission, Row>
where
    P: InstallableProgram,
    Q: WorthQuerySessionQuery<P::Schema, Row = Row> + Clone + DeserializeOwned,
    Admission: WorthQuerySessionQuery<P::Schema> + Clone + Send + Sync,
    Row: Serialize
        + Send
        + 'static
        + WorthQueryApplicationProjection<
            P::Schema,
            <Binding<P::Schema, Q> as ApplicationQueryBinding<P::Schema>>::Query,
        >,
    Binding<P::Schema, Q>: ApplicationQueryBinding<
        P::Schema,
        ResultBinding: ApplicationStructuredValueBinding<Value = Row>,
    >,
    <Binding<P::Schema, Q> as ApplicationQueryBinding<P::Schema>>::ScopeBinding:
        ApplicationQueryScopeResolution<
            P::Schema,
            <Binding<P::Schema, Q> as ApplicationQueryBinding<P::Schema>>::PrincipalIdentity,
        >,
{
    fn request_content_type(&self) -> &'static str {
        CONTENT_TYPE
    }

    fn admit(&self, session: &Session<'_, P>) -> Result<(), ProblemDetails> {
        if self.policy.allow_authorized_secret_reveal && self.secret_encoder.is_none() {
            return Err(ProblemDetails::domain(
                "urn:worth:net:secret-projector-required",
                "The route requires an installed secret projection",
            ));
        }
        session
            .query(self.admission.clone())
            .map(|_| ())
            .map_err(|_| ProblemDetails::unauthenticated())
    }

    fn open(
        &self,
        session: Session<'_, P>,
        input: HttpInput<'_>,
        lease: HttpWorkLease,
    ) -> Result<HttpStreamResponse, ProblemDetails> {
        let request: ProjectionRequest<Q> =
            decode_framed_json(input.body).map_err(|_| ProblemDetails::bad_request())?;
        let binding = request
            .query
            .admitted_request_binding_digest(&session)
            .map_err(|_| ProblemDetails::bad_request())?;
        let scope = cursor_scope(
            &binding,
            session.branch().occurrence_ordinal(),
            input.uri.path(),
        );
        let wake = Arc::new(BridgeLiveSubscriptionWake::default());
        let generation = wake.generation();
        let session = session.with_live_wake(wake.clone()).with_live_delivery(
            delivery(self.policy.backpressure),
            BackpressurePosture::OverflowMarker,
        );
        let row_key = self.row_key;
        let encoder = self.secret_encoder.clone();
        let encode = move |session: &Session<'_, P>, row: &Row, budget| match &encoder {
            Some(encode) => encode(session, row, budget),
            None => canonical_row(row, budget),
        };
        let recheck_secrets = self.policy.allow_authorized_secret_reveal;
        let owned = session.clone().with_deadline(None).into_owned();
        let authority_wake = Arc::new(Notify::new());
        let authority_watch = owned
            .on_commit({
                let notice = authority_wake.clone();
                move || notice.notify_one()
            })
            .map_err(|_| ProblemDetails::bad_request())?;
        let mut subscription = session
            .subscribe_owned(request.query)
            .map_err(|_| ProblemDetails::unauthenticated())?;
        let initial = disclosed_view(
            subscription.current().expect("initial authorized view"),
            row_key,
            |row, budget| encode(&session, row, budget),
        )
        .map_err(|_| ProblemDetails::bad_request())?;
        let watcher = Box::new(move |deadline| {
            let _watch = &authority_watch;
            owned
                .with_session(|session| {
                    let session = session.clone().with_deadline(Some(deadline));
                    let drain_native = subscription
                        .refresh(&session)
                        .map_err(SourceClosed::from)?
                        .is_some();
                    let view = if drain_native || recheck_secrets {
                        subscription
                            .current()
                            .map(|rows| {
                                disclosed_view(rows, row_key, |row, budget| {
                                    encode(&session, row, budget)
                                })
                                .map_err(|_| SourceClosed::Lagged)
                            })
                            .transpose()?
                    } else {
                        None
                    };
                    Ok(ProjectionRefresh { view, drain_native })
                })
                .map_err(|_| {
                    SourceClosed::Revoked(super::ProjectionRevocationReason::Unavailable)
                })?
        });
        PeerStream::open(PeerStreamAdmission {
            signer: self.signer.clone(),
            policy: self.policy,
            scope,
            challenge: request.challenge,
            freshness: request.freshness,
            initial,
            watcher,
            wake,
            authority_wake,
            generation,
            transport: lease,
        })
    }
}

fn cursor_scope(binding: &[u8; 32], branch_occurrence: u64, path: &str) -> [u8; 32] {
    let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
    hash.update(binding);
    hash.update(&branch_occurrence.to_be_bytes());
    hash.update(path.as_bytes());
    hash.finish()
        .as_ref()
        .try_into()
        .expect("SHA-256 digest length")
}

fn delivery(policy: BackpressurePolicy) -> DeliveryCoalescing {
    match policy {
        BackpressurePolicy::CoalesceLatest => DeliveryCoalescing::KeepLatest,
        BackpressurePolicy::Lagged { capacity } => DeliveryCoalescing::BoundedBatch(capacity.get()),
    }
}
