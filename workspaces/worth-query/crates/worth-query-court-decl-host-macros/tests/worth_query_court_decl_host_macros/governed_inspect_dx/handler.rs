//! The owner opens tasks, each planned with its points, and relabels them.
use worth_query_decl::facade::application_schema::ApplicationEncodedScalarValue;
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryApplicationEntityKey, WorthQueryInvariantMutationTarget as Target,
    WorthQueryOperationBodyDenial as Denial,
};

use super::schema::*;

type Failure = HandlerFailure<Denial>;

pub struct OpenDecision(Target<BoardSchema, Sprint>);
pub struct RelabelDecision(Target<BoardSchema, Task>);

pub struct OpenTaskHandler;
impl OperationHandler<BoardSchema, OpenTaskBinding> for OpenTaskHandler {
    fn decide(
        &self,
        input: &OpenTask,
        reader: &mut DecisionReader<'_, '_, '_, BoardSchema, OpenTaskBinding>,
    ) -> Result<OpenDecision, Failure> {
        (|| {
            let sprint = reader.resolve_entity(SprintRow::COL.sprint_id, input.sprint.clone())?;
            Ok::<_, HandlerExecutionDenial>(OpenDecision(reader.mutation_target(&sprint)?))
        })()
        .map_err(HandlerFailure::Execution)
    }

    fn build_candidate(
        &self,
        input: &OpenTask,
        OpenDecision(sprint): OpenDecision,
        writer: &mut CandidateWriter<'_, BoardSchema, OpenTaskBinding>,
    ) -> Result<(), Failure> {
        (|| {
            let sprint = writer.projected_entity(&sprint)?;
            let key = WorthQueryApplicationEntityKey::new(input.task.clone())
                .map_err(HandlerExecutionDenial::new)?;
            let task = writer.create_entity(Task::reference(), key)?;
            writer.initialize_field(&task, TaskRow::COL.task_id, input.task.clone())?;
            writer.initialize_field(&task, TaskRow::COL.label, input.label.clone())?;
            writer.initialize_field(&task, TaskRow::COL.hours, 0)?;
            writer.initialize_field(&task, notes::TaskNotesRow::COL.label, input.label.clone())?;
            let name = format!("plans-{}", input.task);
            let plan = writer.link_for_initialization(Plans::reference(), name, &sprint, &task)?;
            let points = ApplicationEncodedScalarValue::try_new(input.points)
                .map_err(HandlerExecutionDenial::new)?;
            writer.initialize_relation_field(&plan, plan_points(), points)?;
            Ok::<_, HandlerExecutionDenial>(())
        })()
        .map_err(HandlerFailure::Execution)
    }
}

pub struct RelabelHandler;
impl OperationHandler<BoardSchema, RelabelBinding> for RelabelHandler {
    fn decide(
        &self,
        input: &Relabel,
        reader: &mut DecisionReader<'_, '_, '_, BoardSchema, RelabelBinding>,
    ) -> Result<RelabelDecision, Failure> {
        (|| {
            let task = reader.resolve_entity(TaskRow::COL.task_id, input.task.clone())?;
            reader.field(&task, TaskRow::COL.label)?;
            Ok::<_, HandlerExecutionDenial>(RelabelDecision(reader.mutation_target(&task)?))
        })()
        .map_err(HandlerFailure::Execution)
    }

    fn build_candidate(
        &self,
        input: &Relabel,
        RelabelDecision(task): RelabelDecision,
        writer: &mut CandidateWriter<'_, BoardSchema, RelabelBinding>,
    ) -> Result<(), Failure> {
        (|| {
            let task = writer.projected_entity(&task)?;
            writer.write_field(&task, TaskRow::COL.label, input.label.clone())?;
            Ok::<_, HandlerExecutionDenial>(())
        })()
        .map_err(HandlerFailure::Execution)
    }
}
