//! A mutation whose output contract declares one exactly-one role and one
//! at-most-one role. The input names which roles the handler binds, so the
//! same installed binding shows an optional output left unbound, bound once
//! and bound twice, and a required output left unbound.

use crate::domain_computation::primary_graph::tests::fixture::*;
use worth_query_declaration::facade::application_operation::ApplicationMutationOutputContract;
use worth_query_declaration::facade::application_operation::ApplicationMutationOutputRoleDescriptor;
use worth_query_declaration::facade::application_operation::WorthQueryApplicationDeclaredOutputRole;
use worth_query_declaration::facade::application_operation::WorthQueryApplicationOutputRole;
use worth_query_declaration::facade::application_operation::WorthQueryAtMostOneOutput;
use worth_query_declaration::facade::application_operation::WorthQueryExactlyOneOutput;
use worth_query_declaration::facade::application_operation::WorthQueryPreserveOutput;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_declaration::facade::application_schema::ApplicationSchemaDeclarationBuilder;
use worth_query_declaration::facade::application_schema::U64ApplicationValueBinding;
use worth_query_execution::facade::domain_computation::CandidateWriter;
use worth_query_execution::facade::domain_computation::DecisionReader;
use worth_query_execution::facade::domain_computation::HandlerExecutionDenial;
use worth_query_execution::facade::domain_computation::HandlerFailure;
use worth_query_execution::facade::domain_computation::OperationHandler;

/// Which output roles the handler binds.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub enum OptionalOutputPlan {
    RequiredOnly,
    RequiredAndOptional,
    RequiredAndOptionalTwice,
    OptionalOnly,
    RequiredAfterIndexedAbsence,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct OptionalOutputInput {
    pub status: String,
    pub plan: OptionalOutputPlan,
}

worth_query_declaration::worth_query_portable_type!(
    OptionalOutputInput => "worth.query.test.optional-output-input.v1"
);
worth_query_declaration::worth_query_structured_value_binding!(
    pub OptionalOutputInputBinding for OptionalOutputInput {
        identity: "worth.query.test.optional-output-input.v1"
    }
);
worth_query_declaration::worth_query_operation!(
    pub OptionalOutputOperation for IdentityExecutionSchema,
    input OptionalOutputInputBinding
);
impl
    worth_query_declaration::facade::application_schema::OperationRequiresAbility<
        OptionalOutputOperation,
    > for ViewAccount
{
}

/// The role every completed mutation binds exactly once.
pub struct OptionalSubject;

impl WorthQueryApplicationOutputRole for OptionalSubject {
    type Schema = IdentityExecutionSchema;
    type Contract = OptionalOutputs;
    type Entity = Account;
    type Action = WorthQueryPreserveOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "subject";
}

/// The role a completed mutation binds at most once.
pub struct OptionalCompanion;

impl WorthQueryApplicationOutputRole for OptionalCompanion {
    type Schema = IdentityExecutionSchema;
    type Contract = OptionalOutputs;
    type Entity = Account;
    type Action = WorthQueryPreserveOutput;
    type Cardinality = WorthQueryAtMostOneOutput;
    const NAME: &'static str = "companion";
}

pub struct OptionalOutputs;

impl ApplicationMutationOutputContract<IdentityExecutionSchema> for OptionalOutputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] = &[
        <OptionalSubject as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR,
        <OptionalCompanion as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR,
    ];
}

worth_query_declaration::worth_query_mutation_binding!(
    pub OptionalOutputMutationBinding for OptionalOutputInput,
    schema IdentityExecutionSchema,
    identity "worth.query.test.optional-output-mutation.v1",
    input OptionalOutputInputBinding,
    operation OptionalOutputOperation,
    result OptionalOutputInputBinding,
    idempotency String, identity "worth.query.test.optional-output-key.v1",
    decision OptionalOutputInput,
    denial OptionalOutputInputBinding,
    handler identity "worth.query.test.optional-output-handler.v1",
    inspection_disclosure crate::domain_computation::primary_graph::tests::fixture::optional_output_binding::source_disclosure::OptionalOutputDisclosure,
    outputs OptionalOutputs,
    principal IdentityBinding,
        mapping ExternalMapping,
        principal_entity Principal,
        principal_identity u64,
        identity_binding U64ApplicationValueBinding,
    scope AccountStatus,
    field select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountStatus"),
    value optional_output_scope,
);

