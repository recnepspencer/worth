//! Mutations for whole-result live subscription courts & 64-seed DST:
//! status toggle, optional `Due` set/clear, `BlockedBy` link/unlink,
//! `Title`/`Notes` edit, `BoardGrant` status revoke/restore, and subscriber
//! principal enable/disable.
mod task_creation;
use super::queries::date;
use super::schema::*;
use task_creation::create_task;
use worth_foundational::facade::CanonicalDate;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::{
    application_operation::*, application_schema::*, authentication::*, *,
};
use worth_query_host::facade::primary_graph::*;
use worth_query_testkit_document_retention::facade::document_retention_model::operator_identity::operator_identity;

#[derive(Clone, Debug, WorthValue)]
pub struct MutateLiveBoard {
    pub project: String,
    /// 0=Status, 1=Due (due_days<0 => None), 2=Link, 3=Unlink, 4=Title, 5=Notes,
    /// 6=GrantStatus (other=1 active / 2 revoked), 7=PrincipalStatus (other=1 enabled / 0 disabled)
    pub op: u8,
    pub task: u64,
    pub other: u64,
    pub due_days: i64,
    pub text: String,
}
#[derive(Clone, Debug)]
pub struct Mutated;
#[derive(Clone, Debug)]
pub enum Denied {
    MissingEntity,
}
worth_query_structured_value_binding!(pub MutateInput for MutateLiveBoard { identity: "live-whole-result.mutate.input.v1" });
worth_query_structured_value_binding!(pub MutateResult for Mutated { identity: "live-whole-result.mutate.result.v1" });
worth_query_structured_value_binding!(pub MutateDenial for Denied { identity: "live-whole-result.mutate.denial.v1" });
worth_query_operation!(pub MutateLiveBoardOp for Schema, input MutateInput;
    writes [Status, Due, Notes, GrantStatus, MappingStatus]
);
worth_query_operation_reads!(MutateLiveBoardOp => [Contains, BlockedBy, Project, Task]);
worth_query_operation_links!(MutateLiveBoardOp => [BlockedBy, Contains]);
worth_query_operation_creates!(MutateLiveBoardOp => [Task]);
worth_query_operation_deletes!(MutateLiveBoardOp => [Task]);
worth_query_operation_unlinks!(MutateLiveBoardOp => [BlockedBy, Contains]);

pub enum Plan {
    SetStatus(WorthQueryInvariantMutationTarget<Schema, Task>, String),
    SetDue(
        WorthQueryInvariantMutationTarget<Schema, Task>,
        Option<CanonicalDate>,
    ),
    Link(
        WorthQueryInvariantMutationTarget<Schema, Task>,
        WorthQueryInvariantMutationTarget<Schema, Task>,
    ),
    Unlink(
        WorthQueryInvariantMutationTarget<Schema, Task>,
        WorthQueryInvariantMutationTarget<Schema, Task>,
    ),
    SetTitle(WorthQueryInvariantMutationTarget<Schema, Task>, String),
    SetNotes(WorthQueryInvariantMutationTarget<Schema, Task>, String),
    SetGrantStatus(WorthQueryInvariantMutationTarget<Schema, BoardGrant>, u64),
    SetPrincipalStatus(
        WorthQueryInvariantMutationTarget<Schema, ExternalMapping>,
        WorthQueryPrincipalMappingStatus,
    ),
    CreateTask(WorthQueryInvariantMutationTarget<Schema, Project>),
    DeleteTask(
        WorthQueryInvariantMutationTarget<Schema, Project>,
        WorthQueryInvariantMutationTarget<Schema, Task>,
    ),
    Noop,
}

fn mutate_project(input: &MutateLiveBoard) -> String {
    input.project.clone()
}
worth_query_mutation_binding!(pub MutateBinding for MutateLiveBoard, schema Schema,
    identity "live-whole-result.mutate.binding.v1", input MutateInput, operation MutateLiveBoardOp,
    result MutateResult, idempotency u64, identity "live-whole-result.mutate.key.v1",
    decision Plan, denial MutateDenial,
    handler identity "live-whole-result.mutate.handler.v1",
    admission ApplicationConventionalAdmission, program required,
    workflow_requirements ApplicationWorkflowExecutionRequirements::not_applicable(),
    outputs NoApplicationMutationOutputs,
    principal PrincipalBinding, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope ProjectKey, field select_field::<_, _, _, String, _, _>(Board, Project, ProjectFacts, "ProjectKey"), value mutate_project,
);

