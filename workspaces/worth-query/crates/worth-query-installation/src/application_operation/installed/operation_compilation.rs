//! One-operation compilation authority shared by install and reinstallation.

mod capability_demand;
mod decision_reads;
mod external_effect_contract;
mod invariant_selection;
mod program_width;
mod reading_scope_path;
use capability_demand::{operation_capability_count, progression_support_fact_count};
use external_effect_contract::install_portable_external_effect;

use worth_query_declaration::facade::application_aftermath::PortableApplicationAftermathContract;
use worth_query_declaration::facade::application_schema::{
    ApplicationOperationBodyProgram, ApplicationOperationDecisionReadTarget,
    ApplicationSchemaBindingIdentity, ApplicationSchemaMember,
};

use crate::application_aftermath::{
    install_application_aftermath, InstalledExternalEffectContract,
    WorthQueryInstalledAftermathContract,
};
use crate::application_schema::{
    WorthQueryInstalledApplicationInvariantDescriptor,
    WorthQueryInstalledApplicationSchemaContractCatalog,
};
use crate::domain_operation::{
    WorthQueryOperationGraphReadContract, WorthQueryOperationTouchContract,
};
use crate::package::{
    WorthQueryPortableApplicationOperationContractRecord,
    WorthQueryPortableInstalledReconciliationProcedureRecord,
};

use super::super::contract_resolution::{
    ability_requirement_meaning_matches, operation_aftermath, operation_execution_posture,
    operation_mutation_preconditions, operation_projection_work_budget,
};
use super::super::installed_contract_support::{operation_authorization, operation_denial};
use super::super::{
    WorthQueryApplicationOperationInstallationDenial,
    WorthQueryApplicationOperationInstallationDenialKind,
    WorthQueryCompiledApplicationOperationContracts, WorthQueryInstalledAbilityRequirement,
    WorthQueryInstalledApplicationOperationAuthorization,
    WorthQueryInstalledApplicationOperationExecutionPosture,
    WorthQueryInstalledMutationPrecondition, WorthQueryOperationEmissionContract,
};

/// Compilation inputs for one exact operation declaration.
///
/// The constructor accepts only one member set and one operation/input identity.
/// Reads, external effect, aftermath, and executable program cannot be
/// supplied independently or recombined across sibling operations.
pub(super) struct WorthQueryApplicationOperationCompilation<'a> {
    binding: ApplicationSchemaBindingIdentity,
    operation: String,
    input_type: String,
    graph_reads: WorthQueryOperationGraphReadContract,
    projection_work_budget: Option<usize>,
    execution_posture: WorthQueryInstalledApplicationOperationExecutionPosture,
    external_effect: InstalledExternalEffectContract,
    portable_aftermath: Option<PortableApplicationAftermathContract>,
    portable_contract: &'a WorthQueryPortableApplicationOperationContractRecord,
    members: &'a [ApplicationSchemaMember],
}

/// Opaque, whole-operation input accepted by the compiled-contract owner.
pub(in crate::application_operation) struct WorthQuerySealedOperationContractCompilation {
    managed_index_reads:
        Vec<worth_query_declaration::facade::application_query::ApplicationQueryBindingReference>,
    shared_owner_managed_index_reads:
        Vec<crate::application_operation::WorthQuerySharedOwnerManagedIndexRead>,
    body: Option<ApplicationOperationBodyProgram>,
    authorization: WorthQueryInstalledApplicationOperationAuthorization,
    reading_scope_path: Option<crate::application_query::WorthQueryInstalledRootPath>,
    ability_requirements: Vec<WorthQueryInstalledAbilityRequirement>,
    projection_work_budget: Option<usize>,
    additional_authorization_fact_count: usize,
    mutation_preconditions: Vec<WorthQueryInstalledMutationPrecondition>,
    execution_posture: WorthQueryInstalledApplicationOperationExecutionPosture,
    external_effect: InstalledExternalEffectContract,
    aftermath: Option<WorthQueryInstalledAftermathContract>,
    source_inspection_disclosures: Vec<
        worth_query_declaration::facade::application_operation::DeclaredApplicationSourceDisclosure,
    >,
    graph_reads: WorthQueryOperationGraphReadContract,
    touches: WorthQueryOperationTouchContract,
    emissions: WorthQueryOperationEmissionContract,
    graph_mutation_count: usize,
    signing_lifecycle: super::super::contracts::SigningLifecycleClosure,
    invariant_invocations: Vec<WorthQueryInstalledApplicationInvariantDescriptor>,
}

