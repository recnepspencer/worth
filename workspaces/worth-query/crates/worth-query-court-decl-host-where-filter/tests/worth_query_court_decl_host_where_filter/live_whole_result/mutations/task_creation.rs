use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;

pub(super) fn create_task(
    writer: &mut CandidateWriter<'_, Schema, MutateBinding>,
    project: &WorthQueryInvariantMutationTarget<Schema, Project>,
    input: &MutateLiveBoard,
) -> Result<(), HandlerExecutionDenial> {
    let project = writer
        .projected_entity(project)
        .map_err(HandlerExecutionDenial::new)?;
    let key = WorthQueryApplicationEntityKey::new(format!("task-{}", input.task))
        .map_err(HandlerExecutionDenial::new)?;
    let task = writer
        .create_entity_in_context(&project, Task::reference(), key)
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .initialize_field(
            &task,
            select_field::<_, _, _, u64, _, _>(Board, Task, TaskFacts, "TaskKey"),
            input.task,
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .initialize_field(
            &task,
            select_field::<_, _, _, String, _, _>(Board, Task, TaskFacts, "Title"),
            input.text.clone(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .initialize_field(
            &task,
            select_field::<_, _, _, String, _, _>(Board, Task, TaskFacts, "Status"),
            "open".to_owned(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .link(
            Contains::reference(),
            format!("contains-{}", input.task),
            &project,
            &task,
        )
        .map_err(HandlerExecutionDenial::new)
}
