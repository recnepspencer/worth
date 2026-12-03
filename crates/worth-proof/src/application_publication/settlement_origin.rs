//! Attestation by the installed application owner for branch settlement judgment.
use super::{InstalledApplicationPublicationAuthority, InstalledApplicationPublicationOwner};
use std::sync::Arc;

/// A branch basis as selected by the owner for this judgment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BranchSettlementTarget {
    pub runtime_instance: u64,
    pub root: u64,
    pub truth_version: u64,
}

/// Permission to judge transfer of already-authored records at the target.
/// The installed counterpart authenticates the issuer before Native stages it.
///
/// ```compile_fail,E0451
/// use worth_proof::{AdmittedBranchSettlement, BranchSettlementTarget};
/// let _forged = AdmittedBranchSettlement {
///     occurrence: std::sync::Arc::new(()),
///     target: BranchSettlementTarget { runtime_instance: 1, root: 1, truth_version: 1 },
/// };
/// ```
#[derive(Debug)]
pub struct AdmittedBranchSettlement {
    occurrence: Arc<()>,
    target: BranchSettlementTarget,
}

impl InstalledApplicationPublicationOwner {
    pub fn admit_branch_settlement(
        &self,
        target: BranchSettlementTarget,
    ) -> AdmittedBranchSettlement {
        AdmittedBranchSettlement {
            occurrence: Arc::clone(&self.occurrence),
            target,
        }
    }
}

impl InstalledApplicationPublicationAuthority {
    pub fn admits_branch_settlement(
        &self,
        proof: &AdmittedBranchSettlement,
        target: BranchSettlementTarget,
    ) -> bool {
        proof.target == target && Arc::ptr_eq(&self.occurrence, &proof.occurrence)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settlement_authority_is_bound_to_its_issuer_and_selected_basis() {
        let genuine = InstalledApplicationPublicationOwner::fresh();
        let foreign = InstalledApplicationPublicationOwner::fresh();
        let target = BranchSettlementTarget {
            runtime_instance: 7,
            root: 5,
            truth_version: 3,
        };
        let proof = genuine.admit_branch_settlement(target);
        assert!(genuine.authority().admits_branch_settlement(&proof, target));
        assert!(!foreign.authority().admits_branch_settlement(&proof, target));
        assert!(!genuine.authority().admits_branch_settlement(
            &proof,
            BranchSettlementTarget {
                truth_version: 4,
                ..target
            },
        ));
    }
}
