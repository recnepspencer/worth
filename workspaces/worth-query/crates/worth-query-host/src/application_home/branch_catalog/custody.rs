//! A branch operation's view of its Home's durable branch custody.

use std::sync::Arc;

use worth_foundational::Sha256Digest;
use worth_runtime_world::facade::ProductBranchIncarnation;
use worth_store_application::{HomeBranchCustody, HomeCustodyPrincipal};

use super::decision::BranchOperation;
use super::review::BranchRequestKey;
use super::BranchDenial;
use crate::program::InstallableProgram;

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    pub(super) fn custody(&self) -> &Arc<HomeBranchCustody> {
        self.session.home.environments().branch_custody()
    }

    /// The operation's principal, as custody records who acted.
    pub(super) fn custody_principal(&self) -> HomeCustodyPrincipal {
        let principal = self.session.call_principal();
        let identity = principal.identity();
        HomeCustodyPrincipal::new(identity.issuer().to_owned(), identity.subject().to_owned())
    }

    /// The principal's key for one kind of request: two principals' equal keys,
    /// or one principal's keys for different requests, never meet.
    pub(super) fn request_digest(&self, purpose: &[u8], key: &BranchRequestKey) -> [u8; 32] {
        let principal = self.session.call_principal();
        let identity = principal.identity();
        let mut digest = Sha256Digest::default();
        for part in [
            purpose,
            identity.issuer().as_bytes(),
            identity.subject().as_bytes(),
            key.as_str().as_bytes(),
        ] {
            digest.update(&(part.len() as u64).to_le_bytes());
            digest.update(part);
        }
        digest.finish()
    }

    /// Release the redo tip `branch` pins, if it was rewound: the branch no
    /// longer leads back to it.
    pub(super) fn release_redo_tip(&self, branch: u64) -> Result<(), BranchDenial> {
        Ok(self.custody().release_redo_tip(self.execution, branch)?)
    }

    /// The live branch occurrence a custody record names. One deleted, or cut
    /// again under its name, is not it.
    pub(super) fn occurrence_of(
        &self,
        ordinal: u64,
    ) -> Result<ProductBranchIncarnation, BranchDenial> {
        self.installed_branches()?
            .into_iter()
            .filter(|branch| !branch.is_archived())
            .map(|branch| branch.lifecycle_incarnation())
            .find(|occurrence| occurrence.ordinal() == ordinal)
            .ok_or(BranchDenial::BranchIncarnationMismatch)
    }
}

pub(crate) fn release_superseded_redo_tip(
    environments: &crate::application_home::environment_fork::EnvironmentForks,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    branch: u64,
    committed: u64,
) {
    let _ = environments
        .branch_custody()
        .release_superseded_redo_tip(execution, branch, committed);
}
