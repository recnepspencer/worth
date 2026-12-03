//! Slot-scoped Head custody: one current record decoded from one head page.
//!
//! A region whose whole Head cannot fit its working-set pool still serves
//! point reads. The cell reads only the head page holding the record, decodes
//! only that row, and charges only its resident bytes to the Head pool. The
//! lease exposes point lookups and nothing that enumerates the region, so a
//! partial row set can never answer a whole-region question.
use std::sync::Arc;

use super::{Head, RelationalResidencyLease};
use crate::identity::data::{EntityId, PartitionId, RelationId};
use crate::storage::overlay::PartitionState;
use crate::storage::residency::chunked::slot_range::SlotDomain;
use crate::storage::residency::working_set::WorkingSetCharge;
use crate::symbols::data::Symbol;

/// Which record of a region a point read demands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RegionRecordLocus {
    pub domain: SlotDomain,
    pub slot: u64,
}

impl RegionRecordLocus {
    pub fn entity(id: EntityId) -> Self {
        Self {
            domain: SlotDomain::Entity,
            slot: id.slot_index() as u64,
        }
    }

    pub fn relation(id: RelationId) -> Self {
        Self {
            domain: SlotDomain::Relation,
            slot: id.slot_index() as u64,
        }
    }
}

/// One decoded row (with its adjacency entries) and the symbols it names.
#[derive(Debug)]
pub struct ResidentRegionSlot {
    pub partition: PartitionState,
    pub required_symbols: Vec<Symbol>,
    pub _memory: Option<worth_execution::ExecutionMemoryReservation>,
}

/// A counted, charged slot residency. Dropping the last clone returns its
/// working-set bytes.
#[derive(Debug, Clone)]
pub struct RelationalRegionSlotLease {
    slot: Arc<(ResidentRegionSlot, Option<WorkingSetCharge>)>,
}

impl RelationalRegionSlotLease {
    pub(super) fn charged(slot: ResidentRegionSlot, charge: Option<WorkingSetCharge>) -> Self {
        Self {
            slot: Arc::new((slot, charge)),
        }
    }

    fn view(&self) -> super::RelationalRegionHeadView<'_> {
        super::RelationalRegionHeadView::from_owned_partition(&self.slot.0.partition)
    }

    /// Resident bytes this lease holds against the Head pool.
    pub fn charged_bytes(&self) -> u64 {
        self.slot.1.as_ref().map_or(0, WorkingSetCharge::bytes)
    }
}

/// A point read's custody: the whole resident Head when it is (or can be)
/// resident, one charged slot otherwise, or an authenticated absence when the
/// leaf's page roster names no page for the slot.
#[derive(Debug, Clone)]
pub enum RegionRecordLease {
    Region(RelationalResidencyLease<Head>),
    Slot(RelationalRegionSlotLease),
    Absent(PartitionId),
}

impl RegionRecordLease {
    pub fn head_view(&self) -> Option<super::RelationalRegionHeadView<'_>> {
        match self {
            Self::Region(lease) => Some(lease.head_view()),
            Self::Slot(lease) => Some(lease.view()),
            Self::Absent(_) => None,
        }
    }

    pub fn entity_record(
        &self,
        schema: &crate::schema::data::RelationalSchemaRegistry,
        id: EntityId,
    ) -> Option<crate::storage::data::EntityReadRecord> {
        match self {
            Self::Region(lease) => lease.head_view().entity_record(schema, id),
            Self::Slot(lease) => lease.view().entity_record(schema, id),
            Self::Absent(_) => None,
        }
    }

    pub fn relation_record(
        &self,
        schema: &crate::schema::data::RelationalSchemaRegistry,
        id: RelationId,
    ) -> Option<crate::storage::data::RelationReadRecord> {
        match self {
            Self::Region(lease) => lease.head_view().relation_record(schema, id),
            Self::Slot(lease) => lease.view().relation_record(schema, id),
            Self::Absent(_) => None,
        }
    }

    /// Makes the record's symbol text available to `symbols`: the region's
    /// admission for whole custody, the decoded row's own symbols for a slot.
    pub fn admit_symbols(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        symbols: &crate::runtime::state::subsystems::services::symbol_table::RuntimeSymbolTable,
    ) -> Result<(), super::RelationalResidencyDemandFailure> {
        match self {
            Self::Region(lease) => lease.admit_symbols(execution, symbols),
            Self::Slot(lease) => {
                symbols.demand_symbol_ids(execution, lease.slot.0.required_symbols.iter().copied())
            }
            Self::Absent(_) => Ok(()),
        }
    }
}
