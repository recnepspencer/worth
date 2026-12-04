use crate::contracts::diagnostics::data::artifacts::DiagnosticCode;
use crate::contracts::identity::data::primitives::PartitionId;
use crate::contracts::storage::data::read_records::RecordLifecycleState;
use crate::contracts::validation::data::execution::InvariantClass;
use crate::contracts::validation::data::results::storage_inconsistency::StorageInconsistencyScan;
use crate::contracts::validation::data::results::{InvariantViolation, InvariantViolationFields};
use crate::contracts::validation::data::rules::RecordKindTag;
use worth_relational_storage::internal_port::storage::overlay::current_access::CurrentPartitionAccess;
use worth_relational_storage::internal_port::storage::substrate::record_arena::kinds::{
    EntityRecordKind, RecordKind, RelationRecordKind,
};
use worth_relational_storage::internal_port::storage::substrate::record_arena::slot_view::SlotView;

use super::super::super::context::InvariantExecutionContext;
use super::super::common::{storage_inconsistency_violation, StorageInconsistencyContext};

pub(crate) fn evaluate_live_record_sidecar_rule(
    context: &InvariantExecutionContext<'_, '_>,
    class: InvariantClass,
    kind: &RecordKindTag,
) -> Option<InvariantViolation> {
    match kind {
        RecordKindTag::Entity => evaluate_live_record_sidecar::<EntityRecordKind>(
            context,
            class,
            |state, partition_id| state.touched_entity_slots(partition_id),
            |state, partition_id| state.has_touched_entity_slots(partition_id),
            |slot_view| slot_view.kind_id().is_some(),
            "kind id",
            |context, slots| context.metrics().count_entity_slot_scans(slots),
        ),
        RecordKindTag::Relation => evaluate_live_record_sidecar::<RelationRecordKind>(
            context,
            class,
            |state, partition_id| state.touched_relation_slots(partition_id),
            |state, partition_id| state.has_touched_relation_slots(partition_id),
            |slot_view| slot_view.extra().endpoints.is_some(),
            "endpoints",
            |context, slots| context.metrics().count_relation_slot_scans(slots),
        ),
    }
}

fn evaluate_live_record_sidecar<K: RecordKind>(
    context: &InvariantExecutionContext<'_, '_>,
    class: InvariantClass,
    touched_slots: impl Fn(&dyn CurrentPartitionAccess, PartitionId) -> Option<Vec<usize>>,
    has_touched_slots: impl Fn(&dyn CurrentPartitionAccess, PartitionId) -> bool,
    has_required_sidecar: impl Fn(&SlotView<'_, K>) -> bool,
    missing_label: &str,
    count_scans: impl Fn(&InvariantExecutionContext<'_, '_>, usize),
) -> Option<InvariantViolation> {
    let access = context.partition_access();
    let scope = sidecar_scan_scope(access, &has_touched_slots, || context.checkpoint(1))?;
    let partitions: Box<dyn Iterator<Item = PartitionId> + '_> = match &scope {
        SidecarScanScope::Touched(partitions) => Box::new(partitions.iter().copied()),
        SidecarScanScope::TouchedWithinWorld | SidecarScanScope::World => {
            access.partition_ids_iter()
        }
    };
    for partition_id in partitions {
        if !context.checkpoint(1) {
            return None;
        }
        let has_touched_partition = has_touched_slots(access, partition_id);
        if scope.has_touched_surface() && !has_touched_partition {
            continue;
        }
        let Some(partition) = access.get_current_partition(partition_id) else {
            // A touched partition the world does not list is not scanned,
            // exactly as when this scan enumerated the world's partitions.
            if matches!(scope, SidecarScanScope::Touched(_))
                && !access
                    .partition_ids_iter()
                    .any(|listed| listed == partition_id)
            {
                continue;
            }
            if !context.claim_result(4096) {
                return None;
            }
            return Some(storage_inconsistency_violation(
                class,
                format!(
                    "partition {:?} missing during invariant sidecar scan",
                    partition_id
                ),
                StorageInconsistencyContext::default()
                    .with_partition_id(partition_id)
                    .with_scan(StorageInconsistencyScan::LiveRecordSidecar),
            ));
        };
        let touched_slots_for_partition = if has_touched_partition {
            let arena = partition.arena::<K>();
            if !context.check_scratch_peak(
                (arena.slot_count() as u64).saturating_mul(std::mem::size_of::<usize>() as u64),
            ) {
                return None;
            }
            touched_slots(access, partition_id)
        } else {
            None
        };
        let outcome = if let Some(slots) = touched_slots_for_partition {
            count_scans(context, slots.len());
            first_slot_violation(
                context,
                class,
                partition,
                slots,
                &has_required_sidecar,
                missing_label,
            )
        } else if !scope.has_touched_surface() {
            let arena = partition.arena::<K>();
            count_scans(context, arena.slot_count());
            let slots = arena.occupied_slots_iter();
            first_slot_violation(
                context,
                class,
                partition,
                slots,
                &has_required_sidecar,
                missing_label,
            )
        } else {
            SlotScan::Clean
        };
        match outcome {
            SlotScan::Clean => {}
            SlotScan::Stopped => return None,
            SlotScan::Violation(violation) => return Some(violation),
        }
    }
    None
}

