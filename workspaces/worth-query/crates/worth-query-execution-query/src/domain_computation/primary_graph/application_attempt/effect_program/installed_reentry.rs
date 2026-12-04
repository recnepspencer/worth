//! Installed admission authority at typed effect-program re-entry.
use super::*;
use crate::domain_computation::authorization::{BrandTag, WorthQueryAdmittedOperation};
use crate::domain_computation::execution_runtime::{
    product_world::WorthQueryProductRuntime, WorthQueryRuntimeAuthorityIdentity,
};
use crate::domain_computation::primary_graph::WorthQueryAdvancementDenialCommitExt as _;
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationCommitDenial, WorthQueryApplicationCommitOutcome,
};
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use worth_query_execution_attempt::facade::ports::{
    CompleteReadSetInternalPort as _, EffectProgramInternalPort as _,
};
use worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;
use worth_query_installation::facade::InstalledOperationCatalog;

use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial;
use worth_query_installation::facade::ApplicationSchemaBindingIdentity;

/// Opaque entry refusal. Its causes cannot contain a landed receipt or cleanup
/// outcome; only real entry validation and advancement construct this value.
#[derive(Debug)]
pub struct WorthQueryCommitEntryRefusal {
    cause: CommitEntryCause,
}
#[derive(Debug)]
enum CommitEntryCause {
    Installation(WorthQueryApplicationCommitDenial),
    Authorization(WorthQueryOperationAuthorizationDenial),
    Advancement(worth_query_execution_contracts::facade::WorthQueryAdvancementDenial),
}
impl WorthQueryCommitEntryRefusal {
    fn installation(cause: WorthQueryApplicationCommitDenial) -> Self {
        Self {
            cause: CommitEntryCause::Installation(cause),
        }
    }
    fn authorization(cause: WorthQueryOperationAuthorizationDenial) -> Self {
        Self {
            cause: CommitEntryCause::Authorization(cause),
        }
    }
    pub fn from_advancement(
        cause: worth_query_execution_contracts::facade::WorthQueryAdvancementDenial,
    ) -> Self {
        Self {
            cause: CommitEntryCause::Advancement(cause),
        }
    }
    pub fn into_outcome(self) -> WorthQueryApplicationCommitOutcome {
        match self.cause {
            CommitEntryCause::Installation(cause) => {
                WorthQueryApplicationCommitOutcome::Denied(cause)
            }
            CommitEntryCause::Authorization(cause) => current_authority_outcome(cause),
            CommitEntryCause::Advancement(cause) => cause.into_commit_outcome(),
        }
    }
}

pub(crate) fn validate_commit_program(
    product: &WorthQueryProductRuntime,
    authority: WorthQueryRuntimeAuthorityIdentity,
    operations: &InstalledOperationCatalog,
    phase: Option<&WorthQueryAdvancementPhase<'_>>,
    core: &WorthQueryAdmittedOperation,
    tag: &BrandTag,
    binding: &ApplicationSchemaBindingIdentity,
) -> Result<(), WorthQueryCommitEntryRefusal> {
    core.refuse_stale_home_authority(product.owner_ref().owner_identity())
        .map_err(WorthQueryCommitEntryRefusal::authorization)?;
    validate_commit_phase(product, phase)?;
    validate_commit_installation(authority, operations, core, tag, binding)
        .map_err(WorthQueryCommitEntryRefusal::installation)?;
    core.validate_current_authority()
        .map_err(WorthQueryCommitEntryRefusal::authorization)
}
pub(crate) fn validate_commit_lapse_in_advancement(
    product: &WorthQueryProductRuntime,
    phase: &WorthQueryAdvancementPhase<'_>,
    core: &WorthQueryAdmittedOperation,
) -> Result<(), WorthQueryCommitEntryRefusal> {
    core.refuse_stale_home_authority(product.owner_ref().owner_identity())
        .map_err(WorthQueryCommitEntryRefusal::authorization)?;
    validate_commit_phase(product, Some(phase))?;
    core.validate_current_authority()
        .map_err(WorthQueryCommitEntryRefusal::authorization)
}
fn validate_commit_phase(
    product: &WorthQueryProductRuntime,
    phase: Option<&WorthQueryAdvancementPhase<'_>>,
) -> Result<(), WorthQueryCommitEntryRefusal> {
    if let Some(phase) = phase {
        execution_request_for(phase, product).map_err(|cause| {
            WorthQueryCommitEntryRefusal::from_advancement(
                worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::from(cause),
            )
        })?;
    }
    Ok(())
}
fn validate_commit_installation(
    authority: WorthQueryRuntimeAuthorityIdentity,
    operations: &InstalledOperationCatalog,
    core: &WorthQueryAdmittedOperation,
    tag: &BrandTag,
    binding: &ApplicationSchemaBindingIdentity,
) -> Result<(), WorthQueryApplicationCommitDenial> {
    core.validate_installed_entry_with_tag(tag, authority, binding, operations)
        .map_err(installation_denial)
}
fn installation_denial(
    denial: WorthQueryOperationAuthorizationDenial,
) -> WorthQueryApplicationCommitDenial {
    WorthQueryApplicationCommitDenial::request_authority_denied(
        WorthQueryApplicationCommitDenialStage::DecisionReadSet,
        &denial,
    )
}
fn current_authority_outcome(
    denial: WorthQueryOperationAuthorizationDenial,
) -> WorthQueryApplicationCommitOutcome {
    super::super::provider_execution::commit_outcome_from_authorization_denial(
        denial,
        WorthQueryApplicationCommitDenialStage::DecisionReadSet,
    )
}

pub trait EffectProgramInstalledEntryExt {
    fn validate_installed_entry(
        &self,
        authority: WorthQueryRuntimeAuthorityIdentity,
        operations: &InstalledOperationCatalog,
        binding: &ApplicationSchemaBindingIdentity,
    ) -> Result<(), WorthQueryOperationAuthorizationDenial>;
}

impl<Schema, Operation, Input, Scope> EffectProgramInstalledEntryExt
    for WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>
{
    #[inline]
    fn validate_installed_entry(
        &self,
        authority: WorthQueryRuntimeAuthorityIdentity,
        operations: &InstalledOperationCatalog,
        binding: &ApplicationSchemaBindingIdentity,
    ) -> Result<(), WorthQueryOperationAuthorizationDenial> {
        self.read_set()
            .admission()
            .validate_installed_entry(authority, binding, operations)
    }
}
