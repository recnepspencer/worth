use std::time::Duration;

use worth_query_decl::facade::WorthQueryReading;
use worth_query_host::facade::{
    application_contribution::{
        WorthQueryManagedComputationCheckpoint, WorthQueryManagedComputationDenial,
    },
    branches::{SignalReadingInputs, SignalReadingTopology, WorthQuerySignalReadingEvaluator},
    observed::{ObservedReadingChannel, ObservedValue},
    primary_graph::{
        InspectProjectionReader, WorthQueryInvariantEntityIdentity, WorthQueryReading as Reading,
    },
};

use super::fixture::{source_ability, Local, Sample, Schema, Source, SourceRow, Status};

#[derive(WorthQueryReading)]
#[worth_query(
    schema = Schema,
    identity = "observed-status-reading",
    scope = Source,
    root = SourceRow::COL.source_id,
    context = Local,
    stopped = &'static str,
    reads(entities(Source), authorize(source_ability::Publish))
)]
pub struct SourceStatus;

impl Reading<Schema> for SourceStatus {
    const SIGNAL_TOPOLOGY: Option<SignalReadingTopology> = Some(SignalReadingTopology::new(&[&[]]));
    const OBSERVED_CHANNEL: Option<ObservedReadingChannel<Schema, Source>> =
        Some(ObservedReadingChannel::of::<Status<1>>());

    type Observation = ObservedValue<Sample>;
    type Value = ObservedValue<Sample>;

    fn observe(
        &self,
        reader: &mut InspectProjectionReader<'_, '_, Schema, SourceStatusRead>,
        _: &WorthQueryInvariantEntityIdentity<Schema, Source>,
        _: &(),
    ) -> Result<Self::Observation, Self::Stopped> {
        reader
            .observed_sample::<Status<1>>()
            .ok_or("the declared sample must be available to the reading")
    }

    fn compute(
        &self,
        sample: Self::Observation,
        _: &mut WorthQueryManagedComputationCheckpoint<'_>,
    ) -> Result<Self::Value, WorthQueryManagedComputationDenial<Self::Stopped>> {
        Ok(sample)
    }

    fn signal_evaluator(
        &self,
    ) -> Option<
        &dyn WorthQuerySignalReadingEvaluator<
            Observation = ObservedValue<Sample>,
            Value = ObservedValue<Sample>,
            Stopped = &'static str,
        >,
    > {
        Some(self)
    }
}

impl WorthQuerySignalReadingEvaluator for SourceStatus {
    type Observation = ObservedValue<Sample>;
    type Value = ObservedValue<Sample>;
    type Stopped = &'static str;

    fn source(&self, observation: &Self::Observation, _: usize) -> Vec<u8> {
        let encoded = match *observation {
            ObservedValue::Absent => None,
            ObservedValue::Fresh { value, observed_at } => Some((true, value.pending, observed_at)),
            ObservedValue::Stale {
                last_value,
                expired_at,
            } => Some((false, last_value.pending, expired_at)),
        };
        serde_json::to_vec(&encoded).unwrap()
    }

    fn compute_node(
        &self,
        _: usize,
        inputs: SignalReadingInputs<'_>,
        _: &mut WorthQueryManagedComputationCheckpoint<'_>,
    ) -> Result<Vec<u8>, WorthQueryManagedComputationDenial<Self::Stopped>> {
        match inputs {
            SignalReadingInputs::Source(bytes) => Ok(bytes.to_vec()),
            SignalReadingInputs::Derived(_) => Err(WorthQueryManagedComputationDenial::Owner(
                "expected the observed input",
            )),
        }
    }

    fn decode_root(&self, bytes: &[u8]) -> Option<Self::Value> {
        Some(
            match serde_json::from_slice::<Option<(bool, u64, Duration)>>(bytes).ok()? {
                None => ObservedValue::Absent,
                Some((true, pending, observed_at)) => ObservedValue::Fresh {
                    value: Sample { pending },
                    observed_at,
                },
                Some((false, pending, expired_at)) => ObservedValue::Stale {
                    last_value: Sample { pending },
                    expired_at,
                },
            },
        )
    }
}
