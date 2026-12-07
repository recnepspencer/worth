use worth_query_decl::facade::{application_query::ApplicationQueryRootPath, WorthQueryReading};
use worth_query_host::facade::{
    application_contribution::{
        WorthQueryManagedComputationCheckpoint, WorthQueryManagedComputationDenial,
    },
    observed::{ObservedReadingChannel, ObservedReadingDenial, ObservedValue},
    primary_graph::{
        InspectProjectionReader, WorthQueryInvariantEntityIdentity, WorthQueryReading as Reading,
        WorthQueryReadingDenial, WorthQuerySessionReadingDenial,
    },
    WorthQueryReadDenial,
};

use super::fixture::{
    source_ability, Local, Sample, Schema, Source, SourceRow, Status, StatusAuthority,
};
use super::{open, session, ObservedPublication, WorthQueryAdmissionTimeController};

#[derive(WorthQueryReading)]
#[worth_query(
    schema = Schema,
    identity = "related-source-status-reading",
    scope = Source,
    root = SourceRow::COL.source_id,
    context = Local,
    stopped = &'static str,
    reads(
        entities(Source), authorize(source_ability::Publish),
        scope_path(ApplicationQueryRootPath::from(Source::reference()).forward(StatusAuthority::reference())),
    )
)]
pub struct RelatedSourceStatus;

impl Reading<Schema> for RelatedSourceStatus {
    const OBSERVED_CHANNEL: Option<ObservedReadingChannel<Schema, Source>> =
        Some(ObservedReadingChannel::of::<Status<1>>());

    type Observation = ObservedValue<Sample>;
    type Value = ObservedValue<Sample>;

    fn observe(
        &self,
        reader: &mut InspectProjectionReader<'_, '_, Schema, RelatedSourceStatusRead>,
        _: &WorthQueryInvariantEntityIdentity<Schema, Source>,
        _: &(),
    ) -> Result<Self::Observation, Self::Stopped> {
        reader
            .observed_sample::<Status<1>>()
            .ok_or("missing declared sample")
    }

    fn compute(
        &self,
        sample: Self::Observation,
        _: &mut WorthQueryManagedComputationCheckpoint<'_>,
    ) -> Result<Self::Value, WorthQueryManagedComputationDenial<Self::Stopped>> {
        Ok(sample)
    }
}

#[test]
fn authorization_at_a_related_source_does_not_admit_the_roots_sample() {
    let time = WorthQueryAdmissionTimeController::new().unwrap();
    time.hold();
    let clock = time.clock();
    let home = open(None, &clock, 1);
    let owner = session(&home, &clock, "second");
    owner
        .observed()
        .publish::<Status<1>>(ObservedPublication {
            key: 1,
            value: Sample { pending: 29 },
        })
        .unwrap();

    let reader = session(&home, &clock, "first");
    let result = reader.read::<RelatedSourceStatus>(&1, &());
    assert!(
        matches!(
            result,
            Err(WorthQueryReadDenial::Reading(
                WorthQuerySessionReadingDenial::Reading(WorthQueryReadingDenial::Observed(
                    ObservedReadingDenial::PermissionDenied
                ))
            ))
        ),
        "related-scope admission must reach the observed channel and refuse the sample: {result:?}"
    );
}
