use std::{io, marker::PhantomData, sync::Arc};

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use worth_query_decl::facade::{
    application_query::{
        ApplicationQueryBinding, ApplicationQueryIntent, ApplicationQueryScopeResolution,
    },
    application_schema::{ApplicationSchema, ApplicationStructuredValueBinding},
};
use worth_query_host::{
    facade::{
        observed::{ObservedValue, WorthObservedChannel},
        primary_graph::{
            BackpressurePosture, BridgeLiveSubscriptionWake, DeliveryCoalescing, ObservationPolicy,
            WorthQueryApplicationProjection,
        },
        DenialClass, DiagnosticDetail, Reportable, WorthQueryOwnedLiveSubscription,
        WorthQueryTypedLiveRefreshDenial,
    },
    InstallableProgram, Session,
};

use super::{BackpressurePolicy, LiveStreamPolicy, StreamContext};
use crate::protocol::{HttpDisclosurePosture, ProblemDetails};

pub(crate) type Binding<S, Q> = <Q as ApplicationQueryIntent<S>>::Binding;
pub(crate) type Marker<S, Q> = <Binding<S, Q> as ApplicationQueryBinding<S>>::Query;
pub(crate) type Row<S, Q> =
    <<Binding<S, Q> as ApplicationQueryBinding<S>>::ResultBinding as ApplicationStructuredValueBinding>::Value;

pub(crate) trait Source<P: InstallableProgram>: Send {
    fn refresh(
        &mut self,
        session: &Session<'_, P>,
        limit: usize,
    ) -> Result<Option<Vec<u8>>, StreamEnd>;
}

pub(crate) type SourceBox<P> = Box<dyn Source<P>>;

#[derive(Clone, Copy, Debug)]
pub(crate) enum StreamEnd {
    Revoked,
    Lagged,
    Failed,
}

impl StreamEnd {
    fn from_report(denial: &dyn Reportable) -> Self {
        match denial
            .to_operator_report(DiagnosticDetail::Redacted)
            .denial_class()
        {
            DenialClass::Authorization => Self::Revoked,
            _ => Self::Failed,
        }
    }
}

pub(crate) trait SourceFactory<P: InstallableProgram>: Send + Sync {
    fn open(
        &self,
        context: &StreamContext<P::Schema, P>,
        input: Value,
        policy: LiveStreamPolicy,
        wake: &Arc<BridgeLiveSubscriptionWake>,
        disclosure: HttpDisclosurePosture,
    ) -> Result<SourceBox<P>, ProblemDetails>;
}

pub(crate) struct LiveQuery<Q>(pub(crate) PhantomData<fn() -> Q>);

impl<Q> LiveQuery<Q> {
    pub(crate) fn open<S, P>(
        context: &StreamContext<S, P>,
        query: Q,
        policy: LiveStreamPolicy,
        wake: Arc<BridgeLiveSubscriptionWake>,
        disclosure: HttpDisclosurePosture,
    ) -> Result<SourceBox<P>, ProblemDetails>
    where
        S: ApplicationSchema + 'static,
        P: InstallableProgram<Schema = S> + 'static,
        Q: ApplicationQueryIntent<S> + 'static,
        <Binding<S, Q> as ApplicationQueryBinding<S>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                S,
                <Binding<S, Q> as ApplicationQueryBinding<S>>::PrincipalIdentity,
            >,
        Row<S, Q>: WorthQueryApplicationProjection<S, Marker<S, Q>> + Send + Serialize,
    {
        let (coalescing, backpressure) = match policy.backpressure {
            BackpressurePolicy::CoalesceLatest { .. } => (
                DeliveryCoalescing::KeepLatest,
                BackpressurePosture::DropOldest,
            ),
            BackpressurePolicy::DisconnectOnLag {
                max_buffered_frames,
            } => (
                DeliveryCoalescing::BoundedBatch(max_buffered_frames),
                BackpressurePosture::OverflowMarker,
            ),
        };
        let max_results = context
            .home
            .installed_schema()
            .installed_query_binding::<Binding<S, Q>>()
            .map_err(|_| ProblemDetails::internal())?
            .limits()
            .maximum_results()
            .get();
        let session = context
            .session()
            .with_live_limits(policy.backpressure.capacity(), max_results)
            .with_live_delivery(coalescing, backpressure)
            .with_live_wake(wake);
        let subscription = session
            .live()
            .observe(ObservationPolicy::default())
            .subscribe_owned(query)
            .map_err(|denial| ProblemDetails::from_report(&denial, disclosure))?;
        Ok(Box::new(QuerySource {
            subscription,
            initial: true,
        }))
    }
}

