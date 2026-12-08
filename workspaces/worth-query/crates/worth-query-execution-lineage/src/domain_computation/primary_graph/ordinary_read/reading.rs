//! Reading declarations and their read-only observation boundary.
use super::projection::InspectProjectionReader;
use super::reading_memo::WorthQueryReadingMemo;
use crate::domain_computation::primary_graph::{
    WorthQueryInvariantEntityIdentity, WorthQueryManagedComputationCheckpoint,
    WorthQueryManagedComputationDenial,
};
use worth_query_declaration::facade::application_schema::{
    fragment::RecordSelection, ApplicationBindingContext, ApplicationOperationMarkerIdentity,
    ApplicationSchema,
};

pub trait WorthQueryReadingMeta<S: ApplicationSchema>: Send + Sync + 'static {
    const IDENTITY: &'static str;
    const VERSION: u32;
    /// The bounds on computed answers a home keeps, when declared.
    const MEMO: Option<WorthQueryReadingMemo> = None;
    type Operation: ApplicationOperationMarkerIdentity<S> + 'static;
    type Scope;
    type Parameters;
    type Stopped;

    /// Quote owned heap backing for an answer, or decline retention.
    fn memo_footprint(_value: &<Self as WorthQueryReading<S>>::Value) -> Option<usize>
    where
        Self: WorthQueryReading<S>,
    {
        None
    }
}

/// Observe while the read loan is live, then compute on owned data.
pub trait WorthQueryReading<S: ApplicationSchema>: WorthQueryReadingMeta<S> {
    /// The optional authored graph for persistent derived branch readings.
    const SIGNAL_TOPOLOGY: Option<super::SignalReadingTopology> = None;
    /// An optional live input on this reading's authorized root.
    const OBSERVED_CHANNEL: Option<super::observed::ObservedReadingChannel<S, Self::Scope>> = None;

    type Observation: Send + 'static;
    type Value;

    fn observe(
        &self,
        reader: &mut InspectProjectionReader<'_, '_, S, Self::Operation>,
        root: &WorthQueryInvariantEntityIdentity<S, Self::Scope>,
        parameters: &Self::Parameters,
    ) -> Result<Self::Observation, Self::Stopped>;

    fn compute(
        &self,
        observation: Self::Observation,
        checkpoint: &mut WorthQueryManagedComputationCheckpoint<'_>,
    ) -> Result<Self::Value, WorthQueryManagedComputationDenial<Self::Stopped>>;

    fn signal_evaluator(
        &self,
    ) -> Option<
        &dyn super::WorthQuerySignalReadingEvaluator<
            Observation = Self::Observation,
            Value = Self::Value,
            Stopped = Self::Stopped,
        >,
    > {
        None
    }
}

/// A reading a session can execute by naming its root entity.
///
/// `root` is the record field a root value selects the scope by, and `Context`
/// is the authentication context its principal is resolved in.
pub trait WorthQuerySessionReading<S: ApplicationSchema>: WorthQueryReading<S> {
    type Context: ApplicationBindingContext<S>;
    type Root: RecordSelection<Entity = Self::Scope>;

    fn root() -> Self::Root;
}

/// Produce a small result directly within the same read-only loan.
pub trait WorthQuerySimpleReading<S: ApplicationSchema>: WorthQueryReadingMeta<S> {
    type Value;

    fn read(
        &self,
        reader: &mut InspectProjectionReader<'_, '_, S, Self::Operation>,
        root: &WorthQueryInvariantEntityIdentity<S, Self::Scope>,
        parameters: &Self::Parameters,
    ) -> Result<Self::Value, Self::Stopped>;
}
