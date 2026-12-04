use crate::basis::WorthQueryProductBranchAdmissionRefusalKind as AdmissionRefusal;
use crate::domain_computation::execution_runtime::product_world::OwnerCleanupRetirements;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_installation::facade::ApplicationSchema;

use super::super::super::super::operation_recovery::{
    sealed, RecoverableOperation, Recovery, RecoveryFailure, RecoveryOutcome, RecoveryRelease,
    RecoveryReleaseFailure, RecoveryStage,
};
use super::{
    BranchSetAdoptionResolution, WorthQueryBranchSetAdoptionCancellation,
    WorthQueryPreparedBranchSetAdoption,
};
use crate::basis::{WorthQueryProductBranch, WorthQueryProductBranchAdmissionDenial};
use crate::domain_computation::execution_runtime::product_world::WorthQueryProductBranchOwnerCleanupReceipt;
use crate::domain_computation::primary_graph::{
    BranchAdoption, WorthQueryPrimaryGraphApplicationRuntime, WorthQueryUnpublishedBranchAdoption,
};

use super::super::progress::WorthQueryBranchSetAdoptionProgress;

pub(in crate::domain_computation::primary_graph::product_operation) enum BranchSetAdoptionCustody {
    Unpublished(WorthQueryUnpublishedBranchAdoption),
    Recovery(Recovery<BranchAdoption>),
}

/// Completes one blocked branch while preserving the branch set's prefix and suffix.
pub struct BranchSetAdoption {
    branch: WorthQueryProductBranch,
    adoption: WorthQueryPreparedBranchSetAdoption,
}

impl sealed::Sealed for BranchSetAdoption {
    type Custody = BranchSetAdoptionCustody;
}

impl RecoverableOperation for BranchSetAdoption {
    type Output = WorthQueryPreparedBranchSetAdoption;
    type Denial = BranchSetAdoptionDenial;
    type Unpublished = Recovery<Self>;
    type Released = (
        WorthQueryBranchSetAdoptionCancellation,
        WorthQueryProductBranchOwnerCleanupReceipt,
    );
    type ReleaseContext = WorthQueryBranchSetAdoptionCancellation;
}

/// Selection or execution stopped before the blocked branch completed.
#[derive(Debug)]
pub enum BranchSetAdoptionDenial {
    ProductSelection(WorthQueryProductBranchAdmissionDenial),
    Branch(RecoveryStage<BranchAdoption>),
}

impl Recovery<BranchSetAdoption> {
    fn unpublished(
        branch: WorthQueryProductBranch,
        adoption: WorthQueryPreparedBranchSetAdoption,
        unpublished: WorthQueryUnpublishedBranchAdoption,
    ) -> Self {
        Self::new(
            BranchSetAdoption { branch, adoption },
            BranchSetAdoptionCustody::Unpublished(unpublished),
        )
    }

    fn retained(
        branch: WorthQueryProductBranch,
        adoption: WorthQueryPreparedBranchSetAdoption,
        recovery: Recovery<BranchAdoption>,
    ) -> Self {
        Self::new(
            BranchSetAdoption { branch, adoption },
            BranchSetAdoptionCustody::Recovery(recovery),
        )
    }

    pub const fn branch(&self) -> WorthQueryProductBranch {
        self.operation.branch
    }

    /// Returns completed dispositions before the branch under recovery.
    /// That branch's disposition remains in this recovery's separate custody.
    pub fn progress(&self) -> &[WorthQueryBranchSetAdoptionProgress] {
        self.operation.adoption.progress()
    }

    pub fn pending_branches(&self) -> impl Iterator<Item = WorthQueryProductBranch> + '_ {
        self.operation.adoption.pending_branches()
    }

    fn into_parts(
        self,
    ) -> (
        WorthQueryProductBranch,
        WorthQueryPreparedBranchSetAdoption,
        Recovery<BranchAdoption>,
    ) {
        let recovery = match self.state {
            BranchSetAdoptionCustody::Unpublished(unpublished) => unpublished.into_recovery(),
            BranchSetAdoptionCustody::Recovery(recovery) => recovery,
        };
        (self.operation.branch, self.operation.adoption, recovery)
    }
}

impl WorthQueryPreparedBranchSetAdoption {
    /// Transfers the blocking unpublished terminal into a recovery object that
    /// keeps the performed prefix and untouched suffix inseparable from it.
    pub fn begin_recovery(mut self) -> Result<Recovery<BranchSetAdoption>, Self> {
        if !matches!(
            self.resolution_required,
            Some(BranchSetAdoptionResolution::ProductUnpublished(_))
        ) {
            return Err(self);
        }
        let Some(progress) = self.progress.pop() else {
            return Err(self);
        };
        match progress {
            WorthQueryBranchSetAdoptionProgress::ProductUnpublished { branch, adoption } => Ok({
                self.resolution_required = None;
                Recovery::<BranchSetAdoption>::unpublished(branch, self, adoption)
            }),
            progress => {
                self.progress.push(progress);
                Err(self)
            }
        }
    }
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn recover_branch_set_adoption(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        recovery: Recovery<BranchSetAdoption>,
        principal: &worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
    ) -> Result<RecoveryOutcome<BranchSetAdoption>, RecoveryFailure<BranchSetAdoption>> {
        let phase_request =
            match execution_request_for(phase, self.inner.runtime.product_runtime_ref()) {
                Ok(request) => request,
                Err(_) => {
                    return Err(recovery.fail(RecoveryStage::Operation(
                        BranchSetAdoptionDenial::ProductSelection(
                            WorthQueryProductBranchAdmissionDenial::Refused(
                                AdmissionRefusal::ForeignPhase,
                            ),
                        ),
                    )));
                }
            };
        let execution = &phase_request;
        let (branch, adoption, recovery) = recovery.into_parts();
        let selected = match self.on_branch(branch).select_with_request(execution) {
            Ok(selected) => selected,
            Err(denial) => {
                return Err(
                    Recovery::<BranchSetAdoption>::retained(branch, adoption, recovery).fail(
                        RecoveryStage::Operation(BranchSetAdoptionDenial::ProductSelection(denial)),
                    ),
                );
            }
        };
        let recovered = selected
            .recover_branch_adoption_authorized_in_advancement(phase, recovery, principal, request);
        match recovered {
            Ok(outcome) => Ok(outcome.map_scope(
                (branch, adoption),
                |(branch, mut adoption), performed| {
                    adoption
                        .progress
                        .push(WorthQueryBranchSetAdoptionProgress::Performed {
                            branch,
                            adoption: performed,
                        });
                    adoption
                },
                |(branch, adoption), recovery| {
                    Recovery::<BranchSetAdoption>::retained(branch, adoption, recovery)
                },
                |(branch, adoption), next| {
                    Recovery::<BranchSetAdoption>::unpublished(branch, adoption, next)
                },
            )),
            Err(failure) => {
                let (stage, recovery) = failure.into_parts();
                Err(
                    Recovery::<BranchSetAdoption>::retained(branch, adoption, recovery).fail(
                        RecoveryStage::Operation(BranchSetAdoptionDenial::Branch(stage)),
                    ),
                )
            }
        }
    }
}

mod release;