impl<'a> WorthQueryApplicationOperationCompilation<'a> {
    pub(super) fn resolve(
        binding: ApplicationSchemaBindingIdentity,
        members: &'a [ApplicationSchemaMember],
        portable_contract: &'a WorthQueryPortableApplicationOperationContractRecord,
        native_contracts: &WorthQueryInstalledApplicationSchemaContractCatalog,
        operation: &str,
        input_type: &str,
    ) -> Result<Self, WorthQueryApplicationOperationInstallationDenial> {
        if !super::super::operation_declaration_resolution::declared_operation_input(
            members, operation,
        )
        .is_some_and(|installed| installed.as_str() == input_type)
        {
            return Err(operation_denial(
                WorthQueryApplicationOperationInstallationDenialKind::OperationNotInstalled,
                operation,
            ));
        }
        let projection_work_budget = operation_projection_work_budget(members, operation);
        if portable_contract.operation() != operation
            || portable_contract.input_type().as_str() != input_type
        {
            return Err(operation_denial(
                WorthQueryApplicationOperationInstallationDenialKind::InvalidGraphObligationContract,
                operation,
            ));
        }
        let graph_reads = super::super::contracts::install_portable_graph_reads(
            &binding,
            native_contracts,
            portable_contract.graph_reads(),
        )
        .map_err(|()| {
            operation_denial(
                WorthQueryApplicationOperationInstallationDenialKind::InvalidGraphObligationContract,
                operation,
            )
        })?;
        let authored_program_width = program_width::resolve(portable_contract, operation)?;
        if authored_program_width == 0
            && graph_reads
                .roles()
                .iter()
                .all(|role| role.read_scopes().is_empty())
        {
            return Err(operation_denial(
                WorthQueryApplicationOperationInstallationDenialKind::MissingProgram,
                operation,
            ));
        }
        let external_effect = install_portable_external_effect(
            members,
            operation,
            portable_contract.external_effect(),
        )
        .map_err(|_| {
            operation_denial(
            WorthQueryApplicationOperationInstallationDenialKind::InvalidGraphObligationContract,
            operation,
        )
        })?;
        let portable_aftermath = operation_aftermath(members, operation)
            .map_err(|denial| operation_denial(denial.installation_kind(), operation))?;
        Ok(Self {
            binding,
            operation: operation.to_owned(),
            input_type: input_type.to_owned(),
            graph_reads,
            projection_work_budget,
            execution_posture: operation_execution_posture(members, operation, input_type),
            external_effect,
            portable_aftermath,
            portable_contract,
            members,
        })
    }

