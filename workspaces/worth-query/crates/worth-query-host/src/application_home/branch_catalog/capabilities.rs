//! Which branch abilities a session's principal holds, asked without trying them.

use super::decision::{operate, BranchOperation};
use super::{BranchAbility, BranchDenial};
use crate::application_home::environment_fork::SessionBranches;
use crate::program::InstallableProgram;

/// The branch abilities the session's principal holds on the serving branch.
///
/// Every flag is `false` where the program declares no branch authorization,
/// or does not name that ability. It names no branch.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BranchCapabilitySummary {
    pub branch_authorization_configured: bool,
    pub read_branches: bool,
    pub create_branch: bool,
    pub delete_branch: bool,
    pub tag_frontier: bool,
    pub merge: bool,
    pub administer_branch_protection: bool,
}

impl BranchCapabilitySummary {
    /// Whether the principal may see whole-product branch activity.
    pub const fn can_read_branches(&self) -> bool {
        self.read_branches
    }
}

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// Ask each declared branch ability of the session's principal on the
    /// serving branch. An ability it does not hold reports `false`, never a
    /// refusal; a refusal means the question itself could not be asked.
    pub fn capabilities(&self) -> Result<BranchCapabilitySummary, BranchDenial> {
        if P::branch_authorization().is_none() {
            return Ok(BranchCapabilitySummary::default());
        }
        operate(self.session, summarize)
    }
}

fn summarize<P: InstallableProgram>(
    operation: &BranchOperation<'_, '_, P>,
) -> Result<BranchCapabilitySummary, BranchDenial> {
    Ok(BranchCapabilitySummary {
        branch_authorization_configured: true,
        read_branches: operation.granted(BranchAbility::ReadBranches)?,
        create_branch: operation.granted(BranchAbility::CreateBranch)?,
        delete_branch: operation.granted(BranchAbility::DeleteBranch)?,
        tag_frontier: operation.granted(BranchAbility::TagFrontier)?,
        merge: operation.granted(BranchAbility::Merge)?,
        administer_branch_protection: operation
            .granted(BranchAbility::AdministerBranchProtection)?,
    })
}
