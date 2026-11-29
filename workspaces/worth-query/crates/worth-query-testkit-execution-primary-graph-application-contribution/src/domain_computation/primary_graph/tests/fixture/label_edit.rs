//! Ordinary label editing for retained-operation custody courts.
use crate::domain_computation::primary_graph::tests::fixture::*;
use worth_query_declaration::facade::application_operation::*;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_declaration::facade::application_schema::*;
use worth_query_execution::facade::domain_computation::CandidateWriter;
use worth_query_execution::facade::domain_computation::DecisionReader;
use worth_query_execution::facade::domain_computation::HandlerExecutionDenial;
use worth_query_execution::facade::domain_computation::HandlerFailure;
use worth_query_execution::facade::domain_computation::OperationHandler;

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LabelEdit {
    pub status: String,
    pub label: String,
}
worth_query_declaration::worth_query_portable_type!(LabelEdit => "worth.query.test.label-edit.input.v1");
worth_query_declaration::worth_query_structured_value_binding!(
    pub LabelInput for LabelEdit {
        identity: "worth.query.test.label-edit.input.v1"
    }
);
worth_query_declaration::worth_query_operation!(
    pub EditLabel for IdentityExecutionSchema,
    input LabelInput
);
impl worth_query_declaration::facade::application_schema::OperationRequiresAbility<EditLabel>
    for ViewAccount
{
}

worth_query_declaration::worth_query_mutation_binding!(
    pub LabelBinding for LabelEdit,
    schema IdentityExecutionSchema,
    identity "worth.query.test.label-edit.binding.v1",
    input LabelInput,
    operation EditLabel,
    result LabelInput,
    idempotency String, identity "worth.query.test.label-edit.key.v1",
    decision LabelEdit,
    denial LabelInput,
    handler identity "worth.query.test.label-edit.handler.v1",
    program required,
    outputs NoApplicationMutationOutputs,
    principal IdentityBinding, mapping ExternalMapping, principal_entity Principal,
        principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope AccountStatus,
    field select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountStatus"), value label_scope,
);
pub fn label_scope(input: &LabelEdit) -> String {
    input.status.clone()
}
impl ApplicationDeclaredOperation<IdentityExecutionSchema> for EditLabel {
    fn declare_access(
        schema: ApplicationSchemaDeclarationBuilder<IdentityExecutionSchema>,
    ) -> ApplicationSchemaDeclarationBuilder<IdentityExecutionSchema> {
        schema
            .operation_projection_work_budget(Self::reference(), 16)
            .operation_requires_ability(Self::reference(), ViewAccount::reference())
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, String, _, _>(
                    ExecutionRecords,
                    Account,
                    AccountPolicy,
                    "AccountStatus",
                ),
            )
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, String, _, _>(
                    ExecutionRecords,
                    Account,
                    AccountPolicy,
                    "AccountLabel",
                ),
            )
            .operation_write(
                Self::reference(),
                select_field::<_, _, _, String, _, _>(
                    ExecutionRecords,
                    Account,
                    AccountPolicy,
                    "AccountLabel",
                ),
            )
    }
}

pub struct LabelHandler;
impl OperationHandler<IdentityExecutionSchema, LabelBinding> for LabelHandler {
    fn declared_durable_capabilities() -> Option<&'static [worth_query_execution::facade::primary_graph::WorthQueryOperationDurableCapability]>{
        use worth_query_execution::facade::primary_graph::WorthQueryOperationDurableCapability as Capability;
        Some(&[Capability::RelationalMutation])
    }
    fn decide(
        &self,
        input: &LabelEdit,
        reader: &mut DecisionReader<'_, '_, '_, IdentityExecutionSchema, LabelBinding>,
    ) -> Result<LabelEdit, HandlerFailure<LabelEdit>> {
        let account = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(
                ExecutionRecords,
                Account,
                AccountPolicy,
                "AccountStatus",
            ),
            input.status.clone(),
        ) {
            Ok(account) => account,
            Err(denial) => return Err(HandlerFailure::Execution(denial)),
        };
        match reader.field(
            &account,
            select_field::<_, _, _, String, _, _>(
                ExecutionRecords,
                Account,
                AccountPolicy,
                "AccountLabel",
            ),
        ) {
            Ok(Some(_)) => Ok(input.clone()),
            Ok(None) => Err(HandlerFailure::Domain(input.clone())),
            Err(denial) => Err(HandlerFailure::Execution(denial)),
        }
    }
    fn build_candidate(
        &self,
        _: &LabelEdit,
        decision: LabelEdit,
        writer: &mut CandidateWriter<'_, IdentityExecutionSchema, LabelBinding>,
    ) -> Result<LabelEdit, HandlerFailure<LabelEdit>> {
        let written = writer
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
                        "AccountLabel",
                    ),
                    decision.label.clone(),
                )
            });
        match written {
            Ok(()) => Ok(decision),
            Err(denial) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                denial,
            ))),
        }
    }
}

impl worth_query_declaration::facade::application_schema::OperationWrites<EditLabel>
    for AccountLabel
{
}
