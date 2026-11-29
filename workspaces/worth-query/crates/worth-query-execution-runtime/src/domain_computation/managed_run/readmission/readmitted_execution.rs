use super::super::{WorthQueryActiveDirectGraphExecution, WorthQueryActiveWorkflowGraphExecution};
use super::WorthQueryReadmissionEvidence;

pub type WorthQueryReadmittedDirectGraphExecution =
    ReadmittedGraphExecution<WorthQueryActiveDirectGraphExecution>;
pub type WorthQueryReadmittedWorkflowGraphExecution =
    ReadmittedGraphExecution<WorthQueryActiveWorkflowGraphExecution>;

#[must_use = "a readmitted execution must enter the managed-run lifecycle"]
pub struct ReadmittedGraphExecution<Active> {
    active: Active,
    evidence: WorthQueryReadmissionEvidence,
}

impl<Active> ReadmittedGraphExecution<Active> {
    pub(super) fn new(active: Active, evidence: WorthQueryReadmissionEvidence) -> Self {
        Self { active, evidence }
    }

    pub const fn readmission_evidence(&self) -> WorthQueryReadmissionEvidence {
        self.evidence
    }

    pub const fn active(&self) -> &Active {
        &self.active
    }

    pub fn into_active(self) -> Active {
        self.active
    }
}
