//! A fork's durable original can settle after its reader lease has ended.

use crate::application_home::HomeForkPhase;
use worth_foundational::facade::ProgramSupportObligationIdentity;
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_execution::facade::{
    application_home_integration::home_product_branch, product::WorthQueryProductBranch,
};
use worth_query_publication::facade::host_integration::{
    open_expired_fork_settlement, WorthQueryExpiredForkOriginalSettlement,
};

use super::fork::require_forker;
use super::maintenance::require_active_lease;
use super::{ForkDenial, SessionBranches};
use crate::application_home::branch_catalog::{BranchAbility, BranchDenial};
use crate::program::InstallableProgram;

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// Withdraw a durable original whose journal proves it published no effect.
    /// Only the forker can recover it, with fresh whole-product disclosure in
    /// that environment. This entry issues no fork reader session.
    pub fn withdraw_expired_fork_original(
        &self,
        name: &str,
        identity: ProgramSupportObligationIdentity,
    ) -> Result<(), ForkDenial> {
        let withdrawn = self.with_expired_fork_original(name, identity, |settlement| {
            settlement
                .withdraw_no_effect(self.session.home.runtime())
                .map_err(ForkDenial::Original)
        })??;
        if withdrawn {
            Ok(())
        } else {
            Err(ForkDenial::OriginalClose(
                worth_query_publication::facade::application_entry::WorthQueryOperationCloseDenial::NativeObligationRetained,
            ))
        }
    }

    /// Lend recovery authority for one exact original to its native delivery owner.
    /// The loan ends with the callback. An opaque native owner can be carried
    /// to the next call and exposes only the original's settlement operations.
    pub fn with_expired_fork_original<T>(
        &self,
        name: &str,
        identity: ProgramSupportObligationIdentity,
        settle: impl for<'call> FnOnce(WorthQueryExpiredForkOriginalSettlement<'call, P::Schema>) -> T,
    ) -> Result<T, ForkDenial> {
        let session = self.session;
        let principal = session.call_principal();
        let scope = session.fresh_scope();
        let branch = self.admit_expired_original_branch(name, &principal, &scope)?;
        let request = session.request_as(&principal, &scope).on_branch(branch);
        let recovery = open_expired_fork_settlement(identity, &request, session.home.runtime())
            .map_err(ForkDenial::Original)?;
        Ok(settle(recovery))
    }

    fn admit_expired_original_branch(
        &self,
        name: &str,
        principal: &WorthQueryAuthenticatedExternalPrincipal<P::Schema>,
        scope: &WorthQueryRequestScope,
    ) -> Result<WorthQueryProductBranch, ForkDenial> {
        self.settled_in(scope, |settlement| {
            settlement.settle_interrupted()?;
            let catalog = settlement.environments.catalog();
            let entry = catalog.named(name)?.ok_or(ForkDenial::NotFound)?;
            require_forker(&entry.manifest, principal)?;
            if entry.phase != HomeForkPhase::Published {
                return Err(ForkDenial::ForkExpired);
            }
            match require_active_lease(settlement.graph, &catalog.retention()?, &entry) {
                Err(ForkDenial::ForkExpired) => {}
                Ok(_) => return Err(ForkDenial::LeaseStillActive),
                Err(cause) => return Err(cause),
            }
            let branch = settlement
                .environments
                .working_branch(&entry)
                .map(home_product_branch)
                .ok_or(ForkDenial::ForkExpired)?;
            let request = self.session.request_as(principal, scope).on_branch(branch);
            let authorization =
                self.session
                    .home
                    .branch_authorization()
                    .ok_or(ForkDenial::Origin(BranchDenial::AbilityNotDeclared(
                        BranchAbility::ReadBranches,
                    )))?;
            authorization
                .require(BranchAbility::ReadBranches, &request, settlement.phase)
                .map_err(ForkDenial::Origin)?;
            Ok(branch)
        })
    }
}
