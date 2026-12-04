//! `PreparedCorrectionSourcePort` implementation for `WorthQueryPreparedCorrectionSource`.

use std::any::Any;

use worth_execution::ExecutionRequest;
use worth_foundational::facade::CorrectionMaterialPinIdentity;
use worth_proof::HomeIncarnationDenial;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_declaration::facade::{
    application_aftermath::DeclaredAuthoredCorrection,
    application_operation::ApplicationMutationOutputPosture,
};
use worth_query_execution_attempt::facade::ports::PreparedCorrectionSourcePort;
use worth_query_installation::facade::InstalledPreImageDemand;
use worth_relational::facade::{
    history::{BranchId, RelationalCommitReceipt},
    identity::EntityId,
    mvcc::ValidatedRelationalProposal,
    transactions::{CreatedEntityRef, EntityReference, WorkerIntentBatch},
};
use worth_runtime_world::facade::{CompositeCommitIdentity, RuntimeWorldOwnerIdentity};

use crate::basis::WorthQueryProductBranchReadIdentity;
use crate::domain_computation::application_aftermath::WorthQueryCorrectionLineageBinding;
use crate::domain_computation::execution_runtime::WorthQueryRuntimeAuthorityIdentity;
use crate::domain_computation::primary_graph::product_operation::correction_source::WorthQueryPreparedCorrectionSource;
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationCommitDenial, WorthQueryPrimaryGraphLayout,
};
use crate::domain_computation::WorthQueryProviderSessionFailure;
use worth_query_execution_contracts::facade::AuthoredCorrectionCandidateDenial;
use worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;

pub fn downcast_prepared_correction_source(
    port: &dyn PreparedCorrectionSourcePort,
) -> &WorthQueryPreparedCorrectionSource {
    port.as_any()
        .downcast_ref::<WorthQueryPreparedCorrectionSource>()
        .expect("prepared correction source port is always WorthQueryPreparedCorrectionSource")
}

impl PreparedCorrectionSourcePort for WorthQueryPreparedCorrectionSource {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn eq_source(&self, other: &dyn PreparedCorrectionSourcePort) -> bool {
        other
            .as_any()
            .downcast_ref::<Self>()
            .is_some_and(|rhs| self == rhs)
    }

    fn lineage_binding(&self) -> &WorthQueryCorrectionLineageBinding {
        self.lineage_binding()
    }

    fn target_parent(&self) -> &RelationalCommitReceipt {
        self.target_parent()
    }

    fn target_branch(&self) -> &BranchId {
        self.target_branch()
    }

    fn source_world(&self) -> &CompositeCommitIdentity {
        self.source_world()
    }

    fn source_commit(&self) -> &RelationalCommitReceipt {
        self.source_commit()
    }

    fn source_member(
        &self,
    ) -> worth_query_execution_contracts::facade::WorthQueryCorrectionSourceMember {
        self.source_member()
    }

    fn intent_causal_key(&self) -> String {
        self.intent().causal_key()
    }

    fn authored_declaration(&self) -> Option<&DeclaredAuthoredCorrection> {
        self.authored_declaration()
    }

    fn authored_retirement_anchor(&self) -> Option<EntityId> {
        self.authored_retirement_anchor()
    }

    fn authored_retirement_co_anchors(&self) -> Vec<EntityId> {
        self.authored_retirement_co_anchors()
    }

    fn authored_restoration_anchor(
        &self,
        roles: &[(
            &str,
            ApplicationMutationOutputPosture,
            &str,
            &EntityReference,
        )],
        batch: &WorkerIntentBatch,
        request: &WorthQueryRequestScope,
    ) -> Result<Option<(EntityId, CreatedEntityRef)>, AuthoredCorrectionCandidateDenial> {
        self.authored_restoration_anchor(roles.iter().copied(), batch, request)
    }

    fn authored_restoration_co_anchors(
        &self,
        roles: &[(
            &str,
            ApplicationMutationOutputPosture,
            &str,
            &EntityReference,
        )],
    ) -> Vec<(EntityId, CreatedEntityRef)> {
        self.authored_restoration_co_anchors(roles.iter().copied())
    }

    fn matches_admission_basis(
        &self,
        runtime: WorthQueryRuntimeAuthorityIdentity,
        principal: &WorthQueryOperationScopeEntityBinding,
        scope: &WorthQueryOperationScopeEntityBinding,
        target: Option<&WorthQueryProductBranchReadIdentity>,
    ) -> bool {
        self.matches_admission_basis(runtime, principal, scope, target)
    }

    fn admit_home_receiver(
        &self,
        owner: RuntimeWorldOwnerIdentity,
    ) -> Result<(), HomeIncarnationDenial> {
        self.admit_home_receiver(owner)
    }

    fn admit_receiver(
        &self,
        owner: RuntimeWorldOwnerIdentity,
    ) -> Result<(), WorthQueryApplicationCommitDenial> {
        self.admit_receiver(owner)
    }

    fn material_pin(&self) -> Option<CorrectionMaterialPinIdentity> {
        self.material_pin()
    }

    fn validate_authored_candidate(
        &self,
        roles: &[(
            &str,
            ApplicationMutationOutputPosture,
            &str,
            &EntityReference,
        )],
        batch: &WorkerIntentBatch,
        request: &WorthQueryRequestScope,
    ) -> Result<(), AuthoredCorrectionCandidateDenial> {
        self.validate_authored_candidate(roles.iter().copied(), batch, request)
    }

    fn validate_workflow_candidate(
        &self,
        batch: &WorkerIntentBatch,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.validate_workflow_candidate(batch)
    }

    fn capture_coupled_outputs(
        &self,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Option<crate::domain_computation::primary_graph::application_attempt::coupled_outputs::DeclaredCoupledOutputDemands>
{
        self.capture_coupled_outputs(execution)
    }

    fn content(&self) -> &worth_relational::facade::content::RelationalContentAttachments {
        self.content()
    }
}
