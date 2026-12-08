use crate::domain_computation::provider_session::WorthQueryApplicationEffectPosture;
use std::collections::BTreeSet;
use std::sync::Arc;

use worth_relational::facade::identity::KindId;

use super::super::read_set::WorthQueryCompleteApplicationReadSet;
use super::super::WorthQueryProjectedApplicationMutation;

pub use worth_query_execution_lineage::facade::primary_graph::application_attempt::effect_program::model::{
    emission, WorthQueryAdmittedApplicationEmissionBatch, WorthQueryApplicationCreatedRelation,
    WorthQueryApplicationCreationPartition, WorthQueryApplicationEffectEntity,
    WorthQueryApplicationEmission, WorthQueryApplicationOptionalFieldWrite,
    WorthQueryApplicationRealizedEffect,
};

/// A finished effect program: the sealed read set plus the effects authored
/// against it, ready to compare and commit.
///
/// Built by [`WorthQueryApplicationEffectProgramBuilder`]'s `finish`, which
/// re-checked current authority and the output correspondence. Hand it to the
/// application runtime's `compare_and_commit` with an idempotency
/// binding. Building it changed nothing.
pub struct WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope> {
    pub(crate) inbound_completion: Option<Arc<crate::domain_computation::application_aftermath::WorthQueryAcceptedInboundOccurrence>>,
    pub(crate) producer_round_limits: (std::num::NonZeroUsize, std::num::NonZeroUsize),
    pub(crate) authored_stages: Vec<crate::ports::OpaqueAuthoredEditStage<Schema>>,
    pub(crate) synchronous_outputs: Vec<crate::domain_computation::primary_graph::application_contribution::producer::synchronous_outputs::CapturedSynchronousOutputs>,
    pub(crate) savepoint_transaction: Option<Box<super::savepoint::SavepointTransaction>>,
    pub(crate) read_set:
        WorthQueryCompleteApplicationReadSet<
            Schema,
            Operation,
            Input,
            Scope,
            WorthQueryProjectedApplicationMutation,
        >,
    pub(crate) core: EffectProgramCore,
}

pub(crate) struct EffectProgramCore {
    pub(crate) effects:
        Vec<WorthQueryApplicationRealizedEffect>,
    pub(crate) conditional_definition:
        Option<crate::domain_computation::primary_graph::WorthQueryAdmittedApplicationConditionalDefinition>,
    pub(crate) effect_posture:
        crate::domain_computation::provider_session::WorthQueryApplicationEffectPosture,
    pub(crate) output_correspondence:
        super::output_correspondence::WorthQueryApplicationOutputCorrespondenceCandidate,
    /// Declared persistent-name births and postures over this program's
    /// outputs; empty for every unnamed program.
    pub(crate) persistent_names: worth_query_execution_lineage::facade::persistent_naming::AuthoredOperationNaming,
    pub(crate) retain_output_demand_observation: bool,
    pub(crate) retain_client_observation: bool,
    pub(crate) producer_required_invariants:
        &'static [crate::domain_computation::primary_graph::WorthQueryProducerInvariantRequirement],
    pub(crate) output_currentness_facts:
        Option<super::super::OutputCurrentnessFacts>,
    pub(crate) content_attachments:
        super::blobs::EffectProgramAttachments,
    // Last to drop: physical backing releases before its retained grant.

}

impl<Schema, Operation, Input, Scope>
    WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>
{
    /// Carries already-derived effects from a specialized program's authoring boundary.
    pub(in crate::domain_computation::primary_graph::application_attempt) fn from_specialized_effects(
        read_set: WorthQueryCompleteApplicationReadSet<
            Schema,
            Operation,
            Input,
            Scope,
            WorthQueryProjectedApplicationMutation,
        >,
        effect_posture: WorthQueryApplicationEffectPosture,
        effects: Vec<WorthQueryApplicationRealizedEffect>,
        output_currentness_facts: Option<super::super::OutputCurrentnessFacts>,
    ) -> Self {
        Self {
            savepoint_transaction: None,
            synchronous_outputs: Vec::new(),
            authored_stages: Vec::new(),
            inbound_completion: None,
            producer_round_limits: crate::domain_computation::primary_graph::application_contribution::producer::synchronous_outputs::default_producer_round_bounds(),
            read_set,
            core: EffectProgramCore {
                effects,
                conditional_definition: None,
                effect_posture,
                persistent_names: Default::default(),
                output_correspondence: Default::default(),
                retain_output_demand_observation: false,
                retain_client_observation: false,
                producer_required_invariants: &[],
                output_currentness_facts,
                content_attachments: Default::default(),
            },
        }
    }

    /// Bind accepted custody to this already authorized operation and product.
    #[doc(hidden)]
    pub fn bind_inbound_completion(
        &mut self,
        accepted: Arc<
            crate::domain_computation::application_aftermath::WorthQueryAcceptedInboundOccurrence,
        >,
    ) -> Result<(), worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial> {
        use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
        let owner = accepted.owner();
        let operation = owner
            .record()
            .inbound()
            .and_then(|route| route.completion_operation());
        if self.inbound_completion.is_some()
            || operation != Some(self.read_set.admission.operation())
            || owner.committed_product_publication().product_incarnation()
                != self
                    .read_set
                    .lease
                    .product()
                    .observation()
                    .lifecycle_incarnation()
            || owner.relational_runtime_instance_id()
                != self
                    .read_set
                    .lease
                    .handle()
                    .relational_runtime_instance_id()
        {
            return Err(worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial::new(
                worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind::InboundCompletionBindingMismatch,
                "accepted inbound completion is outside the admitted operation or product",
            ));
        }
        self.inbound_completion = Some(accepted);
        Ok(())
    }

    /// Original host controls, carried as facts rather than execution custody.
    pub fn request_scope(
        &self,
    ) -> &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope {
        self.read_set.admission.publication_request()
    }
}

