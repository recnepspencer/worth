//! A touched proposal's sidecar scan is bounded by its touched partitions.
use super::{sidecar_scan_scope, SidecarScanScope};
use crate::contracts::identity::data::primitives::PartitionId;
use std::cell::Cell;
use worth_relational_storage::internal_port::storage::overlay::access::memory::{
    PartitionIdMemory, PartitionIdsDenial,
};
use worth_relational_storage::internal_port::storage::overlay::current_access::CurrentPartitionAccess;
use worth_relational_storage::internal_port::storage::residency::views::RelationalRegionHeadView;

/// Partition source whose world enumeration is optional and observable.
struct PartitionSource {
    world: Option<Vec<PartitionId>>,
    touched_list: Option<Vec<PartitionId>>,
    touched: Vec<PartitionId>,
}

impl CurrentPartitionAccess for PartitionSource {
    fn get_current_partition(&self, _: PartitionId) -> Option<RelationalRegionHeadView<'_>> {
        None
    }

    fn partition_ids(&self) -> Vec<PartitionId> {
        self.world
            .clone()
            .expect("touched-scope discovery must not enumerate all partitions")
    }

    fn partition_ids_with_memory(
        &self,
        _: &mut dyn PartitionIdMemory,
    ) -> Result<Vec<PartitionId>, PartitionIdsDenial> {
        Ok(self.partition_ids())
    }

    fn touched_partition_ids(&self) -> Option<Vec<PartitionId>> {
        self.touched_list.clone()
    }

    fn has_touched_entity_slots(&self, partition_id: PartitionId) -> bool {
        self.touched.contains(&partition_id)
    }
}

fn scope_of(source: &PartitionSource, checkpoints: &Cell<usize>) -> Option<SidecarScanScope> {
    sidecar_scan_scope(
        source,
        |access, partition_id| access.has_touched_entity_slots(partition_id),
        || {
            checkpoints.set(checkpoints.get() + 1);
            true
        },
    )
}

#[test]
fn touched_scope_visits_only_touched_partitions_in_canonical_order() {
    let source = PartitionSource {
        world: None,
        touched_list: Some(vec![PartitionId(9), PartitionId(2), PartitionId(9)]),
        touched: vec![PartitionId(2), PartitionId(9)],
    };
    let checkpoints = Cell::new(0);

    assert_eq!(
        scope_of(&source, &checkpoints),
        Some(SidecarScanScope::Touched(vec![
            PartitionId(2),
            PartitionId(9)
        ]))
    );
    assert_eq!(
        checkpoints.get(),
        0,
        "discovery charged per world partition"
    );
}

#[test]
fn sources_without_a_touched_list_keep_world_discovery() {
    let world = vec![PartitionId(1), PartitionId(2), PartitionId(3)];
    let untouched = PartitionSource {
        world: Some(world.clone()),
        touched_list: None,
        touched: Vec::new(),
    };
    let checkpoints = Cell::new(0);
    assert_eq!(
        scope_of(&untouched, &checkpoints),
        Some(SidecarScanScope::World)
    );
    assert_eq!(checkpoints.get(), world.len());

    let touched_without_list = PartitionSource {
        world: Some(world),
        touched_list: None,
        touched: vec![PartitionId(2)],
    };
    assert_eq!(
        scope_of(&touched_without_list, &Cell::new(0)),
        Some(SidecarScanScope::TouchedWithinWorld)
    );

    let stopped = sidecar_scan_scope(
        &touched_without_list,
        |access, partition_id| access.has_touched_entity_slots(partition_id),
        || false,
    );
    assert_eq!(stopped, None, "a stopped discovery must not choose a scope");
}

#[test]
fn evaluate_skips_unlisted_touched_partitions_and_reports_listed_missing_partitions_in_order() {
    use super::evaluate_live_record_sidecar_rule;
    use crate::contracts::diagnostics::data::artifacts::DiagnosticCode;
    use crate::contracts::validation::data::execution::InvariantClass;
    use crate::contracts::validation::data::results::storage_inconsistency::StorageInconsistencyScan;
    use crate::contracts::validation::data::results::InvariantViolationFields;
    use crate::contracts::validation::data::rules::RecordKindTag;
    use crate::validation::engine::context::InvariantExecutionContext;
    use crate::validation::engine::observation::InvariantObservation;
    use std::sync::{Arc, OnceLock};

    let instrumentation =
        worth_relational_branch::internal_port::runtime::state::subsystems::services::instrumentation::RuntimeInstrumentation::default();
    let view = crate::validation::engine::test_view::empty_invariant_view(&instrumentation);

    // An unlisted touched partition (absent from world) is skipped cleanly.
    let unlisted_only = PartitionSource {
        world: Some(vec![PartitionId(1), PartitionId(2), PartitionId(9)]),
        touched_list: Some(vec![PartitionId(4)]),
        touched: vec![PartitionId(4)],
    };
    let context = InvariantExecutionContext::new(
        &view,
        InvariantObservation::committed_branch(&unlisted_only),
        view.current_version_id(),
        view.current_version_id(),
        None,
        None,
        Arc::new(OnceLock::new()),
    );
    assert_eq!(
        evaluate_live_record_sidecar_rule(
            &context,
            InvariantClass::CommitBoundary,
            &RecordKindTag::Entity,
        ),
        None
    );

    // Unlisted partition 4 is skipped; listed-but-missing partitions [9, 2, 9]
    // report PartitionId(2) first in canonical ascending order.
    let listed_missing = PartitionSource {
        world: Some(vec![PartitionId(1), PartitionId(2), PartitionId(9)]),
        touched_list: Some(vec![
            PartitionId(9),
            PartitionId(4),
            PartitionId(2),
            PartitionId(9),
        ]),
        touched: vec![PartitionId(2), PartitionId(4), PartitionId(9)],
    };
    let context = InvariantExecutionContext::new(
        &view,
        InvariantObservation::committed_branch(&listed_missing),
        view.current_version_id(),
        view.current_version_id(),
        None,
        None,
        Arc::new(OnceLock::new()),
    );
    let violation = evaluate_live_record_sidecar_rule(
        &context,
        InvariantClass::CommitBoundary,
        &RecordKindTag::Entity,
    )
    .expect("missing listed touched partition reports storage inconsistency");
    assert_eq!(violation.code, DiagnosticCode::StorageInconsistencyDetected);
    assert!(matches!(
        violation.fields,
        InvariantViolationFields::StorageInconsistency {
            partition_id: Some(PartitionId(2)),
            scan: Some(StorageInconsistencyScan::LiveRecordSidecar),
            ..
        }
    ));
}