pub struct MutateHandler;
mod handler;

pub struct Registered;
mod authorization;

impl worth_query_decl::facade::application_schema::fragment::Registration<Schema> for Registered {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<Schema>, ApplicationSchemaDeclarationDenial>
    {
        let op = MutateLiveBoardOp::reference();
        Ok(authorization::register(builder)
            .operation(op.definition().no_external_effect().no_aftermath().finish())
            .operation_projection_work_budget(op, 64)
            .operation_read_entity(op, Project::reference())
            .operation_read_entity(op, Task::reference())
            .operation_read_field(
                op,
                select_field::<_, _, _, String, _, _>(Board, Project, ProjectFacts, "ProjectKey"),
            )
            .operation_read_relation(op, Contains::reference())
            .operation_read_relation(op, BlockedBy::reference())
            .operation_read_field(
                op,
                select_field::<_, _, _, u64, _, _>(Board, Task, TaskFacts, "TaskKey"),
            )
            .operation_read_field(
                op,
                select_field::<_, _, _, String, _, _>(Board, Task, TaskFacts, "Title"),
            )
            .operation_read_field(
                op,
                select_field::<_, _, _, String, _, _>(Board, Task, TaskNotes, "Notes"),
            )
            .operation_read_field(
                op,
                select_field::<_, _, _, String, _, _>(Board, Task, TaskFacts, "Status"),
            )
            .operation_read_field(
                op,
                select_field::<_, _, _, <Due as RecordSelection>::Value, _, _>(
                    Board, Task, TaskFacts, "Due",
                ),
            )
            .operation_read_field(
                op,
                select_field::<_, _, _, String, _, _>(
                    Board,
                    BoardGrant,
                    BoardGrantFacts,
                    "GrantIdentity",
                ),
            )
            .operation_read_field(
                op,
                select_field::<_, _, _, u64, _, _>(
                    Board,
                    BoardGrant,
                    BoardGrantFacts,
                    "GrantStatus",
                ),
            )
            .operation_read_field(
                op,
                select_field::<_, _, _, <ExternalIdentityField as RecordSelection>::Value, _, _>(
                    Board,
                    ExternalMapping,
                    ExternalIdentity,
                    "ExternalIdentityField",
                ),
            )
            .operation_read_field(
                op,
                select_field::<_, _, _, <MappingStatus as RecordSelection>::Value, _, _>(
                    Board,
                    ExternalMapping,
                    ExternalIdentity,
                    "MappingStatus",
                ),
            )
            .operation_write(
                op,
                select_field::<_, _, _, String, _, _>(Board, Task, TaskFacts, "Title"),
            )
            .operation_write(
                op,
                select_field::<_, _, _, String, _, _>(Board, Task, TaskNotes, "Notes"),
            )
            .operation_write(
                op,
                select_field::<_, _, _, String, _, _>(Board, Task, TaskFacts, "Status"),
            )
            .operation_write(
                op,
                select_field::<_, _, _, <Due as RecordSelection>::Value, _, _>(
                    Board, Task, TaskFacts, "Due",
                ),
            )
            .operation_write(
                op,
                select_field::<_, _, _, u64, _, _>(
                    Board,
                    BoardGrant,
                    BoardGrantFacts,
                    "GrantStatus",
                ),
            )
            .operation_write(
                op,
                select_field::<_, _, _, <MappingStatus as RecordSelection>::Value, _, _>(
                    Board,
                    ExternalMapping,
                    ExternalIdentity,
                    "MappingStatus",
                ),
            )
            .operation_link(op, BlockedBy::reference())
            .operation_unlink(op, BlockedBy::reference())
            .operation_create(op, Task::reference())
            .operation_delete(op, Task::reference())
            .operation_write(
                op,
                select_field::<_, _, _, u64, _, _>(Board, Task, TaskFacts, "TaskKey"),
            )
            .operation_link(op, Contains::reference())
            .operation_unlink(op, Contains::reference())
            .application_mutation_binding::<MutateBinding>())
    }
}
