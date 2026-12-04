//! Request-admitted traversal of one authenticated current adjacency bucket.
use super::{RelationalAdjacencyDirection, RelationalAdjacencyVisit};
use crate::identity::data::{EntityId, KindId};
use crate::storage::partition::AdjacencyDirection;
use crate::storage::residency::RelationalRegionHeadView;
use crate::visibility::materialization::read_records::reader::adjacency_work_ledger::AdjacencyLeaseLedger;
pub(super) fn visit<Stop>(
    head: Option<RelationalRegionHeadView<'_>>,
    entity: EntityId,
    kind: KindId,
    direction: RelationalAdjacencyDirection,
    instrumentation: &crate::runtime::state::subsystems::services::instrumentation::RuntimeInstrumentation,
    mut visit: impl FnMut(RelationalAdjacencyVisit) -> Result<(), Stop>,
) -> Result<(), Stop> {
    visit(RelationalAdjacencyVisit::List)?;
    visit(RelationalAdjacencyVisit::Prepare { work: 33, bytes: 0 })?;
    let Some(head) = head else {
        return visit(RelationalAdjacencyVisit::Acquired);
    };
    let direction = match direction {
        RelationalAdjacencyDirection::Outgoing => AdjacencyDirection::Outgoing,
        RelationalAdjacencyDirection::Incoming => AdjacencyDirection::Incoming,
    };
    let table = head.adjacency(direction);
    visit(RelationalAdjacencyVisit::Prepare {
        work: table.navigation_work_bound() as u64,
        bytes: 0,
    })?;
    let adjacency = table.get(entity.slot_index());
    if let Some(adjacency) = adjacency {
        visit(RelationalAdjacencyVisit::Prepare {
            work: adjacency.navigation_work_bound() as u64,
            bytes: 0,
        })?;
    }
    let mut ledger = AdjacencyLeaseLedger::default();
    let ids = ledger.lease_current(adjacency, kind);
    let result = (|| {
        visit(RelationalAdjacencyVisit::Acquired)?;
        let mut ids =
            ids.try_iter(|work, bytes| visit(RelationalAdjacencyVisit::Prepare { work, bytes }))?;
        while let Some(id) =
            ids.try_next(|work, bytes| visit(RelationalAdjacencyVisit::Prepare { work, bytes }))?
        {
            visit(RelationalAdjacencyVisit::Relation(*id))?;
        }
        Ok(())
    })();
    ledger.settle_instrumentation(instrumentation);
    result
}

/// The length of one current adjacency bucket, without visiting its ids.
/// The adjacency set keeps each kind's membership count, so this is O(1)
/// after the bucket's navigation.
pub(super) fn length<Stop>(
    head: Option<RelationalRegionHeadView<'_>>,
    entity: EntityId,
    kind: KindId,
    direction: RelationalAdjacencyDirection,
    instrumentation: &crate::runtime::state::subsystems::services::instrumentation::RuntimeInstrumentation,
    mut prepare: impl FnMut(u64) -> Result<(), Stop>,
) -> Result<usize, Stop> {
    prepare(1)?;
    let Some(head) = head else {
        return Ok(0);
    };
    let direction = match direction {
        RelationalAdjacencyDirection::Outgoing => AdjacencyDirection::Outgoing,
        RelationalAdjacencyDirection::Incoming => AdjacencyDirection::Incoming,
    };
    let table = head.adjacency(direction);
    prepare(table.navigation_work_bound() as u64)?;
    let Some(adjacency) = table.get(entity.slot_index()) else {
        return Ok(0);
    };
    prepare(adjacency.navigation_work_bound() as u64)?;
    let mut ledger = AdjacencyLeaseLedger::default();
    let length = ledger.lease_current(Some(adjacency), kind).len();
    ledger.settle_instrumentation(instrumentation);
    Ok(length)
}
