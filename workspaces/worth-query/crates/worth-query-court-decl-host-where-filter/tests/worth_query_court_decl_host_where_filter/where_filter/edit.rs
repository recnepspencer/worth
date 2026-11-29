//! One project-scoped edit rewrites a task's filter-only notes.
use super::schema::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{application_operation::*, application_schema::*, *};
use worth_query_host::facade::primary_graph::*;

#[derive(Clone, Debug, WorthValue)]
pub struct EditNotes {
    pub project: u64,
    pub task: u64,
    pub notes: String,
}
#[derive(Clone, Debug)]
pub struct Edited;
#[derive(Clone, Debug)]
pub enum Denied {
    TaskNotOwned,
}
worth_query_structured_value_binding!(pub InputBinding for EditNotes {identity:"where-filter.edit.input.v1"});
worth_query_structured_value_binding!(pub ResultBinding for Edited {identity:"where-filter.edit.result.v1"});
worth_query_structured_value_binding!(pub DenialBinding for Denied {identity:"where-filter.edit.denial.v1"});
worth_query_operation!(pub EditTask for Schema, input InputBinding;
    writes [Notes]
);
worth_query_operation_reads!(EditTask => [Contains]);
worth_query_operation_creates!(EditTask => [Project]);
fn project(input: &EditNotes) -> u64 {
    input.project
}
worth_query_mutation_binding!(pub Binding for EditNotes, schema Schema,
    identity "where-filter.edit.binding.v1", input InputBinding, operation EditTask,
    result ResultBinding, idempotency u64, identity "where-filter.edit.key.v1",
    decision WorthQueryInvariantMutationTarget<Schema, Task>, denial DenialBinding,
    handler identity "where-filter.edit.handler.v1",
    admission ApplicationConventionalAdmission, program required,
    workflow_requirements ApplicationWorkflowExecutionRequirements::not_applicable(), outputs NoApplicationMutationOutputs,
    principal PrincipalBinding, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope ProjectKey,
    field select_field::<_, _, _, u64, _, _>(Board, Project, ProjectFacts, "ProjectKey"), value project,
);

pub struct Handler;
impl OperationHandler<Schema, Binding> for Handler {
    fn decide(
        &self,
        input: &EditNotes,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
    ) -> Result<WorthQueryInvariantMutationTarget<Schema, Task>, HandlerFailure<Denied>> {
        let project = reader.scope().clone();
        let target = (|| -> Result<_, HandlerExecutionDenial> {
            reader.field(
                &project,
                select_field::<_, _, _, u64, _, _>(Board, Project, ProjectFacts, "ProjectKey"),
            )?;
            let Some(task) = reader.resolve_optional_entity(
                select_field::<_, _, _, u64, _, _>(Board, Task, TaskFacts, "TaskKey"),
                input.task,
            )?
            else {
                return Ok(None);
            };
            for relation in reader
                .relations_to(Contains::reference(), &task)
                .map_err(HandlerExecutionDenial::new)?
            {
                if relation.from().entity_id() == project.entity_id() {
                    reader.field(
                        &task,
                        select_field::<_, _, _, String, _, _>(Board, Task, TaskFacts, "Notes"),
                    )?;
                    return reader.mutation_target(&task).map(Some);
                }
            }
            Ok(None)
        })();
        match target {
            Ok(Some(target)) => Ok(target),
            Ok(None) => Err(HandlerFailure::Domain(Denied::TaskNotOwned)),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }

    fn build_candidate(
        &self,
        input: &EditNotes,
        target: WorthQueryInvariantMutationTarget<Schema, Task>,
        writer: &mut CandidateWriter<'_, Schema, Binding>,
    ) -> Result<Edited, HandlerFailure<Denied>> {
        let effect = writer
            .projected_entity(&target)
            .map_err(HandlerExecutionDenial::new)
            .and_then(|task| {
                writer
                    .write_field(
                        &task,
                        select_field::<_, _, _, String, _, _>(Board, Task, TaskFacts, "Notes"),
                        input.notes.clone(),
                    )
                    .map_err(HandlerExecutionDenial::new)
            });
        match effect {
            Ok(()) => Ok(Edited),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
}

impl worth_query_decl::facade::application_schema::fragment::Registration<Schema> for EditTask {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<Schema>, ApplicationSchemaDeclarationDenial>
    {
        let operation = EditTask::reference();
        Ok(builder
            .operation(
                operation
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .operation_projection_work_budget(operation, 32)
            .operation_read_field(
                operation,
                select_field::<_, _, _, u64, _, _>(Board, Project, ProjectFacts, "ProjectKey"),
            )
            .operation_read_relation(operation, Contains::reference())
            .operation_read_field(
                operation,
                select_field::<_, _, _, u64, _, _>(Board, Task, TaskFacts, "TaskKey"),
            )
            .operation_read_field(
                operation,
                select_field::<_, _, _, String, _, _>(Board, Task, TaskFacts, "Notes"),
            )
            .operation_create(operation, Project::reference())
            .operation_write(
                operation,
                select_field::<_, _, _, u64, _, _>(Board, Project, ProjectFacts, "ProjectKey"),
            )
            .operation_write(
                operation,
                select_field::<_, _, _, String, _, _>(Board, Task, TaskFacts, "Notes"),
            )
            .application_mutation_binding::<Binding>())
    }
}