/// One partition's slot scan: clean, stopped by the request, or a violation.
enum SlotScan {
    Clean,
    Stopped,
    Violation(InvariantViolation),
}

fn first_slot_violation<K: RecordKind>(
    context: &InvariantExecutionContext<'_, '_>,
    class: InvariantClass,
    partition: worth_relational_storage::internal_port::storage::residency::views::RelationalRegionHeadView<'_>,
    slots: impl IntoIterator<Item = usize>,
    has_required_sidecar: &impl Fn(&SlotView<'_, K>) -> bool,
    missing_label: &str,
) -> SlotScan {
    for slot in slots {
        if !context.checkpoint(1) || !context.check_result_peak(4096) {
            return SlotScan::Stopped;
        }
        if let Some(violation) =
            sidecar_violation_for_slot(class, partition, slot, has_required_sidecar, missing_label)
        {
            if !context.claim_result(4096) {
                return SlotScan::Stopped;
            }
            return SlotScan::Violation(violation);
        }
    }
    SlotScan::Clean
}

/// The partitions one sidecar scan visits, decided before any slot work.
#[derive(Debug, PartialEq, Eq)]
enum SidecarScanScope {
    /// The proposal's touched partitions, ascending. The scan never
    /// enumerates the world, so its cost is independent of partition count.
    Touched(Vec<PartitionId>),
    /// A source without a touched list reports touched slots: the world's
    /// partitions are enumerated, but only touched ones are scanned.
    TouchedWithinWorld,
    /// No touched surface: every occupied slot of every partition.
    World,
}

impl SidecarScanScope {
    fn has_touched_surface(&self) -> bool {
        !matches!(self, Self::World)
    }
}

/// `None` when `checkpoint` stops the discovery.
fn sidecar_scan_scope(
    access: &dyn CurrentPartitionAccess,
    has_touched_slots: impl Fn(&dyn CurrentPartitionAccess, PartitionId) -> bool,
    mut checkpoint: impl FnMut() -> bool,
) -> Option<SidecarScanScope> {
    if let Some(mut touched) = access.touched_partition_ids() {
        touched.sort_unstable();
        touched.dedup();
        return Some(SidecarScanScope::Touched(touched));
    }
    for partition_id in access.partition_ids_iter() {
        if !checkpoint() {
            return None;
        }
        if has_touched_slots(access, partition_id) {
            return Some(SidecarScanScope::TouchedWithinWorld);
        }
    }
    Some(SidecarScanScope::World)
}

fn sidecar_violation_for_slot<K: RecordKind>(
    class: InvariantClass,
    partition: worth_relational_storage::internal_port::storage::residency::views::RelationalRegionHeadView<'_>,
    slot: usize,
    has_required_sidecar: &impl Fn(&SlotView<'_, K>) -> bool,
    missing_label: &str,
) -> Option<InvariantViolation> {
    let slot_view = partition.arena::<K>().get_slot(slot)?;
    if slot_view.lifecycle() == RecordLifecycleState::Live && !has_required_sidecar(&slot_view) {
        return Some(InvariantViolation {
            class,
            code: DiagnosticCode::SidecarConsistencyFailure,
            detail: format!(
                "live slot {} in partition {} missing {}",
                slot,
                partition.partition_id().as_u32(),
                missing_label
            ),
            fields: InvariantViolationFields::SidecarConsistency {
                partition_id: partition.partition_id(),
                slot,
                missing_label: missing_label.to_string(),
            },
        });
    }
    None
}

#[cfg(test)]
#[path = "live_record_sidecars/scan_scope_tests.rs"]
mod scan_scope_tests;
