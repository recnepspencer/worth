//! Read facts sealed by completion, before the original brand moves on.
use super::*;
use crate::domain_computation::primary_graph::SealedComputationRetention;

/// Stable facts and workflow evidence from one completed read.
pub(crate) struct CompleteReadSetCore {
    /// The projection namespace of the decision's identities: an effect may
    /// name only an identity issued there. None for an ordinary read.
    pub(crate) projection_authority: Option<u64>,
    pub(crate) application_projection: Option<Arc<CompletedFactProjection>>,
    pub(crate) original_read: Option<Arc<CompletedOriginalRead>>,
    pub(crate) installed_read_scopes: CompletedReadScopes,
    pub(crate) facts: FactPayload,
    pub(crate) content: Option<super::super::FactContent>,
    pub(crate) effect_routes: super::super::CompletedFactRoutes,
    pub(crate) postcondition_carry: Option<
        crate::domain_computation::primary_graph::output_lineage::invalidation::PostconditionCarry,
    >,
    pub(crate) consumed_outputs:
        Vec<worth_query_execution_lineage::facade::primary_graph::output_lineage::consumed_output::ConsumedOutputEvidence>,
    /// The facts the owner calls read, when the handler ran one partitioned
    /// computation.
    pub(crate) computation_facts: Option<SealedComputationFacts>,
    /// The ordinals in `facts`, ascending, of the facts an owner call read.
    pub(crate) computation_fact_ordinals: Arc<[usize]>,
    pub(crate) workflow_authority_binding: Option<WorkflowOperationBindingProof>,
    pub(crate) workflow_birth_binding:
        Option<super::super::workflow_instance_program::WorkflowBirthBindingProof>,
    pub(crate) workflow_succession_binding:
        Option<super::super::workflow_instance_program::WorkflowSuccessionBindingProof>,
    pub(crate) mutation_handler_binding: Option<MutationHandlerBindingProof>,
    pub(crate) local_action_settlement:
        Option<super::super::workflow_transition_program::LocalActionSettlementProof>,
    /// Earned optional-effect guard disposition from the same sealed decision.
    /// It cannot be supplied by a caller or inferred from an absent payload.
    pub(crate) body_external_emission:
        Option<super::super::super::operation_body::emission::BodyExternalEffectSelection>,
}

// Only read completion constructs this data. The admission and phase brand
// never leave the shell; this value cannot mint or rebrand their authority.
pub(super) struct RoutedReadCompletion {
    pub(super) read: CompletedReadFacts,
    pub(super) effect_routes: super::super::CompletedFactRoutes,
}

pub(super) struct CompletedReadFacts {
    pub(super) application_projection: Option<Arc<CompletedFactProjection>>,
    pub(super) original_read: Option<Arc<CompletedOriginalRead>>,
    pub(super) installed_read_scopes: CompletedReadScopes,
    pub(super) facts: FactPayload,
    pub(super) content: Option<super::super::FactContent>,
    pub(super) postcondition_carry:
        Option<super::super::super::output_lineage::invalidation::PostconditionCarry>,
    pub(super) computation_facts: Option<SealedComputationFacts>,
    pub(super) computation_fact_ordinals: Arc<[usize]>,
}

pub(super) struct NativeReadCompletion {
    pub(super) read: CompletedReadFacts,
    pub(super) retained: SealedComputationRetention,
    pub(super) handler_count: usize,
    pub(super) content_work: worth_query_installation::facade::WorthQueryCanonicalWorkEvidence,
}

pub(super) enum PreparedReadCompletion {
    Full(RoutedReadCompletion),
    Native(NativeReadCompletion),
}
