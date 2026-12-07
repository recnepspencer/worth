use super::*;
use crate::domain_computation::primary_graph::{
    application_contribution::with_bootstrap_advancement,
    application_output_demand::{
        WorthQueryAcceptedOutputCheckpointIdentity, WorthQueryAcceptedOutputCheckpointPosture,
    },
};
use worth_foundational::facade::ApplicationBuildIdentity;
use worth_foundational::{
    DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
};
use worth_relational::facade::{
    identity::{EntityId, PartitionId},
    mvcc::RequiredOutputProducingImplementation,
};

#[test]
fn a_publication_keeps_checkpoints_for_each_source_epoch() {
    use WorthQueryAcceptedOutputCheckpointPosture::{Performed, StableReused};
    let policy = ExecutionRequestPolicy::new(
        ExecutionPosture::Serial,
        DeterminismContract::CanonicalBitwise,
        ExecutionBudget::new(std::num::NonZeroUsize::MIN, Some(1 << 20), Some(1_000_000)),
    );
    with_bootstrap_advancement(policy, |phase| {
        let binding = TypeId::of::<()>();
        let correspondence = Arc::new(
            WorthQueryApplicationOutputCorrespondence::from_checkpoint_roles(
                binding,
                binding,
                std::iter::empty(),
                &[],
                |_| None,
                &phase.execution_request(),
            )
            .unwrap(),
        );
        let mut lineage = WorthQueryApplicationOutputLineage::default();
        lineage.install_output_families(BTreeMap::from([(
            "family".to_owned().into(),
            vec![(binding, "output".into())],
        )]));
        lineage.owned_families.insert("family".to_owned().into());

        let origin = CommitId(7);
        let scope = Scope::from_entity(EntityId::new(PartitionId::main(), 1, 1));
        let partition = [3; 32];
        for (source, posture) in [([1; 32], Performed), ([2; 32], StableReused)] {
            let row = WorthQueryReadmittedAcceptedOutput {
                observation: None,
                correspondence: Arc::clone(&correspondence),
                checkpoint: WorthQueryAcceptedOutputCheckpointIdentity {
                    implementation: RequiredOutputProducingImplementation::new(
                        ApplicationBuildIdentity::parse("00000000-0000-4000-8000-000000000001")
                            .unwrap(),
                        [4; 32],
                    ),
                    origin_commit: Some(origin),
                    producer: Arc::new("producer".into()),
                    posture,
                    source,
                    scope,
                    source_partition: partition,
                    producer_dependency: Some([5; 32]),
                    idempotency_key: source,
                    roles: Arc::default(),
                    producer_facts: None,
                    producer_fact_wire_version: 0,
                    metadata: None,
                },
            };
            lineage.index_owned_checkpoint(&row).unwrap();
        }

        let rows = &lineage.owned_checkpoints.by_origin[&(origin, scope, partition)];
        assert_eq!(rows.len(), 2);
        for (source, posture) in [([1; 32], Performed), ([2; 32], StableReused)] {
            let row = rows
                .iter()
                .find(|row| row.checkpoint.source == source)
                .unwrap();
            assert_eq!(row.checkpoint.posture, posture);
        }
    })
    .unwrap();
}
