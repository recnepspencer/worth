//! What a principal may be shown of a diff or a preview.

use worth_query_execution::facade::application_home_integration::{
    admit_disclosure, WorthQueryAdmittedDisclosure, WorthQueryDisclosureGrant,
};
use worth_query_execution::facade::branch_merge::{
    WorthQueryBranchMergeDenial, WorthQueryDisclosureScope,
};

use super::decision::BranchOperation;
use super::{BranchAbility, BranchDenial};
use crate::program::InstallableProgram;

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    /// Admit the whole product. A merge, a pick and a revert read and write all of
    /// it, and so need the abilities that grant all of it.
    pub(super) fn admit_whole(&self) -> Result<WorthQueryAdmittedDisclosure, BranchDenial> {
        self.require(BranchAbility::ReadBranches)?;
        self.require(BranchAbility::Merge)?;
        let grant = WorthQueryDisclosureGrant {
            whole: true,
            scopes: Vec::new(),
        };
        self.admit(None, &grant)
    }

    /// Admit `declared`, where the principal's scopes cover it. No head is
    /// observed and no record read, so a refusal is the same whatever they hold.
    pub(super) fn admit_scope(
        &self,
        declared: &WorthQueryDisclosureScope<P::Schema>,
    ) -> Result<WorthQueryAdmittedDisclosure, BranchDenial> {
        let reads = self.granted(BranchAbility::ReadBranches)?;
        let grant = WorthQueryDisclosureGrant {
            whole: reads && self.granted(BranchAbility::Merge)?,
            scopes: self.granted_scopes()?,
        };
        self.admit(Some(declared), &grant)
    }

    fn admit(
        &self,
        declared: Option<&WorthQueryDisclosureScope<P::Schema>>,
        grant: &WorthQueryDisclosureGrant<'_, P::Schema>,
    ) -> Result<WorthQueryAdmittedDisclosure, BranchDenial> {
        admit_disclosure(self.graph, declared, grant).map_err(|cause| match cause {
            WorthQueryBranchMergeDenial::DisclosureInsufficient => {
                BranchDenial::DisclosureInsufficient
            }
            cause => BranchDenial::Merge(cause),
        })
    }
}
