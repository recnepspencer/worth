use std::cell::{Cell, RefCell};

use super::super::invariant_projection::WorthQueryInvariantProjectionWork;
use super::{WorthQueryApplicationInvariantError, WorthQueryInvariantAccessDenial};

/// One invocation's observations; views borrow it rather than resetting it.
#[derive(Default)]
pub struct InvariantReadObservation {
    work: Cell<WorthQueryInvariantProjectionWork>,
    access_veto: RefCell<Option<WorthQueryInvariantAccessDenial>>,
}

impl InvariantReadObservation {
    pub fn derived(&self, reads: worth_relational::facade::runtime::DerivedRelationReads) {
        self.record(|work| {
            work.record_adjacencies(reads.adjacency_lists, reads.relation_records);
            work.record_endpoints(reads.entity_records);
        });
    }
    pub fn from_preparation(reads: WorthQueryInvariantProjectionWork) -> Self {
        Self {
            work: Cell::new(reads),
            access_veto: RefCell::new(None),
        }
    }

    pub fn reads(&self) -> WorthQueryInvariantProjectionWork {
        self.work.get()
    }

    pub fn refuse_access(&self, veto: &WorthQueryInvariantAccessDenial) {
        self.access_veto
            .borrow_mut()
            .get_or_insert_with(|| veto.clone());
    }

    pub fn check_access<Cause>(&self) -> Result<(), WorthQueryApplicationInvariantError<Cause>> {
        match self.access_veto.borrow().as_ref() {
            Some(veto) => Err(WorthQueryApplicationInvariantError::Access(veto.clone())),
            None => Ok(()),
        }
    }

    pub fn walk(&self, reads: worth_relational::facade::runtime::StructuralWalkReads) {
        self.record(|work| {
            work.record_adjacencies(reads.adjacency_lists, reads.relation_records);
            work.record_endpoints(reads.entity_records);
        });
    }

    pub(super) fn reused_aggregate(&self) {
        self.record(|reads| reads.record_aggregate_lookup(true, 0));
    }

    pub(super) fn aggregate_work(&self, units: u64) {
        self.record(|reads| reads.record_aggregate_work(units));
    }

    pub fn adjacency(&self) {
        self.record(|reads| reads.record_adjacencies(1, 0));
    }

    pub fn edge(&self) {
        self.record(|reads| reads.record_edge());
    }

    pub fn endpoint(&self) {
        self.record(|reads| reads.record_endpoint());
    }

    pub fn field(&self) {
        self.record(|reads| reads.record_fields(1));
    }

    fn record(&self, record: impl FnOnce(&mut WorthQueryInvariantProjectionWork)) {
        let mut reads = self.work.get();
        record(&mut reads);
        self.work.set(reads);
    }
}
