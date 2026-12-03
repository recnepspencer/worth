//! Navigation audit and diagnostics use the result of the native move.
use worth_execution::report::Reportable as _;
use worth_runtime_world::facade::ProductBranchObservation;
use worth_store_application::{HomeBranchAudit, HomeBranchCustodyDenial};

use super::super::audit_trail::{BranchAuditOperation, BranchLabel};
use super::{BranchOperation, StepWay, UndoDenial};
use crate::program::InstallableProgram;

impl StepWay {
    const fn audited(self) -> BranchAuditOperation {
        match self {
            Self::Undo => BranchAuditOperation::Undo,
            Self::Redo => BranchAuditOperation::Redo,
        }
    }
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    pub(super) fn audit_moved_step(
        &self,
        way: StepWay,
        moved: &ProductBranchObservation,
    ) -> Option<String> {
        let operation = way.audited().code();
        self.tap_workspace_step(operation, moved);
        self.custody()
            .record_navigation_audit(
                self.execution,
                moved.lifecycle_incarnation().ordinal(),
                HomeBranchAudit {
                    principal: self.custody_principal(),
                    operation: operation.to_owned(),
                    branch: moved.branch_identity().name().as_str().to_owned(),
                    revision: Some(moved.reference_generation().get()),
                    refusal: None,
                },
            )
            .err()
            .map(|cause| cause.report_code().as_str().to_owned())
    }

    pub(super) fn audit_refused_step(
        &self,
        way: StepWay,
        refusal: &UndoDenial,
    ) -> Result<(), HomeBranchCustodyDenial> {
        self.custody().record_audit(
            self.execution,
            HomeBranchAudit {
                principal: self.custody_principal(),
                operation: way.audited().code().to_owned(),
                branch: self.label(BranchLabel::Branch(self.session.branch())),
                revision: None,
                refusal: Some(refusal.report_code().as_str().to_owned()),
            },
        )
    }
}
