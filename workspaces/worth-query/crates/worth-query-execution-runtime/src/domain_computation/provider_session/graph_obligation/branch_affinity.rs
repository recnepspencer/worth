use std::sync::Arc;

use crate::domain_computation::primary_graph::WorthQueryApplicationBasisIdentity;
use worth_relational::facade::history::BranchId;
use worth_relational::facade::snapshots::SnapshotHandle;
use worth_runtime_bridge::facade::TruthBranchIdentity;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryGraphWorkBranchAffinity {
    truth: TruthBranchIdentity,
}

impl WorthQueryGraphWorkBranchAffinity {
    pub(super) fn from_query_basis(basis: &WorthQueryApplicationBasisIdentity) -> Self {
        Self::from_relational_branch(basis.descriptor().shared_branch_id())
    }

    pub(super) fn from_snapshot(snapshot: &SnapshotHandle) -> Self {
        Self::from_relational_branch(snapshot.shared_branch_id())
    }

    pub(super) fn from_product(product: &crate::basis::WorthQueryProductObservationLease) -> Self {
        Self::from_relational_branch(product.relational_basis_descriptor().shared_branch_id())
    }

    fn from_relational_branch(branch: &Arc<BranchId>) -> Self {
        Self {
            truth: TruthBranchIdentity::relational(Arc::clone(branch)),
        }
    }

    pub fn relational(&self) -> &BranchId {
        self.truth
            .branch_id()
            .expect("graph work has a Relational branch")
    }

    pub const fn truth(&self) -> &TruthBranchIdentity {
        &self.truth
    }

    pub(super) fn admits_query_basis(&self, basis: &WorthQueryApplicationBasisIdentity) -> bool {
        basis.branch_id() == self.relational()
    }

    pub(super) fn admits_snapshot(&self, snapshot: &SnapshotHandle) -> bool {
        snapshot.branch_id() == self.relational()
    }
}

mod court_doors_for_test;
