//! Only the actual grantor can change a grant's current disclosure/READ facts.
use super::{grants::*, *};
use worth_query_decl::facade::application_operation::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_host::facade::primary_graph::*;

#[derive(Clone, Debug, serde::Serialize)]
pub struct SetStatus {
    pub identity: String,
    pub active: bool,
    pub readable: bool,
}
#[derive(Debug)]
pub struct Changed;
#[derive(Debug)]
pub enum Denial {
    Unchanged,
}
worth_query_structured_value_binding!(pub InputBinding for SetStatus {identity:"proposal-application.grant-status.input.v1"});
worth_query_structured_value_binding!(pub ResultBinding for Changed {identity:"proposal-application.grant-status.result.v1"});
worth_query_structured_value_binding!(pub DenialBinding for Denial {identity:"proposal-application.grant-status.denial.v1"});
worth_query_operation!(pub ChangeGrant for Schema,input InputBinding;
    writes [GrantStatus]
);

impl worth_query_decl::facade::application_schema::OperationRequiresAbility<ChangeGrant>
    for ManageGrants
{
}
fn key(input: &SetStatus) -> String {
    input.identity.clone()
}
worth_query_mutation_binding!(pub Binding for SetStatus,schema Schema,
    identity "proposal-application.grant-status.binding.v1",input InputBinding,operation ChangeGrant,
    result ResultBinding,idempotency u64,identity "proposal-application.grant-status.key.v1",
    decision WorthQueryInvariantMutationTarget<Schema,Grant>,denial DenialBinding,
    handler identity "proposal-application.grant-status.handler.v1",program required,
    workflow_requirements ApplicationWorkflowExecutionRequirements::not_applicable(),outputs NoApplicationMutationOutputs,
    principal PrincipalBinding,mapping ExternalMapping,principal_entity Principal,
    principal_identity u64,identity_binding U64ApplicationValueBinding,
    scope GrantIdentity,
    field select_field::<_, _, _, String, _, _>(ProposalRecords, Grant, crate::proposal_acceptance::schema::storage_model::GrantFacts, "GrantIdentity"),value key,
);
pub struct Handler;
impl OperationHandler<Schema, Binding> for Handler {
    fn decide(
        &self,
        input: &SetStatus,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
    ) -> Result<WorthQueryInvariantMutationTarget<Schema, Grant>, HandlerFailure<Denial>> {
        let mut read = || -> Result<_, HandlerExecutionDenial> {
            let grant = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    ProposalRecords,
                    Grant,
                    crate::proposal_acceptance::schema::storage_model::GrantFacts,
                    "GrantIdentity",
                ),
                input.identity.clone(),
            )?;
            let active = reader.field(
                &grant,
                select_field::<_, _, _, u64, _, _>(
                    ProposalRecords,
                    Grant,
                    crate::proposal_acceptance::schema::storage_model::GrantFacts,
                    "GrantStatus",
                ),
            )?;
            let readable = reader.field(
                &grant,
                select_field::<_, _, _, u64, _, _>(
                    ProposalRecords,
                    Grant,
                    crate::proposal_acceptance::schema::storage_model::GrantFacts,
                    "GrantReadStatus",
                ),
            )?;
            if active == Some(u64::from(input.active))
                && readable == Some(u64::from(input.readable))
            {
                return Ok(None);
            }
            reader.mutation_target(&grant).map(Some)
        };
        match read() {
            Ok(Some(target)) => Ok(target),
            Ok(None) => Err(HandlerFailure::Domain(Denial::Unchanged)),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &SetStatus,
        target: WorthQueryInvariantMutationTarget<Schema, Grant>,
        writer: &mut CandidateWriter<'_, Schema, Binding>,
    ) -> Result<Changed, HandlerFailure<Denial>> {
        let mut apply = || -> Result<(), HandlerExecutionDenial> {
            let grant = writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .write_field(
                    &grant,
                    select_field::<_, _, _, u64, _, _>(
                        ProposalRecords,
                        Grant,
                        crate::proposal_acceptance::schema::storage_model::GrantFacts,
                        "GrantStatus",
                    ),
                    u64::from(input.active),
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .write_field(
                    &grant,
                    select_field::<_, _, _, u64, _, _>(
                        ProposalRecords,
                        Grant,
                        crate::proposal_acceptance::schema::storage_model::GrantFacts,
                        "GrantReadStatus",
                    ),
                    u64::from(input.readable),
                )
                .map_err(HandlerExecutionDenial::new)
        };
        match apply() {
            Ok(()) => Ok(Changed),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
}
pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let op = ChangeGrant::reference();
    schema
        .operation(op.definition().no_external_effect().no_aftermath().finish())
        .operation_requires_ability(op, ManageGrants::reference())
        .operation_projection_work_budget(op, 16)
        .operation_read_field(
            op,
            select_field::<_, _, _, String, _, _>(
                ProposalRecords,
                Grant,
                crate::proposal_acceptance::schema::storage_model::GrantFacts,
                "GrantIdentity",
            ),
        )
        .operation_read_field(
            op,
            select_field::<_, _, _, u64, _, _>(
                ProposalRecords,
                Grant,
                crate::proposal_acceptance::schema::storage_model::GrantFacts,
                "GrantStatus",
            ),
        )
        .operation_read_field(
            op,
            select_field::<_, _, _, u64, _, _>(
                ProposalRecords,
                Grant,
                crate::proposal_acceptance::schema::storage_model::GrantFacts,
                "GrantReadStatus",
            ),
        )
        .operation_write(
            op,
            select_field::<_, _, _, u64, _, _>(
                ProposalRecords,
                Grant,
                crate::proposal_acceptance::schema::storage_model::GrantFacts,
                "GrantStatus",
            ),
        )
        .operation_write(
            op,
            select_field::<_, _, _, u64, _, _>(
                ProposalRecords,
                Grant,
                crate::proposal_acceptance::schema::storage_model::GrantFacts,
                "GrantReadStatus",
            ),
        )
        .application_mutation_binding::<Binding>()
}
