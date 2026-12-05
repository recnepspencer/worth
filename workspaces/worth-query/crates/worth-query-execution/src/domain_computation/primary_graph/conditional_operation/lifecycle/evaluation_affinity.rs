use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_runtime_bridge::facade::BridgeConditionalSignalBasisBinding;

/// Identifies the World selection used to build a conditional evaluation.
/// The Signal binding retains execution authority. The World identity and
/// Relational ceiling describe that selection without pinning its history.
pub(in crate::domain_computation::primary_graph::conditional_operation) struct WorthQueryConditionalEvaluationAffinity
{
    identity: crate::basis::WorthQueryProductBranchReadIdentity,
    relational_commit_ceiling: Option<worth_relational::facade::history::CommitId>,
    signal_basis: BridgeConditionalSignalBasisBinding,
}

impl WorthQueryConditionalEvaluationAffinity {
    pub(super) fn new(
        product: &crate::basis::WorthQueryProductBranchLease,
        signal_basis: BridgeConditionalSignalBasisBinding,
    ) -> Self {
        use worth_foundational::facade::FoundationalBranchTarget;
        use worth_relational::facade::history::CommitId;

        let relational_commit_ceiling =
            match product.relational_basis_descriptor().reference().target() {
                FoundationalBranchTarget::Empty => None,
                FoundationalBranchTarget::Basis(target) => {
                    Some(CommitId(target.selected_commit_id()))
                }
            };
        Self {
            identity: crate::basis::WorthQueryProductBranchReadIdentity::from_observation(
                product.observation(),
            ),
            relational_commit_ceiling,
            signal_basis,
        }
    }

    pub(super) fn identity(&self) -> &crate::basis::WorthQueryProductBranchReadIdentity {
        &self.identity
    }

    pub(super) fn is_predecessor_of(
        &self,
        candidate: &crate::basis::WorthQueryProductBranchReadIdentity,
    ) -> bool {
        self.identity.branch_identity() == candidate.branch_identity()
            && self.identity.lifecycle_incarnation() == candidate.lifecycle_incarnation()
            && self.identity.position() < candidate.position()
    }

    pub(super) fn relational_commit_ceiling(
        &self,
    ) -> Option<worth_relational::facade::history::CommitId> {
        self.relational_commit_ceiling
    }

    pub(super) fn signal_basis(&self) -> &BridgeConditionalSignalBasisBinding {
        &self.signal_basis
    }
}
