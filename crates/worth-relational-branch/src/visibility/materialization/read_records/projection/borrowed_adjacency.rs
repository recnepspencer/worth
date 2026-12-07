use crate::identity::data::{EntityId, KindId, RelationId, VersionId};
use crate::storage::overlay::PartitionAccess;
use crate::storage::partition::{AdjacencyDirection, AdjacencyKindBasis};
use crate::visibility::materialization::read_records::reader::adjacency_work_ledger::AdjacencyLeaseLedger;

use super::{
    RelationalAdjacencyDirection, RelationalBorrowedRecordReadDenial, VisibilityProjectionView,
};
use crate::visibility::snapshot_states::SnapshotStateBasis;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RelationalAdjacencyVisit {
    Prepare {
        work: u64,
        bytes: u64,
    },
    List,
    /// The selected list (including an absent/empty list) was acquired.
    Acquired,
    Relation(RelationId),
}

impl VisibilityProjectionView {
    /// Exact selected list revision; the caller admits the anchor metadata and
    /// list visits. No kind names or read records are materialized.
    pub fn read_exact_adjacency_structural_revision(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        anchor: EntityId,
        kind: KindId,
        direction: RelationalAdjacencyDirection,
    ) -> Result<Option<VersionId>, RelationalBorrowedRecordReadDenial> {
        match self.read_exact_adjacency_structural_revision_admitted(
            execution,
            anchor,
            kind,
            direction,
            |_| Ok::<(), std::convert::Infallible>(()),
        ) {
            Ok(result) => result,
            Err(never) => match never {},
        }
    }