impl<Schema, Operation, Input, Scope>
    WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>
{
    pub fn with_consumed_output_for_test(
        mut self,
        evidence: worth_query_execution_lineage::facade::primary_graph::output_lineage::consumed_output::ConsumedOutputEvidence,
    ) -> Self {
        self.read_set.core.consumed_outputs.push(evidence);
        self
    }
}

/// Authors the effects of one candidate against a complete projected read set.
///
/// Begin with `begin_effect_program`. Each write, create, delete, link, unlink,
/// or emit is checked against the operation's installed authority. Call `finish` to get the [`WorthQueryApplicationEffectProgram`].
pub struct WorthQueryApplicationEffectProgramBuilder<Schema, Operation, Input, Scope> {
    pub(crate) read_set: WorthQueryCompleteApplicationReadSet<
        Schema,
        Operation,
        Input,
        Scope,
        WorthQueryProjectedApplicationMutation,
    >,
    pub(crate) authoring: EffectAuthoringCore,
}

pub(crate) struct EffectAuthoringCore {
    pub(crate) blob_stagings: super::blobs::AuthoredBlobStagings,
    pub(super) attempt_blob_staging: Option<worth_runtime_world::facade::AttemptBlobStaging>,
    pub(super) attempt_blobs: Vec<super::blobs::AuthoredBlobField>,
    pub(super) savepoints: super::savepoint::AuthoringSavepoints,
    pub(crate) layout: Arc<super::super::super::schema_layout::WorthQueryPrimaryGraphLayout>,
    pub(crate) program: Arc<()>,
    pub(crate) effects: Vec<WorthQueryApplicationRealizedEffect>,
    pub(crate) field_write_positions: super::FieldWriteIndex,
    pub(crate) case_transitions: super::case_transition::CaseTransitions,
    pub(crate) keys: BTreeSet<(KindId, String)>,
    pub(crate) conditional_definition:
        Option<crate::domain_computation::primary_graph::WorthQueryAdmittedApplicationConditionalDefinition>,
    pub(crate) output_correspondence:
        super::output_correspondence::WorthQueryApplicationOutputCorrespondenceCandidate,
    pub(crate) persistent_names: worth_query_execution_lineage::facade::persistent_naming::AuthoredOperationNaming,
    pub(crate) creation_partition: Option<WorthQueryApplicationCreationPartition>,
    pub(crate) content_attachments: worth_relational::facade::content::RelationalContentAttachments,
    pub(crate) content_denial: Option<crate::domain_computation::primary_graph::WorthQueryValueDecodeDenial>,
    // Last to drop: physical backing releases before its retained grant.

}

impl EffectAuthoringCore {
    pub(super) fn new(
        layout: Arc<super::super::super::schema_layout::WorthQueryPrimaryGraphLayout>,
    ) -> Self {
        Self {
            savepoints: Default::default(),
            layout,
            program: Arc::new(()),
            effects: Vec::new(),
            field_write_positions: super::FieldWriteIndex::default(),
            case_transitions: Default::default(),
            keys: BTreeSet::new(),
            conditional_definition: None,
            output_correspondence: Default::default(),
            persistent_names: Default::default(),
            creation_partition: None,
            content_attachments: Default::default(),
            content_denial: None,
            blob_stagings: Default::default(),
            attempt_blob_staging: None,
            attempt_blobs: Vec::new(),
        }
    }
}

impl<Schema, Operation, Input, Scope>
    WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>
{
    pub(crate) fn refuse_stale_home_authority(
        &self,
        current: worth_runtime_world::facade::RuntimeWorldOwnerIdentity,
    ) -> Result<(), worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial>
    {
        self.read_set.admission.refuse_stale_home_authority(current)
    }
    pub(crate) fn belongs_to_application(
        &self,
        runtime_authority: crate::domain_computation::execution_runtime::WorthQueryRuntimeAuthorityIdentity,
        binding_identity: &worth_query_installation::facade::ApplicationSchemaBindingIdentity,
    ) -> bool {
        self.read_set
            .admission
            .belongs_to(runtime_authority, binding_identity)
    }

    pub fn product_branch(&self) -> crate::basis::WorthQueryProductBranch {
        self.read_set.lease.product().product_branch()
    }

    pub fn with_output_demand_observation(mut self) -> Self {
        self.core.retain_output_demand_observation = true;
        self
    }

    pub(crate) fn with_client_observation(mut self) -> Self {
        self.core.retain_client_observation = true;
        self
    }

    pub(crate) fn with_producer_required_invariants(
        mut self,
        requirements: &'static [crate::domain_computation::primary_graph::WorthQueryProducerInvariantRequirement],
    ) -> Self {
        self.core.producer_required_invariants = requirements;
        self
    }

    pub fn with_authored_edit_stages<Stage: Into<crate::ports::OpaqueAuthoredEditStage<Schema>>>(
        mut self,
        _access: &worth_query_execution_contracts::facade::WorthQueryProgramPublicationAccess,
        stages: Vec<Stage>,
    ) -> Self {
        self.authored_stages = stages.into_iter().map(Into::into).collect();
        self
    }
}

pub mod court_doors_for_test;

#[cfg(test)]
#[path = "model_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;

// Capturing synchronous work must preserve the ordinary program's Send contract.
const _: fn() = || {
    fn send<T: Send>() {}
    send::<WorthQueryApplicationEffectProgram<(), (), u8, ()>>();
};
