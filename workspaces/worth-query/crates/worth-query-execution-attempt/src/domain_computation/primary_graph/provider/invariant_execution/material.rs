use crate::domain_computation::WorthQueryInvariantExecutionFailure;

use super::super::application_attempt_state::WorthQueryStagedApplicationAttempt;

pub(super) struct ApplicationInvariantCandidateMaterial {
    pub(super) savepoint_transaction: Option<Box<crate::ports::SavepointTransaction>>,
    pub(super) publication_appendix: Option<super::publication_appendix::PublicationAppendixPreparation>,
    pub(super) request: worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
    pub(super) admitted_at: Option<worth_foundational::facade::CanonicalTimestamp>,
    pub(super) effect_count: usize,
    pub(super) requirements: Vec<worth_query_installation::facade::WorthQueryInstalledInvariantExecutionRequirement>,
    pub(super) producer_required_invariants:
        &'static [crate::domain_computation::primary_graph::WorthQueryProducerInvariantRequirement],
    pub(super) content_attachments: worth_relational::facade::content::RelationalContentAttachments,
    pub(super) authored_restoration: Option<(worth_relational::facade::history::CommitId, worth_relational::facade::identity::EntityId, worth_relational::facade::transactions::CreatedEntityRef, Vec<(worth_relational::facade::identity::EntityId, worth_relational::facade::transactions::CreatedEntityRef)>)>,
    pub(super) restoration_plan: Option<worth_relational::facade::mvcc::RelationalAuthoredRestoration>,
    pub(super) restoration_publication: Option<worth_relational::facade::mvcc::RequiredOutputPublication>,
    pub(super) fresh_relations: Option<super::relation_reconciliation::FreshRelationReplacement>,
    pub(super) batch: worth_relational::facade::transactions::WorkerIntentBatch,
    /// Declared output names lowered at the attempt's basis; `None` unnamed.
    pub(super) naming_plan: Option<worth_relational::facade::lineage::CommitNamingPlan>,
    pub(super) branch: worth_relational::facade::history::BranchId,
    pub(super) product:
        crate::domain_computation::execution_runtime::product_world::WorthQueryProductPublicationBinding,
    pub(super) decision_facts: usize,
    pub(super) expected_step_preparation_work: crate::domain_computation::primary_graph::application_attempt::WorthQueryExpectedEffectStepPreparationWork,
    pub(super) aftermath_causality: Option<
        crate::domain_computation::application_aftermath::WorthQueryPendingAftermathCausality,
    >,
    /// Supplies the application read, touch and read/touch overlap contracts.
    pub(super) application_contracts: std::sync::Arc<
        worth_query_installation::facade::WorthQueryCompiledApplicationOperationContracts,
    >,
}

impl ApplicationInvariantCandidateMaterial {
    pub(super) fn from_staged(
        staged: &WorthQueryStagedApplicationAttempt<'_>,
        layout: &crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout,
        appendix_policy: Option<(
            &worth_execution::ExecutionRequest<'_, '_>,
            worth_execution::ExecutionAllocationPolicy<'_, '_>,
        )>,
    ) -> Result<Self, WorthQueryInvariantExecutionFailure> {
        let publication_appendix = match appendix_policy {
            Some((execution, policy)) => {
                let control = crate::domain_computation::primary_graph::request_allocation_control::RequestAllocationControl::new(staged.validation_request(), policy);
                super::publication_appendix::PublicationAppendixPreparation::from_attempt(
                    staged.appendix_attempt(),
                    execution,
                    layout,
                    control.policy(),
                )?
            }
            None => None,
        };
        Ok(Self {
            savepoint_transaction: None,
            publication_appendix,
            request: staged.validation_request().clone(),
            admitted_at: staged.admitted_at().ok(),
            effect_count: staged.expected_step_count(),
            requirements: staged.invariant_requirements().to_vec(),
            producer_required_invariants: staged.producer_required_invariants(),
            fresh_relations: super::relation_reconciliation::FreshRelationReplacement::of(
                staged, layout,
            )?,
            batch: staged.batch().clone(),
            naming_plan: staged
                .naming_plan()
                .map_err(|()| super::closure_failure("declared output names were never lowered"))?
                .cloned(),
            restoration_plan: None,
            content_attachments: staged.content_attachments().clone(),
            restoration_publication: None,
            authored_restoration: staged.authored_restoration_anchor()?,
            branch: staged.branch().clone(),
            product: staged.product_publication().clone(),
            decision_facts: staged.decision_fact_count(),
            expected_step_preparation_work: staged.expected_step_preparation_work(),
            aftermath_causality: staged.aftermath_causality().cloned(),
            application_contracts: staged
                .application_read_touch_contracts()
                .cloned()
                .ok_or_else(super::touch_failure)?,
        })
    }
}
