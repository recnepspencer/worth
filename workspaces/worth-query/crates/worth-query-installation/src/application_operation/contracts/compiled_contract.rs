use worth_foundational::facade::CanonicalDigestWorkBudget;
use worth_query_declaration::facade::application_schema::ApplicationOperationBodyProgram;

use crate::application_aftermath::{
    InstalledExternalEffectContract, WorthQueryInstalledAftermathContract,
};
use crate::application_operation::{
    WorthQueryInstalledAbilityRequirement, WorthQueryInstalledApplicationOperationAuthorization,
    WorthQueryInstalledApplicationOperationExecutionPosture,
    WorthQueryInstalledMutationPrecondition, WorthQueryOperationEmissionContract,
};
use crate::canonical_work::WorthQueryCanonicalWorkEvidence;
use crate::domain_computation::{
    WorthQueryExecutionResourceContract, WorthQueryExecutionStrategyContract,
};
use crate::domain_operation::{
    WorthQueryInvariantExecutionContract, WorthQueryOperationDecisionFactContract,
    WorthQueryOperationEffectContract, WorthQueryOperationGraphReadContract,
    WorthQueryOperationInvariantContract, WorthQueryOperationReadTouchOverlapIndex,
    WorthQueryOperationTouchContract,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryCompiledApplicationOperationContracts {
    pub(super) managed_index_reads:
        Vec<worth_query_declaration::facade::application_query::ApplicationQueryBindingReference>,
    pub(super) shared_owner_managed_index_reads: Vec<super::WorthQuerySharedOwnerManagedIndexRead>,
    pub(super) signing_lifecycle: super::SigningLifecycleClosure,
    pub(super) body: Option<ApplicationOperationBodyProgram>,
    pub(super) authorization: WorthQueryInstalledApplicationOperationAuthorization,
    pub(super) reading_scope_path: Option<crate::application_query::WorthQueryInstalledRootPath>,
    pub(super) ability_requirements: Vec<WorthQueryInstalledAbilityRequirement>,
    pub(super) graph_reads: WorthQueryOperationGraphReadContract,
    pub(super) touches: WorthQueryOperationTouchContract,
    pub(super) emissions: WorthQueryOperationEmissionContract,
    pub(super) effects: WorthQueryOperationEffectContract,
    pub(super) invariants: WorthQueryOperationInvariantContract,
    pub(super) decision_facts: WorthQueryOperationDecisionFactContract,
    pub(super) invariant_execution: WorthQueryInvariantExecutionContract,
    pub(super) static_invariant_mask: u8,
    pub(super) resources: WorthQueryExecutionResourceContract,
    pub(super) projection_work_budget: Option<usize>,
    pub(super) additional_authorization_fact_count: usize,
    pub(super) mutation_preconditions: Vec<WorthQueryInstalledMutationPrecondition>,
    pub(super) execution_posture: WorthQueryInstalledApplicationOperationExecutionPosture,
    pub(super) external_effect: InstalledExternalEffectContract,
    pub(super) aftermath: Option<WorthQueryInstalledAftermathContract>,
    pub(super) source_inspection_disclosures: Vec<
        worth_query_declaration::facade::application_operation::DeclaredApplicationSourceDisclosure,
    >,
    pub(super) overlap_index: WorthQueryOperationReadTouchOverlapIndex,
}

impl WorthQueryCompiledApplicationOperationContracts {
    pub const fn has_static_application_invariants(&self) -> bool {
        self.static_invariant_mask != 0
    }

    /// Exact Parent bindings declared by this operation; these describe reads,
    /// while each invocation still admits its current principal and Source.
    pub fn managed_index_reads(&self) -> super::WorthQueryOperationManagedIndexReadView<'_> {
        super::WorthQueryOperationManagedIndexReadView::new(
            &self.managed_index_reads,
            self.graph_reads.roles(),
        )
    }
    /// Every declared peer-scope read of `parent`, one per governing relation.
    /// None declared, a read outside the operation's own scope stays refused.
    pub fn shared_owner_managed_index_reads<'a>(
        &'a self,
        parent: &'a worth_query_declaration::facade::application_query::ApplicationQueryBindingReference,
    ) -> impl Iterator<Item = &'a super::WorthQuerySharedOwnerManagedIndexRead> + 'a {
        self.shared_owner_managed_index_reads
            .iter()
            .filter(move |read| read.parent() == parent)
    }

    pub fn has_shared_owner_managed_index_reads(&self) -> bool {
        !self.shared_owner_managed_index_reads.is_empty()
    }
    /// Native publication closure; it does not enlarge a product handler's writer contract.
    pub fn publication_touches(&self) -> &WorthQueryOperationTouchContract {
        &self.signing_lifecycle.publication_touches
    }
    pub fn signing_lifecycle_rules(&self) -> &[super::WorthQueryInstalledSigningLifecycleRule] {
        &self.signing_lifecycle.rules
    }
    /// Installed executable meaning; advanced callers cannot replace this body.
    pub const fn body(&self) -> Option<&ApplicationOperationBodyProgram> {
        self.body.as_ref()
    }

    /// The componentwise maximum declared by installed mutation bindings for
    /// this operation. Query-owned platform effects cannot exceed these kinds.
    /// Query-owned sidecar capacity for one locally performed workflow step.
    /// It is separate from the product handler's candidate writer ceiling.
    pub fn mutation_preconditions(&self) -> &[WorthQueryInstalledMutationPrecondition] {
        &self.mutation_preconditions
    }

    pub const fn external_effect(&self) -> &InstalledExternalEffectContract {
        &self.external_effect
    }

    pub const fn aftermath(&self) -> Option<&WorthQueryInstalledAftermathContract> {
        self.aftermath.as_ref()
    }

    /// Explicit source associations whose original scope must survive admission.
    /// These descriptions grant no inspection or disclosure permission.
    pub fn source_inspection_disclosures(&self) -> &[worth_query_declaration::facade::application_operation::DeclaredApplicationSourceDisclosure]{
        &self.source_inspection_disclosures
    }

    pub const fn authorization(&self) -> WorthQueryInstalledApplicationOperationAuthorization {
        self.authorization
    }

    pub fn reading_scope_path(
        &self,
    ) -> Option<&crate::application_query::WorthQueryInstalledRootPath> {
        self.reading_scope_path.as_ref()
    }

    pub fn precondition_canonical_work_budget(&self) -> Option<CanonicalDigestWorkBudget> {
        let count = u32::try_from(self.mutation_preconditions.len()).ok()?;
        let entries = count.checked_mul(5)?.checked_add(1)?;
        CanonicalDigestWorkBudget::new(entries, 256 * 1_024)
    }

    pub fn delegation_activation_proposal_canonical_work_budget(
        &self,
    ) -> Option<CanonicalDigestWorkBudget> {
        if !self.execution_posture.requires_delegation_activation() {
            return None;
        }
        let width = u32::try_from(
            self.touches.scopes().len() + usize::from(self.external_effect.is_declared()),
        )
        .ok()?;
        let entries = width.checked_mul(6)?.checked_add(16)?;
        CanonicalDigestWorkBudget::new(entries, 256 * 1_024)
    }

    pub fn capability_revocation_proposal_canonical_work_budget(
        &self,
    ) -> Option<CanonicalDigestWorkBudget> {
        if !self.execution_posture.requires_capability_revocation() {
            return None;
        }
        CanonicalDigestWorkBudget::new(16, 64 * 1_024)
    }

    pub fn canonical_work(&self) -> WorthQueryCanonicalWorkEvidence {
        self.ability_requirements.iter().fold(
            WorthQueryCanonicalWorkEvidence::zero(),
            |work, requirement| work.combine(requirement.canonical_work()),
        )
    }

    pub fn ability_requirements(&self) -> &[WorthQueryInstalledAbilityRequirement] {
        &self.ability_requirements
    }

    pub fn graph_reads(&self) -> &WorthQueryOperationGraphReadContract {
        &self.graph_reads
    }

    pub fn touches(&self) -> &WorthQueryOperationTouchContract {
        &self.touches
    }

    pub const fn emissions(&self) -> &WorthQueryOperationEmissionContract {
        &self.emissions
    }

    pub const fn read_touch_overlap(&self) -> &WorthQueryOperationReadTouchOverlapIndex {
        &self.overlap_index
    }

    pub fn effects(&self) -> &WorthQueryOperationEffectContract {
        &self.effects
    }

    pub fn invariants(&self) -> &WorthQueryOperationInvariantContract {
        &self.invariants
    }

    pub fn decision_facts(&self) -> &WorthQueryOperationDecisionFactContract {
        &self.decision_facts
    }

    pub fn invariant_execution(&self) -> &WorthQueryInvariantExecutionContract {
        &self.invariant_execution
    }

    pub fn resources(&self) -> &WorthQueryExecutionResourceContract {
        &self.resources
    }

    pub fn execution_strategy(&self) -> Option<&WorthQueryExecutionStrategyContract> {
        let [strategy] = self.resources.strategies() else {
            return None;
        };
        Some(strategy)
    }

    pub const fn projection_work_budget(&self) -> Option<usize> {
        self.projection_work_budget
    }

    pub const fn execution_posture(
        &self,
    ) -> WorthQueryInstalledApplicationOperationExecutionPosture {
        self.execution_posture
    }
}
