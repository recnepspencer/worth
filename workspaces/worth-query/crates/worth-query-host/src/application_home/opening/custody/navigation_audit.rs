//! Restore the branch audit projection of each committed World navigation.
use super::{DirectoryHome, HomeCustodyReadmissionDenial as Denial};
use crate::application_home::{HomeBranchAudit, HomeCustodyPrincipal};
use worth_execution::ExecutionRequest;

pub(super) fn reconcile(
    home: &DirectoryHome,
    custody: &crate::application_home::HomeBranchCustody,
    request: &ExecutionRequest<'_, '_>,
) -> Result<(), Denial> {
    let recovered = home
        .world()
        .branch_port()
        .recovered_navigation_audits()
        .map_err(Denial::WorkspaceNavigationAudit)?;
    for audit in recovered {
        let recorded = HomeBranchAudit {
            principal: HomeCustodyPrincipal::new(
                audit.principal.issuer().to_owned(),
                audit.principal.subject().to_owned(),
            ),
            operation: if audit.rewound { "undo" } else { "redo" }.to_owned(),
            branch: audit.branch,
            revision: Some(audit.revision),
            refusal: None,
        };
        custody
            .record_navigation_audit(request, audit.incarnation, recorded)
            .map_err(Denial::BranchCustody)?;
    }
    Ok(())
}
