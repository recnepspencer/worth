//! The input keys touched by one delivered relational commit.
use super::BridgeCorrespondenceDeliveryReceipt;
use crate::facade::BridgePreparedScopedSignalInvalidation;
use worth_relational::facade::history::{BranchId, CommitId};
use worth_signal::facade::{Aspect, CanonicalChangedRegions, NodeId};

/// The source truth of a Signal input. The branch is the lower runtime's
/// authoritative identity, independent of the node's allocation namespace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum BridgeSignalInputTruthClass<'a> {
    Branched(&'a BranchId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BridgeSignalInputKey<'a> {
    pub truth_class: BridgeSignalInputTruthClass<'a>,
    pub graph_instance: u64,
    pub node: NodeId,
    pub aspect: Aspect,
}

/// A borrowed delta for one delivered correspondence. Construction is constant
/// time and iteration visits only the Signal targets admitted for this receipt.
pub struct BridgeBranchSignalInputChanges<'a> {
    branch: &'a BranchId,
    commit: CommitId,
    signal: &'a BridgePreparedScopedSignalInvalidation,
}

impl<'a> BridgeBranchSignalInputChanges<'a> {
    pub const fn branch(&self) -> &'a BranchId {
        self.branch
    }

    pub const fn branch_head_commit(&self) -> CommitId {
        self.commit
    }

    pub fn keys(
        &self,
    ) -> impl ExactSizeIterator<Item = (BridgeSignalInputKey<'a>, &'a CanonicalChangedRegions)> + '_
    {
        let truth_class = BridgeSignalInputTruthClass::Branched(self.branch);
        let graph_instance = self.signal.graph_instance_id();
        self.signal
            .target_changes()
            .map(move |(node, aspect, regions)| {
                (
                    BridgeSignalInputKey {
                        truth_class,
                        graph_instance,
                        node,
                        aspect,
                    },
                    regions,
                )
            })
    }
}

impl BridgeCorrespondenceDeliveryReceipt {
    /// Return the changed Signal inputs of this exact relational commit.
    /// A receipt without relational truth or without Signal delivery has no delta.
    pub fn changed_branch_signal_inputs(&self) -> Option<BridgeBranchSignalInputChanges<'_>> {
        let change_set = self.change_set();
        Some(BridgeBranchSignalInputChanges {
            branch: change_set.branch_identity().branch_id()?,
            commit: change_set.commit_identity().commit_id()?,
            signal: self.prepared_signal_invalidation()?,
        })
    }
}