impl<S, P, Q> SourceFactory<P> for LiveQuery<Q>
where
    S: ApplicationSchema + 'static,
    P: InstallableProgram<Schema = S> + 'static,
    Q: ApplicationQueryIntent<S> + DeserializeOwned + 'static,
    <Binding<S, Q> as ApplicationQueryBinding<S>>::ScopeBinding: ApplicationQueryScopeResolution<
        S,
        <Binding<S, Q> as ApplicationQueryBinding<S>>::PrincipalIdentity,
    >,
    Row<S, Q>: WorthQueryApplicationProjection<S, Marker<S, Q>> + Send + Serialize,
{
    fn open(
        &self,
        context: &StreamContext<S, P>,
        input: Value,
        policy: LiveStreamPolicy,
        wake: &Arc<BridgeLiveSubscriptionWake>,
        disclosure: HttpDisclosurePosture,
    ) -> Result<SourceBox<P>, ProblemDetails> {
        let query = serde_json::from_value(input).map_err(|_| ProblemDetails::bad_request())?;
        Self::open(context, query, policy, wake.clone(), disclosure)
    }
}

struct QuerySource<S: ApplicationSchema, Q: ApplicationQueryIntent<S>>
where
    Row<S, Q>: WorthQueryApplicationProjection<S, Marker<S, Q>>,
{
    subscription: WorthQueryOwnedLiveSubscription<S, Q>,
    initial: bool,
}

impl<S, P, Q> Source<P> for QuerySource<S, Q>
where
    S: ApplicationSchema + 'static,
    P: InstallableProgram<Schema = S>,
    Q: ApplicationQueryIntent<S> + 'static,
    Row<S, Q>: WorthQueryApplicationProjection<S, Marker<S, Q>> + Send + Serialize,
{
    fn refresh(
        &mut self,
        session: &Session<'_, P>,
        limit: usize,
    ) -> Result<Option<Vec<u8>>, StreamEnd> {
        let updated = self
            .subscription
            .refresh(session)
            .map_err(|denial| match denial {
                WorthQueryTypedLiveRefreshDenial::Overflow(_) => StreamEnd::Lagged,
                WorthQueryTypedLiveRefreshDenial::AuthorizationDenied(_)
                | WorthQueryTypedLiveRefreshDenial::StalePrincipal
                | WorthQueryTypedLiveRefreshDenial::SessionExpired => StreamEnd::Revoked,
                _ => StreamEnd::from_report(&denial),
            })?
            .is_some();
        if !std::mem::take(&mut self.initial) && !updated {
            return Ok(None);
        }
        let rows = self.subscription.current().ok_or(StreamEnd::Failed)?;
        encode(rows, limit).map(Some)
    }
}

pub(crate) struct ObservedChannel<C>(pub(crate) PhantomData<fn() -> C>);

impl<S, P, C> SourceFactory<P> for ObservedChannel<C>
where
    S: ApplicationSchema,
    P: InstallableProgram<Schema = S>,
    C: WorthObservedChannel<S>,
    C::Key: DeserializeOwned,
    C::Value: Serialize,
{
    fn open(
        &self,
        context: &StreamContext<S, P>,
        input: Value,
        _: LiveStreamPolicy,
        _: &Arc<BridgeLiveSubscriptionWake>,
        disclosure: HttpDisclosurePosture,
    ) -> Result<SourceBox<P>, ProblemDetails> {
        let key: C::Key =
            serde_json::from_value(input).map_err(|_| ProblemDetails::bad_request())?;
        context
            .session()
            .observed()
            .read::<C>(key.clone())
            .map_err(|denial| ProblemDetails::from_report(&denial, disclosure))?;
        Ok(Box::new(ObservedSource::<S, C> { key, last: None }))
    }
}

struct ObservedSource<S: ApplicationSchema, C: WorthObservedChannel<S>> {
    key: C::Key,
    last: Option<ObservedValue<C::Value>>,
}

impl<S, P, C> Source<P> for ObservedSource<S, C>
where
    S: ApplicationSchema,
    P: InstallableProgram<Schema = S>,
    C: WorthObservedChannel<S>,
    C::Value: Serialize,
{
    fn refresh(
        &mut self,
        session: &Session<'_, P>,
        limit: usize,
    ) -> Result<Option<Vec<u8>>, StreamEnd> {
        let observation = session
            .observed()
            .read::<C>(self.key.clone())
            .map_err(|denial| StreamEnd::from_report(&denial))?;
        if self.last.replace(observation) == Some(observation) {
            return Ok(None);
        }
        let payload = match observation {
            ObservedValue::Fresh { value, observed_at } => {
                Observation::Fresh { value, observed_at }
            }
            ObservedValue::Stale {
                last_value,
                expired_at,
            } => Observation::Stale {
                last_value,
                expired_at,
            },
            ObservedValue::Absent => Observation::Absent,
        };
        encode(&payload, limit).map(Some)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Observation<T> {
    Fresh {
        value: T,
        observed_at: std::time::Duration,
    },
    Stale {
        last_value: T,
        expired_at: std::time::Duration,
    },
    Absent,
}

fn encode(value: &(impl Serialize + ?Sized), limit: usize) -> Result<Vec<u8>, StreamEnd> {
    struct BoundedJson {
        bytes: Vec<u8>,
        limit: usize,
    }

    impl io::Write for BoundedJson {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if bytes.len() > self.limit - self.bytes.len() {
                return Err(io::Error::other("stream message exceeds its byte limit"));
            }
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let mut output = BoundedJson {
        bytes: Vec::new(),
        limit,
    };
    serde_json::to_writer(&mut output, value).map_err(|_| StreamEnd::Failed)?;
    Ok(output.bytes)
}