pub fn optional_output_scope(input: &OptionalOutputInput) -> String {
    input.status.clone()
}

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<IdentityExecutionSchema>,
) -> ApplicationSchemaDeclarationBuilder<IdentityExecutionSchema> {
    let operation = OptionalOutputOperation::reference();
    schema
        .operation(
            operation
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(operation, 8)
        .operation_requires_ability(operation, ViewAccount::reference())
        .operation_write(
            operation,
            select_field::<_, _, _, String, _, _>(
                ExecutionRecords,
                Account,
                AccountPolicy,
                "AccountStatus",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, String, _, _>(
                ExecutionRecords,
                Account,
                AccountPolicy,
                "AccountStatus",
            ),
        )
        .application_mutation_binding::<OptionalOutputMutationBinding>()
}

/// Rewrites the scoped account's status and binds the roles its input plans.
pub struct OptionalOutputHandler;

impl OperationHandler<IdentityExecutionSchema, OptionalOutputMutationBinding>
    for OptionalOutputHandler
{
    fn decide(
        &self,
        input: &OptionalOutputInput,
        reader: &mut DecisionReader<
            '_,
            '_,
            '_,
            IdentityExecutionSchema,
            OptionalOutputMutationBinding,
        >,
    ) -> Result<OptionalOutputInput, HandlerFailure<OptionalOutputInput>> {
        // The decision observes the scoped account, so the candidate may target it.
        if let Err(denial) = reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(
                ExecutionRecords,
                Account,
                AccountPolicy,
                "AccountStatus",
            ),
            input.status.clone(),
        ) {
            return Err(HandlerFailure::Execution(denial));
        }
        if input.plan == OptionalOutputPlan::RequiredAfterIndexedAbsence {
            let prepared =
                match reader.prepare_entity_selection(select_field::<_, _, _, String, _, _>(
                    ExecutionRecords,
                    Account,
                    AccountPolicy,
                    "AccountStatus",
                )) {
                    Ok(prepared) => prepared,
                    Err(denial) => return Err(HandlerFailure::Execution(denial)),
                };
            match reader.select_entities_prepared(&prepared, "pending-membership".to_owned(), 2) {
                Ok(matches) if matches.is_empty() => {}
                Ok(_) => return Err(HandlerFailure::Domain(input.clone())),
                Err(denial) => return Err(HandlerFailure::Execution(denial)),
            }
        }
        Ok(input.clone())
    }

    fn build_candidate(
        &self,
        _: &OptionalOutputInput,
        decision: OptionalOutputInput,
        writer: &mut CandidateWriter<'_, IdentityExecutionSchema, OptionalOutputMutationBinding>,
    ) -> Result<OptionalOutputInput, HandlerFailure<OptionalOutputInput>> {
        let (required, optional) = match decision.plan {
            OptionalOutputPlan::RequiredOnly => (true, 0),
            OptionalOutputPlan::RequiredAndOptional => (true, 1),
            OptionalOutputPlan::RequiredAndOptionalTwice => (true, 2),
            OptionalOutputPlan::OptionalOnly => (false, 1),
            OptionalOutputPlan::RequiredAfterIndexedAbsence => (true, 0),
        };
        let replacement = if decision.plan == OptionalOutputPlan::RequiredAfterIndexedAbsence {
            "pending-membership"
        } else {
            "reviewed"
        };
        let bound = writer
            .resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    ExecutionRecords,
                    Account,
                    AccountPolicy,
                    "AccountStatus",
                ),
                decision.status.clone(),
            )
            .and_then(|account| {
                writer.write_field(
                    &account,
                    select_field::<_, _, _, String, _, _>(
                        ExecutionRecords,
                        Account,
                        AccountPolicy,
                        "AccountStatus",
                    ),
                    replacement.to_owned(),
                )?;
                if required {
                    writer.preserve_output::<OptionalSubject>(&account)?;
                }
                for _ in 0..optional {
                    writer.preserve_output::<OptionalCompanion>(&account)?;
                }
                Ok(())
            });
        match bound {
            Ok(()) => Ok(decision),
            Err(denial) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                denial,
            ))),
        }
    }
}

#[path = "source_disclosure/mod.rs"]
pub mod source_disclosure;

impl worth_query_declaration::facade::application_schema::OperationWrites<OptionalOutputOperation>
    for AccountStatus
{
}