    pub(super) fn compile_contracts(
        self,
        ability_requirements: Vec<WorthQueryInstalledAbilityRequirement>,
        native_contracts: &WorthQueryInstalledApplicationSchemaContractCatalog,
    ) -> Result<
        WorthQueryCompiledApplicationOperationContracts,
        WorthQueryApplicationOperationInstallationDenial,
    > {
        if !ability_requirement_meaning_matches(
            self.members,
            &self.operation,
            &ability_requirements,
        ) {
            return Err(operation_denial(
                WorthQueryApplicationOperationInstallationDenialKind::MissingAbilityPolicy,
                &self.operation,
            ));
        }
        let authorization = operation_authorization(
            &self.operation,
            ability_requirements.len(),
            operation_capability_count(self.members, &self.operation, &self.input_type),
            self.members
                .binary_search(&ApplicationSchemaMember::OperationPrincipalOnly {
                    operation: self.operation.clone(),
                })
                .is_ok(),
        )?;
        let additional_authorization_fact_count =
            progression_support_fact_count(self.members, &self.operation, &self.input_type);
        let mutation_preconditions = self.compile_mutation_preconditions(&ability_requirements)?;
        let (touches, _) =
            super::super::contracts::install_portable_graph_touches(
            &self.binding,
            native_contracts,
            self.portable_contract.touches(),
            &self.graph_reads,
        )
        .map_err(|()| {
            operation_denial(
                WorthQueryApplicationOperationInstallationDenialKind::InvalidGraphObligationContract,
                &self.operation,
            )
        })?;
        let emissions = super::super::contracts::install_portable_effect_emissions(
            self.portable_contract.emissions(),
        );
        let signing_lifecycle = super::super::contracts::SigningLifecycleClosure::derive(
            &self.binding, native_contracts, self.members, &touches, self.portable_contract.body(),
        ).map_err(|()| operation_denial(WorthQueryApplicationOperationInstallationDenialKind::InvalidGraphObligationContract, &self.operation))?;
        let graph_mutation_count = signing_lifecycle.publication_touches.scopes().len();
        let aftermath = install_application_aftermath(&self).map_err(|cause| {
            WorthQueryApplicationOperationInstallationDenial::from_aftermath_denial(
                WorthQueryApplicationOperationInstallationDenialKind::AftermathInstallationDenied,
                &self.operation,
                cause,
            )
        })?;
        let invariant_invocations = self
            .members
            .iter()
            .filter_map(|member| {
                let ApplicationSchemaMember::ApplicationInvariant {
                    invariant,
                    major,
                    minor,
                    execution_point,
                    maximum_work_units,
                    enforcement,
                    required_groups,
                    read_closure,
                    applicability,
                    provider,
                    cost_posture,
                } = member
                else {
                    return None;
                };
                invariant_selection::requires(&signing_lifecycle.publication_touches, applicability)
                    .then(|| {
                        WorthQueryInstalledApplicationInvariantDescriptor::from_installed_parts(
                            invariant.clone(),
                            *major,
                            *minor,
                            *execution_point,
                            *maximum_work_units,
                            *enforcement,
                            required_groups.clone(),
                            read_closure.clone(),
                            applicability.clone(),
                            provider.clone(),
                            *cost_posture,
                        )
                    })
            })
            .collect();
        let sealed = WorthQuerySealedOperationContractCompilation {
            managed_index_reads: self
                .members
                .iter()
                .filter_map(|member| match member {
                    ApplicationSchemaMember::OperationDecisionRead {
                        operation,
                        target: ApplicationOperationDecisionReadTarget::ManagedIndex { parent },
                    } if operation == &self.operation => Some(parent.clone()),
                    _ => None,
                })
                .collect(),
            shared_owner_managed_index_reads: self
                .members
                .iter()
                .filter_map(|member| match member {
                    ApplicationSchemaMember::OperationDecisionRead {
                        operation,
                        target:
                            ApplicationOperationDecisionReadTarget::SharedOwnerManagedIndex {
                                parent,
                                relation,
                                owner,
                                member,
                            },
                    } if operation == &self.operation => Some(
                        crate::application_operation::WorthQuerySharedOwnerManagedIndexRead::new(
                            parent.clone(),
                            relation.clone(),
                            owner.clone(),
                            member.clone(),
                        ),
                    ),
                    _ => None,
                })
                .collect(),
            body: self.portable_contract.body().cloned(),
            authorization,
            reading_scope_path: self.compile_reading_scope_path(&ability_requirements)?,
            ability_requirements,
            projection_work_budget: self.projection_work_budget,
            additional_authorization_fact_count,
            mutation_preconditions,
            execution_posture: self.execution_posture,
            external_effect: self.external_effect,
            aftermath,
            source_inspection_disclosures: self
                .members
                .iter()
                .filter_map(|member| match member {
                    ApplicationSchemaMember::ApplicationMutation { description }
                        if description.operation() == self.operation
                            && description.input_identity().as_str() == self.input_type =>
                    {
                        description.inspection_disclosure().cloned()
                    }
                    _ => None,
                })
                .collect(),
            graph_reads: self.graph_reads,
            touches,
            emissions,
            graph_mutation_count,
            signing_lifecycle,
            invariant_invocations,
        };
        WorthQueryCompiledApplicationOperationContracts::compile(sealed).map_err(|()| {
            operation_denial(
                WorthQueryApplicationOperationInstallationDenialKind::InvalidGraphObligationContract,
                &self.operation,
            )
        })
    }

    fn compile_mutation_preconditions(
        &self,
        abilities: &[WorthQueryInstalledAbilityRequirement],
    ) -> Result<
        Vec<WorthQueryInstalledMutationPrecondition>,
        WorthQueryApplicationOperationInstallationDenial,
    > {
        super::super::precondition_contract::compile_precondition_contract(
            operation_mutation_preconditions(self.members, &self.operation),
            &self.graph_reads,
            abilities,
        )
        .map_err(|()| {
            operation_denial(
                WorthQueryApplicationOperationInstallationDenialKind::InvalidMutationPreconditionContract,
                &self.operation,
            )
        })
    }
}

impl super::aftermath_installation_source_seal::Sealed
    for WorthQueryApplicationOperationCompilation<'_>
{
}

impl super::WorthQueryOperationAftermathInstallationSource
    for WorthQueryApplicationOperationCompilation<'_>
{
    fn binding(&self) -> &ApplicationSchemaBindingIdentity {
        &self.binding
    }

    fn operation(&self) -> &str {
        &self.operation
    }

    fn portable_decision_reads(&self) -> Vec<ApplicationOperationDecisionReadTarget> {
        decision_reads::from_installed(&self.graph_reads)
            .expect("installed projections contain admitted atomic paths")
    }

    fn external_effect(&self) -> &InstalledExternalEffectContract {
        &self.external_effect
    }

    fn portable_aftermath(&self) -> Option<&PortableApplicationAftermathContract> {
        self.portable_aftermath.as_ref()
    }

    fn portable_reconciliation(
        &self,
    ) -> Option<&WorthQueryPortableInstalledReconciliationProcedureRecord> {
        self.portable_contract.reconciliation()
    }
}

mod sealed_input;
