//! Runtime, root and original-observation checks for detached fixed outputs.
use super::{RootConnection, WorthQueryProgramApplicationRuntime};
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationRequiredOutputConnection, WorthQueryOutputDemandDenial,
    WorthQueryOutputDemandDenialKind, WorthQueryPreparedRequiredOutputSource,
};
use crate::equality_type_id::EqualityTypeId as TypeId;
use worth_query_declaration::facade::application_program::{
    ApplicationOutputGraphShape, ApplicationProgramDefinition,
};
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionRefusalKind as PrincipalRefusal;
use worth_query_execution_lineage::facade::ports::PreparedRequiredOutputSourceInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_runtime::facade::ports::ProductBranchInternalPort as _;
impl<Schema, Program> WorthQueryProgramApplicationRuntime<Schema, Program>
where
    Schema: ApplicationSchema + 'static,
    Program: ApplicationProgramDefinition<Schema>,
{
    /// Checks retained required-source custody before a detached continuation
    /// reads or mutates any program state. This validates existing authority;
    /// it neither duplicates the prepared token nor recovers roots from a receipt.
    pub fn validate_required_program_source<Root>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        _: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        prepared: &WorthQueryPreparedRequiredOutputSource,
        receipt: &crate::domain_computation::primary_graph::WorthQueryOutputSourceEvidence,
        observation: &crate::domain_computation::primary_graph::WorthQueryApplicationReadObservation,
        principal: &worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
        branch: crate::basis::WorthQueryProductBranch,
    ) -> Result<(), WorthQueryOutputDemandDenial>
    where
        Root: ApplicationOutputGraphShape<Schema>
            + worth_query_declaration::facade::application_program::ApplicationRequiredOutputRoot,
        RootConnection<Schema, Root>: WorthQueryApplicationRequiredOutputConnection<Schema>,
    {
        let phase_request = match execution_request_for(phase, self.backing.runtime().inner.runtime.product_runtime_ref()) {
            Ok(request) => request,
            Err(cause) => return Err(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial::new(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind::ExecutionRequest(cause.into()), "program-source-phase")),
        };
        let execution = &phase_request;

        if !self.contains_output_root::<Root>() {
            return Err(WorthQueryOutputDemandDenial::new(
                WorthQueryOutputDemandDenialKind::ForeignDemand,
                "required root is not installed",
            ));
        }
        if prepared.runtime_authority()
            != self
                .backing
                .runtime()
                .inner
                .runtime
                .authority_identity()
                .as_u64()
            || prepared.source_commit() != receipt.source_commit()
            || prepared.source_commit() != observation.selected_commit()
            || prepared.product_occurrence() != observation.branch_incarnation()
            || branch.occurrence() != observation.branch_incarnation()
        {
            return Err(WorthQueryOutputDemandDenial::new(
                WorthQueryOutputDemandDenialKind::ForeignSource,
                "required continuation differs from its original runtime or publication",
            ));
        }
        // Retained observations remain readable after retirement; progression
        // also requires the original branch to remain open now.
        self.backing
            .runtime()
            .on_branch(branch)
            .select_with_request(execution)
            .map_err(|denial| {
                WorthQueryOutputDemandDenial::product_selection(
                    denial,
                    "required continuation branch",
                )
            })?;
        self.backing
            .runtime()
            .select_application_read_observation_with_request(execution, observation)
            .map_err(|denial| {
                WorthQueryOutputDemandDenial::product_selection(
                    denial,
                    "required continuation observation",
                )
            })?;
        self.backing.runtime().inner.runtime.output_demands_ref().validate_owned_root_kind(
            prepared,
            crate::domain_computation::primary_graph::application_output_demand::PreparedOutputRootKind::Required(TypeId::of::<Root>()),
        )?;
        use worth_query_admission::facade::authenticated_principal::WorthQueryRequestInterruption;
        let kind = match request.interruption() {
            Some(WorthQueryRequestInterruption::Cancelled) => {
                Some(WorthQueryOutputDemandDenialKind::Cancelled)
            }
            Some(WorthQueryRequestInterruption::DeadlineExceeded) => {
                Some(WorthQueryOutputDemandDenialKind::TimedOut)
            }
            None if self
                .backing
                .runtime()
                .authentication_is_expired(principal.valid_until()) =>
            {
                Some(WorthQueryOutputDemandDenialKind::SourcePrincipal(
                    PrincipalRefusal::ExpiredAuthentication,
                ))
            }
            None => None,
        };
        match kind {
            Some(kind) => Err(WorthQueryOutputDemandDenial::new(
                kind,
                "required continuation request",
            )),
            None => Ok(()),
        }
    }

    /// Validates an initial read-origin continuation without inventing a source receipt.
    pub fn validate_initial_program_source<Root>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        _: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        observation: &crate::domain_computation::primary_graph::WorthQueryApplicationReadObservation,
        branch: crate::basis::WorthQueryProductBranch,
    ) -> Result<(), WorthQueryOutputDemandDenial>
    where
        Root: ApplicationOutputGraphShape<Schema>,
    {
        let phase_request = match execution_request_for(phase, self.backing.runtime().inner.runtime.product_runtime_ref()) {
            Ok(request) => request,
            Err(cause) => return Err(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial::new(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind::ExecutionRequest(cause.into()), "program-source-phase")),
        };
        let execution = &phase_request;

        if !self.contains_output_root::<Root>()
            || branch.occurrence() != observation.branch_incarnation()
        {
            return Err(WorthQueryOutputDemandDenial::new(
                WorthQueryOutputDemandDenialKind::ForeignSource,
                "initial output continuation differs from its original root or occurrence",
            ));
        }
        // Retained observations remain readable after retirement; progression
        // also requires the original branch to remain open now.
        self.backing
            .runtime()
            .on_branch(branch)
            .select_with_request(execution)
            .map_err(|denial| {
                WorthQueryOutputDemandDenial::product_selection(
                    denial,
                    "required continuation branch",
                )
            })?;
        self.backing
            .runtime()
            .select_application_read_observation_with_request(execution, observation)
            .map(|_| ())
            .map_err(|denial| {
                WorthQueryOutputDemandDenial::product_selection(
                    denial,
                    "initial output continuation observation",
                )
            })
    }
}
