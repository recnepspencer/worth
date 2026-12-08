#[allow(unused_imports)] use crate::physical_durability_fixtures::physical_record_journeys::durability_admission::data_durability::root_signal_progression::*;

use worth_store_testkit_store::physical_record_journeys::read_record;
use {
    worth_store_testkit_store::durable_publication::wal_data::settle_single,
    worth_store_testkit_store::physical_record_journeys::configuration,
    worth_store_testkit_store::physical_record_journeys::serving_from_initialization,
};

#[test]
fn root_candidate_preparation_precedes_replacement_and_current_root_advance() {
    let parent = tempfile::tempdir().unwrap();
    let serving = serving_from_initialization(&parent.path().join("store"));
    let (_, placement, _) = configuration();
    let submission = serving.certification_record_submission();
    let settled = settle_single(
        &submission,
        placement,
        worth_store::physical_runtime::PhysicalMutationIdempotencyMaterial::new([164; 32]),
        worth_store::physical_runtime::RecordAppendBatch::try_from_iter([PAYLOAD]).unwrap(),
    );
    let joined = submission
        .join_data_settled_group(
            settled.basis,
            worth_proof::NonEmpty::new(settled.member, Vec::new()),
        )
        .unwrap_or_else(|rejected| panic!("exact group rejected: {:?}", rejected.cause()));

    let replacements_before = serving.media_counters().replacements();
    let prepared = match submission.prepare_root_publication(joined) {
        worth_store::physical_runtime::PhysicalRootPublicationPreparationOutcome::Prepared(prepared) => prepared,
        worth_store::physical_runtime::PhysicalRootPublicationPreparationOutcome::NotStarted(failure) => {
            panic!("root preparation did not start: {:?}", failure.cause())
        }
        worth_store::physical_runtime::PhysicalRootPublicationPreparationOutcome::InspectionRequired(failure) => {
            panic!(
                "root preparation became indeterminate: {:?}",
                failure.cause()
            )
        }
    };
    let record = prepared.settled_members()[0].record_id(0).unwrap();
    assert_eq!(prepared.source_root_generation(), 1);
    assert_eq!(prepared.candidate_root_generation(), 2);
    assert_eq!(serving.media_counters().replacements(), replacements_before);

    let replaced = match serving
        .certification_record_submission()
        .replace_prepared_root(prepared)
    {
        worth_store::physical_runtime::PhysicalRootReplacementOutcome::Replaced(replaced) => {
            replaced
        }
        worth_store::physical_runtime::PhysicalRootReplacementOutcome::NotStarted(failure) => {
            panic!("root replacement did not start: {:?}", failure.cause())
        }
        worth_store::physical_runtime::PhysicalRootReplacementOutcome::InspectionRequired(
            failure,
        ) => {
            panic!(
                "root replacement became indeterminate: {:?} {:?}",
                failure.effect_fate(),
                failure.recovery_disposition()
            )
        }
    };
    assert_eq!(
        serving.media_counters().replacements(),
        replacements_before + 3
    );
    let directory_syncs_before_namespace = serving.media_counters().directory_syncs();
    let durable = match serving
        .certification_record_submission()
        .synchronize_replaced_root_namespace(replaced)
    {
        worth_store::physical_runtime::PhysicalRootNamespaceDurabilityOutcome::Durable(durable) => durable,
        worth_store::physical_runtime::PhysicalRootNamespaceDurabilityOutcome::NotStarted(failure) => {
            panic!(
                "C5_PREDICATE:outcome-order: namespace synchronization did not start: {:?}",
                failure.cause()
            )
        }
        worth_store::physical_runtime::PhysicalRootNamespaceDurabilityOutcome::InspectionRequired(failure) => {
            panic!(
                "namespace synchronization became indeterminate: {:?} {:?}",
                failure.effect_fate(),
                failure.recovery_disposition()
            )
        }
    };
    assert_eq!(
        serving.media_counters().replacements(),
        replacements_before + 3,
        "namespace durability must not replay catalog replacement"
    );
    assert!(
        serving.media_counters().directory_syncs() > directory_syncs_before_namespace,
        "namespace durability requires directory synchronization"
    );
    let completed = match serving
        .certification_record_submission()
        .advance_namespace_durable_root(durable)
    {
        worth_store::physical_runtime::PhysicalCurrentRootAdvanceOutcome::Advanced(completed) => {
            completed
        }
        worth_store::physical_runtime::PhysicalCurrentRootAdvanceOutcome::InspectionRequired(
            failure,
        ) => {
            panic!("current-root advance rejected: {:?}", failure.cause())
        }
    };
    assert_eq!(completed.current_root().generation(), 2);
    let session = serving
        .records()
        .expect("read protection admission")
        .open(
            record,
            worth_store::physical_runtime::RecordReadLimits::new(
                worth_store::physical_runtime::RecordByteLimit::new(PAYLOAD.len() as u32).unwrap(),
            ),
        )
        .unwrap();
    assert_eq!(read_record(session, PAYLOAD.len()).0, PAYLOAD);
    serving.close();
}
