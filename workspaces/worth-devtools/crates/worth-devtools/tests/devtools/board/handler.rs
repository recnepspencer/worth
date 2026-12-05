//! The owner opens, relabels and logs hours on tasks.
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryApplicationEntityKey, WorthQueryInvariantMutationTarget as Target,
    WorthQueryOperationBodyDenial as Denial,
};

use super::schema::*;

type Failure = HandlerFailure<Denial>;

/// The domain code a non-positive hours entry refuses with.
pub const HOURS_NOT_POSITIVE: &str = "board.hours_not_positive";

pub struct OpenDecision(Target<BoardSchema, Sprint>);
pub struct RelabelDecision(Target<BoardSchema, Task>);
pub struct LogHoursDecision(Target<BoardSchema, Task>, i64);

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
            let name = format!("plans-{}", input.task);
            writer.link_for_initialization(Plans::reference(), name, &sprint, &task)?;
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

pub struct LogHoursHandler;
impl OperationHandler<BoardSchema, LogHoursBinding> for LogHoursHandler {
    fn decide(
        &self,
        input: &LogHours,
        reader: &mut DecisionReader<'_, '_, '_, BoardSchema, LogHoursBinding>,
    ) -> Result<LogHoursDecision, Failure> {
        if input.hours <= 0 {
            return Err(HandlerFailure::domain_refusal(HOURS_NOT_POSITIVE, "Log a positive number of hours."));
        }
        (|| {
            let task = reader.resolve_entity(TaskRow::COL.task_id, input.task.clone())?;
            let logged: Option<i64> = reader.field(&task, TaskRow::COL.hours)?;
            let target = reader.mutation_target(&task)?;
            Ok::<_, HandlerExecutionDenial>(LogHoursDecision(
                target,
                logged.unwrap_or(0) + input.hours,
            ))
        })()
        .map_err(HandlerFailure::Execution)
    }

    fn build_candidate(
        &self,
        _input: &LogHours,
        LogHoursDecision(task, total): LogHoursDecision,
        writer: &mut CandidateWriter<'_, BoardSchema, LogHoursBinding>,
    ) -> Result<(), Failure> {
        (|| {
            let task = writer.projected_entity(&task)?;
            writer.write_field(&task, TaskRow::COL.hours, total)?;
            Ok::<_, HandlerExecutionDenial>(())
        })()
        .map_err(HandlerFailure::Execution)
    }
}
