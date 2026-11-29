//! Revocation is an ordinary Query mutation authorized by the recorded issuer.
use super::*;
use crate::model::BankPrincipalId;
use crate::schema::{BankPrincipalBinding, BankPrincipalIdBinding, ExternalPrincipalMapping};
use crate::schema::{DeploymentRecords, ProgramDeploymentGrant, ProgramDeploymentGrantFacts};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};

use worth_query_decl::facade::{
    application_operation::*, worth_query_ability, worth_query_operation, worth_query_policy,
    worth_query_portable_type, worth_query_structured_value_binding,
};
use worth_query_host::facade::primary_graph::WorthQueryInvariantMutationTarget;
worth_query_ability!(pub RevokeProgramDeploymentGrant scoped_to ProgramDeploymentGrant, in BankSchema);
worth_query_policy!(pub ProgramDeploymentGrantIssuerPolicy in BankSchema);
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct ProgramDeploymentRevocationInput {
    pub grant_identity: String,
}

worth_query_portable_type!(ProgramDeploymentRevocationInput => "worth.bank.program-deployment-revocation-input.v1");
worth_query_structured_value_binding!(pub ProgramDeploymentRevocationInputBinding for ProgramDeploymentRevocationInput {
    identity: "worth.bank.program-deployment-revocation-input.v1"
});
worth_query_operation!(pub ProgramDeploymentRevocationOperation for BankSchema, input ProgramDeploymentRevocationInputBinding;
    access { requires_abilities: [RevokeProgramDeploymentGrant]; };
    writes [ProgramDeploymentGrantStatus]
);

#[derive(Clone, Debug)]
pub struct ProgramDeploymentRevocationIntent {
    pub input: ProgramDeploymentRevocationInput,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProgramDeploymentRevocationChanged;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProgramDeploymentRevocationDenial {
    Unchanged,
}

worth_query_structured_value_binding!(pub ProgramDeploymentRevocationChangedBinding for ProgramDeploymentRevocationChanged {
    identity: "worth.bank.program-deployment-revocation-changed.v1"
});
worth_query_structured_value_binding!(pub ProgramDeploymentRevocationDenialBinding for ProgramDeploymentRevocationDenial {
    identity: "worth.bank.program-deployment-revocation-denial.v1"
});

pub struct ProgramDeploymentRevocationBinding;

type GrantScope = ApplicationMutationFieldScope<ProgramDeploymentGrantIdentity>;

impl ApplicationMutationBinding<BankSchema> for ProgramDeploymentRevocationBinding {
    const WORKFLOW_POSTURE: worth_query_decl::facade::application_operation::WorkflowPosture<
        BankSchema,
    > = worth_query_decl::facade::application_operation::WorkflowPosture::Program;

    type Input = ProgramDeploymentRevocationInput;
    type InputBinding = ProgramDeploymentRevocationInputBinding;
    type Result = ProgramDeploymentRevocationChanged;
    type ResultBinding = ProgramDeploymentRevocationChangedBinding;
    type IdempotencyKey = u64;
    type Operation = ProgramDeploymentRevocationOperation;
    type Decision = WorthQueryInvariantMutationTarget<BankSchema, ProgramDeploymentGrant>;
    type Denial = ProgramDeploymentRevocationDenial;
    type DenialBinding = ProgramDeploymentRevocationDenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = GrantScope;
    type PrincipalBinding = BankPrincipalBinding;
    type Mapping = ExternalPrincipalMapping;
    type Principal = Principal;
    type PrincipalIdentity = BankPrincipalId;
    type PrincipalIdentityBinding = BankPrincipalIdBinding;
    type SourceExpectation = NoApplicationMutationSource;

    const IDENTITY: &'static str = "worth.bank.program-deployment-revocation-binding.v1";
    const HANDLER_IDENTITY: &'static str = "worth.bank.program-deployment-revocation-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str =
        "worth.bank.program-deployment-revocation-command.v1";

    fn scope_field() -> ProgramDeploymentGrantIdentity {
        select_field::<_, _, _, <ProgramDeploymentGrantIdentity as RecordSelection>::Value, _, _>(
            DeploymentRecords,
            ProgramDeploymentGrant,
            ProgramDeploymentGrantFacts,
            "ProgramDeploymentGrantIdentity",
        )
    }

    fn principal_binding() -> ApplicationPrincipalBindingRef<
        BankSchema,
        BankPrincipalBinding,
        ExternalPrincipalMapping,
        Principal,
        BankPrincipalId,
        BankPrincipalIdBinding,
    > {
        BankPrincipalBinding::reference()
    }
}

impl ApplicationMutationIntent<BankSchema> for ProgramDeploymentRevocationIntent {
    type Binding = ProgramDeploymentRevocationBinding;

    fn input(&self) -> &ProgramDeploymentRevocationInput {
        &self.input
    }

    fn scope_binding(&self) -> GrantScope {
        GrantScope::new(
            select_field::<_, _, _, <ProgramDeploymentGrantIdentity as RecordSelection>::Value, _, _>(
                DeploymentRecords,
                ProgramDeploymentGrant,
                ProgramDeploymentGrantFacts,
                "ProgramDeploymentGrantIdentity",
            ),
            self.input.grant_identity.clone(),
        )
    }
}

pub(super) fn install(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    schema
        .declared_operation(
            ProgramDeploymentRevocationOperation::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(ProgramDeploymentRevocationOperation::reference(), 64)
        .operation_read_field(
            ProgramDeploymentRevocationOperation::reference(),
            select_field::<_, _, _, <ProgramDeploymentGrantIdentity as RecordSelection>::Value, _, _>(DeploymentRecords, ProgramDeploymentGrant, ProgramDeploymentGrantFacts, "ProgramDeploymentGrantIdentity"),
        )
        .operation_read_field(
            ProgramDeploymentRevocationOperation::reference(),
            select_field::<_, _, _, <ProgramDeploymentGrantStatus as RecordSelection>::Value, _, _>(DeploymentRecords, ProgramDeploymentGrant, ProgramDeploymentGrantFacts, "ProgramDeploymentGrantStatus"),
        )
        .operation_write(
            ProgramDeploymentRevocationOperation::reference(),
            select_field::<_, _, _, <ProgramDeploymentGrantStatus as RecordSelection>::Value, _, _>(DeploymentRecords, ProgramDeploymentGrant, ProgramDeploymentGrantFacts, "ProgramDeploymentGrantStatus"),
        )
        .application_mutation_binding::<ProgramDeploymentRevocationBinding>()
        .ability(RevokeProgramDeploymentGrant::reference())
        .policy(ProgramDeploymentGrantIssuerPolicy::reference())
        .ability_policy(
            RevokeProgramDeploymentGrant::reference(),
            ProgramDeploymentGrantIssuerPolicy::reference(),
            [
                ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
                    .forward(ProgramDeploymentGrantGrantor::reference())
                    .allow(ProgramDeploymentGrant::reference()),
            ],
        )
}

impl
    worth_query_decl::facade::application_operation::ApplicationMutationAdmissionBinding<BankSchema>
    for ProgramDeploymentRevocationBinding
{
    type Admission =
        worth_query_decl::facade::application_operation::ApplicationConventionalAdmission;
}
