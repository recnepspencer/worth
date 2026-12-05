//! A live branch handle retains its real lease and proof-carried readmission phase.
use crate::branch::AdmittedSignalBranchBasis;
use crate::durability::{SignalDurableBranchDescriptor, SignalRecordedSourcePoint};
use worth_proof::{AuthorityMarker, HomeIncarnationFence, SignalBranchReadmitted};

#[derive(Debug)]
struct SignalBranchAdmissionCustody {
    basis: AdmittedSignalBranchBasis,
    point: SignalRecordedSourcePoint,
    fence: HomeIncarnationFence,
}
impl AuthorityMarker for SignalBranchAdmissionCustody {}
/// Runtime custody: the actual branch lease has a lifetime and releases on Drop.
/// Its pure phase is carried by worth-proof, not by a caller assertion.
#[derive(Debug)]
pub struct SignalDurableBranchHandle {
    phase: SignalBranchReadmitted<SignalBranchAdmissionCustody>,
}
impl SignalDurableBranchHandle {
    pub(in crate::branch::owner_services) fn from_owner(
        basis: AdmittedSignalBranchBasis,
        point: SignalRecordedSourcePoint,
        fence: HomeIncarnationFence,
    ) -> Self {
        Self {
            phase: SignalBranchReadmitted::from_owner(SignalBranchAdmissionCustody {
                basis,
                point,
                fence,
            }),
        }
    }
    pub fn descriptor(&self) -> &SignalDurableBranchDescriptor {
        self.phase.admission().point.descriptor()
    }
    pub fn source_point(&self) -> &SignalRecordedSourcePoint {
        &self.phase.admission().point
    }
    pub fn basis(&self) -> &AdmittedSignalBranchBasis {
        &self.phase.admission().basis
    }
    /// Descriptive binding for a grant issued by the installed composing owner.
    pub fn retirement_commitment(&self) -> [u8; 32] {
        let mut digest = worth_foundational::Sha256Digest::default();
        digest.update(b"worth:signal-branch-retirement:v1");
        digest.update(&self.source_point().reference().digest());
        digest.finish()
    }

    pub(in crate::branch::owner_services) fn into_basis(self) -> AdmittedSignalBranchBasis {
        self.phase.consume(|custody| custody.basis)
    }

    pub(in crate::branch::owner_services) fn fence(&self) -> HomeIncarnationFence {
        self.phase.admission().fence
    }
}
