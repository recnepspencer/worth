use super::*;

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
        .initialize_field(&task, TaskKey::at("TaskKey"), input.task)
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .initialize_field(&task, Title::at("Title"), input.text.clone())
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .initialize_field(&task, Status::at("Status"), "open".to_owned())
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
