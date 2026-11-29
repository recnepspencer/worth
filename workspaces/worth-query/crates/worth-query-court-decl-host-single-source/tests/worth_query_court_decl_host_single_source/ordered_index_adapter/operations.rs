//! Operations (`CreateTask`, `RenameTask`, `RescheduleTask`, `DeleteTask`) for ordered-index courts.
use super::queries::{BodyResultBinding, DaymarkContext};
use super::schema::*;
use worth_foundational::facade::WorthValue;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{
    application_operation::*, application_schema::*, worth_query_mutation_binding,
    worth_query_operation, worth_query_structured_value_binding,
};
use worth_query_host::facade::primary_graph::*;

#[derive(Clone, Debug, WorthValue)]
pub struct CreateTask {
    pub workspace: String,
    pub key: u64,
    pub title: String,
    pub start_min: i64,
    pub end_min: i64,
}
worth_query_structured_value_binding!(pub CreateTaskInput for CreateTask {
    identity: "ordered-index-adapter.create-task-input.v1",
    capture_input: true
});
worth_query_operation!(pub CreateTaskOp for DaymarkSchema, input CreateTaskInput;
    access {
        read_entities: [Workspace];
        read_fields: [select_field::<_, _, _, String, _, _>(Daymark, Workspace, WorkspaceFacts, "WorkspaceKey")];
        writes: [
            select_field::<_, _, _, u64, _, _>(Daymark, TaskItem, TaskFacts, "TaskKey"),
            select_field::<_, _, _, String, _, _>(Daymark, TaskItem, TaskFacts, "TaskTitle"),
            select_field::<_, _, _, i64, _, _>(Daymark, TaskItem, TaskFacts, "StartMin"),
            select_field::<_, _, _, i64, _, _>(Daymark, TaskItem, TaskFacts, "EndMin")
        ];
        creates: [TaskItem];
        links: [ContainsTask];
    }
);
fn create_scope(input: &CreateTask) -> String {
    input.workspace.clone()
}
worth_query_mutation_binding!(pub CreateTaskBinding for CreateTask, schema DaymarkSchema, context DaymarkContext,
    identity "ordered-index-adapter.create-task-binding.v1", input CreateTaskInput,
    operation CreateTaskOp, result BodyResultBinding,
    decision WorthQueryInvariantMutationTarget<DaymarkSchema, Workspace>,
    handler identity "ordered-index-adapter.create-task-handler.v1", program required,
    outputs NoApplicationMutationOutputs,
    scope WorkspaceKeyField, field select_field::<_, _, _, String, _, _>(Daymark, Workspace, WorkspaceFacts, "WorkspaceKey"), value create_scope,
);
pub struct CreateTaskHandler;
impl OperationHandler<DaymarkSchema, CreateTaskBinding> for CreateTaskHandler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[])
    }
    fn decide(
        &self,
        input: &CreateTask,
        reader: &mut DecisionReader<'_, '_, '_, DaymarkSchema, CreateTaskBinding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<DaymarkSchema, Workspace>,
        HandlerFailure<WorthQueryOperationBodyDenial>,
    > {
        if input.start_min >= input.end_min {
            return Err(HandlerFailure::Domain(
                WorthQueryOperationBodyDenial::InputMismatch {
                    member: "end_min".to_owned(),
                },
            ));
        }
        let result = reader
            .resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    Daymark,
                    Workspace,
                    WorkspaceFacts,
                    "WorkspaceKey",
                ),
                input.workspace.clone(),
            )
            .and_then(|ws| {
                reader.entity(&ws, Workspace::reference())?;
                reader.mutation_target(&ws)
            });
        match result {
            Ok(target) => Ok(target),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &CreateTask,
        ws_target: WorthQueryInvariantMutationTarget<DaymarkSchema, Workspace>,
        writer: &mut CandidateWriter<'_, DaymarkSchema, CreateTaskBinding>,
    ) -> Result<(), HandlerFailure<WorthQueryOperationBodyDenial>> {
        let result = (|| {
            let ws = writer.projected_entity(&ws_target)?;
            let key = WorthQueryApplicationEntityKey::new(format!("task-{}", input.key)).unwrap();
            let task = writer.create_entity_in_context(&ws, TaskItem::reference(), key)?;
            writer.initialize_field(
                &task,
                select_field::<_, _, _, u64, _, _>(Daymark, TaskItem, TaskFacts, "TaskKey"),
                input.key,
            )?;
            writer.initialize_field(
                &task,
                select_field::<_, _, _, String, _, _>(Daymark, TaskItem, TaskFacts, "TaskTitle"),
                input.title.clone(),
            )?;
            writer.initialize_field(
                &task,
                select_field::<_, _, _, i64, _, _>(Daymark, TaskItem, TaskFacts, "StartMin"),
                input.start_min,
            )?;
            writer.initialize_field(
                &task,
                select_field::<_, _, _, i64, _, _>(Daymark, TaskItem, TaskFacts, "EndMin"),
                input.end_min,
            )?;
            writer.link(
                ContainsTask::reference(),
                format!("contains-{}", input.key),
                &ws,
                &task,
            )
        })();
        match result {
            Ok(()) => Ok(()),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}

#[derive(Clone, Debug, WorthValue)]
pub struct RenameTask {
    pub key: u64,
    pub title: String,
}
worth_query_structured_value_binding!(pub RenameTaskInput for RenameTask {
    identity: "ordered-index-adapter.rename-task-input.v1",
    capture_input: true,
    fields: [required("title", title: String)]
});
worth_query_operation!(pub RenameTaskOp for DaymarkSchema, input RenameTaskInput;
    access { read_fields: [select_field::<_, _, _, u64, _, _>(Daymark, TaskItem, TaskFacts, "TaskKey")]; };
    reads [TaskItem]
);
fn rename_scope(input: &RenameTask) -> u64 {
    input.key
}
worth_query_mutation_binding!(pub RenameTaskBinding for RenameTask, schema DaymarkSchema, context DaymarkContext,
    identity "ordered-index-adapter.rename-task-binding.v1", input RenameTaskInput,
    operation RenameTaskOp, result BodyResultBinding,
    decision WorthQueryOperationBodyDecision<DaymarkSchema, TaskItem>,
    handler identity "ordered-index-adapter.rename-task-body.v1", program required,
    outputs NoApplicationMutationOutputs,
    scope TaskKeyField, field select_field::<_, _, _, u64, _, _>(Daymark, TaskItem, TaskFacts, "TaskKey"), value rename_scope,
);
pub fn rename_task_definition(
) -> ApplicationOperationDefinition<DaymarkSchema, RenameTaskOp, RenameTask> {
    let body = RenameTaskOp::reference()
        .body()
        .assign_input(
            select_field::<_, _, _, String, _, _>(Daymark, TaskItem, TaskFacts, "TaskTitle"),
            InputMember::required("title", |input: &RenameTask| &input.title),
        )
        .unwrap()
        .finish()
        .unwrap();
    RenameTaskOp::reference()
        .definition()
        .no_external_effect()
        .no_aftermath()
        .finish()
        .with_body(body)
        .unwrap()
}

#[derive(Clone, Debug, WorthValue)]
pub struct RescheduleTask {
    pub key: u64,
    pub start_min: i64,
    pub end_min: i64,
}
worth_query_structured_value_binding!(pub RescheduleTaskInput for RescheduleTask {
    identity: "ordered-index-adapter.reschedule-task-input.v1",
    capture_input: true
});
worth_query_operation!(pub RescheduleTaskOp for DaymarkSchema, input RescheduleTaskInput;
    access {
        read_entities: [TaskItem];
        read_fields: [
            select_field::<_, _, _, u64, _, _>(Daymark, TaskItem, TaskFacts, "TaskKey"),
            select_field::<_, _, _, i64, _, _>(Daymark, TaskItem, TaskFacts, "StartMin"),
            select_field::<_, _, _, i64, _, _>(Daymark, TaskItem, TaskFacts, "EndMin")
        ];
        writes: [select_field::<_, _, _, i64, _, _>(Daymark, TaskItem, TaskFacts, "StartMin"), select_field::<_, _, _, i64, _, _>(Daymark, TaskItem, TaskFacts, "EndMin")];
    }
);
fn reschedule_scope(input: &RescheduleTask) -> u64 {
    input.key
}
worth_query_mutation_binding!(pub RescheduleTaskBinding for RescheduleTask, schema DaymarkSchema, context DaymarkContext,
    identity "ordered-index-adapter.reschedule-task-binding.v1", input RescheduleTaskInput,
    operation RescheduleTaskOp, result BodyResultBinding,
    decision WorthQueryInvariantMutationTarget<DaymarkSchema, TaskItem>,
    handler identity "ordered-index-adapter.reschedule-task-handler.v1", program required,
    outputs NoApplicationMutationOutputs,
    scope TaskKeyField, field select_field::<_, _, _, u64, _, _>(Daymark, TaskItem, TaskFacts, "TaskKey"), value reschedule_scope,
);
pub struct RescheduleTaskHandler;
impl OperationHandler<DaymarkSchema, RescheduleTaskBinding> for RescheduleTaskHandler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[])
    }
    fn decide(
        &self,
        input: &RescheduleTask,
        reader: &mut DecisionReader<'_, '_, '_, DaymarkSchema, RescheduleTaskBinding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<DaymarkSchema, TaskItem>,
        HandlerFailure<WorthQueryOperationBodyDenial>,
    > {
        if input.start_min >= input.end_min {
            return Err(HandlerFailure::Domain(
                WorthQueryOperationBodyDenial::InputMismatch {
                    member: "end_min".to_owned(),
                },
            ));
        }
        let result = reader
            .resolve_entity(
                select_field::<_, _, _, u64, _, _>(Daymark, TaskItem, TaskFacts, "TaskKey"),
                input.key,
            )
            .and_then(|task| {
                reader.entity(&task, TaskItem::reference())?;
                reader.field(
                    &task,
                    select_field::<_, _, _, i64, _, _>(Daymark, TaskItem, TaskFacts, "StartMin"),
                )?;
                reader.field(
                    &task,
                    select_field::<_, _, _, i64, _, _>(Daymark, TaskItem, TaskFacts, "EndMin"),
                )?;
                reader.mutation_target(&task)
            });
        match result {
            Ok(target) => Ok(target),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &RescheduleTask,
        target: WorthQueryInvariantMutationTarget<DaymarkSchema, TaskItem>,
        writer: &mut CandidateWriter<'_, DaymarkSchema, RescheduleTaskBinding>,
    ) -> Result<(), HandlerFailure<WorthQueryOperationBodyDenial>> {
        let result = (|| {
            let task = writer.projected_entity(&target)?;
            writer.write_field(
                &task,
                select_field::<_, _, _, i64, _, _>(Daymark, TaskItem, TaskFacts, "StartMin"),
                input.start_min,
            )?;
            writer.write_field(
                &task,
                select_field::<_, _, _, i64, _, _>(Daymark, TaskItem, TaskFacts, "EndMin"),
                input.end_min,
            )
        })();
        match result {
            Ok(()) => Ok(()),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}

#[derive(Clone, Debug, WorthValue)]
pub struct DeleteTask {
    pub workspace: String,
    pub key: u64,
}
worth_query_structured_value_binding!(pub DeleteTaskInput for DeleteTask {
    identity: "ordered-index-adapter.delete-task-input.v1",
    capture_input: true
});
worth_query_operation!(pub DeleteTaskOp for DaymarkSchema, input DeleteTaskInput;
    access {
        read_entities: [Workspace, TaskItem];
        read_fields: [select_field::<_, _, _, String, _, _>(Daymark, Workspace, WorkspaceFacts, "WorkspaceKey"), select_field::<_, _, _, u64, _, _>(Daymark, TaskItem, TaskFacts, "TaskKey")];
        read_relations: [ContainsTask];
        deletes: [TaskItem];
        unlinks: [ContainsTask];
    }
);
fn delete_scope(input: &DeleteTask) -> String {
    input.workspace.clone()
}
pub struct DeleteDecision {
    ws: WorthQueryInvariantMutationTarget<DaymarkSchema, Workspace>,
    task: WorthQueryInvariantMutationTarget<DaymarkSchema, TaskItem>,
}
worth_query_mutation_binding!(pub DeleteTaskBinding for DeleteTask, schema DaymarkSchema, context DaymarkContext,
    identity "ordered-index-adapter.delete-task-binding.v1", input DeleteTaskInput,
    operation DeleteTaskOp, result BodyResultBinding,
    decision DeleteDecision,
    handler identity "ordered-index-adapter.delete-task-handler.v1", program required,
    outputs NoApplicationMutationOutputs,
    scope WorkspaceKeyField, field select_field::<_, _, _, String, _, _>(Daymark, Workspace, WorkspaceFacts, "WorkspaceKey"), value delete_scope,
);
pub struct DeleteTaskHandler;
impl OperationHandler<DaymarkSchema, DeleteTaskBinding> for DeleteTaskHandler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[])
    }
    fn decide(
        &self,
        input: &DeleteTask,
        reader: &mut DecisionReader<'_, '_, '_, DaymarkSchema, DeleteTaskBinding>,
    ) -> Result<DeleteDecision, HandlerFailure<WorthQueryOperationBodyDenial>> {
        let result = (|| {
            let ws = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    Daymark,
                    Workspace,
                    WorkspaceFacts,
                    "WorkspaceKey",
                ),
                input.workspace.clone(),
            )?;
            let task = reader.resolve_entity(
                select_field::<_, _, _, u64, _, _>(Daymark, TaskItem, TaskFacts, "TaskKey"),
                input.key,
            )?;
            reader.entity(&ws, Workspace::reference())?;
            reader.entity(&task, TaskItem::reference())?;
            reader
                .relations_from(ContainsTask::reference(), &ws)
                .map_err(HandlerExecutionDenial::new)?;
            Ok(DeleteDecision {
                ws: reader.mutation_target(&ws)?,
                task: reader.mutation_target(&task)?,
            })
        })();
        match result {
            Ok(decision) => Ok(decision),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        _: &DeleteTask,
        decision: DeleteDecision,
        writer: &mut CandidateWriter<'_, DaymarkSchema, DeleteTaskBinding>,
    ) -> Result<(), HandlerFailure<WorthQueryOperationBodyDenial>> {
        let result = (|| {
            let ws = writer.projected_entity(&decision.ws)?;
            let task = writer.projected_entity(&decision.task)?;
            writer.unlink(ContainsTask::reference(), &ws, &task)?;
            writer.delete_entity(TaskItem::reference(), &task)
        })();
        match result {
            Ok(()) => Ok(()),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}

impl worth_query_decl::facade::application_schema::OperationWrites<RescheduleTaskOp>
    for StartMinField
{
}
