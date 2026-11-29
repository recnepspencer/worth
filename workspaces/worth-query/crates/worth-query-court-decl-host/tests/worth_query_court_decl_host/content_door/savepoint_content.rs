//! An accepted authoring scope hands its bounded attachments to commit once.
use super::*;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_relational::facade::content::MAXIMUM_STAGED_CONTENT_BYTES;

pub(super) const MODE: u64 = 21;
const SAMPLES_PER_FRAME: usize = 11 * 1024 * 1024 / size_of::<i64>();

pub(super) fn stage(
    writer: &mut CandidateWriter<'_, Schema, operation::Binding>,
    target: &WorthQueryApplicationEffectEntity<Schema, Record>,
) {
    writer
        .with_savepoint::<_, WorthQuerySavepointDenial>(|step| {
            let grid = codec::Grid {
                rows: 1,
                columns: SAMPLES_PER_FRAME as u32,
                samples: vec![7; SAMPLES_PER_FRAME],
                corrupt_result: false,
                swallow_sink_refusal: false,
                cancel_during_encoding: None,
            };
            step.write_content(target, samples(), &grid).unwrap();
            step.write_content(
                target,
                content_field(
                    select_field::<_, _, _, <OtherValues as RecordSelection>::Value, _, _>(
                        ContentModel,
                        Record,
                        OtherSamples,
                        "OtherValues",
                    ),
                    codec::OtherGrid,
                ),
                &grid,
            )
            .unwrap();
            step.write_content(
                target,
                content_field(
                    select_field::<_, _, _, <VersionedValues as RecordSelection>::Value, _, _>(
                        ContentModel,
                        Record,
                        VersionedSamples,
                        "VersionedValues",
                    ),
                    codec::GridV2,
                ),
                &grid,
            )
            .unwrap();
            Ok(())
        })
        .expect("native validation accepts the attached content at the savepoint");
}

#[test]
fn accepted_savepoint_content_is_not_reattached_at_commit() {
    // Three referenced formats clear the half-limit even before their headers.
    assert!(3 * SAMPLES_PER_FRAME * size_of::<i64>() > MAXIMUM_STAGED_CONTENT_BYTES / 2);
    let host = world::install();
    let outcome = world::edit(&host, MODE, vec![], vec![], "savepoint-content");
    assert!(
        matches!(
            outcome,
            WorthQueryApplicationMutationOutcome::Committed { .. }
        ),
        "the same three frames fit in the final transaction: {outcome:?}",
    );
}
