//! Whole-operation compiler input is consumed exhaustively by the contract owner.
use super::*;
impl WorthQuerySealedOperationContractCompilation {
    #[allow(clippy::type_complexity)]
    pub(in crate::application_operation) fn into_parts(
        self,
    ) -> (
        (
            Vec<worth_query_declaration::facade::application_query::ApplicationQueryBindingReference>,
            Vec<crate::application_operation::WorthQuerySharedOwnerManagedIndexRead>,
        ),
        Option<ApplicationOperationBodyProgram>,
        WorthQueryInstalledApplicationOperationAuthorization,
        Option<crate::application_query::WorthQueryInstalledRootPath>,
        Vec<WorthQueryInstalledAbilityRequirement>,
        Option<usize>,
        usize,
        Vec<WorthQueryInstalledMutationPrecondition>,
        WorthQueryInstalledApplicationOperationExecutionPosture,
        InstalledExternalEffectContract,
        Option<WorthQueryInstalledAftermathContract>,
        Vec<worth_query_declaration::facade::application_operation::DeclaredApplicationSourceDisclosure>,
        WorthQueryOperationGraphReadContract,
        WorthQueryOperationTouchContract,
        WorthQueryOperationEmissionContract,
        usize,
        super::super::super::contracts::SigningLifecycleClosure,
        Vec<WorthQueryInstalledApplicationInvariantDescriptor>,
    ){
        (
            (
                self.managed_index_reads,
                self.shared_owner_managed_index_reads,
            ),
            self.body,
            self.authorization,
            self.reading_scope_path,
            self.ability_requirements,
            self.projection_work_budget,
            self.additional_authorization_fact_count,
            self.mutation_preconditions,
            self.execution_posture,
            self.external_effect,
            self.aftermath,
            self.source_inspection_disclosures,
            self.graph_reads,
            self.touches,
            self.emissions,
            self.graph_mutation_count,
            self.signing_lifecycle,
            self.invariant_invocations,
        )
    }
}