    /// Admit each exact-root read before using the selected entity and
    /// adjacency trees. The unrestricted entry shares this authority core.
    pub fn read_exact_adjacency_structural_revision_admitted<Stop>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        anchor: EntityId,
        kind: KindId,
        direction: RelationalAdjacencyDirection,
        mut admit: impl FnMut(u64) -> Result<(), Stop>,
    ) -> Result<Result<Option<VersionId>, RelationalBorrowedRecordReadDenial>, Stop> {
        let SnapshotStateBasis::Exact(_) = &self.basis else {
            return Ok(Err(RelationalBorrowedRecordReadDenial::ExactBasisRequired));
        };
        let lease = match self.demand_exact_record_lazy(
            execution,
            anchor.partition_id,
            crate::storage::residency::RegionRecordLocus::entity(anchor),
        ) {
            Ok(lease) => lease,
            Err(cause) => return Ok(Err(RelationalBorrowedRecordReadDenial::Execution(cause))),
        };
        let Some(entity_work) = self.exact_entity_state_read_work_bound() else {
            return Ok(Err(RelationalBorrowedRecordReadDenial::ExactBasisRequired));
        };
        admit(entity_work)?;
        match self.read_exact_entity_state(execution, anchor, |_, _| ()) {
            Ok(Some(())) => {}
            Ok(None) => return Ok(Ok(None)),
            Err(denial) => return Ok(Err(denial)),
        }
        admit(33)?;
        let direction = match direction {
            RelationalAdjacencyDirection::Outgoing => AdjacencyDirection::Outgoing,
            RelationalAdjacencyDirection::Incoming => AdjacencyDirection::Incoming,
        };
        let Some(partition) = lease.as_ref().and_then(|l| l.head_view()) else {
            return Ok(Ok(None));
        };
        let table = partition.adjacency(direction);
        admit(table.navigation_work_bound() as u64)?;
        let Some(adjacency) = table.get(anchor.slot_index()) else {
            return Ok(Ok(None));
        };
        admit(adjacency.structural_revision_navigation_work_bound() as u64)?;
        Ok(Ok(adjacency.structural_revision(kind)))
    }

    /// The number of ids one exact current adjacency list holds: the degree
    /// the adjacency table already maintains, read without visiting the list.
    /// `None` on a basis that is not exact (its list must be visited).
    pub fn exact_adjacency_len<Stop>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        entity: EntityId,
        kind: KindId,
        direction: RelationalAdjacencyDirection,
        prepare: impl FnMut(u64) -> Result<(), Stop>,
    ) -> Result<Result<Option<usize>, Stop>, crate::execution::denial_cause::RelationalExecutionDenialCause>
    {
        if !self.is_exact_basis() {
            return Ok(Ok(None));
        }
        let lease = self.demand_exact_record_lazy(
            execution,
            entity.partition_id,
            crate::storage::residency::RegionRecordLocus::entity(entity),
        )?;
        let head = lease.as_ref().and_then(|l| l.head_view());
        Ok(super::current_adjacency::length(
            head,
            entity,
            kind,
            direction,
            &self.instrumentation,
            prepare,
        )
        .map(Some))
    }

    /// `List` precedes the selected list lookup; each id is borrowed from its
    /// exact pinned substrate. A refusing visitor stops before the next id.
    pub fn try_visit_adjacency_ids<Stop>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        entity: EntityId,
        kind: KindId,
        direction: RelationalAdjacencyDirection,
        mut visit: impl FnMut(RelationalAdjacencyVisit) -> Result<(), Stop>,
    ) -> Result<Result<(), Stop>, crate::execution::denial_cause::RelationalExecutionDenialCause>
    {
        if self.is_exact_basis() {
            let lease = self.demand_exact_record_lazy(
                execution,
                entity.partition_id,
                crate::storage::residency::RegionRecordLocus::entity(entity),
            )?;
            let head = lease.as_ref().and_then(|l| l.head_view());
            return crate::visibility::materialization::read_records::read_request::checked(
                execution,
                || {
                    super::current_adjacency::visit(
                        head,
                        entity,
                        kind,
                        direction,
                        &self.instrumentation,
                        |event| {
                            if matches!(event, RelationalAdjacencyVisit::Relation(_)) {
                                execution.record_read_work(
                                    worth_execution::ReadWorkKind::AdjacencyEntry,
                                );
                            }
                            visit(event)
                        },
                    )
                },
            );
        }
        self.demand_regions_full(execution, [entity.partition_id])?;
        crate::visibility::materialization::read_records::read_request::checked(execution, || {
            visit(RelationalAdjacencyVisit::List)?;
            visit(RelationalAdjacencyVisit::Prepare { work: 33, bytes: 0 })?;
            let Some(root) = self.basis.root() else {
                return Ok(());
            };
            let direction = match direction {
                RelationalAdjacencyDirection::Outgoing => AdjacencyDirection::Outgoing,
                RelationalAdjacencyDirection::Incoming => AdjacencyDirection::Incoming,
            };
            let basis = AdjacencyKindBasis::of_current_version(
                self.basis.root_version() == Some(self.version_id()),
            );
            let table = root
                .get_partition(entity.partition_id)
                .map(|partition| direction.table(partition));
            let adjacency = if let Some(table) = table {
                visit(RelationalAdjacencyVisit::Prepare {
                    work: table.navigation_work_bound() as u64,
                    bytes: 0,
                })?;
                table.get(entity.slot_index())
            } else {
                None
            };
            if let Some(adjacency) = adjacency {
                visit(RelationalAdjacencyVisit::Prepare {
                    work: adjacency.selected_kind_navigation_work_bound(basis) as u64,
                    bytes: 0,
                })?;
            }
            let mut ledger = AdjacencyLeaseLedger::default();
            let ids = ledger.lease(adjacency, basis, kind);
            let result = (|| {
                visit(RelationalAdjacencyVisit::Acquired)?;
                let mut ids = ids.try_iter(|work, bytes| {
                    visit(RelationalAdjacencyVisit::Prepare { work, bytes })
                })?;
                while let Some(id) = ids.try_next(|work, bytes| {
                    visit(RelationalAdjacencyVisit::Prepare { work, bytes })
                })? {
                    execution.record_read_work(worth_execution::ReadWorkKind::AdjacencyEntry);
                    visit(RelationalAdjacencyVisit::Relation(*id))?;
                }
                Ok(())
            })();
            ledger.settle_instrumentation(&self.instrumentation);
            result
        })
    }
}
