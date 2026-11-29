//! Reading declarations and their read-only observation boundary.
use super::projection::InspectProjectionReader;
use crate::domain_computation::primary_graph::{
    WorthQueryInvariantEntityIdentity, WorthQueryManagedComputationCheckpoint,
    WorthQueryManagedComputationDenial,
};
use worth_query_declaration::facade::application_schema::{
    ApplicationOperationMarkerIdentity, ApplicationSchema,
};

pub trait WorthQueryReadingMeta<S: ApplicationSchema>: Send + Sync + 'static {
    const IDENTITY: &'static str;
    const VERSION: u32;
    type Operation: ApplicationOperationMarkerIdentity<S> + 'static;
    type Scope;
    type Parameters;
    type Stopped;
}

/// Observe while the read loan is live, then compute on owned data.
pub trait WorthQueryReading<S: ApplicationSchema>: WorthQueryReadingMeta<S> {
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
